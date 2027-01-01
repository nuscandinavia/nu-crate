use crate::loops::{Loops, Mark};
use crate::tints::{name, Picks};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap as Map, panic::catch_unwind};

#[derive(Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase", default)]
struct Side {
    bpm: f64,
    first: f64,
    hot: Map<String, f64>,
    memory: Vec<f64>,
    pink_hot: Vec<String>,
    pink_memory: Vec<f64>,
    cue_colors: Picks,
    cue_loops: Loops,
    info: Map<String, String>,
}
#[derive(Deserialize)]
struct Request {
    before: Side,
    after: Side,
}
#[derive(Serialize, Default, Debug, PartialEq)]
struct Difference {
    layout: Vec<String>,
    info: Vec<String>,
}

const INFO: [(&str, bool); 23] = [
    ("Key", true), ("Genre", true), ("Style", true), ("Rating", true), ("Color", true), ("Release date", true),
    ("Title", false), ("Artist", false), ("Comments", false), ("Analysis note", false), ("Cover", false),
    ("Album", true), ("Album artist", true), ("Remixer", true), ("Label", true), ("Year", true), ("Track number", true), ("Disc", true),
    ("Original artist", true), ("Composer", true), ("Lyricist", true), ("Mix name", true), ("ISRC", true),
];

fn plain(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    if places == 0 { text } else { text.trim_end_matches('0').trim_end_matches('.').to_string() }
}

fn signed(value: f64, places: usize) -> String {
    format!("{}{}", if value < 0. { "−" } else { "+" }, plain(value.abs(), places))
}

fn units(value: f64, places: usize, unit: &str) -> String {
    let text = signed(value, places);
    let one = &text[text.chars().next().map_or(0, char::len_utf8)..] == "1";
    format!("{text} {unit}{}", if one { "" } else { "s" })
}

fn milliseconds(value: f64) -> String {
    format!("{} ms", signed(value, if value.abs() < 9.95 { 1 } else { 0 }))
}

fn plural(n: usize, unit: &str) -> String {
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

struct Grids {
    beat: f64,
    nudge: f64,
    turn: i64,
    same_tempo: bool,
    before: (f64, f64),
    after: (f64, f64),
}

impl Grids {
    fn new(a: &Side, b: &Side) -> Option<Self> {
        let good = |side: &Side| (20.0..=400.0).contains(&side.bpm) && side.first.is_finite();
        if !good(a) || !good(b) {
            return None;
        }
        let beat = 60. / b.bpm;
        let same_tempo = (a.bpm - b.bpm).abs() < 0.0005;
        let gap = b.first - a.first;
        let beats = (gap / beat).round();
        Some(Self {
            beat, same_tempo, nudge: gap - beats * beat,
            turn: match (beats as i64).rem_euclid(4) { 3 => -1, turn => turn },
            before: (a.first, a.bpm / 60.), after: (b.first, b.bpm / 60.),
        })
    }
    fn moved(&self, a: f64, b: f64) -> f64 {
        if (a - b).abs() < 0.002 {
            return 0.;
        }
        let beats = if self.same_tempo {
            (b - a - self.nudge) / self.beat
        } else {
            (b - self.after.0) * self.after.1 - (a - self.before.0) * self.before.1
        };
        let along = self.turn as f64;
        if beats.abs() * self.beat < 0.002 || self.same_tempo && self.turn != 0 && (beats - along).abs() * self.beat < 0.002 { 0. } else { beats }
    }
    fn step(&self, beats: f64) -> String {
        let near = |value: f64| (value - value.round()).abs() < 0.02;
        if near(beats / 4.) && beats.abs() > 2. {
            units((beats / 4.).round(), 0, "bar")
        } else if beats.abs() * self.beat < 0.06 {
            milliseconds(beats * self.beat * 1000.)
        } else {
            units(beats, 2, "beat")
        }
    }
    fn place(&self, at: f64) -> String {
        let beats = ((at - self.after.0) * self.after.1 + 0.02).floor() as i64;
        format!("{}.{}", beats.div_euclid(4) + 1, beats.rem_euclid(4) + 1)
    }
}

fn layout(a: &Side, b: &Side) -> Vec<String> {
    let mut out = vec![];
    let Some(grids) = Grids::new(a, b) else {
        return out;
    };
    if !grids.same_tempo {
        out.push(format!("{} → {} BPM", plain(a.bpm, 3), plain(b.bpm, 3)));
    }
    if grids.turn != 0 {
        out.push(format!("Downbeat {}", units(grids.turn as f64, 0, "beat")));
    }
    if grids.nudge.abs() >= 0.00005 {
        out.push(format!("Grid {}", milliseconds(grids.nudge * 1000.)));
    }
    let mut steps: Vec<(String, Vec<&str>)> = vec![];
    let (mut kept, mut moved, mut last) = (0, 0, 0.);
    for (slot, at) in &a.hot {
        let Some(new) = b.hot.get(slot) else { continue };
        kept += 1;
        let beats = grids.moved(*at, *new);
        if beats == 0. {
            continue;
        }
        moved += 1;
        last = *new;
        let step = grids.step(beats);
        match steps.iter_mut().find(|row| row.0 == step) {
            Some(row) => row.1.push(slot),
            None => steps.push((step, vec![slot])),
        }
    }
    if moved == kept && moved > 3 && steps.len() == 1 {
        out.push(format!("All hot cues {}", steps[0].0));
    } else if steps.len() > 2 || moved > 5 {
        out.push(format!("{moved} of {kept} hot cues moved"));
    } else {
        for (step, slots) in &steps {
            let place = if moved == 1 { format!(" to {}", grids.place(last)) } else { String::new() };
            out.push(format!("{} {step}{place}", slots.join(", ")));
        }
    }
    for (from, to, word) in [(a, b, "added"), (b, a, "removed")] {
        let slots: Vec<&str> = to.hot.keys().filter(|slot| !from.hot.contains_key(*slot)).map(String::as_str).collect();
        match slots.len() {
            0 => {}
            1..=3 => out.push(format!("{} {word}", slots.join(", "))),
            n => out.push(format!("{} {word}", plural(n, "hot cue"))),
        }
    }
    let found = |list: &[f64], at: f64, back: bool| {
        list.iter().any(|other| if back { grids.moved(at, *other) } else { grids.moved(*other, at) } == 0.)
    };
    let fresh = b.memory.iter().filter(|at| !found(&a.memory, **at, false)).count();
    let gone = a.memory.iter().filter(|at| !found(&b.memory, **at, true)).count();
    match (a.memory.len(), b.memory.len()) {
        (0, 0) => {}
        (0, n) => out.push(format!("{} added", plural(n, "memory cue"))),
        (n, 0) => out.push(format!("{} removed", plural(n, "memory cue"))),
        (n, m) if n != m => out.push(format!("{n} → {}", plural(m, "memory cue"))),
        _ if fresh.max(gone) > 0 => out.push(format!("{} moved", plural(fresh.max(gone), "memory cue"))),
        _ => {}
    }
    let word = |memory: bool, code: Option<u8>, pink: bool| {
        code.and_then(|code| name(memory, code)).and_then(|name| name.to_str().ok()).map_or(if pink { "pink" } else { "blue" }.to_string(), str::to_lowercase)
    };
    let tint = |side: &Side, slot: &String| word(false, side.cue_colors.hot.get(slot).copied(), side.pink_hot.contains(slot));
    let turned: Vec<&String> = a.hot.keys().filter(|slot| b.hot.contains_key(*slot) && tint(a, slot) != tint(b, slot)).collect();
    let pink = |side: &Side, at: f64| word(true, side.cue_colors.memory(at), side.pink_memory.contains(&at));
    let marks = a.memory.iter().flat_map(|at| b.memory.iter().map(move |other| (*at, *other)))
        .filter(|(at, other)| grids.moved(*at, *other) == 0. && pink(a, *at) != pink(b, *other)).count();
    if marks == 0 && !turned.is_empty() && turned.len() <= 3 && turned.iter().all(|slot| tint(b, slot) == tint(b, turned[0])) {
        let names: Vec<&str> = turned.iter().map(|slot| slot.as_str()).collect();
        out.push(format!("{} now {}", names.join(", "), tint(b, turned[0])));
    } else if turned.len() + marks > 0 {
        out.push(format!("{} changed", plural(turned.len() + marks, "cue color")));
    }
    out.extend(loops(a, b, &grids));
    out
}

fn loops(a: &Side, b: &Side, grids: &Grids) -> Vec<String> {
    let pace = if b.bpm > 0. { a.bpm / b.bpm } else { 1. };
    let same = |old: f64, new: f64| (old - new).abs() < 0.002 || (old * pace - new).abs() < 0.002;
    let size = |beats: f64, length: f64| if beats > 0. { plural_beats(beats) } else { format!("{} s", plain(length, 2)) };
    let hot = |side: &Side, slot: &String| side.cue_loops.hot.get(slot).zip(side.hot.get(slot)).map(|(span, at)| (span.beats, span.end - at));
    let mut out = vec![];
    for slot in a.hot.keys().chain(b.hot.keys().filter(|slot| !a.hot.contains_key(*slot))) {
        match (hot(a, slot), hot(b, slot)) {
            (None, Some((beats, length))) => out.push(format!("Loop {slot}, {}", size(beats, length))),
            (Some(_), None) if b.hot.contains_key(slot) => out.push(format!("Loop {slot} removed")),
            (Some(old), Some(new)) if !same(old.1, new.1) => out.push(format!("Loop {slot} {} → {}", size(old.0, old.1), size(new.0, new.1))),
            _ => {}
        }
    }
    let alike = |x: &Mark, y: &Mark| grids.moved(x.at, y.at) == 0. && same(x.end - x.at, y.end - y.at);
    let (old, new) = (&a.cue_loops, &b.cue_loops);
    let fresh = new.memory.iter().filter(|mark| !old.memory.iter().any(|was| alike(was, mark))).count();
    let gone = old.memory.iter().filter(|mark| !new.memory.iter().any(|now| alike(mark, now))).count();
    match (old.memory.len(), new.memory.len()) {
        (n, m) if m > n => out.push(format!("{} added", plural(m - n, "memory loop"))),
        (n, m) if m < n => out.push(format!("{} removed", plural(n - m, "memory loop"))),
        _ if fresh.max(gone) > 0 => out.push(format!("{} changed", plural(fresh.max(gone), "memory loop"))),
        _ => {}
    }
    match (&old.active, &new.active) {
        (None, Some(_)) => out.push("Active loop set".into()),
        (Some(_), None) => out.push("Active loop removed".into()),
        (Some(x), Some(y)) if !alike(x, y) => out.push("Active loop changed".into()),
        _ => {}
    }
    out
}

fn plural_beats(beats: f64) -> String {
    format!("{} beat{}", plain(beats, 3), if beats == 1. { "" } else { "s" })
}

fn info(a: &Side, b: &Side) -> Vec<String> {
    let text = |side: &Side, name: &str| side.info.get(name).cloned().unwrap_or_default();
    INFO.iter().filter_map(|(name, values)| {
        let (old, new) = (text(a, name), text(b, name));
        if old == new {
            return None;
        }
        if !values {
            return Some(name.to_string());
        }
        Some(match (old.is_empty(), new.is_empty()) {
            (true, _) => format!("{name} {new}"),
            (_, true) => format!("{name} removed"),
            _ => format!("{name} {old} → {new}"),
        })
    }).collect()
}

/// # Safety
/// src and dst are non-overlapping valid buffers of len and cap bytes respectively.
/// Failure returns zero and leaves the destination untouched.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_difference(src: *const u8, len: usize, dst: *mut u8, cap: usize) -> usize {
    if src.is_null() || dst.is_null() || !(1..=1_048_576).contains(&len) {
        return 0;
    }
    catch_unwind(|| {
        let Request { before, after } = serde_json::from_slice(std::slice::from_raw_parts(src, len)).ok()?;
        let bytes = serde_json::to_vec(&Difference { layout: layout(&before, &after), info: info(&before, &after) }).ok()?;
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
    use crate::loops::Span;

    fn side() -> Side {
        let bar = |n: f64| n * 2.;
        Side {
            bpm: 120., first: 0.,
            hot: [("A", 0.), ("B", 16.), ("C", 32.), ("D", 64.), ("E", 80.), ("F", 48.), ("G", 90.), ("H", 112.)]
                .map(|(slot, at)| (slot.to_string(), bar(at))).into(),
            memory: [0., 16., 32., 48., 64., 80.].map(bar).into(),
            pink_hot: vec!["C".into()], pink_memory: vec![bar(32.)], cue_colors: Picks::default(), cue_loops: Loops::default(), info: Map::new(),
        }
    }
    fn check(change: impl Fn(&mut Side), wanted: &[&str]) {
        let (a, mut b) = (side(), side());
        change(&mut b);
        assert_eq!(layout(&a, &b), wanted);
    }
    fn shift(side: &mut Side, by: f64) {
        side.first += by;
        side.hot.values_mut().chain(&mut side.memory).chain(&mut side.pink_memory).for_each(|at| *at += by);
    }

    #[test]
    fn loops_are_told_in_few_words() {
        let span = |end, beats| Span { end, beats };
        let mark = |at, end, beats| Mark { at, end, beats };
        check(|b| { b.cue_loops.hot.insert("C".into(), span(80., 32.)); }, &["Loop C, 32 beats"]);
        check(|b| b.cue_loops.memory = vec![mark(32., 40., 16.)], &["1 memory loop added"]);
        check(|b| b.cue_loops.active = Some(mark(64., 80., 32.)), &["Active loop set"]);
        let mut a = side();
        a.cue_loops = Loops { hot: [("C".into(), span(80., 32.)), ("D".into(), span(129.5, 0.))].into(), memory: vec![mark(32., 40., 16.)], active: Some(mark(64., 80., 32.)) };
        let mut b = a.clone();
        assert_eq!(layout(&a, &b), [""; 0]);
        b.cue_loops.hot.insert("C".into(), span(72., 16.));
        b.cue_loops.hot.remove("D");
        b.cue_loops.memory[0].end = 48.;
        b.cue_loops.active = None;
        assert_eq!(layout(&a, &b), ["Loop C 32 beats → 16 beats", "Loop D removed", "1 memory loop changed", "Active loop removed"]);
        assert_eq!(layout(&b, &a)[1], "Loop D, 1.5 s");
        let mut moved = a.clone();
        shift(&mut moved, 0.012);
        moved.cue_loops.hot.values_mut().for_each(|span| span.end += 0.012);
        moved.cue_loops.memory.iter_mut().chain(&mut moved.cue_loops.active).for_each(|mark| (mark.at, mark.end) = (mark.at + 0.012, mark.end + 0.012));
        assert_eq!(layout(&a, &moved), ["Grid +12 ms"]);
        let mut gone = a.clone();
        gone.hot.remove("C");
        gone.cue_loops.hot.remove("C");
        assert_eq!(layout(&a, &gone), ["C removed"]);
    }

    #[test]
    fn a_grid_move_is_not_a_cue_move() {
        check(|_| {}, &[]);
        check(|b| shift(b, 0.012), &["Grid +12 ms"]);
        check(|b| shift(b, -0.0004), &["Grid −0.4 ms"]);
        check(|b| b.first = 0.012, &["Grid +12 ms"]);
        check(|b| shift(b, 0.5), &["Downbeat +1 beat"]);
        check(|b| b.first = 1.503, &["Downbeat −1 beat", "Grid +3 ms"]);
        check(|b| b.first = 4., &[]);
    }

    #[test]
    fn cue_moves_are_named_or_counted() {
        check(|b| { b.hot.insert("C".into(), 128.); }, &["C +32 bars to 65.1"]);
        check(|b| { b.hot.insert("C".into(), 64.5); }, &["C +1 beat to 33.2"]);
        check(|b| { b.hot.insert("C".into(), 64.02); }, &["C +20 ms to 33.1"]);
        check(|b| { b.hot.insert("G".into(), 180.25); }, &["G +0.5 beats to 91.1"]);
        check(|b| for slot in ["B", "C"] { *b.hot.get_mut(slot).unwrap() += 32.; }, &["B, C +16 bars"]);
        check(|b| b.hot.values_mut().for_each(|at| *at += 2.), &["All hot cues +1 bar"]);
        check(|b| for (n, slot) in ["A", "B", "C", "D", "E", "F"].iter().enumerate() { *b.hot.get_mut(*slot).unwrap() += 2. * (n + 1) as f64; },
            &["6 of 8 hot cues moved"]);
        check(|b| { b.hot.remove("H"); b.hot.remove("D"); }, &["D, H removed"]);
        check(|b| { shift(b, 0.012); *b.hot.get_mut("E").unwrap() -= 32.; }, &["Grid +12 ms", "E −16 bars to 65.1"]);
    }

    #[test]
    fn chosen_colors_are_named() {
        let mark = |at, color| crate::tints::Mark { at, color };
        check(|b| { b.cue_colors.hot.insert("B".into(), 42); }, &["B now red"]);
        check(|b| { b.cue_colors.hot = [("B".into(), 22), ("E".into(), 22)].into(); }, &["B, E now green"]);
        check(|b| { b.cue_colors.hot = [("B".into(), 22), ("E".into(), 5)].into(); }, &["2 cue colors changed"]);
        check(|b| b.cue_colors.memory = vec![mark(32., 3)], &["1 cue color changed"]);
        check(|b| { shift(b, 0.012); b.cue_colors.memory = vec![mark(32.012, 0)]; }, &["Grid +12 ms", "1 cue color changed"]);
        check(|b| b.cue_colors.memory = vec![mark(64., 1), mark(32., 7)], &[]);
        let (mut a, b) = (side(), side());
        a.cue_colors.hot.insert("C".into(), 42);
        assert_eq!(layout(&a, &b), ["C now pink"]);
    }

    #[test]
    fn empty_tracks_memories_and_colors() {
        let bare = Side { bpm: 120., ..Side::default() };
        assert_eq!(layout(&bare, &side()), ["8 hot cues added", "6 memory cues added"]);
        assert_eq!(layout(&side(), &bare), ["8 hot cues removed", "6 memory cues removed"]);
        check(|b| { b.memory.pop(); }, &["6 → 5 memory cues"]);
        check(|b| b.memory[1] += 2., &["1 memory cue moved"]);
        check(|b| b.pink_hot = vec!["C".into(), "E".into()], &["E now pink"]);
        check(|b| b.pink_hot.clear(), &["C now blue"]);
        check(|b| { b.pink_hot.clear(); b.pink_memory.clear(); }, &["2 cue colors changed"]);
        check(|b| { b.bpm = 121.; b.hot.values_mut().chain(&mut b.memory).chain(&mut b.pink_memory).for_each(|at| *at *= 120. / 121.); }, &["120 → 121 BPM"]);
    }

    #[test]
    fn information_and_bad_input() {
        let with = |rows: &[(&str, &str)]| Side { info: rows.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(), ..side() };
        assert_eq!(info(&with(&[("Key", "8A"), ("Title", "x")]), &with(&[("Key", "9A"), ("Title", "y"), ("Genre", "DNB")])),
            ["Key 8A → 9A", "Genre DNB", "Title"]);
        assert_eq!(info(&with(&[("Rating", "4")]), &with(&[])), ["Rating removed"]);
        let broken = Side { bpm: 0., ..side() };
        assert!(layout(&broken, &side()).is_empty() && layout(&side(), &broken).is_empty());
        let mut out = [0u8; 512];
        let text = br#"{"before":{"bpm":120,"first":0},"after":{"bpm":121,"first":0,"info":{"Rating":"4"}}}"#;
        let n = unsafe { nu_studio_difference(text.as_ptr(), text.len(), out.as_mut_ptr(), out.len()) };
        assert_eq!(std::str::from_utf8(&out[..n]).unwrap(), r#"{"layout":["120 → 121 BPM"],"info":["Rating 4"]}"#);
        assert_eq!(unsafe { nu_studio_difference(text.as_ptr(), text.len(), out.as_mut_ptr(), 8) }, 0);
        assert_eq!(unsafe { nu_studio_difference(b"{".as_ptr(), 1, out.as_mut_ptr(), 512) }, 0);
    }
}
