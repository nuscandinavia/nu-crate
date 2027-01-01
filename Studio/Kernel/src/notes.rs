use crate::intro::many;
use crate::journal::hand;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::panic::catch_unwind;
use std::ptr::null_mut;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Hold {
    Open,
    Kept,
}

#[derive(Clone, Debug, Deserialize)]
struct Item {
    id: String,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    reply: Option<String>,
    #[serde(default)]
    hold: Option<Hold>,
    #[serde(default)]
    batch: Option<String>,
}

impl Item {
    fn unanswered(&self) -> bool {
        self.note.is_some() && self.reply.is_none()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Act {
    Look,
    Shelve,
    Send,
    Keep,
}

#[derive(Deserialize)]
struct Ask {
    act: Act,
    items: Vec<Item>,
    #[serde(default)]
    locked: BTreeSet<String>,
    #[serde(default)]
    ids: Option<BTreeSet<String>>,
}

fn decide(ask: &mut Ask) {
    let (act, locked, ids) = (ask.act, &ask.locked, &ask.ids);
    for item in ask.items.iter_mut().filter(|item| item.unanswered()) {
        if act != Act::Shelve && locked.contains(&item.id) {
            continue;
        }
        let meant = match ids {
            Some(ids) => ids.contains(&item.id) && item.hold.is_some(),
            None => item.hold == Some(Hold::Open),
        };
        item.hold = match act {
            Act::Shelve if item.hold.is_none() => Some(Hold::Open),
            Act::Send if meant => None,
            Act::Keep if meant => Some(Hold::Kept),
            _ => item.hold,
        };
    }
}

fn question(items: &[Item], locked: &BTreeSet<String>) -> Option<Value> {
    let open: Vec<&Item> = items.iter().filter(|item| item.unanswered() && item.hold == Some(Hold::Open) && !locked.contains(&item.id)).collect();
    let notes = open.iter().map(|item| item.batch.as_ref().unwrap_or(&item.id)).collect::<BTreeSet<_>>().len();
    if notes == 0 {
        return None;
    }
    let about = if open.len() == notes { String::new() } else { format!(" about {}", many(open.len() as u64, "track", "tracks")) };
    let (send, keep) = if notes == 1 { ("Send it", "Keep it here") } else { ("Send them", "Keep them here") };
    Some(json!({
        "count": notes,
        "text": format!("{}{about} on this Mac. Send {} to Codex?", many(notes as u64, "note", "notes"), if notes == 1 { "it" } else { "them" }),
        "send": send,
        "keep": keep,
    }))
}

fn answer(mut ask: Ask) -> Value {
    decide(&mut ask);
    let holds: BTreeMap<&str, Hold> = ask.items.iter().filter(|item| item.unanswered()).filter_map(|item| Some((item.id.as_str(), item.hold?))).collect();
    json!({ "holds": holds, "question": question(&ask.items, &ask.locked) })
}

const ON: u32 = 1;
const MISSING: u32 = 2;
const OPEN: u32 = 4;
const KEPT: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(u8)]
enum Stage {
    Flow,
    Off,
    Missing,
    Open,
    Kept,
}

fn stage(flags: u32) -> Stage {
    let is = |flag| flags & flag != 0;
    match (is(ON), is(MISSING)) {
        _ if is(KEPT) => Stage::Kept,
        (_, true) => Stage::Missing,
        (true, _) if is(OPEN) => Stage::Open,
        (true, _) => Stage::Flow,
        (false, false) => Stage::Off,
    }
}

#[no_mangle]
pub extern "C" fn nu_studio_note_stage(flags: u32) -> u8 {
    stage(flags) as u8
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_notes(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(std::slice::from_raw_parts(input, length)) else { return null_mut() };
    catch_unwind(|| answer(ask)).map_or(null_mut(), |found| hand(found.to_string().into_bytes(), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(act: &str, items: Value, more: Value) -> Value {
        let mut ask = json!({ "act": act, "items": items });
        for (key, value) in more.as_object().unwrap() {
            ask[key] = value.clone();
        }
        answer(serde_json::from_value(ask).unwrap())
    }
    fn four() -> Value {
        json!([
            { "id": "1", "note": "The drop is late.", "hold": "open" },
            { "id": "2", "note": "No second drop.", "hold": "open" },
            { "id": "3", "note": "Its key is 9A.", "reply": "Done." },
            { "id": "4" },
        ])
    }

    #[test]
    fn notes_written_without_codex_wait_for_an_answer() {
        let items = json!([{ "id": "1", "note": "A" }, { "id": "2", "note": "B", "hold": "kept" }, { "id": "3", "note": "C", "reply": "Yes." }, { "id": "4" }]);
        assert_eq!(told("look", items.clone(), json!({}))["holds"], json!({ "2": "kept" }));
        let shelved = told("shelve", items, json!({}));
        assert_eq!(shelved["holds"], json!({ "1": "open", "2": "kept" }));
        assert_eq!(shelved["question"]["text"], "1 note on this Mac. Send it to Codex?");
        assert_eq!((&shelved["question"]["send"], &shelved["question"]["keep"]), (&json!("Send it"), &json!("Keep it here")));
    }

    #[test]
    fn the_question_counts_what_would_go() {
        let asked = told("look", four(), json!({}));
        assert_eq!(asked["question"], json!({ "count": 2, "text": "2 notes on this Mac. Send them to Codex?", "send": "Send them", "keep": "Keep them here" }));
        let one = told("look", four(), json!({ "locked": ["1"] }));
        assert_eq!(one["question"]["count"], 1);
        assert!(told("look", four(), json!({ "locked": ["1", "2"] }))["question"].is_null());
        let same: Vec<Value> = (0..1_200).map(|n| json!({ "id": n.to_string(), "note": "Same", "hold": "open", "batch": "one" })).collect();
        assert_eq!(told("look", json!(same), json!({}))["question"]["text"], "1 note about 1 200 tracks on this Mac. Send it to Codex?");
    }

    #[test]
    fn separate_notes_with_identical_words_are_counted_individually() {
        let items = json!([
            {"id":"1", "note":"Too early", "hold":"open"},
            {"id":"2", "note":"Too early", "hold":"open"},
            {"id":"3", "note":"Too early", "hold":"open", "batch":"abc"},
            {"id":"4", "note":"Too early", "hold":"open", "batch":"abc"},
        ]);
        assert_eq!(told("look", items, json!({}))["question"]["text"], "3 notes about 4 tracks on this Mac. Send them to Codex?");
    }

    #[test]
    fn an_answer_settles_all_of_them_or_one() {
        let sent = told("send", four(), json!({}));
        assert_eq!((&sent["holds"], &sent["question"]), (&json!({}), &Value::Null));
        let kept = told("keep", four(), json!({}));
        assert_eq!((&kept["holds"], &kept["question"]), (&json!({ "1": "kept", "2": "kept" }), &Value::Null));
        assert_eq!(told("send", four(), json!({ "ids": ["2"] }))["holds"], json!({ "1": "open" }));
        assert_eq!(told("send", json!([{ "id": "2", "note": "B", "hold": "kept" }]), json!({ "ids": ["2"] }))["holds"], json!({}));
        assert_eq!(told("send", json!([{ "id": "2", "note": "B", "hold": "kept" }]), json!({}))["holds"], json!({ "2": "kept" }));
        assert_eq!(told("send", four(), json!({ "locked": ["1"] }))["holds"], json!({ "1": "open" }));
        assert_eq!(told("send", four(), json!({ "locked": ["1"], "ids": ["1","2"] }))["holds"], json!({ "1": "open" }));
    }

    #[test]
    fn the_state_of_a_note_says_where_it_is() {
        for (flags, want) in [(0, Stage::Off), (OPEN, Stage::Off), (MISSING | OPEN, Stage::Missing), (ON, Stage::Flow), (ON | MISSING, Stage::Missing), (ON | OPEN, Stage::Open), (ON | KEPT, Stage::Kept), (KEPT, Stage::Kept)] {
            assert_eq!(stage(flags), want, "{flags}");
        }
    }

    #[test]
    fn a_request_that_cannot_be_read_gives_nothing() {
        let mut size = 0;
        for text in ["", "{}", "{\"act\":\"other\",\"items\":[]}"] {
            assert!(unsafe { nu_studio_notes(text.as_ptr(), text.len(), &mut size) }.is_null());
        }
        assert!(unsafe { nu_studio_notes(std::ptr::null(), 0, &mut size) }.is_null());
    }
}
