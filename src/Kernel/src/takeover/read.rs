use super::slurp;
use super::xml::tags;
use serde_json::{json, Map, Value as V};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const LARGEST: u64 = 16 << 20;
const WANTED: [&str; 14] = [
    "EqualizerMode", "DeckLoadLock", "CrossFaderCurve", "AutoGain", "KeyStringSetting", "TrafficLightRange", "playedTime",
    "Player0_MasterTempo", "Player1_MasterTempo", "Player1_BeatJumpBeat", "Player2_BeatJumpBeat", "performaceKeyMapping", "writeMytag",
    "TrackSeparationEnable",
];
const COLUMNS: [(u32, &str); 27] = [
    (1, "added"), (21, "title"), (22, "artist"), (23, "album"), (24, "genre"), (25, "comments"), (26, "year"), (27, "rating"), (28, "plays"),
    (29, "bpm"), (30, "trackNumber"), (32, "composer"), (33, "label"), (34, "key"), (35, "color"), (36, "fileType"), (37, "bitrate"),
    (38, "location"), (39, "created"), (41, "fileName"), (42, "size"), (43, "sampleRate"), (44, "time"), (47, "disc"), (52, "bitDepth"),
    (53, "release"), (58, "position"),
];
const PICTURES: [(u32, &[&str]); 6] = [(60, &["art"]), (61, &["art"]), (63, &["title", "artist"]), (65, &["hotCues"]), (68, &["preview"]), (70, &["myTag"])];
const ELSEWHERE: [(u32, &str); 7] = [(31, "Remixer"), (46, "Album Artist"), (48, "Mix Name"), (49, "Original Artist"), (67, "Message"), (69, "Grouping"), (72, "Lyricist")];
const DELAYS: [i64; 5] = [1, 5, 15, 30, 60];

#[derive(Default)]
struct Found {
    values: BTreeMap<String, String>,
}

impl Found {
    fn number(&self, key: &str) -> Option<i64> {
        self.values.get(key)?.trim().parse().ok()
    }
    fn agreed(&self, keys: [&str; 2]) -> Option<i64> {
        self.number(keys[0]).filter(|value| self.number(keys[1]) == Some(*value))
    }
}

fn known(folder: &Path) -> Option<Found> {
    let bytes = slurp(&folder.join("rekordbox3.settings"), LARGEST)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut found = Found::default();
    for tag in tags(&text) {
        let name = tag.word("name").filter(|name| tag.kind == "VALUE" && WANTED.contains(&name.as_str()));
        if let Some((name, value)) = name.zip(tag.word("val")) {
            found.values.insert(name, value);
        }
    }
    Some(found)
}

pub fn notation(folder: &Path) -> Option<i64> {
    known(folder)?.number("KeyStringSetting").filter(|value| [1, 2].contains(value))
}

impl Found {
    fn lock(&self) -> Option<bool> {
        self.number("DeckLoadLock").filter(|value| (1..=3).contains(value)).map(|value| value > 1)
    }
}

pub fn lock(folder: &Path) -> Option<bool> {
    known(folder)?.lock()
}

fn range(folder: &Path) -> Option<i64> {
    let bytes = slurp(&folder.join("PlaySettings.xml"), 1 << 20)?;
    let text = String::from_utf8_lossy(&bytes);
    let at = |key: &str| tags(&text).filter(|tag| tag.kind == "VALUE" && tag.word("name").as_deref() == Some(key)).last()?.word("val")?.trim().parse::<i64>().ok();
    at("TempoRange0").filter(|value| at("TempoRange1") == Some(*value))
}

#[derive(Default)]
struct List {
    columns: Vec<&'static str>,
    missing: Vec<&'static str>,
    lights: Option<bool>,
}

fn list(folder: &Path) -> List {
    let Some(bytes) = slurp(&folder.join("browseSetting.xml"), LARGEST) else { return List::default() };
    let text = String::from_utf8_lossy(&bytes);
    let mut found = List::default();
    let mut tables = BTreeMap::<usize, Vec<u32>>::new();
    let mut table = None;
    let order = ["TableHeader-PlaylistTracks", "TableHeader-CollectionTracks", "TableHeader-PlaylistTracks-FullArtwork", "TableHeader-CollectionTracks-FullArtwork"];
    for tag in tags(&text) {
        match tag.kind {
            "VALUE" => {
                let name = tag.word("name").unwrap_or_default();
                table = order.iter().position(|wanted| *wanted == name);
                if name == "TrafficLightKeyEnabled" {
                    found.lights = tag.word("val").and_then(|value| match value.trim() { "0" => Some(false), "1" => Some(true), _ => None });
                }
            }
            "/VALUE" => table = None,
            "COLUMN" => {
                if let (Some(table), Some(id), Some("1")) = (table, tag.word("id").and_then(|id| id.trim().parse().ok()), tag.word("visible").as_deref()) {
                    tables.entry(table).or_default().push(id);
                }
            }
            _ => {}
        }
    }
    let Some((_, ids)) = tables.into_iter().find(|(_, ids)| ids.iter().any(|id| [21, 63].contains(id))) else { return found };
    for id in ids {
        let one = COLUMNS.iter().find(|(known, _)| *known == id).map(|(_, name)| std::slice::from_ref(name));
        let names = one.or_else(|| PICTURES.iter().find(|(known, _)| *known == id).map(|(_, names)| *names)).unwrap_or_default();
        for name in names {
            if !found.columns.contains(name) {
                found.columns.push(name);
            }
        }
        if let Some((_, name)) = ELSEWHERE.iter().find(|(known, _)| *known == id) {
            found.missing.push(name);
        }
    }
    found
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

fn joined(names: &[&str]) -> String {
    match names {
        [rest @ .., last] if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
        _ => names.concat(),
    }
}

fn first(text: String) -> String {
    let mut all = text.chars();
    all.next().map(|c| c.to_uppercase().collect::<String>() + all.as_str()).unwrap_or_default()
}

struct Keys {
    kind: &'static str,
    name: String,
    path: PathBuf,
    count: usize,
    left: usize,
}

fn keys(folder: &Path, chosen: Option<&String>) -> Keys {
    let id = chosen.map(|id| id.trim()).filter(|id| !id.is_empty() && id.len() < 24 && id.chars().all(|c| c.is_ascii_digit()));
    let path = folder.join("KeyMappings").join(format!("rekordbox_{}.mappings", id.unwrap_or("0000000000000")));
    let bare = |kind| Keys { kind, name: String::new(), path: PathBuf::new(), count: 0, left: 0 };
    let own = id.is_some_and(|id| !id.starts_with("0000000000") && !id.chars().all(|c| c == '9'));
    match id {
        Some("0000000000010") => return bare("second"),
        _ if !own => return bare("standard"),
        _ => {}
    }
    match slurp(&path, 1 << 20).and_then(|bytes| crate::keyplan::peek(&bytes)) {
        Some((name, count, left)) if count > 0 => Keys { kind: "own", name, path, count, left },
        _ => bare("unread"),
    }
}

fn maps(folder: &Path) -> Vec<(String, PathBuf)> {
    let mut found: Vec<_> = std::fs::read_dir(folder.join("MidiMappings")).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| {
        path.file_name().is_some_and(|name| name.to_string_lossy().ends_with(".midi.csv"))
    }).filter_map(|path| {
        let bytes = slurp(&path, 8 << 20)?;
        let text = String::from_utf8_lossy(&bytes);
        let rows = text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with(['@', '#', '\u{feff}'])).count();
        let name = path.file_name()?.to_string_lossy().trim_end_matches(".midi.csv").to_string();
        (rows > 0).then_some((name, path))
    }).collect();
    found.sort();
    found
}

pub fn settings(folder: &Path, menus: Option<&Path>) -> V {
    let found = known(folder);
    let here = found.is_some();
    let found = found.unwrap_or_default();
    let list = list(folder);
    let mut sets = Map::new();
    let mut lines = vec![];
    let mut line = |name: &str, parts: Vec<String>| {
        if !parts.is_empty() {
            lines.push(json!({"name": name, "text": first(parts.join(", "))}));
        }
    };

    let mut parts = vec![];
    if let Some(range) = range(folder).and_then(|range| match range { 6 | 10 | 16 => Some(range), 100 => Some(50), _ => None }) {
        sets.insert("studio.tempoRange".into(), json!(range));
        parts.push(if range == 50 { "wide tempo range".into() } else { format!("±{range}% tempo") });
    }
    if let Some(on) = found.agreed(["Player0_MasterTempo", "Player1_MasterTempo"]).filter(|value| [0, 1].contains(value)) {
        sets.insert("studio.keyLock".into(), json!(on == 1));
        if on == 0 {
            parts.push("master tempo off".into());
        }
    }
    if let Some(bars) = found.agreed(["Player1_BeatJumpBeat", "Player2_BeatJumpBeat"]).filter(|value| (10..=13).contains(value)).map(|value| 1 << (value - 9)) {
        sets.insert("studio.beatJump".into(), json!(bars));
        parts.push(format!("{bars}-bar jumps"));
    }
    if let Some(lock) = found.lock() {
        sets.insert("studio.protectPlaying".into(), json!(lock));
        if lock {
            parts.push("playing decks locked".into());
        }
    }
    line("Decks", parts);

    let mut parts = vec![];
    if let Some(mode) = found.number("EqualizerMode").filter(|value| [0, 1].contains(value)) {
        sets.insert("studio.eqMode".into(), json!(if mode == 1 { "EQ" } else { "ISO" }));
        parts.push(if mode == 1 { "EQ".to_string() } else { "isolator".into() });
    }
    if let Some(curve) = found.number("CrossFaderCurve").filter(|value| (0..=32).contains(value)) {
        sets.insert("studio.crossfaderCurve".into(), json!((curve as f64 / 32. * 200.).round() / 200.));
        if curve != 16 {
            parts.push(if curve < 16 { "softer crossfader".into() } else { "sharper crossfader".into() });
        }
    }
    if let Some(on) = found.number("AutoGain").filter(|value| [0, 1].contains(value)) {
        sets.insert("studio.autoGain".into(), json!(on == 1));
        if on == 1 {
            parts.push("auto gain".into());
        }
    }
    line("Mixer", parts);

    let stems = found.number("TrackSeparationEnable").filter(|value| [0, 1].contains(value)).map(|on| on == 1);
    if stems == Some(true) {
        sets.insert("studio.stems".into(), json!(true));
        line("Stems", vec!["on".into()]);
    }

    let mut parts = vec![];
    if !list.columns.is_empty() {
        parts.push(format!("{} in Rekordbox order", count(list.columns.len(), "column")));
    }
    if let Some(form) = found.number("KeyStringSetting").filter(|value| [1, 2].contains(value)) {
        sets.insert("studio.camelot".into(), json!(form == 2));
        parts.push(if form == 2 { "keys as 8A".into() } else { "keys as Am".to_string() });
    }
    if let Some(on) = list.lights {
        sets.insert("studio.keyHighlights".into(), json!(on));
        if on && found.number("TrafficLightRange") == Some(1) {
            sets.insert("studio.showRelative".into(), json!(false));
            sets.insert("studio.showAdjacent".into(), json!(false));
        }
        if !on {
            parts.push("no key highlights".into());
        }
    }
    if let Some(seconds) = found.number("playedTime").filter(|value| DELAYS.contains(value)) {
        sets.insert("studio.playDelay".into(), json!(seconds));
    }
    if let Some(on) = found.number("writeMytag").filter(|value| [0, 1].contains(value)) {
        sets.insert("studio.myTagComments".into(), json!(on == 1));
        if on == 1 {
            parts.push("My Tags in comments".into());
        }
    }
    line("Track list", parts);

    let (players, menus) = crate::stick::there(folder, menus);
    let parts = [(players, "player settings"), (menus, "categories, sort order and color names")].into_iter().filter(|(there, _)| *there).map(|(_, name)| name.to_string()).collect();
    line("USB", parts);

    let keys = keys(folder, found.values.get("performaceKeyMapping"));
    let maps = maps(folder);
    let mut left = vec![];
    if !list.missing.is_empty() {
        left.push(format!("NU CRATE has no {} column.", joined(&list.missing)));
    }
    left.extend(maps.iter().map(|(name, _)| format!("Your mapping for {name} can be imported under Controllers.")));
    json!({
        "found": here || !list.columns.is_empty() || players,
        "folder": folder,
        "lines": lines,
        "sets": sets,
        "columns": list.columns,
        "stems": stems,
        "keys": {"kind": keys.kind, "name": keys.name, "path": keys.path, "count": keys.count, "left": keys.left},
        "midi": maps.into_iter().map(|(name, path)| json!({"name": name, "path": path})).collect::<Vec<_>>(),
        "left": left,
    })
}
