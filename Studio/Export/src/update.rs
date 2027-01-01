use crate::{
    bond, judge, known::Past, lists::{self, Shelf}, look::{self, fold, Held}, ledger::{self, Ledger}, mirror::{self, From, Home, Item, Made},
    finger::{self, Print}, mend::{self, Mended}, order, owned::{Kind, Owned}, player, plan::{self, Act, Plan, Wish}, pool::{self, Pool, Song},
    progress::{self, Progress}, private_folder, proof::Files, scratch, stick::{Stick, HOLD}, swap::{self, Change, Done, Gone, Job, Load, Stop, Wrote}, text_check, trail, twin, Result,
};
use ::stick::{files as clock, hand, model::{Fault, Look, Tag}, screen::Screen, sync};
use serde::{de::IgnoredAny, Deserialize, Deserializer};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Library {
    db: u64,
    #[serde(deserialize_with = "labels")]
    tags: Option<Vec<Tag>>,
    links: BTreeMap<String, (Vec<u64>, Vec<u64>)>,
    file: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Label {
    id: u64,
    #[serde(default)]
    seq: u32,
    name: String,
    #[serde(default)]
    attribute: u8,
    #[serde(default)]
    parent: u64,
}

impl Label {
    fn tag(self) -> Option<Tag> {
        Some(Tag { id: self.id.try_into().ok()?, parent: self.parent.try_into().ok()?, order: self.seq.into(), name: self.name, group: self.attribute == 1 })
    }
}

fn labels<'de, D: Deserializer<'de>>(from: D) -> std::result::Result<Option<Vec<Tag>>, D::Error> {
    Ok(Option::<Vec<Label>>::deserialize(from)?.map(|all| all.into_iter().filter_map(Label::tag).collect()))
}

#[derive(Deserialize, Default)]
struct Extra {
    #[serde(default)]
    db: u64,
    #[serde(default)]
    tags: Vec<(u64, u64, u32, String, u8)>,
    #[serde(default)]
    cues: BTreeMap<String, f64>,
}

#[derive(Deserialize)]
struct Smart {
    #[serde(default)]
    tracks: Vec<(String, IgnoredAny, IgnoredAny, IgnoredAny, Vec<i64>)>,
    usb: Option<Extra>,
}

fn smart(file: Option<&Path>) -> Option<Smart> {
    serde_json::from_slice(&fs::read(file?).ok()?).ok()
}

pub fn owner(file: Option<&Path>) -> u64 {
    smart(file).and_then(|found| found.usb).map_or(0, |extra| extra.db)
}

pub struct Known {
    pub db: u64,
    pub tags: Vec<Tag>,
    pub linked: BTreeMap<String, Vec<u64>>,
    cues: BTreeMap<String, f64>,
}

impl Library {
    pub fn read(&self) -> Option<Known> {
        let found = smart(self.file.as_deref())?;
        let extra = found.usb?;
        let tags = self.tags.clone().unwrap_or_else(|| extra.tags.into_iter().filter_map(|(id, parent, seq, name, attribute)| Label { id, seq, name, attribute, parent }.tag()).collect());
        let real = tags.iter().filter(|tag| !tag.group).map(|tag| u64::from(tag.id)).collect::<BTreeSet<_>>();
        let mut linked = found.tracks.into_iter()
            .map(|(id, _, _, _, tags)| (id, tags.into_iter().filter_map(|tag| u64::try_from(tag).ok()).collect::<Vec<_>>())).collect::<BTreeMap<_, _>>();
        for (id, (on, off)) in &self.links {
            let tags = linked.entry(id.clone()).or_default();
            tags.retain(|tag| !off.contains(tag) && !on.contains(tag));
            tags.extend(on);
        }
        linked.values_mut().for_each(|tags| tags.retain(|tag| real.contains(tag)));
        Some(Known { db: if self.db == 0 { extra.db } else { self.db }, tags, linked, cues: extra.cues })
    }
}

pub fn known(library: &mut Library, tracks: &mut [Value]) {
    let Some(found) = library.read() else { return };
    for track in tracks {
        let id = track["id"].as_str().map(str::to_owned).or_else(|| track["id"].as_u64().map(|id| id.to_string())).unwrap_or_default();
        if let (Some(at), true) = (found.cues.get(&id), track["changed"].is_null()) {
            track["changed"] = json!(at);
        }
        if let (Some(tags), true) = (found.linked.get(&id), track["myTags"].is_null()) {
            track["myTags"] = json!(tags);
        }
    }
    library.db = found.db;
    library.tags = Some(found.tags);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Order {
    pub destination: PathBuf,
    usb_identity: Option<String>,
    pub record: PathBuf,
    importer: Option<PathBuf>,
    #[serde(default)]
    permit: bool,
    pub like: Option<String>,
    #[serde(default)]
    lists: Vec<Shelf>,
    #[serde(default)]
    drop: BTreeSet<u32>,
    #[serde(default)]
    drop_songs: BTreeSet<u32>,
    #[serde(default)]
    mine: Vec<String>,
    #[serde(default)]
    pub library: Library,
    #[serde(default)]
    tracks: Vec<Value>,
    #[serde(default)]
    pub songs: Vec<String>,
    device_name: Option<String>,
    pub categories: Option<Vec<String>>,
    pub sorts: Option<Vec<String>>,
    pub sub_column: Option<String>,
    pub display: Option<Screen>,
    #[serde(default)]
    pub player_files: BTreeMap<String, String>,
    pub profile: Option<PathBuf>,
    pub background: Option<u8>,
    #[serde(default)]
    pub color_names: Vec<String>,
    #[serde(default)]
    pub restyle: bool,
    #[serde(default)]
    quick: bool,
    #[serde(default)]
    convert: bool,
    #[serde(default)]
    edited: BTreeSet<String>,
    expect: Option<String>,
    #[cfg(test)]
    pub trial: Option<crate::stick::Trial>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Mend {
    destination: PathBuf,
    usb_identity: Option<String>,
    record: PathBuf,
    importer: Option<PathBuf>,
    #[serde(default)]
    permit: bool,
}

#[derive(Debug)]
pub struct Asked(pub &'static str, pub String);
impl std::fmt::Display for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for Asked {}

fn plain(error: Box<dyn std::error::Error>, stick: bool) -> Box<dyn std::error::Error> {
    let code = error.downcast_ref::<std::io::Error>().and_then(std::io::Error::raw_os_error);
    let code = code.or_else(|| match error.downcast_ref::<Fault>() {
        Some(Fault::Full) => Some(28),
        Some(Fault::Locked) => Some(30),
        Some(Fault::Gone) => Some(5),
        _ => None,
    });
    match code.or_else(|| error.downcast_ref::<rustix::io::Errno>().map(|error| error.raw_os_error())) {
        Some(28) if stick => Asked("full", "The USB is full".into()).into(),
        Some(28) => "This Mac needs more free space for the update".into(),
        Some(30) => Asked("broken", "This USB is read only".into()).into(),
        Some(5 | 6 | 19) => Asked("broken", "The USB stopped answering. Try another port or another USB".into()).into(),
        _ => error,
    }
}

fn noted(error: Box<dyn std::error::Error>, note: Option<String>) -> Box<dyn std::error::Error> {
    let Some(note) = note else { return error };
    let text = format!("{}. {note}", error.to_string().trim_end_matches('.'));
    match error.downcast_ref::<Asked>() {
        Some(asked) => Asked(asked.0, text).into(),
        None => text.into(),
    }
}

pub fn reply(done: Result<Value>) -> Value {
    renamed(done.unwrap_or_else(|error| {
        let error = plain(error, false);
        let kind = error.downcast_ref::<Asked>().map(|asked| asked.0);
        json!({"error":error.to_string(),"canceled":progress::canceled(),"kind":kind})
    }))
}

pub fn renamed(mut answer: Value) -> Value {
    let all = hand::renamed().iter().map(|path| path.display().to_string()).collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>();
    if !all.is_empty() && answer.is_object() {
        let text = format!("NU CRATE could not use these files on this Mac and kept them under a new name: {}.", swap::named(&all));
        let key = if answer["error"].is_string() { "error" } else { "note" };
        let more = answer[key].as_str().map_or_else(|| text.clone(), |old| format!("{}. {text}", old.trim_end_matches('.')));
        answer[key] = json!(more);
    }
    answer
}

fn guard(stick: &Stick, permit: bool, importer: Option<&PathBuf>) -> Result<Option<Arc<File>>> {
    if !stick.paired {
        return Ok(None);
    }
    if !permit {
        return Err(Asked("permit", "This USB also feeds the history importer. Allow updates to it first".into()).into());
    }
    let path = importer.ok_or("The history importer was not found, so this USB stays as it is")?;
    Ok(Some(bond::lock(path, &mut progress::check)?))
}

fn mended(stick: &Stick, folder: &Path, say: &mut dyn FnMut(u64, u64) -> Result<()>) -> Result<Option<Mended>> {
    let found = mend::recover(stick, folder, say)?;
    ledger::close(folder, found.is_some())?;
    Ok(found)
}

fn told(answer: &mut Value, note: Option<String>, stays: &[String]) {
    if let Some(note) = note {
        answer["note"] = json!(note);
    }
    if !stays.is_empty() {
        answer["stays"] = json!(stays);
    }
}

pub fn mend(order: &Mend) -> Result<Value> {
    let record = ledger::real(&order.record)?;
    let stick = Stick::open(&order.destination, order.usb_identity.as_deref(), true)?;
    ledger::apart(&record, &stick.key)?;
    stick.seal(true)?;
    if !swap::pending(&stick)? {
        ledger::close(&record.join(&stick.key), false)?;
        return Ok(json!({"recovered":null}));
    }
    let _held = guard(&stick, order.permit, order.importer.as_ref())?;
    let found = mended(&stick, &record.join(&stick.key), &mut |_, _| Ok(()))?;
    let mut answer = json!({"recovered":found.as_ref().map(Mended::word)});
    if let Some(found) = found {
        told(&mut answer, found.note(), &found.rest.stays);
    }
    Ok(answer)
}

struct Style {
    look: Look,
    files: Vec<(String, Vec<u8>)>,
    digest: String,
}

pub fn look_of(order: &Order) -> Result<(Vec<(String, Vec<u8>)>, String)> {
    if order.background.is_some_and(|color| color > 8) {
        return Err("Unknown background color".into());
    }
    let mut files = player::files(order.display.as_ref(), &order.player_files)?;
    files.extend(player::profile(order.profile.as_deref()));
    let text = serde_json::to_string(&(&order.device_name, &order.categories, &order.sorts, &order.sub_column, &files, order.background, &order.color_names))?;
    Ok((files, blake3::hash(text.as_bytes()).to_hex().to_string()))
}

fn style(order: &Order, held: &Held, ledger: &Ledger, unlike: bool) -> Result<(Style, bool)> {
    let (files, digest) = look_of(order)?;
    let edited = order.restyle || unlike || !ledger.settings.is_empty() && ledger.settings != digest;
    let name = order.device_name.clone().unwrap_or_else(|| "NU CRATE".into());
    let mut look = if let Some(one) = &held.one {
        one.library.look.clone()
    } else {
        text_check(&name)?;
        Look { name, ..held.old.as_ref().map(|old| old.look.clone()).unwrap_or_default() }
    };
    if held.blank() || edited {
        order_menus(order, &mut look)?;
        player::names(&mut look.colors, &order.color_names)?;
        look.background = order.background.unwrap_or(look.background);
    }
    Ok((Style { look, files, digest }, edited))
}

fn order_menus(wish: &Order, look: &mut Look) -> Result<()> {
    order(&mut look.menus, wish.categories.clone())?;
    order(&mut look.sorts, wish.sorts.clone())?;
    ::stick::look::count(&mut look.menus);
    ::stick::look::count(&mut look.sorts);
    if let Some(column) = wish.sub_column.as_ref().filter(|name| !name.is_empty()) {
        let known = |item: u16| ::stick::look::name(item).is_some_and(|name| name.eq_ignore_ascii_case(column));
        look.column = Some(look.sorts.iter().find(|slot| known(slot.item)).ok_or("Unsupported sub-column")?.item);
    }
    Ok(())
}

fn shown(plan: &Plan, held: &Held, stick: &Stick, songs: &[Song], tones: bool, recovered: Option<&str>) -> Result<Value> {
    let (free, cluster) = stick.room()?;
    let companions = plan.rows.iter().filter_map(|row| match &row.act {
        Act::Put(put) if put.fresh || put.anlz || put.cover => Some(songs[put.song].track.extras(cluster)),
        _ => None,
    });
    let base = held.files.values().map(|data| data.len() as u64).sum::<u64>() * 2 + 64 * cluster;
    let need = plan.bytes + companions.sum::<u64>() + base + HOLD;
    let mut hash = blake3::Hasher::new();
    hash.update(held.token.as_bytes());
    for row in &plan.rows {
        let kind = match &row.act {
            Act::Keep => 0,
            Act::Put(put) => 1 + u8::from(put.anlz) + 2 * u8::from(put.sound) + 4 * u8::from(put.cover) + 8 * u8::from(put.tags) + 16 * u8::from(put.fresh),
        };
        hash.update(format!("{:?}{}{kind};", row.id, row.content).as_bytes());
    }
    hash.update(format!("{:?}{:?}", plan.lists, plan.gone).as_bytes());
    let problems = plan.problems.iter().map(|(kind, list)| (*kind, list.iter().map(|(id, note)| json!({"id":id,"note":note})).collect::<Vec<_>>())).collect::<BTreeMap<_, _>>();
    Ok(json!({
        "token": hash.finalize().to_hex().to_string(),
        "key": stick.key,
        "name": stick.name,
        "paired": stick.paired,
        "new": plan.added,
        "changed": plan.changed,
        "removed": plan.gone.len(),
        "listsNew": plan.lists_added,
        "listsChanged": plan.lists_changed,
        "listsRemoved": plan.lists_removed,
        "listsKept": plan.held,
        "bytes": plan.bytes,
        "free": free,
        "short": need.saturating_sub(free),
        "kept": plan.kept,
        "limited": plan.limited,
        "problems": problems,
        "pairs": plan.pairs,
        "split": plan.split,
        "settings": tones,
        "empty": plan.empty() && !plan.split && !tones,
        "recovered": recovered,
    }))
}

fn record(order: &Order, held: &Held, plan: &Plan) -> Result<Option<Vec<u8>>> {
    let db = order.library.db;
    if db == 0 || held.sync.as_ref().is_some_and(|sync| sync.library != db) {
        return Ok(None);
    }
    let old = held.sync.clone().unwrap_or_default();
    let mut tree = vec![];
    let mut ticked = vec![];
    let mut ids = BTreeSet::new();
    let there = plan.lists.iter().map(|list| (list.id, list)).collect::<BTreeMap<_, _>>();
    for list in &plan.lists {
        let Some(shelf) = list.shelf.as_ref().filter(|id| id.bytes().all(|byte| byte.is_ascii_digit())) else { continue };
        let id = u64::from(lists::numeric(shelf)?);
        let parent = there.get(&list.parent).and_then(|up| up.shelf.as_ref()).map_or(Ok(0), |up| lists::numeric(up))?;
        let kind = order.lists.iter().find(|wish| wish.id == *shelf).map_or(0, |wish| wish.kind);
        tree.push(sync::Node { id, parent: parent.into(), kind, place: list.id });
        ids.insert(id);
        if !list.folder {
            ticked.push(id);
        }
    }
    for id in &old.ticked {
        let device = old.places.get(id).copied().unwrap_or(0);
        if !ids.contains(id) && there.get(&device).is_some_and(|list| list.shelf.is_none()) {
            tree.push(sync::Node { id: *id, parent: 0, kind: 0, place: device });
            ids.insert(*id);
            ticked.push(*id);
        }
    }
    Ok(Some(sync::write(db, old.automatic, &tree, &ticked, clock::millis(), &old.times)))
}

#[allow(clippy::too_many_arguments)]
fn change(stick: &Stick, held: &Held, plan: &Plan, made: &mut Made, songs: &[Song], order: &Order, style: &Style, edited: bool, owned: &Owned) -> Result<Change> {
    let mut out = Change::default();
    let known = swap::used(held);
    let mine = |path: &str| -> Result<bool> { Ok(!["Contents/", "PIONEER/Artwork/"].iter().any(|top| path.starts_with(top)) || matches!(owned.sure(path)?, Kind::Ours(_))) };
    let items = std::mem::take(&mut made.items);
    let receipt = bond::receipt(stick, owned, held, &made.held, plan, songs, &made.ids, &items, order.library.db)?;
    let mut audio = vec![];
    for Item { path, from, size, audio: sound } in items {
        let load = Load { path, from, size };
        if stick.holds(&load.path)? {
            if !known.contains(&fold(&load.path)) || !mine(&load.path)? {
                return Err(format!("{} is not from NU CRATE. The USB was not changed", load.path).into());
            }
            out.swaps.push(load);
        } else if sound {
            audio.push(load);
        } else {
            out.adds.push(load);
        }
    }
    audio.append(&mut out.adds);
    out.adds = audio;
    let place = |path: &str, data: Vec<u8>, list: &mut Vec<Load>| {
        if held.files.get(path) != Some(&data) {
            list.push(Load { path: path.into(), size: data.len() as u64, from: From::Bytes(data) });
        }
    };
    for (name, data) in &style.files {
        let path = format!("PIONEER/{name}");
        if edited || !held.files.contains_key(&path) {
            place(&path, data.clone(), &mut out.swaps);
        }
    }
    for path in [look::ONE, look::EXTRA, look::LEGACY] {
        let data = made.databases.remove(path).ok_or("The library did not verify")?;
        place(path, data, &mut out.swaps);
    }
    if let Some(data) = record(order, held, plan)? {
        for path in look::SYNC {
            place(path, data.clone(), &mut out.swaps);
        }
    }
    if let Some(data) = receipt {
        place(look::MANIFEST, data, &mut out.swaps);
    }
    let side = |ours: bool| move |path: &&str| held.files.get(*path).is_some_and(|data| hand::side_file(path, data) == ours);
    out.wipe = [look::WAL, look::SHM].into_iter().filter(side(true)).map(Into::into).collect();
    out.late = look::CORE.into_iter().filter(side(true)).map(Into::into).collect();
    let after = swap::used(&made.held);
    let own = held.manifest.iter().flat_map(|receipt| &receipt.songs).filter(|entry| entry.theirs).map(|entry| fold(&entry.path)).collect::<BTreeSet<_>>();
    let (mut gone, mut stays) = (BTreeMap::new(), [look::WAL, look::SHM].into_iter().chain(look::CORE).filter(side(false)).map(str::to_owned).collect::<BTreeSet<_>>());
    let mut leave = |path: &str| -> Result<()> {
        let path = crate::stick::clean(path)?;
        let place = ["Contents/", "PIONEER/USBANLZ/", "PIONEER/Artwork/"].iter().any(|top| path.len() > top.len() && path.is_char_boundary(top.len()) && path[..top.len()].eq_ignore_ascii_case(top));
        if place && !after.contains(&fold(path)) && !own.contains(&fold(path)) {
            match owned.sure(path)? {
                Kind::Ours(known) => { gone.insert(path.to_owned(), known); }
                Kind::Other => { stays.insert(path.to_owned()); }
                Kind::Gone => {}
            }
        }
        Ok(())
    };
    let changed = plan.rows.iter().filter(|row| matches!(row.act, Act::Put(_))).filter_map(|row| row.id);
    for id in plan.gone.iter().copied().chain(changed) {
        let row = held.track(id).ok_or("A song on the USB is missing")?;
        leave(&row.path)?;
        if !row.analysis.is_empty() {
            for ext in ["DAT", "EXT", "2EX"] {
                leave(&look::sibling(&row.analysis, ext))?;
            }
        }
        for path in mirror::pictures(held.cover(row)) {
            leave(&path)?;
        }
    }
    out.gone = gone.into_iter().map(|(path, known)| Gone { path, known }).collect();
    out.stays = stays.into_iter().collect();
    out.seen = owned.looked();
    Ok(out)
}

fn leaving(owned: &Owned, held: &Held, plan: &Plan) -> Result<Vec<String>> {
    let mut others = vec![];
    let replaced = plan.rows.iter().filter(|row| matches!(&row.act, Act::Put(put) if put.sound)).filter_map(|row| row.id);
    for id in plan.gone.iter().copied().chain(replaced) {
        progress::check()?;
        let row = held.track(id).ok_or("A song on the USB is missing")?;
        if owned.sure(&row.path)? == Kind::Other {
            others.push(row.path.clone());
        }
    }
    Ok(others)
}

#[allow(clippy::too_many_arguments)]
fn next(stick: &Stick, old: &Ledger, files: &Files, plan: &Plan, songs: &[Song], ids: &[u32], after: &Held, wrote: &Wrote, turned: &BTreeMap<String, Print>, order: &Order, update: &str, digest: &str) -> Result<Ledger> {
    let mut out = Ledger { schema: ledger::SCHEMA, update: update.into(), written: clock::now(), settings: digest.into(), ..Default::default() };
    let mark = |path: &str| -> Result<Option<crate::stick::Mark>> {
        let path = path.trim_start_matches('/');
        Ok(match wrote.get(path) { Some(seal) => seal.mark, None => stick.mark(path)? })
    };
    for (row, id) in plan.rows.iter().zip(ids) {
        let Some(mut entry) = row.entry.clone() else { continue };
        let track = after.track(*id).ok_or("The library did not verify")?;
        entry.id = *id;
        entry.audio.clone_from(&track.path);
        if let Act::Put(put) = &row.act {
            entry.sound = mark(&track.path)?;
            entry.anlz = BTreeMap::new();
            for ext in ["DAT", "EXT", "2EX"] {
                if let Some(found) = mark(&look::sibling(&track.analysis, ext))? {
                    entry.anlz.insert(ext.into(), found);
                }
            }
            if put.sound || entry.print == Default::default() {
                entry.print = songs[put.song].print()?;
            }
            if put.sound {
                entry.wrote = turned.get(&fold(&track.path)).cloned();
            }
        }
        out.tracks.insert(row.content.to_string(), entry);
    }
    for list in &plan.lists {
        let Some(shelf) = &list.shelf else { continue };
        let entries = order.lists.iter().find(|wish| wish.id == *shelf).map(|wish| wish.ids.clone()).unwrap_or_default();
        out.lists.insert(shelf.clone(), ledger::Shelf { id: list.id, entries, rows: list.rows.iter().map(|row| ids[*row]).collect() });
    }
    let wrote = wrote.iter().map(|(path, seal)| (fold(path), *seal)).collect();
    let mut files = files.left(swap::used(after).iter(), &wrote);
    if old.files.is_none() {
        files.learn(&out, after, songs);
    }
    out.files = Some(files.pack());
    if out.settings.is_empty() {
        out.settings.clone_from(&old.settings);
    }
    Ok(out)
}

pub fn run(mut order: Order, live: bool, act: bool) -> Result<Value> {
    let mut tracks = std::mem::take(&mut order.tracks);
    known(&mut order.library, &mut tracks);
    order.songs = tracks.iter().filter_map(pool::number).map(|id| id.to_string()).collect();
    let pool = Pool::new(tracks, std::mem::take(&mut order.edited))?;
    serve(order, &pool, Progress::new(live), act)
}

pub fn serve(order: Order, pool: &Pool, progress: Progress, act: bool) -> Result<Value> {
    let place = order.destination.clone();
    attend(order, pool, progress, act).map_err(|error| {
        if error.is::<Asked>() || progress::canceled() || fs::metadata(&place).is_ok() {
            return error;
        }
        Asked("away", "The USB was unplugged. Nothing on it was changed".into()).into()
    })
}

fn attend(mut order: Order, pool: &Pool, mut progress: Progress, act: bool) -> Result<Value> {
    let start = Instant::now();
    #[cfg(test)]
    crate::stick::Trial::set(order.trial.as_ref());
    order.record = ledger::real(&order.record)?;
    let mut stick = Stick::open(&order.destination, order.usb_identity.as_deref(), true)?;
    ledger::apart(&order.record, &stick.key)?;
    stick.quick = order.quick;
    let folder = order.record.join(&stick.key);
    stick.seal(act)?;
    if !act && swap::pending(&stick)? {
        stick.seal(true)?;
    }
    let waiting = swap::pending(&stick)?;
    let _importer = if act || waiting { guard(&stick, order.permit, order.importer.as_ref())? } else { None };
    let part = if act { 0.05 } else { 1. };
    let recovered = if waiting {
        mended(&stick, &folder, &mut |done, total| {
            progress::check()?;
            progress.send("reading", 0, 0, "", part * done as f64 / total.max(1) as f64);
            Ok(())
        })?
    } else {
        None
    };
    progress.send("reading", 0, 0, "", 0.);
    let mut old = Ledger::read(&folder)?;
    if old.tracks.is_empty() && old.files.is_none() {
        old.files = trail::left(&stick.key)?;
    }
    let work = private_folder(&scratch()?, "nu-crate-update-")?;
    let (room, files) = (work.path().join("stick"), work.path().join("work"));
    hand::folders(&room)?;
    hand::folders(&files)?;
    let mut held = Held::read(&stick, &room)?;
    let past = Past::new(old, &folder, &held)?;
    let old = &past.ledger;
    let unlike = twin::follow(&mut order, &stick, &held, pool.folder())?;
    let (style, edited) = style(&order, &held, old, unlike)?;
    let db = if order.library.db != 0 { order.library.db } else { held.manifest.as_ref().map_or(0, |receipt| receipt.library) };
    order.library.db = db;
    let tags = order.library.tags.clone().unwrap_or_default();
    let home = Home { db, tags: &tags, look: &style.look, convert: order.convert, shared: pool.folder() };
    past.settle(&stick, &mut held, &files)?;

    let mine = order.mine.iter().filter_map(|id| id.parse().ok()).collect::<BTreeSet<u64>>();
    let missing = |id: &u64| !old.tracks.get(&id.to_string()).is_some_and(|entry| held.track(entry.id).is_some_and(|row| fold(&row.path) == fold(&entry.audio)));
    let ids = order.songs.iter().map(|id| id.parse()).collect::<std::result::Result<Vec<u64>, _>>()?;
    let again = ids.iter().copied().filter(missing).collect::<BTreeSet<u64>>();
    let songs = pool.songs(&ids, old, &again)?;
    order.lists = if order.lists.is_empty() { vec![] } else { lists::ordered(std::mem::take(&mut order.lists))? };
    let wish = Wish { songs: &songs, lists: order.lists.clone(), drop: order.drop.clone(), drop_songs: order.drop_songs.clone(), mine, db, shared: pool.folder() };
    let owned = Owned::new(&stick, &held, &past);
    let plan = plan::plan(&stick, &held, &past, &owned, &wish, &mut |done, total| {
        progress::check()?;
        progress.send("reading", done, total, "", part * done as f64 / total.max(1) as f64);
        Ok(())
    })?;
    let mut answer = shown(&plan, &held, &stick, &songs, edited, recovered.as_ref().map(Mended::word))?;
    let before = recovered.as_ref().and_then(Mended::note);
    let mut stays = recovered.map(|found| found.rest.stays).unwrap_or_default();
    told(&mut answer, before.clone(), &stays);
    if !act {
        return Ok(answer);
    }
    if order.expect.as_ref().is_some_and(|expected| Some(expected.as_str()) != answer["token"].as_str()) {
        answer["error"] = json!("The USB or the library changed. Look at the new numbers and update again");
        answer["kind"] = json!("changed");
        return Ok(answer);
    }
    if answer["empty"] == json!(true) {
        let ids = plan.rows.iter().map(|row| row.id.ok_or("Missing song")).collect::<std::result::Result<Vec<_>, _>>()?;
        let update = blake3::hash(clock::now().as_bytes()).to_hex().to_string();
        let ledger = next(&stick, old, past.files(), &plan, &songs, &ids, &held, &Wrote::new(), &BTreeMap::new(), &order, &update, &style.digest)?;
        ledger.propose(&folder)?;
        Ledger::commit(&folder, &update)?;
        let _ = trail::taken(&stick.key);
        twin::keep(&folder, &stick, &held);
        answer["done"] = json!(true);
        return Ok(answer);
    }
    if let Some(short) = answer["short"].as_u64().filter(|short| *short > 0) {
        return Err(Asked("room", format!("Not enough room on the USB. {:.1} GB more is needed", (short as f64 / 1e9).max(0.1))).into());
    }
    let others = leaving(&owned, &held, &plan)?;
    let mut made = mirror::make(&stick, &owned, &held, &plan, &songs, &home, &others, &files, &mut |done, total, title| {
        progress::check()?;
        progress.send("preparing", done, total, title, 0.05 + 0.15 * done as f64 / total.max(1) as f64);
        Ok(())
    })?;
    progress.send("preparing", 0, 0, "", 0.2);
    let ids = made.ids.clone();
    let case = judge::Case { before: &held, plan: &plan, songs: &songs, ids: &ids, db };
    judge::library(&case, &made.held)?;
    judge::files(&case, &stick, &made.held, &made.items)?;
    let turned = made.items.iter().filter(|item| item.audio).filter_map(|item| match &item.from {
        From::File(path) if path.starts_with(pool.folder()) => Some((fold(&item.path), path)),
        _ => None,
    });
    let turned = turned.map(|(at, path)| Ok((at, finger::print(&mut File::open(path)?)?))).collect::<Result<BTreeMap<_, _>>>()?;
    let change = change(&stick, &held, &plan, &mut made, &songs, &order, &style, edited, &owned)?;
    let update = blake3::hash(format!("{}{}", clock::now(), held.token).as_bytes()).to_hex().to_string();
    let total = change.adds.iter().chain(&change.swaps).map(|load| load.size).sum::<u64>().max(1);
    let titles = plan.rows.iter().zip(&ids).filter_map(|(_, id)| made.held.track(*id)).map(|track| (track.path.trim_start_matches('/').to_owned(), track.title.clone())).collect::<BTreeMap<_, _>>();
    let count = change.adds.iter().filter(|load| titles.contains_key(&load.path)).count();
    let mut wrote = 0;
    let mut seen = BTreeSet::new();
    let folder = folder.as_path();
    let job = Job {
        folder,
        token: &held.token,
        update: &update,
        ledger: &mut |marks| next(&stick, old, past.files(), &plan, &songs, &ids, &made.held, marks, &turned, &order, &update, &style.digest)?.propose(folder),
        check: &mut || {
            for song in plan.rows.iter().filter_map(|row| match &row.act { Act::Put(put) if put.sound => Some(&songs[put.song]), _ => None }) {
                let now = fs::metadata(&song.track.path)?;
                if (now.len(), now.mtime()) != (song.source.1, song.source.2) {
                    return Err(format!("{} changed during the update. Nothing on the USB was replaced", song.track.title).into());
                }
            }
            Ok(())
        },
        judge: &mut |now| judge::library(&case, now),
        step: &mut |path, bytes| {
            wrote += bytes;
            let title = titles.get(path).map_or("", String::as_str);
            if !title.is_empty() {
                seen.insert(path.to_owned());
            }
            progress.send("writing", seen.len().saturating_sub(1), count, title, 0.2 + 0.75 * wrote as f64 / total as f64);
            Ok(())
        },
    };
    ledger::open(folder)?;
    let done = swap::publish(&stick, &change, job);
    if !matches!(done, Err(Stop::Open(_))) {
        ledger::close(folder, false)?;
    }
    let Done { backup, rest } = done.map_err(|stop| -> Box<dyn std::error::Error> {
        match stop {
            Stop::Before(error, note) => noted(plain(error, true), note),
            Stop::Open(_) if fs::metadata(&order.destination).is_err() || stick.recheck().is_err() => {
                Asked("unplugged", "The USB was unplugged. Plug it in again and NU CRATE puts it in order".into()).into()
            }
            Stop::Open(error) => Asked("open", format!("The update stopped. Plug the USB in again and NU CRATE puts it in order. {}", plain(error, true))).into(),
        }
    })?;
    let _ = trail::taken(&stick.key);
    twin::keep(folder, &stick, &made.held);
    let mut left = change.stays.iter().cloned().chain(rest.stays).collect::<Vec<_>>();
    left.sort_by_key(|path| !path.starts_with("Contents/"));
    stays.extend(left.iter().cloned());
    let here = swap::Rest { stays: left, aside: rest.aside };
    told(&mut answer, swap::joined([before, here.note()]), &stays);
    answer["done"] = json!(true);
    answer["wrote"] = json!(total);
    answer["seconds"] = json!(start.elapsed().as_secs_f64());
    answer["backup"] = json!(backup);
    answer["songs"] = json!(made.held.library.songs.len());
    answer["lists"] = json!(made.held.library.lists.iter().filter(|list| !list.folder).count());
    Ok(answer)
}

pub fn remember(mut order: Order) -> Result<Value> {
    let mut tracks = std::mem::take(&mut order.tracks);
    known(&mut order.library, &mut tracks);
    let ids = tracks.iter().filter_map(pool::number).collect::<Vec<_>>();
    let pool = Pool::new(tracks, std::mem::take(&mut order.edited))?;
    order.record = ledger::real(&order.record)?;
    let stick = Stick::open(&order.destination, order.usb_identity.as_deref(), false)?;
    ledger::apart(&order.record, &stick.key)?;
    stick.seal(true)?;
    let folder = order.record.join(&stick.key);
    let work = private_folder(&scratch()?, "nu-crate-update-")?;
    let held = Held::read(&stick, work.path())?;
    let empty = Ledger::default();
    let songs = pool.songs(&ids, &empty, &BTreeSet::new())?;
    let ids = held.library.songs.iter().map(|song| (song.content, song.id)).collect::<BTreeMap<_, _>>();
    let update = blake3::hash(format!("{}{}", clock::now(), held.token).as_bytes()).to_hex().to_string();
    let mut out = Ledger { schema: ledger::SCHEMA, update: update.clone(), written: clock::now(), settings: look_of(&order)?.1, ..Default::default() };
    for song in &songs {
        let (Some(id), Some((_, Some(facts)))) = (ids.get(&song.id), song.checked()) else { continue };
        let row = held.track(*id).ok_or("A song on the USB is missing")?;
        let (sound, anlz) = plan::marks_of(&stick, &row.path, &row.analysis)?;
        let wrote = if plan::turned(song, row) { stick.open_file(&row.path)?.map(|mut file| finger::print(&mut file)).transpose()? } else { None };
        out.tracks.insert(song.id.to_string(), ledger::Entry {
            id: *id,
            audio: row.path.clone(),
            recipe: song.recipe.clone(),
            facts: facts.clone(),
            cues: facts.cues.clone(),
            grid: facts.grid.clone(),
            rating: facts.rating,
            color: facts.color,
            print: song.print()?,
            wrote,
            source: song.source.clone(),
            sound,
            anlz,
            ..ledger::Entry::default()
        });
    }
    for shelf in &order.lists {
        let id = lists::numeric(&shelf.id)?;
        if let Some(list) = held.library.lists.iter().find(|list| list.id == id) {
            out.lists.insert(shelf.id.clone(), ledger::Shelf { id, entries: shelf.ids.clone(), rows: list.songs.clone() });
        }
    }
    out.files = Some(trail::taken(&stick.key)?.left(swap::used(&held).iter(), &HashMap::new()).pack());
    let count = out.tracks.len();
    out.propose(&folder)?;
    Ledger::commit(&folder, &update)?;
    twin::keep(&folder, &stick, &held);
    Ok(json!({"key":stick.key,"songs":count}))
}
