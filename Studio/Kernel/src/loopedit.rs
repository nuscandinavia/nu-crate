use crate::loops::{Loops, Mark, Span};
use serde::Deserialize;
use std::panic::catch_unwind;

const NEAR: f64 = 0.002;
const SIZES: std::ops::RangeInclusive<f64> = 0.125..=128.;

#[derive(Deserialize)]
#[serde(tag = "name", rename_all = "lowercase")]
enum Edit {
    Save { mark: Mark },
    Size { beats: f64, beat: f64 },
    Drop,
    Active { on: bool },
}

#[derive(Deserialize)]
struct Request {
    loops: Loops,
    slot: Option<String>,
    at: f64,
    edit: Edit,
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < NEAR
}

fn edited(r: &Request) -> Option<Loops> {
    let mut out = r.loops.clone();
    if r.slot.as_deref() == Some("active") {
        let old = out.active?;
        out.active = match r.edit {
            Edit::Save { mark } if mark.end > mark.at => Some(mark),
            Edit::Size { beats, beat } if beat > 0. && SIZES.contains(&beats) => Some(Mark { at: old.at, end: old.at + beats * beat, beats }),
            Edit::Drop | Edit::Active { on: false } => None,
            _ => return None,
        };
        return Some(out);
    }
    let old = match &r.slot {
        Some(slot) => out.hot.get(slot).map(|span| Mark { at: r.at, end: span.end, beats: span.beats }),
        None => out.memory(r.at).copied(),
    };
    let next = match r.edit {
        Edit::Save { mark } if mark.end > mark.at => Some(mark),
        Edit::Size { beats, beat } if old.is_some() && beat > 0. && SIZES.contains(&beats) => Some(Mark { at: r.at, end: r.at + beats * beat, beats }),
        Edit::Drop => None,
        Edit::Active { on } => {
            out.active = if on { Some(old?) } else { None };
            return Some(out);
        }
        _ => return None,
    };
    if old.zip(out.active).is_some_and(|(old, active)| near(old.at, active.at) && near(old.end, active.end)) {
        out.active = next;
    }
    match &r.slot {
        Some(slot) => {
            out.hot.remove(slot);
            if let Some(mark) = next {
                out.hot.insert(slot.clone(), Span { end: mark.end, beats: mark.beats });
            }
        }
        None => {
            out.memory.retain(|mark| !near(mark.at, r.at) && !next.is_some_and(|next| near(mark.at, next.at)));
            out.memory.extend(next);
            out.memory.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
    }
    Some(out)
}

fn plain(value: f64, digits: usize) -> String {
    let text = format!("{value:.digits$}");
    if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.').into() } else { text }
}

fn words(beats: f64, seconds: f64, short: bool) -> String {
    if beats <= 0. {
        return format!("{} s", plain(seconds.max(0.), if seconds < 1. { 2 } else { 1 }));
    }
    let part = (1. / beats).round();
    let count = if beats < 1. && (part * beats - 1.).abs() < 1e-6 { format!("1/{part}") } else { plain(beats, 2) };
    if short { count } else { format!("{count} beat{}", if beats <= 1. { "" } else { "s" }) }
}

unsafe fn answer(bytes: Option<Vec<u8>>, dst: *mut u8, cap: usize) -> usize {
    let Some(bytes) = bytes.filter(|bytes| bytes.len() <= cap && !dst.is_null()) else { return 0 };
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
    bytes.len()
}

/// # Safety
/// src and dst are non-overlapping valid buffers of len and cap bytes respectively.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_loop_edit(src: *const u8, len: usize, dst: *mut u8, cap: usize) -> usize {
    if src.is_null() || !(1..=1_048_576).contains(&len) {
        return 0;
    }
    let input = std::slice::from_raw_parts(src, len);
    let found = catch_unwind(|| serde_json::to_vec(&edited(&serde_json::from_slice(input).ok()?)?).ok()).ok().flatten();
    answer(found, dst, cap)
}

/// # Safety
/// dst is a valid buffer of cap bytes.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_loop_words(beats: f64, seconds: f64, short: bool, dst: *mut u8, cap: usize) -> usize {
    answer(Some(words(beats, seconds, short).into_bytes()), dst, cap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn mark(at: f64, end: f64, beats: f64) -> Mark {
        Mark { at, end, beats }
    }
    fn span(end: f64, beats: f64) -> Span {
        Span { end, beats }
    }
    fn start() -> Loops {
        Loops { hot: [("C".into(), span(48., 32.))].into(), memory: vec![mark(64., 72., 16.)], active: Some(mark(32., 48., 32.)) }
    }
    fn ask(loops: &Loops, slot: Option<&str>, at: f64, edit: Value) -> Option<Loops> {
        edited(&serde_json::from_value(json!({"loops": loops, "slot": slot, "at": at, "edit": edit})).unwrap())
    }

    #[test]
    fn a_running_loop_is_saved_on_a_pad_or_in_memory() {
        let saved = ask(&start(), Some("D"), 80., json!({"name": "save", "mark": mark(80., 88., 16.)})).unwrap();
        assert_eq!((saved.hot["D"], saved.hot["C"], saved.active), (span(88., 16.), span(48., 32.), Some(mark(32., 48., 32.))));
        let memory = ask(&start(), None, 10., json!({"name": "save", "mark": mark(10., 11.3, 0.)})).unwrap();
        assert_eq!(memory.memory, [mark(10., 11.3, 0.), mark(64., 72., 16.)]);
        let again = ask(&memory, None, 64., json!({"name": "save", "mark": mark(64., 66., 4.)})).unwrap();
        assert_eq!(again.memory, [mark(10., 11.3, 0.), mark(64., 66., 4.)]);
        assert!(ask(&start(), Some("D"), 80., json!({"name": "save", "mark": mark(80., 80., 0.)})).is_none());
    }

    #[test]
    fn the_active_loop_follows_the_loop_it_was_made_from() {
        let short = ask(&start(), Some("C"), 32., json!({"name": "size", "beats": 16., "beat": 0.5})).unwrap();
        assert_eq!((short.hot["C"], short.active), (span(40., 16.), Some(mark(32., 40., 16.))));
        let gone = ask(&start(), Some("C"), 32., json!({"name": "drop"})).unwrap();
        assert!(gone.hot.is_empty() && gone.active.is_none() && gone.memory.len() == 1);
        let other = ask(&start(), None, 64., json!({"name": "drop"})).unwrap();
        assert!(other.memory.is_empty() && other.active.is_some());
    }

    #[test]
    fn one_loop_is_the_active_one() {
        let on = ask(&start(), None, 64., json!({"name": "active", "on": true})).unwrap();
        assert_eq!(on.active, Some(mark(64., 72., 16.)));
        assert_eq!(ask(&on, None, 64., json!({"name": "active", "on": false})).unwrap().active, None);
        assert!(ask(&start(), Some("D"), 80., json!({"name": "active", "on": true})).is_none());
        assert_eq!(ask(&start(), Some("D"), 32., json!({"name": "active", "on": false})).unwrap().active, None);
    }

    #[test]
    fn an_active_loop_without_a_cue_is_edited_alone() {
        let alone = Loops { memory: vec![mark(64., 72., 16.)], active: Some(mark(64., 80., 32.)), ..Loops::default() };
        let short = ask(&alone, Some("active"), 64., json!({"name": "size", "beats": 8., "beat": 0.5})).unwrap();
        assert_eq!((short.active, &short.memory), (Some(mark(64., 68., 8.)), &alone.memory));
        for edit in [json!({"name": "drop"}), json!({"name": "active", "on": false})] {
            let gone = ask(&alone, Some("active"), 64., edit).unwrap();
            assert_eq!((gone.active, gone.memory), (None, alone.memory.clone()));
        }
        assert!(ask(&Loops::default(), Some("active"), 64., json!({"name": "drop"})).is_none());
    }

    #[test]
    fn only_a_loop_has_a_length() {
        assert!(ask(&start(), Some("D"), 80., json!({"name": "size", "beats": 4., "beat": 0.5})).is_none());
        for beats in [0., 0.1, 256.] {
            assert!(ask(&start(), Some("C"), 32., json!({"name": "size", "beats": beats, "beat": 0.5})).is_none());
        }
    }

    #[test]
    fn lengths_are_told_in_beats_or_seconds() {
        for (beats, seconds, short, long) in [(16., 8., "16", "16 beats"), (1., 0.5, "1", "1 beat"), (0.5, 0.25, "1/2", "1/2 beat"), (0.125, 0.06, "1/8", "1/8 beat"),
            (1.5, 0.75, "1.5", "1.5 beats"), (0.75, 0.3, "0.75", "0.75 beat"), (0., 3.27, "3.3 s", "3.3 s"), (0., 0.372, "0.37 s", "0.37 s"), (0., 12., "12 s", "12 s")] {
            assert_eq!((words(beats, seconds, true).as_str(), words(beats, seconds, false).as_str()), (short, long));
        }
    }

    #[test]
    fn a_broken_request_is_refused() {
        let mut out = [7u8; 64];
        assert_eq!(unsafe { nu_studio_loop_edit(b"{}".as_ptr(), 2, out.as_mut_ptr(), 64) }, 0);
        assert_eq!(unsafe { nu_studio_loop_words(16., 8., false, out.as_mut_ptr(), 4) }, 0);
        assert_eq!(out, [7; 64]);
        assert_eq!(unsafe { nu_studio_loop_words(16., 8., false, out.as_mut_ptr(), 64) }, 8);
    }
}
