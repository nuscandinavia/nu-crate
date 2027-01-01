mod fields;
mod files;
mod returns;
use crate::journal::hand;
use fields::{Field, Kind, KINDS, SCREEN};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap as Map;
use std::fs::{symlink_metadata, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};

const PROFILE: &str = "djprofile.nxs";
const PROFILE_SIZE: usize = 160;
pub const CATEGORIES: [&str; 22] = [
    "GENRE", "ARTIST", "ALBUM", "TRACK", "BPM", "RATING", "YEAR", "REMIXER", "LABEL", "ORIGINAL ARTIST", "KEY", "COLOR", "TIME", "BITRATE",
    "FILE NAME", "PLAYLIST", "HOT CUE BANK", "HISTORY", "SEARCH", "DATE ADDED", "FOLDER", "MATCHING",
];
pub const SORTS: [&str; 17] = [
    "DEFAULT", "ALPHABET", "ARTIST", "ALBUM", "BPM", "RATING", "GENRE", "COMMENTS", "TIME", "REMIXER", "LABEL", "ORIGINAL ARTIST", "KEY",
    "BITRATE", "COLOR", "DJ PLAY COUNT", "DATE ADDED",
];
const PLAIN: [&str; 2] = ["DEFAULT", "ALPHABET"];

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    Fields,
    Look { folder: Option<PathBuf>, menus: Option<PathBuf>, #[serde(default)] stamp: String },
    Settle(Settle),
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Settle {
    rekordbox: Map<String, String>,
    saved: Map<String, String>,
    own: Map<String, String>,
    screen: Option<bool>,
    player: Option<bool>,
}

#[derive(Deserialize)]
struct Library {
    version: u32,
    categories: Vec<String>,
    sorts: Vec<String>,
    column: Option<String>,
    #[serde(default)]
    colors: Vec<String>,
}

#[derive(Serialize, PartialEq, Debug)]
struct Menus {
    cats: Vec<String>,
    sorts: Vec<String>,
    column: String,
    colors: Vec<String>,
}

fn stamp(path: &Path) -> Option<String> {
    let found = symlink_metadata(path).ok().filter(|found| found.is_file())?;
    Some(format!("{}:{}:{}.{}", found.ino(), found.len(), found.mtime(), found.mtime_nsec()))
}

fn read(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let size = symlink_metadata(path).ok().filter(|found| found.is_file())?.len();
    if size > limit {
        return None;
    }
    let mut out = Vec::new();
    File::open(path).ok()?.take(limit).read_to_end(&mut out).ok()?;
    Some(out)
}

fn known(names: Vec<String>, all: &[&str]) -> Vec<String> {
    let mut out = Vec::<String>::new();
    for name in names {
        let name = name.trim_matches(|c| c == '\u{FFFA}' || c == '\u{FFFB}').to_uppercase();
        if all.contains(&name.as_str()) && !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn menus(path: &Path) -> Option<Menus> {
    let found: Library = serde_json::from_slice(&read(path, 65536)?).ok()?;
    let (cats, sorts) = (known(found.categories, &CATEGORIES), known(found.sorts, &SORTS));
    if found.version != 1 || cats.is_empty() || sorts.is_empty() {
        return None;
    }
    let column = known(found.column.into_iter().collect(), &SORTS).pop().filter(|name| !PLAIN.contains(&name.as_str()));
    let colors = if found.colors.len() == 8 { found.colors } else { vec![] };
    Some(Menus { cats, sorts, column: column.unwrap_or_default(), colors })
}

fn look(folder: Option<&Path>, library: Option<&Path>, before: &str) -> Value {
    let paths = KINDS.iter().map(|kind| kind.name).chain([PROFILE]).filter_map(|name| Some(folder?.join(name)));
    let now = paths.chain(library.map(Path::to_path_buf)).map(|path| stamp(&path).unwrap_or_default()).collect::<Vec<_>>().join("|");
    if now == before {
        return Value::Null;
    }
    let mut found = Map::new();
    for kind in KINDS {
        let data = folder.and_then(|folder| read(&folder.join(kind.name), files::LIMIT)).filter(|data| files::sealed(data, kind).is_some());
        if let Some(data) = data {
            found.insert(kind.name, files::text(&data));
        }
    }
    let profile = folder.map(|folder| folder.join(PROFILE)).filter(|path| read(path, files::LIMIT).is_some_and(|data| data.len() == PROFILE_SIZE && data.iter().any(|&byte| byte != 0)));
    json!({"stamp": now, "files": found, "profile": profile, "menus": library.and_then(menus)})
}

pub fn there(folder: &Path, library: Option<&Path>) -> (bool, bool) {
    let sealed = |kind: &Kind| read(&folder.join(kind.name), files::LIMIT).is_some_and(|data| files::sealed(&data, *kind).is_some());
    (KINDS.iter().any(sealed), library.and_then(menus).is_some())
}

fn whole(from: &Map<String, String>, kind: Kind) -> Option<(Vec<u8>, bool)> {
    let data = from.get(kind.name).and_then(|text| files::bytes(text))?;
    let whole = files::sealed(&data, kind)?;
    Some((data, whole))
}

fn put(data: &mut [u8], field: &Field, value: &str) -> bool {
    let Some(choice) = field.choices.iter().find(|choice| choice.id == value) else { return false };
    let spot = &mut data[files::BODY + field.at];
    if *spot == choice.byte {
        return false;
    }
    *spot = choice.byte;
    true
}

fn settle(ask: &Settle) -> Value {
    let all = fields::all();
    let (mut values, mut usual) = (Map::<&str, Option<&str>>::new(), Map::<&str, Option<&str>>::new());
    let mut out = Map::<&str, String>::new();
    let follows = KINDS.iter().any(|kind| whole(&ask.rekordbox, *kind).is_some());
    let source = |kind: Kind| (kind != SCREEN).then(|| whole(&ask.saved, kind)).flatten().or_else(|| whole(&ask.rekordbox, kind));
    let bare = KINDS.iter().filter(|kind| **kind != SCREEN).all(|kind| source(*kind).is_none());
    let (screen, player) = (ask.screen.unwrap_or(follows), ask.player.unwrap_or(follows || !bare));
    for kind in KINDS {
        let base = source(kind);
        let real = base.is_some();
        let (mut data, whole) = base.unwrap_or_else(|| (files::usual(kind), kind.whole));
        let (mut changed, mut touched) = (false, false);
        for field in all.iter().filter(|field| field.file == kind) {
            let name = |byte| field.choices.iter().find(|choice| choice.byte == byte).map(|choice| choice.id);
            usual.insert(field.id, name(data[files::BODY + field.at]));
            if let Some(value) = ask.own.get(field.id) {
                touched |= field.choices.iter().any(|choice| choice.id == value);
                changed |= put(&mut data, field, value);
            }
            values.insert(field.id, name(data[files::BODY + field.at]));
        }
        if changed {
            files::seal(&mut data, kind, whole);
        }
        if if kind == SCREEN { screen } else { player && (real || follows || bare || touched) } {
            out.insert(kind.name, files::text(&data));
        }
    }
    json!({"screen": screen, "player": player, "values": values, "base": usual, "files": out})
}

fn answer(ask: &[u8]) -> Option<Vec<u8>> {
    let reply = match serde_json::from_slice(ask).ok()? {
        Ask::Fields => json!(fields::all()),
        Ask::Look { folder, menus, stamp } => look(folder.as_deref(), menus.as_deref(), &stamp),
        Ask::Settle(ask) => settle(&ask),
    };
    serde_json::to_vec(&reply).ok()
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_stick(ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if ask.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let ask = std::slice::from_raw_parts(ask, length);
    catch_unwind(|| answer(ask)).ok().flatten().map_or(std::ptr::null_mut(), |reply| hand(reply, size))
}

#[cfg(test)]
mod tests;
