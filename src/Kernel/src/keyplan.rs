mod commands;
mod keys;
mod store;
#[cfg(test)]
mod tests;

use commands::{all, find};
use keys::{Layout, Stroke};
use serde_json::{json, Value as V};
use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use store::{Outcome, Shelf, Template};

static SHELF: Mutex<Option<(Shelf, Vec<u8>)>> = Mutex::new(None);

pub fn peek(bytes: &[u8]) -> Option<(String, usize, usize)> {
    let shelf = SHELF.lock().unwrap_or_else(|broken| broken.into_inner());
    let usual = Default::default();
    let found = store::mappings(bytes)?;
    let (count, left) = found.weigh(shelf.as_ref().map_or(&usual, |(shelf, _)| &shelf.layout));
    Some((found.name, count, left))
}

fn sorry(error: &io::Error, reading: bool) -> &'static str {
    match error.kind() {
        ErrorKind::InvalidData => "That file has no shortcuts NU CRATE can read.",
        ErrorKind::NotFound => "The file was not found.",
        ErrorKind::PermissionDenied if reading => "The file could not be opened.",
        ErrorKind::StorageFull => "The disk is full.",
        _ => "The shortcuts could not be saved.",
    }
}

fn state(shelf: &Shelf) -> V {
    let plan = shelf.plan();
    let keys: Vec<Vec<String>> = plan.0.iter().map(|keys| keys.iter().map(Stroke::write).collect()).collect();
    let live: Vec<Vec<Option<String>>> = plan.live(shelf.wide()).iter().map(|keys| keys.iter().map(|key| key.as_ref().map(Stroke::write)).collect()).collect();
    json!({"template": shelf.chosen.word(), "undo": shelf.undoable(), "mine": shelf.mine(), "note": shelf.note, "moved": shelf.moved(), "keys": keys, "live": live})
}

fn table() -> V {
    all().iter().map(|command| json!({
        "name": command.name, "act": command.act, "id": command.id, "group": command.group, "deck": command.deck,
        "short": command.short, "long": command.long, "label": command.label, "badge": command.badge.map(String::from),
        "apart": command.apart, "repeats": command.repeats, "anywhere": command.anywhere, "fixed": command.fixed,
    })).collect()
}

fn answer(shelf: &mut Shelf, ask: &V) -> io::Result<V> {
    let word = |key: &str| ask[key].as_str().unwrap_or_default();
    let stroke = |key: &str| ask[key].as_str().and_then(|text| Stroke::read(text, &HashMap::new()));
    let template = |key: &str| Template::read(word(key)).ok_or_else(|| io::Error::from(ErrorKind::InvalidInput));
    let command = || find(word("command")).ok_or_else(|| io::Error::from(ErrorKind::InvalidInput));
    let mut said = json!({});
    match word("ask") {
        "commands" => return Ok(json!({"commands": table()})),
        "layout" => {
            let types = ask["types"].as_object().into_iter().flatten();
            let types = types.filter_map(|(code, typed)| Some((code.parse().ok()?, typed.as_str()?.chars().next()?))).collect();
            shelf.layout = Layout::new(&types);
            return Ok(json!({"names": shelf.layout.names, "caps": shelf.layout.caps}));
        }
        "open" => {
            let file = ask["file"].as_str().map(PathBuf::from);
            shelf.open(Path::new(word("zk")), Path::new(word("rekordbox")), file);
        }
        "decks" => shelf.four = ask["count"].as_u64() > Some(2),
        "choose" => shelf.choose(template("template")?)?,
        "start" => shelf.start(template("template")?)?,
        "set" => {
            let new = stroke("key").ok_or(ErrorKind::InvalidInput)?;
            match shelf.set(command()?, stroke("old").as_ref(), new, word("how"))? {
                Outcome::Done => {}
                Outcome::Refused(why) => said = json!({"refused": why}),
                Outcome::Taken(owner) => said = json!({"taken": all()[owner].name}),
            }
        }
        "clear" => shelf.clear(command()?, stroke("key").as_ref())?,
        "reset" => shelf.reset(command()?)?,
        "undo" => {
            shelf.undo()?;
        }
        "import" => said = json!({"said": shelf.import(Path::new(word("path")))?}),
        "export" => {
            shelf.export(Path::new(word("path")))?;
            said = json!({"said": "Exported."});
        }
        _ => {}
    }
    let mut whole = state(shelf);
    if let (Some(whole), V::Object(said)) = (whole.as_object_mut(), said) {
        whole.extend(said);
    }
    Ok(whole)
}

#[no_mangle]
pub unsafe extern "C" fn nu_keys_ask(ask: *const u8, length: usize, size: *mut usize) -> *const u8 {
    if ask.is_null() || size.is_null() {
        return std::ptr::null();
    }
    *size = 0;
    let ask: V = serde_json::from_slice(std::slice::from_raw_parts(ask, length)).unwrap_or_default();
    let mut shelf = SHELF.lock().unwrap_or_else(|broken| broken.into_inner());
    let (shelf, reply) = shelf.get_or_insert_with(Default::default);
    let said = catch_unwind(AssertUnwindSafe(|| {
        answer(shelf, &ask).unwrap_or_else(|error| {
            let mut whole = state(shelf);
            whole["error"] = sorry(&error, ask["ask"] == "import").into();
            whole
        })
    }));
    *reply = said.unwrap_or_else(|_| json!({"error": "The shortcuts could not be read."})).to_string().into_bytes();
    *size = reply.len();
    reply.as_ptr()
}
