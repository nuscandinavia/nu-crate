use crate::preview::{HOT, MEMORY};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap as Map, ffi::{c_char, CStr}, panic::catch_unwind};

const HOT_NAMES: [(u8, &CStr); 16] = [
    (42, c"Red"), (38, c"Orange"), (32, c"Gold"), (30, c"Yellow"), (26, c"Lime"), (22, c"Green"), (18, c"Emerald"),
    (14, c"Teal"), (9, c"Cyan"), (5, c"Sky"), (62, c"Indigo"), (60, c"Lavender"), (56, c"Violet"), (49, c"Magenta"),
    (45, c"Pink"), (1, c"Blue"),
];
const MEMORY_NAMES: [(u8, &CStr); 9] = [
    (0, c"No color"), (2, c"Red"), (3, c"Orange"), (4, c"Yellow"), (5, c"Green"), (6, c"Aqua"), (7, c"Blue"), (8, c"Purple"), (1, c"Pink"),
];
const FREE: usize = 14;
const NEAR: f64 = 0.002;

fn names(memory: bool) -> &'static [(u8, &'static CStr)] {
    if memory { &MEMORY_NAMES } else { &HOT_NAMES }
}

pub fn name(memory: bool, code: u8) -> Option<&'static CStr> {
    names(memory).iter().find(|row| row.0 == code).map(|row| row.1)
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct Picks {
    pub hot: Map<String, u8>,
    pub memory: Vec<Mark>,
}
#[derive(Deserialize, Clone)]
pub struct Mark {
    pub at: f64,
    pub color: u8,
}
impl Picks {
    pub fn memory(&self, at: f64) -> Option<u8> {
        self.memory.iter().find(|mark| (mark.at - at).abs() < NEAR).map(|mark| mark.color)
    }
}

#[derive(Deserialize)]
pub(crate) struct Cues {
    pub(crate) bpm: f64,
    pub(crate) first: f64,
    pub(crate) hot: Map<String, f64>,
    pub(crate) memory: Vec<f64>,
}
#[derive(Deserialize)]
struct Request {
    before: Cues,
    after: Cues,
    picks: Picks,
    source: Option<String>,
    target: Option<String>,
    placed: bool,
}
#[derive(Serialize, Debug, PartialEq, Default)]
struct Kept {
    hot: Map<String, u8>,
    memory: Vec<(usize, u8)>,
}

#[derive(Clone, Copy)]
pub(crate) struct Move {
    pub(crate) scale: f64,
    from: f64,
    to: f64,
}
impl Move {
    const STAY: Self = Self { scale: 1., from: 0., to: 0. };
    pub(crate) fn at(self, t: f64) -> f64 {
        self.to + (t - self.from) * self.scale
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < NEAR
}

fn moves(a: &Cues, b: &Cues) -> Vec<Move> {
    let mut all = vec![Move::STAY];
    if ![a.bpm, b.bpm].iter().all(|bpm| (20.0..=400.0).contains(bpm)) {
        return all;
    }
    let beat = 60. / b.bpm;
    let (plain, turned) = (a.bpm / b.bpm, a.bpm / b.bpm * (b.bpm / a.bpm).log2().round().exp2());
    for unit in [beat * 4., beat, f64::INFINITY] {
        let gap = b.first - a.first;
        let to = if unit.is_finite() { b.first - (gap / unit).round() * unit } else { b.first };
        all.extend([plain, turned].map(|scale| Move { scale, from: a.first, to }));
    }
    all
}

pub(crate) fn drift(before: &Cues, after: &Cues) -> Move {
    let score = |step: &Move| {
        before.hot.iter().filter(|(slot, t)| after.hot.get(*slot).is_some_and(|now| near(step.at(**t), *now))).count()
            + before.memory.iter().filter(|t| after.memory.iter().any(|now| near(step.at(**t), *now))).count()
    };
    let mut best = (Move::STAY, 0);
    for step in moves(before, after) {
        let found = score(&step);
        if found > best.1 {
            best = (step, found);
        }
    }
    best.0
}

fn carry(r: &Request) -> Kept {
    let renamed = |slot: &String| match (&r.source, &r.target) {
        (Some(source), Some(target)) if source == slot => Some(target.clone()),
        (Some(_), Some(target)) if target == slot => None,
        _ => Some(slot.clone()),
    };
    let best = drift(&r.before, &r.after);
    let same = |old: f64, now: f64| near(best.at(old), now) || near(old, now);
    let mut kept = Kept::default();
    for (slot, color) in &r.picks.hot {
        let Some(to) = renamed(slot) else { continue };
        let (Some(old), Some(now)) = (r.before.hot.get(slot), r.after.hot.get(&to)) else { continue };
        if !r.placed || same(*old, *now) {
            kept.hot.insert(to, *color);
        }
    }
    let find = |t: f64| r.after.memory.iter().position(|now| near(t, *now));
    let mut memory = Map::new();
    for mark in &r.picks.memory {
        let paired = || {
            let slot = r.before.hot.iter().find(|(_, t)| near(**t, mark.at)).and_then(|(slot, _)| renamed(slot))?;
            find(*r.after.hot.get(&slot)?)
        };
        if let Some(at) = find(best.at(mark.at)).or_else(|| find(mark.at)).or_else(|| if r.placed { None } else { paired() }) {
            memory.entry(at).or_insert(mark.color);
        }
    }
    kept.memory = memory.into_iter().collect();
    kept
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_cue_palette(memory: bool, out: *mut u32, cap: usize) -> usize {
    let (table, list): (&[u32], _) = if memory { (&MEMORY, &MEMORY_NAMES[..]) } else { (&HOT, &HOT_NAMES[..FREE]) };
    if out.is_null() || cap < list.len() {
        return 0;
    }
    for (i, (code, _)) in list.iter().enumerate() {
        out.add(i).write(u32::from(*code) << 24 | table[*code as usize]);
    }
    list.len()
}

#[no_mangle]
extern "C" fn nu_studio_cue_name(memory: bool, code: u8) -> *const c_char {
    name(memory, code).map_or(std::ptr::null(), CStr::as_ptr)
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_cue_voiced(spans: *const f64, count: usize, from: f64, to: f64) -> bool {
    !spans.is_null() && std::slice::from_raw_parts(spans, count * 2).chunks_exact(2).any(|q| q[1].min(to) - q[0].max(from) >= 1.)
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_cue_carry(src: *const u8, len: usize, dst: *mut u8, cap: usize) -> usize {
    if src.is_null() || dst.is_null() || !(1..=1_048_576).contains(&len) {
        return 0;
    }
    catch_unwind(|| {
        let request = serde_json::from_slice(std::slice::from_raw_parts(src, len)).ok()?;
        let bytes = serde_json::to_vec(&carry(&request)).ok()?;
        if bytes.len() > cap {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        Some(bytes.len())
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value as V};

    fn cues(bpm: f64, first: f64, hot: &[(&str, f64)], memory: &[f64]) -> V {
        json!({"bpm": bpm, "first": first, "hot": hot.iter().map(|(s, t)| (s.to_string(), json!(t))).collect::<serde_json::Map<_, _>>(), "memory": memory})
    }
    fn picks() -> V {
        json!({"hot": {"C": 42, "E": 22}, "memory": [{"at": 32.0, "color": 5}, {"at": 48.0, "color": 0}]})
    }
    fn run(before: &V, after: &V, more: V) -> Kept {
        let mut request = json!({"before": before, "after": after, "picks": picks(), "placed": false});
        request.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        carry(&serde_json::from_value(request).unwrap())
    }
    fn kept(hot: &[(&str, u8)], memory: &[(usize, u8)]) -> Kept {
        Kept { hot: hot.iter().map(|(s, c)| (s.to_string(), *c)).collect(), memory: memory.to_vec() }
    }
    fn base() -> V {
        cues(120., 0., &[("C", 32.), ("E", 64.), ("G", 41.)], &[0., 32., 48., 64.])
    }

    #[test]
    fn the_palettes_are_the_ones_rekordbox_offers() {
        let read = |memory| {
            let mut out = [0u32; 16];
            let n = unsafe { nu_studio_cue_palette(memory, out.as_mut_ptr(), 16) };
            out[..n].to_vec()
        };
        let (hot, memory) = (read(false), read(true));
        assert_eq!((hot.len(), memory.len()), (14, 9));
        assert_eq!((hot[0], memory[0], memory[8]), (42 << 24 | 0xe82828, 0xff0000, 1 << 24 | 0xff2ea8));
        let mut offered: Vec<u8> = HOT_NAMES.iter().map(|row| row.0).collect();
        offered.sort();
        assert_eq!(offered, [1, 5, 9, 14, 18, 22, 26, 30, 32, 38, 42, 45, 49, 56, 60, 62]);
        for memory in [false, true] {
            let mut labels: Vec<_> = names(memory).iter().map(|row| row.1).collect();
            labels.sort();
            labels.dedup();
            assert_eq!(labels.len(), names(memory).len());
        }
        assert_eq!(unsafe { nu_studio_cue_palette(false, [0u32; 4].as_mut_ptr(), 4) }, 0);
        assert!(nu_studio_cue_name(true, 9).is_null() && nu_studio_cue_name(false, 2).is_null());
    }

    #[test]
    fn colors_move_with_the_grid_and_the_tempo() {
        let all = kept(&[("C", 42), ("E", 22)], &[(1, 5), (2, 0)]);
        let a = base();
        assert_eq!(run(&a, &a, json!({})), all);
        for by in [0.001, 0.012, 0.25, -0.012, 0.5, 1.0] {
            let first = f64::rem_euclid(by, 2.);
            let b = cues(120., first, &[("C", 32. + by), ("E", 64. + by), ("G", 41.)], &[by.max(0.), 32. + by, 48. + by, 64. + by]);
            for placed in [false, true] {
                assert_eq!(run(&a, &b, json!({"placed": placed})), all, "{by} {placed}");
            }
        }
        for bpm in [119.97, 121., 128., 150., 60., 240., 240.05] {
            for scale in [120. / bpm, 120. / bpm * f64::exp2(f64::log2(bpm / 120.).round())] {
                let b = cues(bpm, 0., &[("C", 32. * scale), ("E", 64. * scale), ("G", 41.)], &[0., 32. * scale, 48. * scale, 64. * scale]);
                assert_eq!(run(&a, &b, json!({})), all, "{bpm} {scale}");
            }
        }
        let unset = cues(0., 0., &[("C", 32.), ("E", 64.)], &[0., 32., 48., 64.]);
        assert_eq!(run(&unset, &base(), json!({})), all);
    }

    #[test]
    fn a_moved_cue_keeps_its_color_and_a_replaced_one_does_not() {
        let a = base();
        let b = cues(120., 0., &[("C", 40.), ("E", 64.), ("G", 41.)], &[8., 40., 48., 64.]);
        assert_eq!(run(&a, &b, json!({})), kept(&[("C", 42), ("E", 22)], &[(1, 5), (2, 0)]));
        assert_eq!(run(&a, &b, json!({"placed": true})), kept(&[("E", 22)], &[(2, 0)]));
        let gone = cues(120., 0., &[("E", 64.)], &[0., 64.]);
        assert_eq!(run(&a, &gone, json!({})), kept(&[("E", 22)], &[]));
        assert_eq!(run(&a, &cues(120., 0., &[], &[]), json!({})), Kept::default());
    }

    #[test]
    fn a_new_letter_takes_the_color_along() {
        let a = base();
        let b = cues(120., 0., &[("D", 32.), ("E", 64.), ("G", 41.)], &[0., 32., 48., 64.]);
        assert_eq!(run(&a, &b, json!({"source": "C", "target": "D"})).hot, kept(&[("D", 42), ("E", 22)], &[]).hot);
        let b = cues(120., 0., &[("E", 32.), ("G", 41.)], &[0., 32., 48., 64.]);
        assert_eq!(run(&a, &b, json!({"source": "C", "target": "E"})).hot, kept(&[("E", 42)], &[]).hot);
        let b = cues(120., 0., &[("C", 41.), ("E", 64.)], &[0., 32., 48., 64.]);
        assert_eq!(run(&a, &b, json!({"source": "G", "target": "C"})).hot, kept(&[("E", 22)], &[]).hot);
    }

    #[test]
    fn a_second_of_singing_makes_a_cue_vocal() {
        let spans = [10., 12., 30., 30.5];
        let sung = |from, to| unsafe { nu_studio_cue_voiced(spans.as_ptr(), 2, from, to) };
        assert!(sung(0., 40.) && sung(11., 40.) && !sung(11.5, 40.) && !sung(12., 40.) && !sung(0., 10.5));
        assert!(!unsafe { nu_studio_cue_voiced(std::ptr::null(), 0, 0., 40.) });
    }

    #[test]
    fn a_broken_request_is_refused() {
        let mut out = [7u8; 64];
        for bad in ["", "{}", "[]", "{\"before\":1}"] {
            assert_eq!(unsafe { nu_studio_cue_carry(bad.as_ptr(), bad.len(), out.as_mut_ptr(), 64) }, 0);
        }
        let good = json!({"before": base(), "after": base(), "picks": picks(), "placed": false}).to_string();
        assert_eq!(unsafe { nu_studio_cue_carry(good.as_ptr(), good.len(), out.as_mut_ptr(), 4) }, 0);
        assert_eq!(out, [7; 64]);
        let n = unsafe { nu_studio_cue_carry(good.as_ptr(), good.len(), out.as_mut_ptr(), 64) };
        assert_eq!(&out[..n], br#"{"hot":{"C":42,"E":22},"memory":[[1,5],[2,0]]}"#);
    }
}
