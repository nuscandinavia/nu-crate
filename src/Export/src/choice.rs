use crate::{
    ledger::{self, Ledger},
    lists::Shelf,
    look::Held,
    plan, private_folder, scratch,
    stick::Stick,
    swap, twin, Result,
};
use ::stick::hand::Who;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const SCHEMA: u32 = 1;
const FILE: &str = "choice.json";

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Choice {
    pub schema: u32,
    pub name: String,
    pub lists: BTreeSet<String>,
    pub songs: Vec<String>,
    pub without: BTreeSet<String>,
    pub permit: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub like: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Visit {
    destination: PathBuf,
    usb_identity: Option<String>,
    record: PathBuf,
    #[serde(default)]
    db: u64,
    file: Option<PathBuf>,
    #[serde(default)]
    lists: Vec<Shelf>,
    #[serde(default)]
    empty: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Note {
    record: PathBuf,
    key: String,
    choice: Choice,
}

pub fn read(folder: &Path) -> Result<Option<Choice>> {
    let path = folder.join(FILE);
    let Some(data) = ledger::data(&path)? else { return Ok(None) };
    match serde_json::from_slice::<Choice>(&data) {
        Ok(found) if found.schema == SCHEMA => Ok(Some(found)),
        Ok(found) if found.schema > SCHEMA => Err("This USB was set up by a newer NU CRATE".into()),
        _ => {
            ledger::beside(&path)?;
            Ok(None)
        }
    }
}

fn store(folder: &Path, choice: Choice) -> Result<()> {
    let ours = |data: &[u8]| serde_json::from_slice::<Choice>(data).is_ok_and(|found| found.schema != 0);
    ledger::store(Who::Record, &folder.join(FILE), &serde_json::to_vec_pretty(&Choice { schema: SCHEMA, ..choice })?, &ours)
}

pub fn leader(record: &Path, key: &str, like: Option<&str>) -> Option<(String, Choice, String)> {
    let mut seen = BTreeSet::from([key.to_owned()]);
    let (mut next, mut found, mut name) = (like?.to_owned(), None, None);
    loop {
        if !twin::named(&next) || !seen.insert(next.clone()) {
            return found.zip(name).map(|((key, choice), name)| (key, choice, name));
        }
        let Some(choice) = read(&record.join(&next)).ok().flatten() else {
            return found.zip(name).map(|((key, choice), name)| (key, choice, name));
        };
        name.get_or_insert_with(|| choice.name.clone());
        let then = choice.like.clone();
        found = Some((next, choice));
        match then {
            Some(key) => next = key,
            None => return found.zip(name).map(|((key, choice), name)| (key, choice, name)),
        }
    }
}

pub fn save(mut note: Note) -> Result<Value> {
    note.record = ledger::real(&note.record)?;
    if !twin::named(&note.key) || note.choice.like.as_deref().is_some_and(|key| !twin::named(key) || key == note.key) {
        return Err("Unknown USB".into());
    }
    ledger::apart(&note.record, &note.key)?;
    let folder = note.record.join(&note.key);
    read(&folder)?;
    if let Some((key, lead, _)) = leader(&note.record, &note.key, note.choice.like.as_deref()) {
        if (&lead.lists, &lead.songs, &lead.without) != (&note.choice.lists, &note.choice.songs, &note.choice.without) {
            let (lists, songs, without) = (note.choice.lists.clone(), note.choice.songs.clone(), note.choice.without.clone());
            store(&note.record.join(key), Choice { lists, songs, without, ..lead })?;
        }
    }
    store(&folder, note.choice)?;
    Ok(json!({"saved":true}))
}

pub fn visit(mut order: Visit) -> Result<Value> {
    order.record = ledger::real(&order.record)?;
    let stick = Stick::open(&order.destination, order.usb_identity.as_deref(), true)?;
    ledger::apart(&order.record, &stick.key)?;
    let folder = order.record.join(&stick.key);
    let kept = read(&folder)?;
    let ledger = Ledger::read(&folder)?;
    let work = private_folder(&scratch()?, "nu-crate-update-")?;
    let held = Held::read(&stick, work.path())?;
    if held.blank() && !stick.mounted && !order.empty {
        return Err("Choose a blank destination or a folder containing PIONEER/rekordbox".into());
    }
    twin::keep(&folder, &stick, &held);
    let db = if order.db != 0 { order.db } else { crate::update::owner(order.file.as_deref()) };
    let found = plan::matched(&held, &ledger, order.lists, db)?;
    let listed = held.library.lists.iter().filter(|list| !list.folder).flat_map(|list| &list.songs).collect::<BTreeSet<_>>();
    let loose = held.library.songs.iter().map(|song| song.id).filter(|id| !listed.contains(id)).collect::<Vec<_>>();
    let mut choice = kept.unwrap_or_else(|| Choice { schema: 0, name: stick.name.clone(), lists: found.keys().cloned().collect(), ..Default::default() });
    let lead = leader(&order.record, &stick.key, choice.like.as_deref());
    let like = lead.as_ref().map(|(root, _, name)| json!({"key":choice.like,"root":root,"name":name}));
    match lead {
        Some((_, lead, _)) => (choice.lists, choice.songs, choice.without) = (lead.lists, lead.songs, lead.without),
        None => choice.like = None,
    }
    let both = held.one.is_some() && held.old.is_some();
    Ok(json!({
        "key": stick.key,
        "name": stick.name,
        "paired": stick.paired,
        "pending": swap::pending(&stick)?,
        "choice": choice,
        "like": like,
        "matched": found,
        "loose": loose,
        "empty": held.blank(),
        "both": both,
        "known": !ledger.tracks.is_empty(),
    }))
}
