use crate::{
    model::{broken, Cue, Library, Result, Session},
    one::{self, Shelf},
};
use rusqlite::types::Value;
use serde::{
    de::{MapAccess, Visitor},
    ser::SerializeMap,
    Deserialize, Deserializer, Serialize, Serializer,
};
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fmt};

pub const VERSION: u32 = 2;

#[derive(Clone, Debug, Default)]
pub struct Loose(Vec<(String, Box<RawValue>)>);

impl PartialEq for Loose {
    fn eq(&self, other: &Self) -> bool {
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(|(a, b)| a.0 == b.0 && a.1.get() == b.1.get())
    }
}

impl Serialize for Loose {
    fn serialize<S: Serializer>(&self, to: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = to.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

struct Keys;

impl<'de> Visitor<'de> for Keys {
    type Value = Loose;

    fn expecting(&self, out: &mut fmt::Formatter) -> fmt::Result {
        out.write_str("an object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Loose, A::Error> {
        let mut out = vec![];
        while let Some((key, value)) = map.next_entry::<String, Box<RawValue>>()? {
            let value = RawValue::from_string(tight(value.get())).map_err(serde::de::Error::custom)?;
            out.push((key, value));
        }
        Ok(Loose(out))
    }
}

impl<'de> Deserialize<'de> for Loose {
    fn deserialize<D: Deserializer<'de>>(from: D) -> std::result::Result<Self, D::Error> {
        from.deserialize_map(Keys)
    }
}

fn tight(text: &str) -> String {
    let (mut quoted, mut turned) = (false, false);
    let keep = |sign: &char| {
        let space = !quoted && matches!(sign, ' ' | '\n' | '\r' | '\t');
        if *sign == '"' && !turned {
            quoted = !quoted;
        }
        turned = quoted && *sign == '\\' && !turned;
        !space
    };
    text.chars().filter(keep).collect()
}

impl Loose {
    fn get(&self, key: &str) -> Option<&RawValue> {
        self.0.iter().find(|(own, _)| own == key).map(|(_, value)| &**value).filter(|value| value.get() != "null")
    }

    fn set(&mut self, key: &str, text: &str) -> Result<()> {
        let value = RawValue::from_string(format!("\"{text}\"")).or_else(|_| broken("The receipt cannot be written"))?;
        match self.0.iter_mut().find(|(own, _)| own == key) {
            Some((_, own)) => *own = value,
            None => self.0.push((key.to_owned(), value)),
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Receipt {
    #[serde(default)]
    pub generation: Option<Loose>,
    #[serde(default, rename = "db_id")]
    pub library: u64,
    #[serde(default, rename = "baseline")]
    pub state: Option<State>,
    pub version: u32,
    #[serde(rename = "written")]
    pub when: String,
    #[serde(default, rename = "tracks")]
    pub songs: Vec<Entry>,
    #[serde(default, rename = "playlists")]
    pub lists: Vec<Page>,
    #[serde(default, rename = "loose")]
    pub alone: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(default, rename = "analysis_hashes")]
    pub sums: BTreeMap<String, u64>,
    #[serde(default, rename = "analysis_extensions")]
    pub kinds: Vec<String>,
    #[serde(default, rename = "audio_hash")]
    pub sum: u64,
    #[serde(rename = "export_id")]
    pub id: u32,
    #[serde(rename = "library_id")]
    pub content: u64,
    #[serde(rename = "source")]
    pub from: String,
    #[serde(rename = "audio")]
    pub path: String,
    #[serde(rename = "anlz_dir")]
    pub folder: String,
    pub size: u64,
    #[serde(rename = "modified")]
    pub time: i64,
    #[serde(rename = "analysis")]
    pub mixed: u64,
    #[serde(default, rename = "artwork")]
    pub cover: String,
    #[serde(default, rename = "conversion")]
    pub turned: String,
    #[serde(default, rename = "conversion_source_hash")]
    pub first: u64,
    #[serde(default, rename = "in_place")]
    pub theirs: bool,
    #[serde(default, rename = "preserved", skip_serializing_if = "Option::is_none")]
    pub foreign: Option<bool>,
    #[serde(default, rename = "copy_stamp", skip_serializing_if = "Option::is_none")]
    pub stamp: Option<(u64, i64)>,
}

fn zero(value: &u64) -> bool {
    *value == 0
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    #[serde(default, rename = "device_only")]
    pub theirs: bool,
    #[serde(default, rename = "export_id")]
    pub id: u32,
    #[serde(default)]
    pub folder: bool,
    #[serde(rename = "library_id")]
    pub content: u64,
    #[serde(default, rename = "history_id", skip_serializing_if = "zero")]
    pub session: u64,
    pub name: String,
    #[serde(default, rename = "library_entries", skip_serializing_if = "Option::is_none")]
    pub songs: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    #[serde(rename = "legacy")]
    pub old: Option<View>,
    #[serde(rename = "one")]
    pub new: Option<View>,
    #[serde(rename = "identity")]
    pub origins: BTreeMap<u32, (u64, u64)>,
    #[serde(rename = "history")]
    pub plays: Vec<Shown>,
    #[serde(rename = "legacy_history")]
    pub old_plays: Vec<Shown>,
    pub cues: Vec<String>,
    #[serde(rename = "my_tags")]
    pub tags: Vec<Mark>,
    #[serde(rename = "tag_memberships")]
    pub marks: BTreeMap<u32, Vec<u64>>,
    #[serde(rename = "legacy_background")]
    pub background: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub id: u64,
    #[serde(rename = "seq")]
    pub order: i64,
    pub name: String,
    #[serde(rename = "attribute")]
    pub kind: i64,
    pub parent: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct View {
    #[serde(rename = "tracks")]
    pub songs: Vec<Line>,
    #[serde(rename = "playlists")]
    pub lists: Vec<Shown>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub label: String,
    pub key: String,
    pub id: u32,
    pub title: String,
    pub path: String,
    pub analysis: String,
    #[serde(rename = "bpm")]
    pub tempo: u32,
    pub rating: u32,
    pub color: u32,
    pub comment: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shown {
    pub id: u32,
    pub parent: u32,
    pub name: String,
    pub folder: bool,
    #[serde(rename = "sequence")]
    pub order: i64,
    #[serde(rename = "tracks")]
    pub songs: Vec<u32>,
}

impl View {
    pub fn of(library: &Library) -> Self {
        let mut songs: Vec<Line> = library.songs.iter().map(|song| Line {
            artist: song.artist.clone(),
            album: song.album.clone(),
            genre: song.genre.clone(),
            label: song.label.clone(),
            key: song.key.clone(),
            id: song.id,
            title: song.title.clone(),
            path: song.path.clone(),
            analysis: song.analysis.clone(),
            tempo: song.tempo,
            rating: song.rating.into(),
            color: song.color.into(),
            comment: song.comment.clone(),
        }).collect();
        songs.sort_by_key(|song| song.id);
        let mut lists: Vec<Shown> = library.lists.iter().map(|list| Shown {
            id: list.id,
            parent: list.parent,
            name: list.name.clone(),
            folder: list.folder,
            order: list.order.into(),
            songs: list.songs.clone(),
        }).collect();
        lists.sort_by_key(|list| (list.parent, list.order, list.id));
        let (mut parent, mut next) = (None, 0);
        for list in &mut lists {
            next = if parent == Some(list.parent) { next + 1 } else { 1 };
            (parent, list.order) = (Some(list.parent), next);
        }
        Self { songs, lists }
    }
}

fn plays(sessions: &[Session], order: impl Fn(&Session) -> i64) -> Vec<Shown> {
    let mut out: Vec<Shown> = sessions.iter().map(|session| Shown {
        id: session.id,
        parent: session.parent,
        name: session.name.clone(),
        folder: session.folder,
        order: order(session),
        songs: session.songs.clone(),
    }).collect();
    out.sort_by_key(|session| session.id);
    out
}

fn cell(value: &Value) -> String {
    match value {
        Value::Text(text) => format!("Text({:?})", text.as_bytes()),
        other => format!("{other:?}"),
    }
}

fn uncell(text: &str) -> Option<Value> {
    let inner = |kind: &str| text.strip_prefix(kind)?.strip_suffix(')');
    let bytes = |list: &str| -> Option<Vec<u8>> {
        let list = list.strip_prefix('[')?.strip_suffix(']')?;
        list.split(',').map(str::trim).filter(|byte| !byte.is_empty()).map(|byte| byte.parse().ok()).collect()
    };
    if text == "Null" {
        return Some(Value::Null);
    }
    inner("Integer(").and_then(|value| value.parse().ok()).map(Value::Integer)
        .or_else(|| inner("Real(").and_then(|value| value.parse().ok()).map(Value::Real))
        .or_else(|| inner("Text(").and_then(bytes).and_then(|text| String::from_utf8(text).ok()).map(Value::Text))
        .or_else(|| inner("Blob(").and_then(bytes).map(Value::Blob))
}

pub fn cues(state: &State) -> BTreeMap<u32, Vec<Cue>> {
    let rows = state.cues.iter().filter_map(|line| line.strip_suffix('|')?.split('|').map(uncell).collect::<Option<Vec<_>>>());
    one::told(rows.filter_map(|row| match row.get(1) {
        Some(Value::Integer(song)) => Some((u32::try_from(*song).ok()?, row)),
        _ => None,
    }))
}

impl State {
    pub fn of(old: Option<&Library>, new: Option<&Shelf>) -> Self {
        let mut out = Self { old: old.map(View::of), new: new.map(|new| View::of(&new.library)), ..Self::default() };
        for song in old.into_iter().chain(new.map(|new| &new.library)).flat_map(|library| &library.songs) {
            out.origins.insert(song.id, (song.owner, song.content));
        }
        if let Some(old) = old {
            out.old_plays = plays(&old.sessions, |session| session.id.into());
            out.background = old.look.background.into();
        }
        if let Some(new) = new {
            out.plays = plays(&new.library.sessions, |session| session.order);
            out.cues = new.rest.cues.iter().map(|(_, row)| row.iter().map(|value| cell(value) + "|").collect()).collect();
            out.tags = new.library.tags.iter().map(|tag| Mark { id: tag.id.into(), order: tag.order, name: tag.name.clone(), kind: tag.group.into(), parent: tag.parent.into() }).collect();
            out.marks = new.library.songs.iter().filter(|song| !song.tags.is_empty()).map(|song| (song.id, song.tags.iter().map(|tag| u64::from(*tag)).collect())).collect();
        }
        out
    }
}

pub fn read(bytes: &[u8]) -> Option<Receipt> {
    serde_json::from_slice::<Receipt>(bytes).ok().filter(|receipt| receipt.version == VERSION)
}

fn sum<T: Serialize>(value: &T) -> Result<String> {
    match serde_json::to_vec(value) {
        Ok(bytes) => Ok(blake3::hash(&bytes).to_hex().to_string()),
        Err(error) => broken(error.to_string()),
    }
}

impl Receipt {
    pub fn structure(&self) -> Result<String> {
        let part = |key: &str| self.generation.as_ref().and_then(|generation| generation.get(key));
        let mut out = sum(&(self.library, &self.songs, &self.lists, &self.alone, &self.state, part("device_sources")))?;
        if let Some(files) = part("r1_files").filter(|files| files.get() != "{}") {
            out = sum(&("xdj-r1-v1", out, files))?;
        }
        if let Some(epoch) = part("history_epoch") {
            out = sum(&("usb-history-epoch-v1", out, epoch))?;
        }
        Ok(out)
    }

    pub fn write(&mut self) -> Result<Vec<u8>> {
        let structure = self.structure()?;
        if let Some(generation) = &mut self.generation {
            generation.set("structure", &structure)?;
        }
        serde_json::to_vec(self).or_else(|error| broken(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ma_21_unknown_content_keeps_its_order() {
        let text = r#"{ "generation": { "zeta": [1, { "b": "a \" b", "a": 2 }], "structure": "old", "alpha": null },
            "db_id": 5, "version": 2, "written": "w", "more": 1, "tracks": [ { "export_id": 1, "library_id": 2, "source": "s", "audio": "a", "anlz_dir": "", "size": 1, "modified": 2, "analysis": 3 } ] }"#;
        let mut receipt = read(text.as_bytes()).unwrap();
        let out = String::from_utf8(receipt.write().unwrap()).unwrap();
        let structure = receipt.structure().unwrap();
        assert!(out.starts_with(&format!(r#"{{"generation":{{"zeta":[1,{{"b":"a \" b","a":2}}],"structure":"{structure}","alpha":null}},"db_id":5,"baseline":null,"version":2,"written":"w","tracks":[{{"analysis_hashes":{{}},"#)), "{out}");
        assert!(out.ends_with(r#""conversion":"","conversion_source_hash":0,"in_place":false}],"playlists":[],"loose":[]}"#), "{out}");
        assert_eq!(read(out.as_bytes()).unwrap(), receipt);
        for bad in [text.replace("\"version\": 2", "\"version\": 1"), text.replace("\"written\"", "\"other\""), "{".into()] {
            assert_eq!(read(bad.as_bytes()), None);
        }
    }

    #[test]
    fn ma_33_cue_rows_as_text() {
        let row = [Value::Integer(5), Value::Real(1.5), Value::Text("Rø".into()), Value::Text(String::new()), Value::Null, Value::Blob(vec![1, 2])];
        let text: String = row.iter().map(|value| cell(value) + "|").collect();
        assert_eq!(text, "Integer(5)|Real(1.5)|Text([82, 195, 184])|Text([])|Null|Blob([1, 2])|");
        let back = text.strip_suffix('|').unwrap().split('|').map(uncell).collect::<Option<Vec<_>>>();
        assert_eq!(back.unwrap(), row);
        for bad in ["", "Integer(x)", "Text([256])", "Text([195])", "Text(1)", "Other(1)"] {
            assert_eq!(uncell(bad), None, "{bad}");
        }
    }

    #[test]
    fn cues_come_back_from_the_text() {
        let line = "Integer(9)|Integer(4)|Integer(2)|Integer(7)|Text([82, 195, 184])|Integer(1)|Integer(4)|Integer(1)|Integer(1500999)|Integer(2500000)|";
        let far = "Integer(10)|Integer(4)|Integer(0)|Null|Null|Integer(0)|Integer(0)|Integer(0)|Integer(77000)|Integer(-1)|";
        let state = State { cues: vec![line.into(), far.into(), "Integer(11)|Text([1])|".into(), "nonsense".into()], ..State::default() };
        let first = Cue { kind: 2, at: 1500, end: Some(2500), code: 7, note: "Rø".into(), active: true, beats: 4, per: 1, ..Cue::default() };
        assert_eq!(cues(&state), BTreeMap::from([(4, vec![first, Cue { at: 77, ..Cue::default() }])]));
    }
}
