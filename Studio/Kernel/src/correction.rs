use crate::journal::hand;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::panic::catch_unwind;
use std::ptr::null_mut;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct Step {
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
}

#[derive(Deserialize)]
struct Track {
    bpm: f64,
    first: f64,
    key: String,
    genre: String,
    hot: BTreeMap<String, f64>,
    #[serde(default)]
    protected: bool,
    #[serde(default)]
    changing: bool,
}

#[derive(Default, Deserialize)]
struct Sound {
    #[serde(default)]
    tempo: bool,
    #[serde(default)]
    loops: bool,
    #[serde(default)]
    key: bool,
}

#[derive(Deserialize)]
struct Ask {
    steps: Vec<Step>,
    track: Track,
    #[serde(default)]
    grid: Option<[f64; 2]>,
    #[serde(default)]
    sound: Sound,
}

#[derive(Debug, Default, PartialEq, Serialize)]
struct Told {
    now: Vec<Step>,
    later: Vec<Step>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<String>,
}

fn same(a: Option<f64>, b: Option<f64>, slack: f64) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() < slack,
        (a, b) => a.is_none() && b.is_none(),
    }
}

fn octave(old: f64, new: f64) -> bool {
    [0.25, 0.5, 2., 4.].iter().any(|scale| (old * scale / new - 1.).abs() < 1e-4)
}

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

enum Fate {
    Now,
    Later(&'static str),
    Done,
    Hand(String),
    Several,
}

fn fate(step: &Step, ask: &Ask) -> Fate {
    let (track, sound) = (&ask.track, &ask.sound);
    let slot = step.action.chars().last().map(String::from).unwrap_or_default();
    let cue = step.action.starts_with("Set ") || step.action.starts_with("Clear ");
    if track.changing && !["Key", "Genre"].contains(&step.action.as_str()) {
        return Fate::Several;
    }
    if cue {
        let at = track.hot.get(&slot).copied();
        if same(at, step.at, 0.002) {
            return Fate::Done;
        }
        if ask.grid.is_some_and(|[bpm, first]| (bpm - track.bpm).abs() >= 0.005 || (first - track.first).abs() >= 0.0005) {
            return Fate::Hand("the beatgrid".into());
        }
        return if same(at, step.was, 0.0005) { Fate::Now } else { Fate::Hand(slot) };
    }
    match step.action.as_str() {
        "Align bar" if same(step.at, Some(track.first), 0.0005) => Fate::Done,
        "Align bar" if same(step.was, Some(track.first), 0.0005) => Fate::Now,
        "Align bar" => Fate::Hand("the beatgrid".into()),
        "Change BPM" => match step.at {
            Some(at) if (at - track.bpm).abs() < 0.005 => Fate::Done,
            Some(_) if !same(step.was, Some(track.bpm), 0.005) => Fate::Hand("the BPM".into()),
            Some(_) if sound.loops => Fate::Later("loop"),
            Some(at) if sound.tempo && !octave(track.bpm, at) => Fate::Later("deck"),
            Some(_) => Fate::Now,
            None => Fate::Done,
        },
        "Key" if step.text.as_ref() == Some(&track.key) => Fate::Done,
        "Key" if step.from.as_ref() != Some(&track.key) => Fate::Hand("the key".into()),
        "Key" if sound.key => Fate::Later("deck"),
        "Key" => Fate::Now,
        "Genre" if step.text.as_ref() == Some(&track.genre) => Fate::Done,
        "Genre" if step.from.as_ref() != Some(&track.genre) => Fate::Hand("the genre".into()),
        "Genre" => Fate::Now,
        _ => Fate::Done,
    }
}

fn judge(ask: &Ask) -> Told {
    let mut told = Told::default();
    if ask.track.protected {
        told.line = (!ask.steps.is_empty()).then(|| "The track is protected. Nothing changed.".into());
        return told;
    }
    let (mut hands, mut waits, mut several): (Vec<String>, Vec<&str>, bool) = (vec![], vec![], false);
    for step in &ask.steps {
        match fate(step, ask) {
            Fate::Now => told.now.push(step.clone()),
            Fate::Later(why) => {
                waits.push(why);
                told.later.push(step.clone());
            }
            Fate::Done => {}
            Fate::Several => several = true,
            Fate::Hand(name) if hands.contains(&name) => {}
            Fate::Hand(name) => hands.push(name),
        }
    }
    let mut lines = vec![];
    if several {
        lines.push("This track has several tempos. Set its cues and beatgrid by hand.".to_string());
    }
    if !hands.is_empty() {
        let edits = if hands.len() == 1 { "Your edit stays." } else { "Your edits stay." };
        lines.push(format!("You changed {} after sending. {edits}", listed(&hands)));
    }
    if !told.later.is_empty() {
        let names: Vec<String> = told.later.iter().map(|step| if step.action == "Key" { "key".into() } else { "BPM".into() }).collect();
        let verb = if names.len() == 1 { "changes" } else { "change" };
        let when = if waits.contains(&"loop") && !waits.contains(&"deck") { "the loop ends" } else { "the deck stops" };
        lines.push(format!("The {} {verb} when {when}.", listed(&names)));
    }
    told.line = (!lines.is_empty()).then(|| lines.join(" "));
    told
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_correction(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(std::slice::from_raw_parts(input, length)) else { return null_mut() };
    catch_unwind(|| json!(judge(&ask))).map_or(null_mut(), |found: Value| hand(found.to_string().into_bytes(), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps() -> Value {
        json!([
            {"action": "Set E", "at": 208.0, "was": 192.0}, {"action": "Clear F", "was": 160.0}, {"action": "Align bar", "at": 0.5, "was": 0.0},
            {"action": "Change BPM", "at": 126.0, "was": 120.0}, {"action": "Key", "text": "8A", "from": "7A"}, {"action": "Genre", "text": "UKG", "from": "DNB"}
        ])
    }
    fn told(change: Value, more: Value) -> Told {
        let mut track = json!({"bpm": 120.0, "first": 0.0, "key": "7A", "genre": "DNB", "hot": {"C": 96.0, "E": 192.0, "F": 160.0}});
        for (key, value) in change.as_object().unwrap() {
            track[key] = value.clone();
        }
        let mut ask = json!({"steps": steps(), "track": track, "grid": [120.0, 0.0]});
        for (key, value) in more.as_object().unwrap() {
            ask[key] = value.clone();
        }
        judge(&serde_json::from_value(ask).unwrap())
    }
    fn names(list: &[Step]) -> Vec<&str> {
        list.iter().map(|step| step.action.as_str()).collect()
    }
    const ALL: [&str; 6] = ["Set E", "Clear F", "Align bar", "Change BPM", "Key", "Genre"];

    #[test]
    fn everything_lands_at_once_when_nothing_can_be_heard() {
        let found = told(json!({}), json!({}));
        assert_eq!((names(&found.now), found.later.len(), found.line), (ALL.into(), 0, None));
        let double = told(json!({}), json!({"sound": {"tempo": true}, "steps": [{"action": "Change BPM", "at": 240.0, "was": 120.0}]}));
        assert_eq!((names(&double.now), double.line), (vec!["Change BPM"], None));
    }

    #[test]
    fn what_can_be_heard_waits_and_says_so() {
        let found = told(json!({}), json!({"sound": {"tempo": true}}));
        assert_eq!((names(&found.now), names(&found.later)), (vec!["Set E", "Clear F", "Align bar", "Key", "Genre"], vec!["Change BPM"]));
        assert_eq!(found.line.as_deref(), Some("The BPM changes when the deck stops."));
        assert_eq!(told(json!({}), json!({"sound": {"loops": true}})).line.as_deref(), Some("The BPM changes when the loop ends."));
        let both = told(json!({}), json!({"sound": {"tempo": true, "key": true}}));
        assert_eq!((names(&both.later), both.line.as_deref()), (vec!["Change BPM", "Key"], Some("The BPM and key change when the deck stops.")));
    }

    #[test]
    fn an_edit_by_hand_since_the_note_stays() {
        let found = told(json!({"hot": {"C": 96.0, "E": 200.0, "F": 160.0}}), json!({}));
        assert_eq!((names(&found.now), found.line.as_deref()), (vec!["Clear F", "Align bar", "Change BPM", "Key", "Genre"], Some("You changed E after sending. Your edit stays.")));
        let more = told(json!({"key": "9A", "genre": "HOUSE", "hot": {"C": 96.0, "E": 192.0}}), json!({}));
        assert_eq!((names(&more.now), more.line.as_deref()), (vec!["Set E", "Align bar", "Change BPM"], Some("You changed the key and the genre after sending. Your edits stay.")));
        let grid = told(json!({"first": 1.0}), json!({}));
        assert_eq!((names(&grid.now), grid.line.as_deref()), (vec!["Change BPM", "Key", "Genre"], Some("You changed the beatgrid after sending. Your edit stays.")));
    }

    #[test]
    fn what_is_already_so_needs_no_step() {
        let found = told(json!({"hot": {"E": 208.0}, "first": 0.5, "bpm": 126.0, "key": "8A", "genre": "UKG"}), json!({}));
        assert_eq!(found, Told::default());
    }

    #[test]
    fn protected_and_changing_tracks_keep_their_layout() {
        let locked = told(json!({"protected": true}), json!({}));
        assert_eq!((locked.now.len(), locked.later.len(), locked.line.as_deref()), (0, 0, Some("The track is protected. Nothing changed.")));
        let several = told(json!({"changing": true}), json!({}));
        assert_eq!((names(&several.now), several.line.as_deref()), (vec!["Key", "Genre"], Some("This track has several tempos. Set its cues and beatgrid by hand.")));
    }

    #[test]
    fn a_question_that_cannot_be_read_gives_nothing() {
        let mut size = 0;
        for text in ["", "{}", "[]"] {
            assert!(unsafe { nu_studio_correction(text.as_ptr(), text.len(), &mut size) }.is_null());
        }
        assert!(unsafe { nu_studio_correction(std::ptr::null(), 0, &mut size) }.is_null());
    }
}
