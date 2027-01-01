use crate::Result;
use ::stick::model::Cue;
use serde::Deserialize;
use std::collections::BTreeMap;

#[path = "../../Kernel/src/pairs.rs"]
mod pairs;
#[path = "../../Kernel/src/cuenames.rs"]
mod cuenames;
use pairs::Spot;

const ACTIVE: u8 = 4;

#[derive(Deserialize, Clone, Copy)]
struct Span {
    end: f64,
    #[serde(default)]
    beats: f64,
}

#[derive(Deserialize, Clone, Copy)]
struct Mark {
    at: f64,
    end: f64,
    #[serde(default)]
    beats: f64,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
pub struct CueLoops {
    hot: BTreeMap<String, Span>,
    memory: Vec<Mark>,
    active: Option<Mark>,
}

#[derive(Deserialize)]
pub struct CueName {
    kind: u8,
    ms: i64,
    name: String,
}

fn ms(at: f64) -> i64 {
    (at * 1000.).round().max(0.) as i64
}

fn from(raw: &[Cue], cues: &[Cue]) -> Vec<Option<usize>> {
    let spots = |list: &[Cue]| list.iter().map(|cue| Spot { kind: cue.kind, ms: cue.at.into(), noted: false }).collect::<Vec<_>>();
    pairs::pair(&spots(raw), &spots(cues))
}

pub fn name(cues: &mut [Cue], raw: &[Cue], own: Option<&[CueName]>) {
    let names: Vec<String> = if let Some(own) = own {
        let mut left: Vec<_> = own.iter().collect();
        let mut find = |cue: &Cue| left.iter().position(|own| (own.kind, own.ms) == (cue.kind, cue.at.into())).map(|at| left.remove(at).name.clone());
        cues.iter().map(|cue| find(cue).unwrap_or_default()).collect()
    } else {
        let spots = |list: &[Cue]| list.iter().map(|cue| cuenames::Cue { kind: cue.kind, ms: cue.at.into(), end: cue.end.unwrap_or(0).into() }).collect::<Vec<_>>();
        cuenames::heirs(&spots(raw), &spots(cues), |at| at, false).into_iter().map(|at| at.map_or_else(String::new, |at| raw[at].note.clone())).collect()
    };
    for (cue, name) in cues.iter_mut().zip(names) {
        cue.note = whole(name);
    }
}

pub fn whole(mut name: String) -> String {
    name.truncate(name.find('\0').unwrap_or(name.len()));
    name
}

pub fn carry(cues: &mut [Cue], raw: &[Cue], manual: &BTreeMap<String, bool>) -> Result<()> {
    if raw.iter().any(|cue| cue.kind > 9 || cue.shade > 8) {
        return Err("Unsupported protected cue".into());
    }
    let colors = from(raw, cues);
    for (cue, color) in cues.iter_mut().zip(colors) {
        let pink = |cue: &Cue| if cue.plain() { cue.shade == 1 } else { cue.code == 45 };
        let chosen = !cue.plain() && manual.contains_key(&char::from(b'@' + cue.slot() as u8).to_string());
        if let Some(was) = color.map(|at| &raw[at]).filter(|was| !chosen && was.kind == cue.kind && pink(was) == pink(cue)) {
            (cue.shade, cue.code) = (was.shade, was.code);
        }
    }
    Ok(())
}

pub fn stretch(cues: &mut Vec<Cue>, own: Option<&CueLoops>, raw: &[Cue], end: u32) -> Result<()> {
    let known = || raw.iter().filter(|cue| cue.end.is_some_and(|out| out > cue.at));
    let lead = known().rfind(|cue| cue.kind == ACTIVE);
    let set = |cue: &mut Cue, out: f64, beats: f64| {
        if ms(out) > i64::from(cue.at) {
            let old = known().find(|was| was.kind == cue.kind && (pairs::beats(was.beats, was.per) - beats).abs() < 1e-6);
            (cue.beats, cue.per) = old.map_or_else(|| pairs::sized(beats), |was| (was.beats, was.per));
            cue.end = u32::try_from(ms(out)).ok();
        }
    };
    for cue in cues.iter_mut() {
        (cue.end, cue.active, cue.beats, cue.per) = (None, false, 0, 0);
    }
    cues.retain(|cue| cue.kind != ACTIVE);
    if let Some(own) = own {
        for (slot, span) in &own.hot {
            if let Some(cue) = cues.iter_mut().find(|cue| !cue.plain() && char::from(b'@' + cue.slot() as u8).to_string() == *slot) {
                set(cue, span.end, span.beats);
            }
        }
        for mark in &own.memory {
            let far = |cue: &Cue| (i64::from(cue.at) - ms(mark.at)).abs();
            if let Some(cue) = cues.iter_mut().filter(|cue| cue.kind == 0 && cue.end.is_none() && far(cue) <= 2).min_by_key(|cue| far(cue)) {
                set(cue, mark.end, mark.beats);
            }
        }
        if let Some(mark) = own.active {
            let same = |a: u32, b: f64| (i64::from(a) - ms(b)).abs() <= 1;
            let fits = |cue: &Cue| same(cue.at, mark.at) && cue.end.is_some_and(|out| same(out, mark.end));
            let flagged = |kind: u8| known().any(|was| was.kind == kind && was.active);
            if let Some(cue) = cues.iter_mut().find(|cue| !lead.is_some_and(fits) && fits(cue) && flagged(cue.kind)) {
                cue.active = true;
            } else {
                let mut cue = Cue { kind: ACTIVE, at: ms(mark.at).try_into()?, active: true, ..Default::default() };
                if let Some(was) = lead {
                    cue.shade = was.shade;
                }
                set(&mut cue, mark.end, mark.beats);
                cues.extend(cue.end.is_some().then_some(cue));
            }
        }
    } else {
        for cue in cues.iter_mut() {
            if let Some(was) = known().find(|was| (was.kind, was.at) == (cue.kind, cue.at)) {
                (cue.end, cue.active, cue.beats, cue.per) = (was.end, was.active, was.beats, was.per);
            }
        }
        cues.extend(lead.cloned());
    }
    cues.sort_by_key(|cue| (!cue.plain(), if cue.plain() { cue.at } else { 0 }));
    if cues.iter().any(|cue| cue.at >= end || cue.end.is_some_and(|out| out > end)) {
        return Err("Loop outside audio duration".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::audio::Track;
    use ::stick::model::Cue;
    use serde_json::{json, Value};

    fn raw() -> Vec<Cue> {
        let cue = |kind: u8, at: u32| Cue { kind, at, ..Default::default() };
        vec![
            Cue { shade: 5, note: "in".into(), ..cue(0, 500) },
            Cue { code: 45, end: Some(2500), beats: 3, per: 1, note: "hook".into(), ..cue(3, 1000) },
            Cue { shade: 3, end: Some(3000), beats: 4, per: 1, active: true, ..cue(4, 1000) },
            Cue { code: 22, ..cue(5, 2000) },
            Cue { end: Some(2300), ..cue(0, 2000) },
        ]
    }
    fn song(more: Value) -> Value {
        let mut song = json!({"id": "1", "path": "/unused", "title": "fixture", "bpm": 120, "duration": 4, "first": 0.5, "protected": true, "rawCues": raw(),
            "hot": {"C": 1.0, "D": 2.0}, "memory": [0.5, 2.0], "pinkHot": ["C"], "pinkMemory": []});
        song.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        song
    }
    fn read(more: Value, edited: bool) -> Result<Vec<Cue>, String> {
        let mut track: Track = serde_json::from_value(song(more)).unwrap();
        track.edited = edited;
        track.cues(4000, 12000).map(Option::unwrap).map_err(|e| e.to_string())
    }
    type Row = (u8, u32, Option<u32>, (u16, u16), bool, u8, String);
    fn rows(cues: &[Cue]) -> Vec<Row> {
        cues.iter().map(|c| (c.kind, c.at, c.end, (c.beats, c.per), c.active, c.shade + c.code, c.note.clone())).collect()
    }
    fn row(kind: u8, at: u32, end: Option<u32>, size: (u16, u16), active: bool, color: u8, note: &str) -> Row {
        (kind, at, end, size, active, color, note.into())
    }

    #[test]
    fn an_unedited_protected_track_keeps_its_rows() {
        assert_eq!(read(json!({}), false).unwrap(), raw());
        assert_eq!(read(json!({"cueLoops": {"hot": {}}, "hot": {}, "cueColors": {"hot": {"C": 1}, "memory": []}}), false).unwrap(), raw());
        let mut same = read(json!({}), true).unwrap();
        let mut first = raw();
        same.sort_by_key(|cue| (cue.kind, cue.at));
        first.sort_by_key(|cue| (cue.kind, cue.at));
        assert_eq!(same, first);
    }

    #[test]
    fn edited_loops_reach_the_stick_with_notes_and_colors() {
        let loops = json!({"hot": {"C": {"end": 1.5, "beats": 1.0}, "D": {"end": 2.0625, "beats": 0.125}}, "memory": [{"at": 0.75, "end": 1.1, "beats": 0}], "active": {"at": 2.0, "end": 3.0, "beats": 2.0}});
        let found = read(json!({"cueLoops": loops, "hot": {"C": 1.0, "D": 2.0, "H": 3.5}, "memory": [0.75, 2.0]}), true).unwrap();
        assert_eq!(rows(&found), [
            row(0, 750, Some(1100), (0, 0), false, 5, "in"), row(0, 2000, None, (0, 0), false, 0, ""), row(4, 2000, Some(3000), (2, 1), true, 3, ""),
            row(3, 1000, Some(1500), (1, 1), false, 45, "hook"), row(5, 2000, Some(2063), (1, 8), false, 22, ""), row(9, 3500, None, (0, 0), false, 1, ""),
        ]);
        let none = read(json!({"cueLoops": {"hot": {}, "memory": [], "active": null}}), true).unwrap();
        assert!(none.len() == 4 && none.iter().all(|cue| cue.end.is_none() && !cue.active && cue.per == 0));
        assert_eq!(none.iter().filter(|cue| !cue.note.is_empty()).count(), 2);
        assert_eq!(read(json!({"cueLoops": {"active": {"at": 3.0, "end": 4.2, "beats": 0}}}), true).unwrap_err(), "Loop outside audio duration");
        let picked = read(json!({"cueColors": {"hot": {"D": 9}, "memory": []}, "manualColors": {"C": false}, "pinkHot": []}), true).unwrap();
        assert_eq!(picked.iter().filter(|cue| !cue.plain()).map(|cue| cue.code).collect::<Vec<_>>(), [1, 9]);
    }

    #[test]
    fn names_told_by_the_library_win() {
        let told = json!([{"kind": 0, "ms": 500, "name": ""}, {"kind": 3, "ms": 2500, "name": "Überløp 🎛"}, {"kind": 5, "ms": 2000, "name": "hook"}, {"kind": 4, "ms": 1000, "name": "a\u{0}b"}, {"kind": 9, "ms": 1, "name": "x"}]);
        let found = read(json!({"cueNames": told, "hot": {"C": 2.5, "D": 2.0}, "memory": [0.5]}), true).unwrap();
        let notes = |cues: &[Cue]| cues.iter().map(|cue| (cue.kind, cue.at, cue.note.clone())).collect::<Vec<_>>();
        assert_eq!(notes(&found), [(0, 500, String::new()), (4, 1000, "a".into()), (3, 2500, "Überløp 🎛".into()), (5, 2000, "hook".into())]);
        let plain = read(json!({"cueNames": [{"kind": 5, "ms": 2000, "name": "back"}], "protected": false, "rawCues": null}), false).unwrap();
        assert_eq!(notes(&plain).into_iter().filter(|cue| !cue.2.is_empty()).collect::<Vec<_>>(), [(5, 2000, "back".into())]);
        assert_eq!(read(json!({"cueNames": told}), false).unwrap(), raw());
    }

    #[test]
    fn a_new_active_loop_takes_no_name() {
        let mut named = raw();
        named[2].note = "long".into();
        let lead = |own: Value| read(json!({"rawCues": named, "cueLoops": own}), true).unwrap().into_iter().find(|cue| cue.kind == 4).unwrap().note;
        assert_eq!(lead(json!({"active": {"at": 1.0, "end": 2.0, "beats": 2.0}})), "long");
        assert_eq!(lead(json!({"active": {"at": 3.0, "end": 3.5, "beats": 1.0}})), "");
        assert_eq!(lead(Value::Null), "long");
    }

    #[test]
    fn a_plain_track_can_get_its_first_loop() {
        let loops = json!({"hot": {"C": {"end": 3.0, "beats": 4.0}}, "active": {"at": 1.0, "end": 3.0, "beats": 4.0}});
        let more = json!({"protected": false, "rawCues": null, "cueLoops": loops});
        assert_eq!(rows(&read(more, false).unwrap()), [
            row(0, 500, None, (0, 0), false, 7, ""), row(4, 1000, Some(3000), (4, 1), true, 0, ""), row(0, 2000, None, (0, 0), false, 7, ""),
            row(3, 1000, Some(3000), (4, 1), false, 45, ""), row(5, 2000, None, (0, 0), false, 1, ""),
        ]);
    }

    #[test]
    fn the_active_mark_stays_on_its_cue() {
        let mut marked = raw();
        marked.remove(2);
        marked[1].active = true;
        let active = |own: Value| read(json!({"rawCues": marked, "cueLoops": own}), true).unwrap().iter().filter(|cue| cue.active).map(|cue| cue.kind).collect::<Vec<_>>();
        assert_eq!(active(json!({"hot": {"C": {"end": 3.0, "beats": 4.0}}, "active": {"at": 1.0, "end": 3.0, "beats": 4.0}})), [3]);
        assert_eq!(active(json!({"hot": {"C": {"end": 3.0, "beats": 4.0}}, "active": {"at": 2.0, "end": 3.0, "beats": 2.0}})), [4]);
        assert!(active(json!({"hot": {"C": {"end": 3.0, "beats": 4.0}}})).is_empty());
        assert_eq!(active(Value::Null), [3]);
    }
}
