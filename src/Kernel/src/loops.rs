use crate::tints::{drift, Cues};
use serde::{Deserialize, Serialize};
use serde_json::Value as V;
use std::{collections::BTreeMap as Map, panic::catch_unwind};

const NEAR: f64 = 0.002;
pub const ACTIVE: i64 = 4;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Span {
    pub end: f64,
    #[serde(default)]
    pub beats: f64,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub struct Mark {
    pub at: f64,
    pub end: f64,
    #[serde(default)]
    pub beats: f64,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Loops {
    pub hot: Map<String, Span>,
    pub memory: Vec<Mark>,
    pub active: Option<Mark>,
}

pub fn letter(kind: i64) -> Option<char> {
    match kind {
        1..=3 => Some((b'@' + kind as u8) as char),
        5..=9 => Some((b'?' + kind as u8) as char),
        _ => None,
    }
}

impl Loops {
    pub fn is_empty(&self) -> bool {
        self.hot.is_empty() && self.memory.is_empty() && self.active.is_none()
    }
    pub fn memory(&self, at: f64) -> Option<&Mark> {
        self.memory.iter().find(|mark| (mark.at - at).abs() < NEAR)
    }
    pub fn of(track: &V) -> Self {
        match &track["cueLoops"] {
            V::Null => Self::raw(track),
            own => Self::deserialize(own).unwrap_or_default(),
        }
    }
    pub fn raw(track: &V) -> Self {
        let mut out = Self::default();
        let mut flagged = None;
        for cue in track["rawCues"].as_array().into_iter().flatten() {
            let (Some(kind), Some(from), Some(to)) = (cue["kind"].as_i64(), cue["time_ms"].as_i64(), cue["loop_time_ms"].as_i64()) else { continue };
            let (up, down) = (cue["loop_numerator"].as_f64().unwrap_or(0.), cue["loop_denominator"].as_f64().unwrap_or(0.));
            let mark = Mark { at: from as f64 / 1000., end: to as f64 / 1000., beats: if up > 0. && down > 0. { up / down } else { 0. } };
            if to <= from {
                continue;
            }
            let there = |at: &V| at.as_f64().filter(|at| (at - mark.at).abs() < NEAR);
            if kind == ACTIVE {
                out.active = Some(mark);
                continue;
            }
            if let Some(slot) = letter(kind).map(String::from) {
                if there(&track["hot"][&slot]).is_none() {
                    continue;
                }
                out.hot.insert(slot, Span { end: mark.end, beats: mark.beats });
            } else if kind == 0 {
                let Some(at) = track["memory"].as_array().into_iter().flatten().find_map(there) else { continue };
                if out.memory(at).is_none() {
                    out.memory.push(Mark { at, ..mark });
                }
            } else {
                continue;
            }
            if cue["active_loop"] == true {
                flagged = Some(mark);
            }
        }
        out.memory.sort_by(|a, b| a.at.total_cmp(&b.at));
        out.active = out.active.or(flagged);
        out
    }
}

#[derive(Deserialize)]
struct Request {
    before: Cues,
    after: Cues,
    loops: Loops,
    source: Option<String>,
    target: Option<String>,
}

fn carry(r: &Request) -> Loops {
    let step = drift(&r.before, &r.after);
    let turn = if r.before.bpm > 0. && r.after.bpm > 0. { r.after.bpm / r.before.bpm * step.scale } else { 1. };
    let sized = |from: f64, end: f64, beats: f64, at: f64| (at + (end - from) * step.scale, beats * turn);
    let mut out = Loops::default();
    for (slot, span) in &r.loops.hot {
        let to = match (&r.source, &r.target) {
            (Some(source), Some(target)) if source == slot => target,
            (_, Some(target)) if target == slot => continue,
            _ => slot,
        };
        let (Some(old), Some(now)) = (r.before.hot.get(slot), r.after.hot.get(to)) else { continue };
        let (end, beats) = sized(*old, span.end, span.beats, *now);
        out.hot.insert(to.clone(), Span { end, beats });
    }
    let find = |t: f64| r.after.memory.iter().copied().find(|now| (now - t).abs() < NEAR);
    let paired = |at: f64| {
        let slot = r.before.hot.iter().find(|(_, t)| (**t - at).abs() < NEAR)?.0;
        find(*r.after.hot.get(slot)?)
    };
    for mark in &r.loops.memory {
        let Some(at) = find(step.at(mark.at)).or_else(|| find(mark.at)).or_else(|| paired(mark.at)) else { continue };
        if out.memory(at).is_none() {
            let (end, beats) = sized(mark.at, mark.end, mark.beats, at);
            out.memory.push(Mark { at, end, beats });
        }
    }
    out.memory.sort_by(|a, b| a.at.total_cmp(&b.at));
    out.active = r.loops.active.map(|mark| {
        let at = step.at(mark.at).max(0.);
        let (end, beats) = sized(mark.at, mark.end, mark.beats, at);
        Mark { at, end, beats }
    });
    out
}

unsafe fn answer(src: *const u8, len: usize, dst: *mut u8, cap: usize, work: impl FnOnce(&[u8]) -> Option<Loops> + std::panic::UnwindSafe) -> usize {
    if src.is_null() || dst.is_null() || !(1..=1_048_576).contains(&len) {
        return 0;
    }
    let input = std::slice::from_raw_parts(src, len);
    let bytes = catch_unwind(|| work(input).and_then(|loops| serde_json::to_vec(&loops).ok())).ok().flatten().filter(|bytes| bytes.len() <= cap);
    let Some(bytes) = bytes else { return 0 };
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
    bytes.len()
}

/// # Safety
/// src and dst are non-overlapping valid buffers of len and cap bytes respectively.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_loops(src: *const u8, len: usize, dst: *mut u8, cap: usize) -> usize {
    answer(src, len, dst, cap, |input| Some(Loops::raw(&serde_json::from_slice(input).ok()?)))
}

/// # Safety
/// src and dst are non-overlapping valid buffers of len and cap bytes respectively.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_loop_carry(src: *const u8, len: usize, dst: *mut u8, cap: usize) -> usize {
    answer(src, len, dst, cap, |input| Some(carry(&serde_json::from_slice(input).ok()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn raw(kind: i64, at: i64, end: i64, beats: i64, active: bool) -> V {
        json!({"kind": kind, "time_ms": at, "loop_time_ms": end, "loop_numerator": beats, "loop_denominator": i64::from(beats > 0), "active_loop": active, "color_id": 0, "color_code": 0, "comment": ""})
    }
    fn track(cues: &[V]) -> V {
        json!({"hot": {"C": 32.0, "D": 64.0}, "memory": [0.0, 32.0, 64.0], "rawCues": cues})
    }
    fn span(end: f64, beats: f64) -> Span {
        Span { end, beats }
    }
    fn mark(at: f64, end: f64, beats: f64) -> Mark {
        Mark { at, end, beats }
    }
    fn same(a: &Loops, b: &Loops) {
        let flat = |l: &Loops| {
            let mut out: Vec<(String, [f64; 3])> = l.hot.iter().map(|(s, v)| (s.clone(), [0., v.end, v.beats])).collect();
            out.extend(l.memory.iter().chain(&l.active).map(|m| ("M".into(), [m.at, m.end, m.beats])));
            out
        };
        let (x, y) = (flat(a), flat(b));
        assert!(x.len() == y.len() && x.iter().zip(&y).all(|(p, q)| p.0 == q.0 && p.1.iter().zip(q.1).all(|(u, v)| (u - v).abs() < 1e-6)), "{a:?}\n{b:?}");
    }

    #[test]
    fn every_letter_has_its_kind() {
        assert_eq!((0..12).filter_map(letter).collect::<String>(), "ABCDEFGH");
        assert_eq!((letter(3), letter(4), letter(5), letter(9)), (Some('C'), None, Some('D'), Some('H')));
    }

    #[test]
    fn rekordbox_loops_are_read_from_the_original_cues() {
        let found = Loops::of(&track(&[raw(3, 32000, 48000, 32, false), raw(0, 64000, 65500, 0, false), raw(4, 64000, 80000, 32, true), raw(0, 0, 0, 0, false)]));
        same(&found, &Loops { hot: [("C".into(), span(48., 32.))].into(), memory: vec![mark(64., 65.5, 0.)], active: Some(mark(64., 80., 32.)) });
        let flagged = Loops::of(&track(&[raw(3, 32000, 48000, 32, true)]));
        assert_eq!(flagged.active, Some(mark(32., 48., 32.)));
        assert!(Loops::of(&track(&[raw(3, 31000, 48000, 32, false), raw(0, 5000, 6000, 2, false), raw(10, 1000, 2000, 2, false)])).is_empty());
        assert!(Loops::of(&json!({"hot": {}, "memory": []})).is_empty());
    }

    #[test]
    fn own_loops_replace_the_original_ones() {
        let mut own = track(&[raw(3, 32000, 48000, 32, false)]);
        own["cueLoops"] = json!({"hot": {}, "memory": [{"at": 0.0, "end": 2.0, "beats": 4.0}]});
        same(&Loops::of(&own), &Loops { memory: vec![mark(0., 2., 4.)], ..Loops::default() });
        own["cueLoops"] = json!({});
        assert!(Loops::of(&own).is_empty());
        own["cueLoops"] = V::Null;
        assert_eq!(Loops::of(&own).hot.len(), 1);
    }

    fn cues(bpm: f64, first: f64, hot: &[(&str, f64)], memory: &[f64]) -> V {
        json!({"bpm": bpm, "first": first, "hot": hot.iter().map(|(s, t)| (s.to_string(), json!(t))).collect::<serde_json::Map<_, _>>(), "memory": memory})
    }
    fn moved(after: V, more: V) -> Loops {
        let loops = Loops { hot: [("C".into(), span(48., 32.)), ("D".into(), span(66., 4.))].into(), memory: vec![mark(64., 72., 16.)], active: Some(mark(80., 96., 32.)) };
        let mut request = json!({"before": cues(120., 0., &[("C", 32.), ("D", 64.)], &[0., 32., 64.]), "after": after, "loops": loops});
        request.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        carry(&serde_json::from_value(request).unwrap())
    }

    #[test]
    fn loops_follow_the_grid_and_the_tempo() {
        let nudge = moved(cues(120., 0.012, &[("C", 32.012), ("D", 64.012)], &[0.012, 32.012, 64.012]), json!({}));
        same(&nudge, &Loops { hot: [("C".into(), span(48.012, 32.)), ("D".into(), span(66.012, 4.))].into(), memory: vec![mark(64.012, 72.012, 16.)], active: Some(mark(80.012, 96.012, 32.)) });
        let slow = 120. / 100.;
        let tempo = moved(cues(100., 0., &[("C", 32. * slow), ("D", 64. * slow)], &[0., 32. * slow, 64. * slow]), json!({}));
        same(&tempo, &Loops { hot: [("C".into(), span(48. * slow, 32.)), ("D".into(), span(66. * slow, 4.))].into(), memory: vec![mark(64. * slow, 72. * slow, 16.)], active: Some(mark(80. * slow, 96. * slow, 32.)) });
        let double = moved(cues(240., 0., &[("C", 32.), ("D", 64.)], &[0., 32., 64.]), json!({}));
        same(&double, &Loops { hot: [("C".into(), span(48., 64.)), ("D".into(), span(66., 8.))].into(), memory: vec![mark(64., 72., 32.)], active: Some(mark(80., 96., 64.)) });
    }

    #[test]
    fn a_moved_cue_takes_its_loop_along_and_a_new_one_has_none() {
        let after = cues(120., 0., &[("C", 40.), ("D", 64.)], &[0., 40., 64.]);
        same(&moved(after.clone(), json!({})), &Loops { hot: [("C".into(), span(56., 32.)), ("D".into(), span(66., 4.))].into(), memory: vec![mark(64., 72., 16.)], active: Some(mark(80., 96., 32.)) });
        assert_eq!(moved(after, json!({"target": "C"})).hot.keys().collect::<Vec<_>>(), ["D"]);
        let renamed = moved(cues(120., 0., &[("D", 32.)], &[0., 32., 64.]), json!({"source": "C", "target": "D"}));
        same(&renamed, &Loops { hot: [("D".into(), span(48., 32.))].into(), memory: vec![mark(64., 72., 16.)], active: Some(mark(80., 96., 32.)) });
        assert!(moved(cues(120., 0., &[], &[]), json!({})).hot.is_empty());
    }

    #[test]
    fn a_broken_request_is_refused() {
        let mut out = [7u8; 256];
        assert_eq!(unsafe { nu_studio_loops(b"{".as_ptr(), 1, out.as_mut_ptr(), 256) }, 0);
        assert_eq!(unsafe { nu_studio_loop_carry(b"{}".as_ptr(), 2, out.as_mut_ptr(), 256) }, 0);
        let good = track(&[raw(3, 32000, 48000, 32, false)]).to_string();
        assert_eq!(unsafe { nu_studio_loops(good.as_ptr(), good.len(), out.as_mut_ptr(), 8) }, 0);
        assert_eq!(out, [7; 256]);
        let n = unsafe { nu_studio_loops(good.as_ptr(), good.len(), out.as_mut_ptr(), 256) };
        assert_eq!(&out[..n], br#"{"hot":{"C":{"end":48.0,"beats":32.0}},"memory":[],"active":null}"#);
    }
}
