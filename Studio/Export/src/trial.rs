use crate::{stick::FUSE, update, Result};
use ::stick::{
    anlz::{self, Change, File as Sheet},
    library,
    model::{Cue, Library, Look, Trio},
    names::composed,
    one::{self, Mode},
    files::now,
    receipt::{Receipt, State, VERSION},
};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

mod closing;
mod hands;
mod home;
mod kept;
mod many;
mod near;
mod plain;
mod proof;
mod safe;
mod tapes;

pub struct Shop {
    _dir: Option<tempfile::TempDir>,
    pub root: PathBuf,
    pub stick: PathBuf,
    pub songs: BTreeMap<u32, Value>,
    pub lists: Vec<Value>,
    pub more: Value,
}

type Seen = BTreeMap<String, (String, i64, u64)>;

pub fn walk(root: &Path) -> Seen {
    let mut out = Seen::new();
    let mut open = vec![root.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                open.push(entry.path());
            } else {
                let meta = entry.metadata().unwrap();
                let name = entry.path().strip_prefix(root).unwrap().to_string_lossy().into_owned();
                out.insert(composed(&name), (blake3::hash(&fs::read(entry.path()).unwrap()).to_hex().to_string(), meta.mtime(), meta.ino()));
            }
        }
    }
    out.retain(|name, _| ![".fseventsd", ".Spotlight", ".Trashes", ".TemporaryItems"].iter().any(|own| name.starts_with(own)));
    out
}

fn wav(path: &Path, seed: u32) {
    tone(path, seed, 52_920);
}

fn tone(path: &Path, seed: u32, frames: u32) {
    let bytes = frames * 4;
    let mut data = Vec::with_capacity(bytes as usize + 44);
    data.extend(b"RIFF");
    data.extend((bytes + 36).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16_u32.to_le_bytes());
    data.extend([1, 0, 2, 0]);
    data.extend(44_100_u32.to_le_bytes());
    data.extend(176_400_u32.to_le_bytes());
    data.extend([4, 0, 16, 0]);
    data.extend(b"data");
    data.extend(bytes.to_le_bytes());
    let mut state = seed.wrapping_mul(2_654_435_761).max(1);
    for i in 0..frames {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let beat = if i % 22_050 < 2_000 { 9_000 } else { 900 };
        let value = ((state % (2 * beat)) as i32 - beat as i32) as i16;
        data.extend(value.to_le_bytes());
        data.extend(value.to_le_bytes());
    }
    fs::write(path, data).unwrap();
    fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + u64::from(seed) * 10)).unwrap();
}

fn picture(path: &Path, shade: u8) {
    let mut data = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
    data.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    data.extend([0xff, 0xfe, 0, 4, shade, shade]);
    data.extend([0xff, 0xd9]);
    fs::write(path, data).unwrap();
}

impl Shop {
    pub fn new(count: u32) -> Self {
        let dir = tempfile::tempdir_in("target").unwrap();
        let root = dir.path().canonicalize().unwrap();
        let stick = root.join("stick");
        fs::create_dir(&stick).unwrap();
        let mut shop = Self { _dir: Some(dir), root, stick, songs: BTreeMap::new(), lists: vec![], more: json!({}) };
        fs::create_dir(shop.root.join("music")).unwrap();
        for id in 1..=count {
            shop.add(id);
        }
        shop
    }

    pub fn add(&mut self, id: u32) {
        let folder = self.root.join(format!("music/{id}"));
        fs::create_dir_all(&folder).unwrap();
        let audio = folder.join(format!("Song {id}.wav"));
        if !audio.exists() {
            wav(&audio, id);
            picture(&folder.join("cover.jpg"), (id % 250) as u8);
        }
        self.songs.insert(id, json!({
            "id": id.to_string(), "path": audio, "title": format!("Song {id}"), "artist": format!("Artist {}", id % 7), "album": format!("Record {}", id % 5),
            "genre": "Test", "key": "8A", "label": "Label", "comment": "", "duration": 1.2, "bpm": 120.0, "first": 0.0, "rating": id % 6, "color": id % 9,
            "hot": {"A": 0.25, "C": 0.75}, "memory": [0.25, 0.5], "pinkHot": ["C"], "pinkMemory": [0.5]
        }));
        if matches!(id, 4 | 5 | 14) {
            let art = folder.join("art");
            fs::create_dir_all(&art).unwrap();
            for (i, name) in ["artwork.jpg", "artwork_m.jpg", "artwork_s.jpg"].iter().enumerate() {
                if !art.join(name).exists() {
                    picture(&art.join(name), 100 + id as u8 + 20 * i as u8);
                }
            }
            self.songs.get_mut(&id).unwrap()["artwork"] = json!(art.join("artwork.jpg"));
        }
    }

    pub fn list(&mut self, id: &str, name: &str, parent: &str, songs: &[u32]) {
        let order = self.lists.len();
        self.lists.push(json!({"id":id,"name":name,"parent":parent,"order":order,"kind":0,"ids":songs.iter().map(u32::to_string).collect::<Vec<_>>()}));
    }

    pub fn folder(&mut self, id: &str, name: &str, parent: &str) {
        let order = self.lists.len();
        self.lists.push(json!({"id":id,"name":name,"parent":parent,"order":order,"kind":1}));
    }

    pub fn record(&self) -> PathBuf {
        self.root.join("data")
    }

    pub fn order(&self) -> Value {
        let mut used = self.lists.iter().flat_map(|list| list["ids"].as_array().cloned().unwrap_or_default()).filter_map(|id| id.as_str()?.parse().ok()).collect::<BTreeSet<u32>>();
        used.extend(self.more["loose"].as_array().into_iter().flatten().filter_map(|id| Some(id.as_u64()? as u32)));
        let mut order = json!({
            "destination": self.stick, "record": self.record(), "lists": self.lists, "deviceName": "Test stick",
            "categories": ["PLAYLIST", "BPM", "KEY"], "sorts": ["BPM", "KEY"], "subColumn": "KEY",
            "library": {"db": 77, "tags": null}, "tracks": used.iter().filter_map(|id| self.songs.get(id)).collect::<Vec<_>>()
        });
        for (name, value) in self.more.as_object().unwrap().iter().filter(|(name, _)| *name != "loose") {
            order[name] = value.clone();
        }
        order
    }

    pub fn run(&self, act: bool) -> Result<Value> {
        update::run(serde_json::from_value(self.order())?, false, act)
    }

    pub fn sync(&self) -> Value {
        let seen = self.run(false).unwrap();
        let done = self.run(true).unwrap();
        for name in ["new", "changed", "removed", "listsNew", "listsChanged", "listsRemoved", "token"] {
            assert_eq!(seen[name], done[name], "{name}");
        }
        assert_eq!(done["done"], json!(true), "{done}");
        self.check();
        self.settled();
        done
    }

    pub fn settled(&self) {
        let again = self.run(false).unwrap();
        assert_eq!(again["empty"], json!(true), "{again}");
    }

    pub fn check(&self) {
        let found = Truth::read(&self.stick);
        let names = |ids: &[String]| ids.iter().filter(|id| self.songs.contains_key(&id.parse().unwrap())).map(|id| self.songs[&id.parse().unwrap()]["title"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        let parents = self.lists.iter().map(|list| (list["id"].as_str().unwrap(), list["name"].as_str().unwrap())).collect::<BTreeMap<_, _>>();
        for list in &self.lists {
            let ids = list["ids"].as_array().cloned().unwrap_or_default().iter().map(|id| id.as_str().unwrap().to_owned()).collect::<Vec<_>>();
            let parent = parents.get(list["parent"].as_str().unwrap()).copied().unwrap_or("");
            let key = (parent.to_owned(), list["name"].as_str().unwrap().to_owned());
            assert_eq!(found.lists.get(&key), Some(&names(&ids)), "{key:?}");
        }
        for song in self.order()["tracks"].as_array().unwrap() {
            let id = song["id"].as_str().unwrap().parse::<u32>().unwrap();
            let there = found.songs.values().find(|there| there.content == u64::from(id) && there.db == 77).unwrap_or_else(|| panic!("song {id}"));
            assert_eq!(there.title, song["title"].as_str().unwrap());
            assert_eq!((there.rating, there.color), (song["rating"].as_u64().unwrap() as u8, song["color"].as_u64().unwrap() as u8), "song {id}");
            assert_eq!(fs::read(self.stick.join(there.path.trim_start_matches('/'))).unwrap(), fs::read(song["path"].as_str().unwrap()).unwrap(), "audio {id}");
            let track = serde_json::from_value::<crate::audio::Track>(song.clone()).unwrap();
            let (_, facts) = track.examine();
            let facts = facts.unwrap();
            assert!(crate::look::same(&there.cues, facts.cues.as_deref().unwrap(), true), "cues {id} {:?} {:?}", there.cues, facts.cues);
            assert_eq!(there.grid, facts.grid);
            let cover = track.cover().unwrap();
            for (path, medium) in crate::mirror::pictures(&there.cover).iter().zip([false, true, false, true]) {
                assert_eq!(fs::read(self.stick.join(path)).unwrap(), fs::read(crate::audio::picture(&cover, medium)).unwrap(), "cover {id} {path}");
            }
        }
    }
}

pub fn changed(root: &Path) -> Connection {
    one::open(&root.join("PIONEER/rekordbox/exportLibrary.db"), Mode::Change).unwrap()
}

pub fn newer(root: &Path) -> Connection {
    one::open(&root.join("PIONEER/rekordbox/exportLibrary.db"), Mode::Read).unwrap()
}

pub fn older(root: &Path) -> Library {
    library::read(&fs::read(root.join("PIONEER/rekordbox/export.pdb")).unwrap()).unwrap()
}

pub fn looks(root: &Path) -> (Look, Look) {
    (one::look(&newer(root)).unwrap(), older(root).look)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tune {
    pub content: u64,
    pub db: u64,
    pub title: String,
    pub path: String,
    pub rating: u8,
    pub color: u8,
    pub cues: Vec<Cue>,
    pub grid: String,
    pub cover: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Truth {
    pub songs: BTreeMap<u32, Tune>,
    pub lists: BTreeMap<(String, String), Vec<String>>,
    pub order: Vec<(u32, String)>,
    pub plays: BTreeMap<String, Vec<String>>,
}

impl Truth {
    pub fn read(root: &Path) -> Self {
        let (old, db) = (older(root), newer(root));
        assert_eq!(db.query_row("PRAGMA integrity_check", [], |row| row.get::<_, String>(0)).unwrap(), "ok");
        let mut songs = BTreeMap::new();
        for row in &old.songs {
            let (title, path, rating, color, cover, content, owner, anlz) = db.query_row(
                "SELECT title,path,rating,color_id,COALESCE((SELECT path FROM image i WHERE i.image_id=c.image_id),''),masterContentId,masterDbId,analysisDataFilePath FROM content c WHERE content_id=?1",
                [row.id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, u8>(2)?, r.get::<_, u8>(3)?, r.get::<_, String>(4)?, r.get::<_, i64>(5)? as u64, r.get::<_, i64>(6)? as u64, r.get::<_, String>(7)?)),
            ).unwrap();
            assert_eq!((&title, &path, rating, color, content, owner, &anlz), (&row.title, &row.path, row.rating, row.color, row.content, row.owner, &row.analysis));
            let dat = root.join(anlz.trim_start_matches('/'));
            let [data, more] = ["DAT", "EXT"].map(|ext| fs::read(dat.with_extension(ext)).unwrap());
            let parsed = Sheet::read(&data).unwrap();
            assert!(parsed.path().as_deref() == Some(path.as_str()), "{path}");
            assert!(root.join(path.trim_start_matches('/')).is_file(), "{path}");
            let cues = Sheet::read(&more).unwrap().strict_cues().unwrap().into_iter().map(crate::look::cue).collect::<Vec<_>>();
            let table = db.prepare("SELECT kind,inUsec/1000,CASE WHEN outUsec<0 THEN -1 ELSE outUsec/1000 END FROM cue WHERE content_id=?1").unwrap()
                .query_map([row.id], |r| Ok((r.get::<_, u8>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))).unwrap().map(|r| r.unwrap()).collect::<BTreeSet<_>>();
            let plain = cues.iter().map(|cue| (cue.kind, i64::from(cue.at), cue.end.map_or(-1, i64::from))).collect::<BTreeSet<_>>();
            assert!(table == plain, "{title} {table:?} {plain:?}");
            songs.insert(row.id, Tune { content, db: owner, title, path, rating, color, cues, grid: crate::audio::beats(&parsed.beats().unwrap()), cover });
        }
        assert_eq!(db.query_row("SELECT COUNT(*) FROM content", [], |row| row.get::<_, u32>(0)).unwrap() as usize, songs.len());
        let mut lists = BTreeMap::new();
        let mut order = vec![];
        let names = old.lists.iter().map(|list| (list.id, list.name.clone())).collect::<BTreeMap<_, _>>();
        let mut rows = old.lists.iter().collect::<Vec<_>>();
        rows.sort_by_key(|list| (list.parent, list.order, list.id));
        for row in rows {
            let titles = row.songs.iter().map(|id| songs[id].title.clone()).collect::<Vec<_>>();
            let new = db.prepare("SELECT content_id FROM playlist_content WHERE playlist_id=?1 ORDER BY sequenceNo").unwrap()
                .query_map([row.id], |r| r.get::<_, u32>(0)).unwrap().map(|id| songs[&id.unwrap()].title.clone()).collect::<Vec<_>>();
            assert_eq!(titles, new, "{}", row.name);
            let (name, parent) = db.query_row("SELECT name,playlist_id_parent FROM playlist WHERE playlist_id=?1", [row.id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?))).unwrap();
            assert_eq!((&name, parent), (&row.name, row.parent));
            lists.insert((names.get(&row.parent).cloned().unwrap_or_default(), row.name.clone()), titles);
            order.push((row.parent, row.name.clone()));
        }
        assert_eq!(db.query_row("SELECT COUNT(*) FROM playlist", [], |row| row.get::<_, u32>(0)).unwrap() as usize, lists.len());
        let mut plays = BTreeMap::new();
        let mut query = db.prepare("SELECT h.name,c.content_id FROM history h JOIN history_content c ON c.history_id=h.history_id ORDER BY h.history_id,c.sequenceNo").unwrap();
        for row in query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?))).unwrap() {
            let (name, id) = row.unwrap();
            plays.entry(name).or_insert_with(Vec::new).push(songs[&id].title.clone());
        }
        Self { songs, lists, order, plays }
    }
}

type Glance = (BTreeMap<u32, String>, BTreeMap<u32, Vec<u32>>);

fn glance(root: &Path) -> [Glance; 2] {
    let there = |title: String, path: &str, anlz: &str| {
        assert_eq!(fs::metadata(root.join(path.trim_start_matches('/'))).unwrap().len(), 211_724, "{path}");
        assert!(!Sheet::read(&fs::read(root.join(anlz.trim_start_matches('/'))).unwrap()).unwrap().beats().unwrap().is_empty());
        title
    };
    let (old, db) = (older(root), newer(root));
    let songs = old.songs.iter().map(|song| (song.id, there(song.title.clone(), &song.path, &song.analysis))).collect::<BTreeMap<_, _>>();
    let lists = old.lists.iter().filter(|list| !list.songs.is_empty()).map(|list| (list.id, list.songs.clone())).collect::<BTreeMap<_, _>>();
    let new = db.prepare("SELECT content_id,title,path,analysisDataFilePath FROM content").unwrap()
        .query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))).unwrap()
        .map(|row| row.unwrap()).map(|(id, title, path, anlz)| (id, there(title, &path, &anlz))).collect::<BTreeMap<_, _>>();
    let mut new_lists = BTreeMap::<u32, Vec<u32>>::new();
    for row in db.prepare("SELECT playlist_id,content_id FROM playlist_content ORDER BY playlist_id,sequenceNo").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap() {
        let (list, id) = row.unwrap();
        new_lists.entry(list).or_default().push(id);
    }
    for (songs, lists) in [(&songs, &lists), (&new, &new_lists)] {
        assert!(lists.values().flatten().all(|id| songs.contains_key(id)));
    }
    [(songs, lists), (new, new_lists)]
}

pub fn untouched(before: &Seen, after: &Seen, allowed: &dyn Fn(&str) -> bool) {
    for (name, was) in before.iter().filter(|(name, _)| !allowed(name)) {
        assert_eq!(after.get(name), Some(was), "{name}");
    }
    for name in after.keys().filter(|name| !allowed(name)) {
        assert!(before.contains_key(name), "new file {name}");
    }
}

fn database(name: &str) -> bool {
    name.starts_with("PIONEER/rekordbox/")
}

#[test]
fn a_blank_stick_fills_and_then_stands_still() {
    FUSE.set(None);
    let mut shop = Shop::new(6);
    shop.folder("900", "Folder", "root");
    shop.list("901", "One", "900", &[1, 2, 3]);
    shop.list("902", "Two", "root", &[3, 4, 5, 6]);
    let done = shop.sync();
    assert_eq!((&done["new"], &done["changed"], &done["removed"]), (&json!(6), &json!(0), &json!(0)));
    let before = walk(&shop.stick);
    let done = shop.run(true).unwrap();
    assert_eq!(done["empty"], json!(true));
    untouched(&before, &walk(&shop.stick), &|_| false);
}

fn leftovers(shop: &Shop) {
    let found = Truth::read(&shop.stick);
    let mut used = BTreeSet::new();
    for tune in found.songs.values() {
        used.insert(tune.path.trim_start_matches('/').to_lowercase());
        used.extend(crate::mirror::pictures(&tune.cover).iter().map(|path| path.to_lowercase()));
    }
    for name in walk(&shop.stick).keys().map(|name| name.to_lowercase()).filter(|name| !name.contains("private")) {
        let own = name.starts_with("contents/") || name.starts_with("pioneer/artwork/");
        assert!(!own || used.contains(&name), "left over {name}");
        assert!(!name.contains("/._") && !name.starts_with("._") && !name.contains(".ds_store") && !name.contains(".nu-crate"), "{name}");
    }
    let sets = walk(&shop.stick).keys().filter(|name| name.ends_with("ANLZ0000.DAT")).count();
    assert_eq!(sets, found.songs.len());
}

fn standard(count: u32) -> Shop {
    FUSE.set(None);
    arranged(Shop::new(count), count)
}

fn arranged(mut shop: Shop, count: u32) -> Shop {
    shop.folder("900", "Folder", "root");
    shop.list("901", "One", "900", &(1..=count / 2).collect::<Vec<_>>());
    shop.list("902", "Two", "root", &(count / 3..=count).collect::<Vec<_>>());
    shop
}

#[test]
fn only_what_differs_is_written() {
    let mut shop = standard(24);
    shop.sync();
    let audio = |name: &str| name.starts_with("Contents/");
    let anlz = |name: &str| name.starts_with("PIONEER/USBANLZ/");
    let art = |name: &str| name.starts_with("PIONEER/Artwork/");

    let before = walk(&shop.stick);
    for id in 25..=29 {
        shop.add(id);
    }
    shop.lists[1]["ids"].as_array_mut().unwrap().extend((25..=29).map(|id| json!(id.to_string())));
    let done = shop.sync();
    assert_eq!((&done["new"], &done["changed"], &done["removed"]), (&json!(5), &json!(0), &json!(0)));
    let after = walk(&shop.stick);
    for (name, was) in before.iter().filter(|(name, _)| !database(name)) {
        assert_eq!(after.get(name), Some(was), "{name}");
    }
    assert_eq!(after.keys().filter(|name| audio(name) && !before.contains_key(*name)).count(), 5);
    leftovers(&shop);

    let before = after;
    for id in [2, 9, 14] {
        shop.songs.get_mut(&id).unwrap()["hot"] = json!({"A": 0.25, "B": 0.5, "D": 1.0});
        shop.songs.get_mut(&id).unwrap()["pinkHot"] = json!(["B"]);
    }
    let done = shop.sync();
    assert_eq!((&done["new"], &done["changed"], &done["removed"], &done["bytes"]), (&json!(0), &json!(3), &json!(0), &json!(0)));
    let after = walk(&shop.stick);
    untouched(&before, &after, &|name| database(name) || anlz(name));
    assert_eq!(before.iter().filter(|(name, was)| anlz(name) && after.get(*name) != Some(was)).count(), 6);

    let before = after;
    picture(&shop.root.join("music/7/cover.jpg"), 251);
    let done = shop.sync();
    assert_eq!((&done["new"], &done["changed"], &done["removed"]), (&json!(0), &json!(1), &json!(0)));
    let after = walk(&shop.stick);
    untouched(&before, &after, &|name| database(name) || art(name));
    leftovers(&shop);

    let before = after;
    shop.songs.get_mut(&3).unwrap()["title"] = json!("Another name");
    shop.songs.get_mut(&3).unwrap()["artist"] = json!("Another artist");
    shop.songs.get_mut(&3).unwrap()["album"] = json!("Another record");
    shop.songs.get_mut(&3).unwrap()["rating"] = json!(1);
    shop.songs.get_mut(&3).unwrap()["color"] = json!(8);
    shop.lists[1]["name"] = json!("Renamed");
    let last = shop.lists.remove(2);
    shop.lists.insert(0, last);
    for (i, list) in shop.lists.iter_mut().enumerate() {
        list["order"] = json!(i);
    }
    shop.lists[2]["ids"].as_array_mut().unwrap().reverse();
    let done = shop.sync();
    assert_eq!((&done["new"], &done["changed"], &done["removed"]), (&json!(0), &json!(1), &json!(0)));
    let after = walk(&shop.stick);
    untouched(&before, &after, &database);
    let order = Truth::read(&shop.stick).order.into_iter().filter(|(parent, _)| *parent == 0).map(|(_, name)| name).collect::<Vec<_>>();
    assert_eq!(order, ["Two", "Folder"]);

    let before = after;
    shop.lists[2]["ids"].as_array_mut().unwrap().retain(|id| id != "1");
    shop.lists[0]["ids"].as_array_mut().unwrap().retain(|id| id != "24");
    let twice = shop.lists[2]["ids"][0].clone();
    shop.lists[0]["ids"].as_array_mut().unwrap().push(twice);
    let done = shop.sync();
    assert_eq!((&done["new"], &done["removed"]), (&json!(0), &json!(2)));
    let after = walk(&shop.stick);
    for (name, was) in &after {
        assert!(database(name) || before.get(name) == Some(was), "{name}");
    }
    assert_eq!(before.keys().filter(|name| audio(name) && !after.contains_key(*name)).count(), 2);
    leftovers(&shop);
}

fn edit(root: &Path, sql: &str) {
    changed(root).execute_batch(sql).unwrap();
}

fn rekordbox(shop: &Shop, db: u64, ids: &[u32], lists: &[(u32, &str, &[usize])]) {
    exported(shop, db, ids, lists);
    fs::remove_dir_all(shop.stick.join("PIONEER/rbxport")).unwrap();
}

fn exported(shop: &Shop, db: u64, ids: &[u32], lists: &[(u32, &str, &[usize])]) {
    let tracks = ids.iter().map(|id| shop.songs[id].clone()).collect::<Vec<_>>();
    let lists = lists.iter().enumerate().map(|(order, (id, name, rows))| {
        json!({"id": id.to_string(), "name": name, "parent": "root", "order": order, "kind": 0, "ids": rows.iter().map(|at| ids[*at].to_string()).collect::<Vec<_>>()})
    }).collect::<Vec<_>>();
    let make = |name: &str| {
        let order = json!({"destination": shop.stick, "record": shop.root.join(format!("rb-{db}")), "lists": lists, "deviceName": name, "library": {"db": db, "tags": null}, "tracks": tracks});
        assert_eq!(update::run(serde_json::from_value(order).unwrap(), false, true).unwrap()["done"], json!(true));
    };
    let receipt = shop.stick.join(crate::look::MANIFEST);
    fs::create_dir_all(receipt.parent().unwrap()).unwrap();
    let mut blank = Receipt { library: db, version: VERSION, state: Some(State::of(None, None)), when: now(), ..Receipt::default() };
    fs::write(receipt, blank.write().unwrap()).unwrap();
    make("Theirs");
    edit(&shop.stick, "INSERT INTO history VALUES(7,1,'HISTORY 001',0,0); INSERT INTO history_content VALUES(7,1,1),(7,2,2),(7,1,3);");
    make("Their stick");
    for name in ["playlists3.sync", "playlists3Plus.sync"] {
        let path = shop.stick.join("PIONEER/rekordbox").join(name);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("AutomaticSync=\"0\""));
        fs::write(path, text.replace("AutomaticSync=\"0\"", "AutomaticSync=\"1\"")).unwrap();
    }
    let put = |path: &str, data: &[u8]| {
        let path = shop.stick.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    };
    put("Engine Library/Database2/m.db", b"engine");
    put("Private/notes.txt", b"notes");
    put("Contents/loose.txt", b"loose");
    put("PIONEER/rekordbox/exportSyncCore.db", b"core");
    put("PIONEER/DEVSETTING.DAT", b"mine");
}

#[test]
fn a_rekordbox_stick_keeps_what_is_not_ours() {
    let mut shop = standard(12);
    rekordbox(&shop, 55, &[1, 2, 3, 4], &[(40, "Set", &[0, 1, 2]), (41, "Other", &[3, 0])]);
    let start = Truth::read(&shop.stick);
    assert_eq!(start.plays["HISTORY 001"], ["Song 1", "Song 2", "Song 1"]);
    let before = walk(&shop.stick);
    for id in 1..=4 {
        shop.songs.get_mut(&id).unwrap()["title"] = json!(format!("Library {id}"));
        let from = shop.root.join(format!("music/{id}/Song {id}.wav"));
        let to = shop.root.join(format!("music/{id}/Own {id}.wav"));
        fs::rename(from, &to).unwrap();
        shop.songs.get_mut(&id).unwrap()["path"] = json!(to);
    }
    let done = shop.sync();
    assert_eq!(done["new"], json!(12));
    let after = walk(&shop.stick);
    for (name, was) in before.iter().filter(|(name, _)| !database(name)) {
        assert_eq!(after.get(name), Some(was), "{name}");
    }
    assert!(!after.contains_key("PIONEER/rekordbox/exportSyncCore.db"));
    let now = Truth::read(&shop.stick);
    assert_eq!(now.plays, start.plays);
    for (id, song) in &start.songs {
        assert_eq!(now.songs.get(id), Some(song));
    }
    for (key, titles) in &start.lists {
        assert_eq!(now.lists.get(key), Some(titles));
    }
    let sync = fs::read_to_string(shop.stick.join("PIONEER/rekordbox/playlists3.sync")).unwrap();
    assert!(sync.contains("DBID=\"55\""));

    shop.more["drop"] = json!([41]);
    shop.run(true).unwrap();
    let now = Truth::read(&shop.stick);
    assert!(!now.lists.contains_key(&(String::new(), "Other".into())));
    assert_eq!(now.plays, start.plays);
    assert_eq!(now.songs.len(), 16);
    assert!(walk(&shop.stick).contains_key("Private/notes.txt"));
}

fn names_of(shop: &Shop, title: &str) -> (crate::names::Names, u16, u32, u16, String) {
    let found = one::read(&shop.stick.join("PIONEER/rekordbox/exportLibrary.db")).unwrap().library;
    let song = found.songs.iter().find(|song| song.title == title).unwrap();
    let old = older(&shop.stick).songs.into_iter().find(|old| old.id == song.id).unwrap();
    (crate::names::Names::of(song), old.year, old.track, old.disc, old.released)
}

fn tagged(shop: &mut Shop, id: u32, tags: Value) {
    shop.songs.get_mut(&id).unwrap().as_object_mut().unwrap().extend(tags.as_object().unwrap().clone());
}

#[test]
fn further_tags_reach_both_libraries_and_follow_edits() {
    let mut shop = standard(8);
    tagged(&mut shop, 1, json!({"albumArtist": "Various", "remixer": "Mixer", "originalArtist": "First", "composer": "Writer", "lyricist": "Poet", "subtitle": "VIP",
        "isrc": "NOX012600001", "year": 1999, "track": 3, "disc": 2, "released": "2001-05-06"}));
    tagged(&mut shop, 6, json!({"album": "Record 1", "albumArtist": "Other"}));
    shop.sync();
    let want = crate::names::Names { album_artist: "Various".into(), remixer: "Mixer".into(), original_artist: "First".into(), composer: "Writer".into(), lyricist: "Poet".into(),
        subtitle: "VIP".into(), isrc: "NOX012600001".into(), year: 1999, track: 3, disc: 2 };
    assert_eq!(names_of(&shop, "Song 1"), (want.clone(), 1999, 3, 2, "2001-05-06".into()));
    assert_eq!(names_of(&shop, "Song 6").0.album_artist, "Other");
    assert_eq!(names_of(&shop, "Song 2").0, crate::names::Names::default());

    tagged(&mut shop, 2, json!({"title": "Song 2 new", "comment": "x"}));
    let done = shop.sync();
    assert_eq!(done["changed"], json!(1));
    assert_eq!(names_of(&shop, "Song 1").0, want);
    assert_eq!(names_of(&shop, "Song 6").0.album_artist, "Other");

    tagged(&mut shop, 1, json!({"albumArtist": null, "remixer": null, "composer": "New", "year": null, "track": null, "isrc": null}));
    let done = shop.sync();
    assert_eq!(done["changed"], json!(1));
    let now = crate::names::Names { album_artist: String::new(), remixer: String::new(), composer: "New".into(), isrc: String::new(), year: 2001, track: 0, ..want };
    assert_eq!(names_of(&shop, "Song 1"), (now, 2001, 0, 2, "2001-05-06".into()));
    assert_eq!(names_of(&shop, "Song 6").0.album_artist, "Other");
}

#[test]
fn tags_on_a_rekordbox_stick_stay_when_we_know_nothing_better() {
    let mut shop = Shop::new(3);
    FUSE.set(None);
    rekordbox(&shop, 77, &[1, 2, 3], &[(901, "One", &[0, 1, 2])]);
    edit(&shop.stick, "INSERT INTO artist VALUES(900,'Theirs','Theirs'); UPDATE content SET artist_id_composer=900,subtitle='Dub' WHERE title IN ('Song 1','Song 2');");
    shop.list("901", "One", "root", &[1, 2, 3]);
    assert_eq!(shop.run(false).unwrap()["changed"], json!(0));
    tagged(&mut shop, 1, json!({"composer": "Ours", "comment": "x"}));
    tagged(&mut shop, 2, json!({"comment": "x"}));
    assert_eq!(shop.sync()["changed"], json!(2));
    let (one, two) = (names_of(&shop, "Song 1").0, names_of(&shop, "Song 2").0);
    assert_eq!((one.composer.as_str(), one.subtitle.as_str(), two.composer.as_str(), two.subtitle.as_str()), ("Ours", "Dub", "Theirs", "Dub"));
    tagged(&mut shop, 1, json!({"composer": null}));
    assert_eq!(shop.sync()["changed"], json!(1));
    assert_eq!(names_of(&shop, "Song 1").0.composer, "");
}

#[test]
fn a_stick_from_the_same_library_is_taken_over() {
    let mut shop = Shop::new(6);
    FUSE.set(None);
    rekordbox(&shop, 77, &[1, 2, 3, 4], &[(901, "One", &[0, 1, 2]), (902, "Two", &[3, 0])]);
    let before = walk(&shop.stick);
    shop.list("901", "One", "root", &[1, 2, 3, 5]);
    shop.list("902", "Two", "root", &[4, 1]);
    let seen = shop.run(false).unwrap();
    assert_eq!(seen["pairs"], json!({"901": 901, "902": 902}));
    assert_eq!((&seen["new"], &seen["changed"], &seen["removed"], &seen["listsNew"]), (&json!(1), &json!(0), &json!(0), &json!(0)), "{seen}");
    shop.sync();
    let after = walk(&shop.stick);
    for (name, was) in before.iter().filter(|(name, _)| !database(name)) {
        assert_eq!(after.get(name), Some(was), "{name}");
    }
    let sync = fs::read_to_string(shop.stick.join("PIONEER/rekordbox/playlists3.sync")).unwrap();
    assert!(sync.contains("DBID=\"77\"") && sync.contains("AutomaticSync=\"1\""));
    assert_eq!(Truth::read(&shop.stick).plays["HISTORY 001"].len(), 3);

    shop.lists.remove(1);
    shop.lists[0]["ids"] = json!(["3", "5"]);
    let done = shop.sync();
    assert_eq!(done["removed"], json!(1), "played songs stay");
    let now = Truth::read(&shop.stick);
    assert_eq!(now.lists.len(), 1);
    assert_eq!(now.songs.values().map(|song| song.title.as_str()).collect::<BTreeSet<_>>(), BTreeSet::from(["Song 1", "Song 2", "Song 3", "Song 5"]));
}

fn play_with(shop: &Shop, title: &str, change: &dyn Fn(&mut Vec<Cue>)) {
    let found = Truth::read(&shop.stick);
    let (id, tune) = found.songs.iter().find(|(_, song)| song.title == title).unwrap();
    let mut cues = tune.cues.clone();
    change(&mut cues);
    let db = changed(&shop.stick);
    let anlz = db.query_row("SELECT analysisDataFilePath FROM content WHERE content_id=?1", [id], |row| row.get::<_, String>(0)).unwrap();
    db.execute("DELETE FROM cue WHERE content_id=?1", [id]).unwrap();
    let next = db.query_row("SELECT COALESCE(MAX(cue_id),0) FROM cue", [], |row| row.get::<_, i64>(0)).unwrap();
    for (i, cue) in cues.iter().enumerate() {
        db.execute(
            "INSERT INTO cue(cue_id,content_id,kind,colorTableIndex,cueComment,isActiveLoop,beatLoopNumerator,beatLoopDenominator,inUsec,outUsec) VALUES(?1,?2,?3,?4,'',0,0,0,?5,-1)",
            (next + 1 + i as i64, id, cue.kind, cue.code, i64::from(cue.at) * 1000),
        ).unwrap();
    }
    recue(&shop.stick.join(anlz.trim_start_matches('/')), &cues);
}

pub fn recue(dat: &Path, cues: &[Cue]) {
    let [old, ext, two] = ["DAT", "EXT", "2EX"].map(|kind| fs::read(dat.with_extension(kind)).unwrap());
    let from = Trio { dat: old, ext, two };
    let path = Sheet::read(&from.dat).unwrap().path().unwrap();
    let to = anlz::turn(&from, &Change { path: &path, cues: Some(cues), ..Change::default() }).unwrap();
    for (kind, data) in [("DAT", to.dat), ("EXT", to.ext)] {
        fs::write(dat.with_extension(kind), data).unwrap();
    }
}

fn cues_of(shop: &Shop, title: &str) -> Vec<(u32, u32)> {
    let found = Truth::read(&shop.stick);
    let mut cues = found.songs.values().find(|song| song.title == title).unwrap().cues.iter().map(|cue| (cue.slot(), cue.at)).collect::<Vec<_>>();
    cues.sort_unstable();
    cues
}

fn moved(shop: &mut Shop, id: u32, at: f64) {
    shop.songs.get_mut(&id).unwrap()["hot"] = json!({"A": at, "C": 0.75});
}

#[test]
fn the_newer_cue_wins_and_a_doubt_keeps_the_players() {
    let mut shop = standard(8);
    shop.sync();
    let tap = |at: u32| move |cues: &mut Vec<Cue>| cues.push(Cue { kind: 2, at, code: 1, ..Default::default() });
    play_with(&shop, "Song 1", &tap(333));
    play_with(&shop, "Song 2", &tap(444));
    moved(&mut shop, 2, 0.3);
    moved(&mut shop, 3, 0.4);
    let seen = shop.run(false).unwrap();
    let kept = seen["kept"].as_array().unwrap().iter().map(|kept| kept["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(kept, ["1", "2"]);
    let done = shop.run(true).unwrap();
    assert_eq!(done["changed"], json!(1));
    assert!(cues_of(&shop, "Song 1").contains(&(2, 333)));
    assert!(cues_of(&shop, "Song 2").contains(&(2, 444)));
    assert!(cues_of(&shop, "Song 3").contains(&(1, 400)));
    let again = shop.run(false).unwrap();
    assert_eq!((again["empty"].clone(), again["kept"].as_array().unwrap().len()), (json!(true), 2));
    shop.songs.get_mut(&1).unwrap()["title"] = json!("Song 1");
    shop.songs.get_mut(&1).unwrap()["comment"] = json!("new words");
    shop.run(true).unwrap();
    assert!(cues_of(&shop, "Song 1").contains(&(2, 333)));
    shop.more["mine"] = json!(["1", "2"]);
    shop.run(true).unwrap();
    shop.more["mine"] = Value::Null;
    shop.more.as_object_mut().unwrap().remove("mine");
    shop.check();
    shop.settled();
}

#[test]
fn stars_from_a_player_stay_and_both_libraries_agree() {
    let mut shop = standard(8);
    shop.sync();
    edit(&shop.stick, "UPDATE content SET rating=5 WHERE title='Song 1'; UPDATE content SET rating=1,color_id=2 WHERE title='Song 2'");
    shop.songs.get_mut(&2).unwrap()["rating"] = json!(4);
    shop.songs.get_mut(&3).unwrap()["rating"] = json!(2);
    let seen = shop.run(false).unwrap();
    assert_eq!(seen["split"], json!(true));
    assert_eq!(seen["kept"].as_array().unwrap().len(), 2, "{seen}");
    shop.run(true).unwrap();
    let found = Truth::read(&shop.stick);
    let of = |title: &str| found.songs.values().find(|song| song.title == title).map(|song| (song.rating, song.color)).unwrap();
    assert_eq!((of("Song 1"), of("Song 2"), of("Song 3")), ((5, 1), (1, 2), (2, 3)));
    shop.settled();
}

#[test]
fn one_library_gets_its_partner() {
    for lost in ["exportLibrary.db", "export.pdb"] {
        let mut shop = standard(6);
        shop.sync();
        fs::remove_file(shop.stick.join("PIONEER/rekordbox").join(lost)).unwrap();
        let before = walk(&shop.stick);
        let seen = shop.run(false).unwrap();
        assert_eq!((&seen["split"], &seen["new"]), (&json!(true), &json!(0)), "{lost} {seen}");
        shop.add(7);
        shop.lists[1]["ids"].as_array_mut().unwrap().push(json!("7"));
        shop.sync();
        let after = walk(&shop.stick);
        for (name, was) in before.iter().filter(|(name, _)| !database(name)) {
            assert_eq!(after.get(name), Some(was), "{name}");
        }
    }
}

fn wipe(folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    for entry in fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        if [".fseventsd", ".Spotlight-V100", ".Trashes", ".TemporaryItems"].iter().any(|own| entry.file_name() == *own) {
            continue;
        }
        if entry.file_type().unwrap().is_dir() { fs::remove_dir_all(entry.path()).unwrap() } else if let Err(error) = fs::remove_file(entry.path()) {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        }
    }
}

fn copy(from: &Path, to: &Path) {
    wipe(to);
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::write(&target, fs::read(entry.path()).unwrap()).unwrap();
            let meta = entry.metadata().unwrap();
            let times = std::os::darwin::fs::FileTimesExt::set_created(fs::FileTimes::new(), meta.created().unwrap()).set_modified(meta.modified().unwrap());
            fs::File::options().write(true).open(&target).unwrap().set_times(times).unwrap();
        }
        let shadow = format!("._{}", entry.file_name().to_string_lossy());
        if !from.join(&shadow).exists() {
            let _ = fs::remove_file(to.join(&shadow));
        }
    }
}

#[test]
fn a_stop_anywhere_leaves_the_old_or_the_new_library() {
    stops(standard(6), if std::env::var_os("NU_LONG").is_some() { 1 } else { 4 });
}

fn stops(mut shop: Shop, stride: u64) {
    shop.sync();
    fs::create_dir(shop.stick.join("Private")).unwrap();
    fs::write(shop.stick.join("Private/notes.txt"), b"notes").unwrap();
    let old = Truth::read(&shop.stick);
    let [was, _] = glance(&shop.stick);
    let (kept, data) = (shop.root.join("kept"), shop.root.join("kept-data"));
    copy(&shop.stick, &kept);
    copy(&shop.record(), &data);
    let plain = |seen: Seen| seen.into_iter().filter(|(name, _)| !name.contains("._")).map(|(name, was)| (name, was.0)).collect::<BTreeMap<_, _>>();
    let old_files = plain(walk(&shop.stick));
    shop.add(7);
    moved(&mut shop, 2, 0.4);
    picture(&shop.root.join("music/3/cover.jpg"), 252);
    wav(&shop.root.join("music/4/Song 4.wav"), 99);
    shop.lists[1]["ids"] = json!(["2", "3", "7"]);
    shop.lists[2]["ids"] = json!(["4", "7"]);
    shop.lists[2]["name"] = json!("Three");
    shop.sync();
    leftovers(&shop);
    let new = Truth::read(&shop.stick);
    let [next, _] = glance(&shop.stick);
    assert_ne!(was, next);
    let (mut undone, mut finished, mut steps) = (0, 0, 0);
    loop {
        copy(&kept, &shop.stick);
        copy(&data, &shop.record());
        FUSE.set(Some(steps));
        let done = shop.run(true);
        let cut = FUSE.get() == Some(0);
        FUSE.set(None);
        if !cut {
            assert_eq!(done.unwrap()["done"], json!(true));
            break;
        }
        for library in glance(&shop.stick) {
            assert!(library == was || library == next, "step {steps}");
        }
        let mend = update::mend(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record()})).unwrap()).unwrap();
        let there = Truth::read(&shop.stick);
        match mend["recovered"].as_str() {
            Some("finished") => {
                assert!(there == new, "step {steps}");
                leftovers(&shop);
                shop.settled();
                finished += 1;
            }
            Some("undone") | None => {
                if there == old {
                    assert!(plain(walk(&shop.stick)) == old_files, "step {steps}");
                    undone += 1;
                } else {
                    assert!(there == new, "step {steps}");
                }
                shop.sync();
                assert!(Truth::read(&shop.stick) == new, "step {steps}");
            }
            other => panic!("{other:?} at {steps}"),
        }
        leftovers(&shop);
        assert!(walk(&shop.stick).contains_key("Private/notes.txt"));
        steps += stride;
    }
    println!("{steps} steps, {undone} undone, {finished} finished");
    assert!(steps > 40 && undone > 10 / stride && finished > 5 / stride);
}

#[test]
fn a_stop_during_the_repair_is_repaired_too() {
    let mut shop = standard(4);
    shop.sync();
    let (kept, data) = (shop.root.join("kept"), shop.root.join("kept-data"));
    shop.add(5);
    shop.lists[2]["ids"] = json!(["5", "4"]);
    let old = Truth::read(&shop.stick);
    copy(&shop.stick, &kept);
    copy(&shop.record(), &data);
    shop.sync();
    let new = Truth::read(&shop.stick);
    let mend = |shop: &Shop| update::mend(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record()})).unwrap());
    let mut last = 0;
    let (wide, tight) = if std::env::var_os("NU_LONG").is_some() { (5, 1) } else { (13, 3) };
    'cuts: for first in (0..).step_by(wide) {
        for second in (0..).step_by(tight) {
            copy(&kept, &shop.stick);
            copy(&data, &shop.record());
            FUSE.set(Some(first));
            let _ = shop.run(true);
            if FUSE.get() != Some(0) {
                FUSE.set(None);
                break 'cuts;
            }
            FUSE.set(Some(second));
            let _ = mend(&shop);
            let cut = FUSE.get() == Some(0);
            FUSE.set(None);
            mend(&shop).unwrap();
            let there = Truth::read(&shop.stick);
            assert!(there == old || there == new, "{first} {second}");
            leftovers(&shop);
            last += 1;
            if !cut {
                break;
            }
        }
    }
    println!("{last} double stops");
    assert!(last > 15);
}

#[test]
fn a_new_file_for_a_song_lands_beside_the_old_one_first() {
    let shop = standard(6);
    shop.sync();
    let old = Truth::read(&shop.stick);
    let before = walk(&shop.stick);
    for (seed, name) in [(90, "Song 4-1.wav"), (91, "Song 4.wav")] {
        wav(&shop.root.join("music/4/Song 4.wav"), seed);
        let done = shop.sync();
        assert_eq!((&done["new"], &done["changed"], &done["removed"]), (&json!(0), &json!(1), &json!(0)));
        let now = Truth::read(&shop.stick);
        let tune = now.songs.values().find(|song| song.title == "Song 4").unwrap();
        assert!(tune.path.ends_with(name), "{}", tune.path);
        assert!(now.songs.keys().eq(old.songs.keys()));
        leftovers(&shop);
    }
    let after = walk(&shop.stick);
    let four = |name: &str| name.contains("Song 4");
    untouched(&before, &after, &|name| database(name) || four(name) || name.starts_with("PIONEER/USBANLZ/"));
}

#[test]
fn names_of_other_files_are_never_taken() {
    let mut shop = standard(4);
    let spot = shop.stick.join("Contents/Artist 1/Record 1");
    fs::create_dir_all(&spot).unwrap();
    fs::write(spot.join("SONG 1.wav"), b"somebody else").unwrap();
    fs::write(shop.stick.join("Contents/.DS_Store"), b"finder").unwrap();
    let before = walk(&shop.stick);
    shop.sync();
    let after = walk(&shop.stick);
    for (name, was) in &before {
        assert_eq!(after.get(name), Some(was), "{name}");
    }
    shop.songs.get_mut(&1).unwrap()["rating"] = json!(5);
    shop.sync();
    assert_eq!(walk(&shop.stick).get("Contents/Artist 1/Record 1/SONG 1.wav"), before.get("Contents/Artist 1/Record 1/SONG 1.wav"));
}

#[test]
fn an_empty_cover_is_skipped() {
    let shop = standard(3);
    fs::write(shop.root.join("music/2/cover.jpg"), b"").unwrap();
    let done = shop.run(true).unwrap();
    assert_eq!((&done["done"], &done["new"]), (&json!(true), &json!(3)));
    let found = Truth::read(&shop.stick);
    let covers = found.songs.values().map(|song| (song.title.clone(), song.cover.is_empty())).collect::<BTreeMap<_, _>>();
    assert_eq!(covers, BTreeMap::from([("Song 1".into(), false), ("Song 2".into(), true), ("Song 3".into(), false)]));
    shop.settled();
    picture(&shop.root.join("music/2/cover.jpg"), 40);
    let done = shop.sync();
    assert_eq!(done["changed"], json!(1));
}

#[test]
fn single_songs_and_wishes_to_take_off() {
    let mut shop = standard(6);
    shop.add(9);
    shop.more["loose"] = json!([9]);
    let done = shop.sync();
    assert_eq!(done["new"], json!(7));
    let id = *Truth::read(&shop.stick).songs.iter().find(|(_, song)| song.title == "Song 9").unwrap().0;
    shop.more["loose"] = json!([]);
    let done = shop.sync();
    assert_eq!(done["removed"], json!(1));
    assert!(!Truth::read(&shop.stick).songs.contains_key(&id));
    rekordbox(&shop, 55, &[1, 2], &[(40, "Set", &[0, 1])]);
    shop.lists = vec![];
    let seen = shop.run(false).unwrap();
    let there = Truth::read(&shop.stick);
    let own = there.songs.iter().filter(|(_, song)| song.db == 55).map(|(id, _)| *id).collect::<Vec<_>>();
    shop.more["dropSongs"] = json!([own[0]]);
    let _ = seen;
    shop.run(true).unwrap();
    assert!(!Truth::read(&shop.stick).songs.contains_key(&own[0]) || Truth::read(&shop.stick).plays.values().flatten().count() == 3);
}

#[test]
fn my_tags_follow_the_library_file() {
    let mut shop = standard(3);
    let file = shop.root.join("smart.json");
    fs::write(&file, serde_json::to_vec(&json!({
        "tracks": [["1", 0, 0, 0, [11, 12, -11]], ["2", 0, 0, 0, []]],
        "usb": {"db": 77, "tags": [[10, 0, 1, "Mood", 1], [11, 10, 1, "Dark", 0], [12, 10, 2, "Warm", 0]]}
    })).unwrap()).unwrap();
    shop.more["library"] = json!({"db": 0, "file": file});
    let tags = |shop: &Shop| {
        let db = newer(&shop.stick);
        let mut query = db.prepare("SELECT c.title,t.name FROM myTag_content m JOIN content c USING(content_id) JOIN myTag t USING(myTag_id) ORDER BY 1,2").unwrap();
        let rows = query.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))).unwrap().map(|row| row.unwrap()).collect::<Vec<_>>();
        rows
    };
    shop.sync();
    assert_eq!(tags(&shop), [("Song 1".into(), "Dark".into()), ("Song 1".into(), "Warm".into())]);
    shop.songs.get_mut(&2).unwrap()["myTags"] = json!([12]);
    let done = shop.sync();
    assert_eq!(done["changed"], json!(1));
    assert_eq!(tags(&shop).len(), 3);
}

#[test]
fn settings_changed_here_reach_the_stick_and_the_rest_stays() {
    let mut shop = standard(3);
    let look = |shop: &Shop| {
        let (new, old) = looks(&shop.stick);
        (new.background, old.background, new.colors[0].clone(), new.sorts.len())
    };
    let profile = shop.root.join("djprofile.nxs");
    let mut data = vec![0; 160];
    data[20..27].copy_from_slice(b"Example");
    fs::write(&profile, &data).unwrap();
    shop.more["background"] = json!(2);
    shop.sync();
    let first = look(&shop);
    assert_eq!((first.0, first.1), (2, 2));
    shop.more["background"] = json!(4);
    shop.more["colorNames"] = json!(["Warm", "B", "C", "D", "E", "F", "G", "H"]);
    shop.more["profile"] = json!(profile);
    let seen = shop.run(false).unwrap();
    assert_eq!((&seen["settings"], &seen["empty"], &seen["changed"]), (&json!(true), &json!(false), &json!(0)));
    shop.sync();
    assert_eq!(look(&shop), (4, 4, "Warm".into(), first.3));
    assert_eq!(fs::read(shop.stick.join("PIONEER/djprofile.nxs")).unwrap(), data);
    shop.songs.get_mut(&1).unwrap()["comment"] = json!("later");
    shop.sync();
    assert_eq!(look(&shop), (4, 4, "Warm".into(), first.3));
    shop.more["background"] = json!(0);
    shop.sync();
    assert_eq!(look(&shop), (0, 0, "Warm".into(), first.3));
}

#[test]
fn a_stick_from_rekordbox_takes_settings_only_when_they_were_changed_here() {
    let mut shop = standard(3);
    shop.more["background"] = json!(3);
    shop.sync();
    fs::remove_dir_all(shop.record()).unwrap();
    let look = |shop: &Shop| looks(&shop.stick).0.background;
    shop.more["background"] = json!(5);
    shop.run(true).unwrap();
    assert_eq!(look(&shop), 3);
    shop.settled();
    fs::remove_dir_all(shop.record()).unwrap();
    shop.more["restyle"] = json!(true);
    shop.run(true).unwrap();
    assert_eq!(look(&shop), 5);
}

#[test]
fn records_that_are_damaged_or_newer_are_kept() {
    let shop = standard(3);
    shop.sync();
    let folder = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().path();
    fs::write(folder.join("state.json"), b"{broken").unwrap();
    shop.settled();
    assert_eq!(fs::read(folder.join("state.damaged-1.json")).unwrap(), b"{broken");
    let before = walk(&shop.stick);
    shop.run(true).unwrap();
    untouched(&before, &walk(&shop.stick), &|_| false);
    fs::write(folder.join("state.json"), br#"{"schema":99}"#).unwrap();
    assert!(shop.run(true).unwrap_err().to_string().contains("newer"));
    assert_eq!(fs::read(folder.join("state.json")).unwrap(), br#"{"schema":99}"#);
}

#[test]
fn five_backups_stay() {
    let mut shop = standard(3);
    for turn in 0..7 {
        shop.songs.get_mut(&1).unwrap()["comment"] = json!(format!("turn {turn}"));
        shop.sync();
    }
    let folder = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().path();
    let all = fs::read_dir(folder.join("backup")).unwrap().map(|entry| entry.unwrap().path()).collect::<Vec<_>>();
    assert_eq!(all.len(), 5);
    assert!(all.iter().all(|one| one.join("PIONEER/rekordbox/exportLibrary.db").is_file() && !one.join("Contents").exists()));
    assert!(!folder.join("open").exists() && !folder.join("pending.json").exists());
}

#[test]
fn a_fresh_export_can_be_remembered() {
    let shop = standard(5);
    shop.sync();
    let folder = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().path();
    let first = crate::ledger::Ledger::read(&folder).unwrap();
    fs::remove_dir_all(shop.record()).unwrap();
    update::remember(serde_json::from_value(shop.order()).unwrap()).unwrap();
    let second = crate::ledger::Ledger::read(&folder).unwrap();
    assert_eq!((first.tracks, first.lists, first.settings), (second.tracks, second.lists, second.settings));
    shop.settled();
}

fn imported(shop: &Shop, tool: &Path) -> Value {
    let copy = tempfile::tempdir_in(&shop.root).unwrap();
    for (name, path) in [("manifest.json", "PIONEER/rbxport/manifest.json"), ("exportLibrary.db", "PIONEER/rekordbox/exportLibrary.db"), ("export.pdb", "PIONEER/rekordbox/export.pdb"), ("m.db", "Engine Library/Database2/m.db")] {
        fs::copy(shop.stick.join(path), copy.path().join(name)).unwrap();
    }
    let done = std::process::Command::new(tool).arg(copy.path()).arg("snapshot").output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    serde_json::from_slice(&done.stdout).unwrap()
}

#[test]
fn the_importer_reads_the_same_plays_and_stars_after_an_update() {
    let Some(tool) = std::env::var_os("NU_HISTORY").map(PathBuf::from) else { return };
    let mut shop = standard(9);
    let home = 1_928_663_865_u64;
    exported(&shop, home, &[1, 2, 3, 4, 5, 6], &[(901, "One", &[0, 1, 2, 3]), (902, "Two", &[2, 3, 4, 5])]);
    let songs = |shop: &Shop| Truth::read(&shop.stick).songs.into_iter().map(|(id, song)| (song.title.clone(), (id, song))).collect::<BTreeMap<_, _>>();
    let there = songs(&shop);
    let engine = shop.stick.join("Engine Library/Database2/m.db");
    fs::remove_file(&engine).unwrap();
    let db = rusqlite::Connection::open(&engine).unwrap();
    db.execute_batch("CREATE TABLE Track(id INTEGER PRIMARY KEY,pdbImportKey INTEGER,path TEXT,rating INTEGER,isAvailable INTEGER,lastEditTime INTEGER,timeLastPlayed INTEGER)").unwrap();
    for song in there.values() {
        let stars = if song.1.title == "Song 4" { 100 } else { i64::from(song.1.rating) * 20 };
        db.execute("INSERT INTO Track(pdbImportKey,path,rating,isAvailable,lastEditTime,timeLastPlayed) VALUES(?1,?2,?3,1,strftime('%s','now'),0)", (song.0, format!("..{}", song.1.path), stars)).unwrap();
    }
    drop(db);
    edit(&shop.stick, "UPDATE content SET rating=1 WHERE title='Song 2'; UPDATE content SET rating=5 WHERE title='Song 3'");
    std::thread::sleep(std::time::Duration::from_millis(2100));
    let before = imported(&shop, &tool);
    assert_eq!(before["ratings"]["issues"], json!([]), "{before}");
    let stars = |found: &Value| found["ratings"]["tracks"].as_array().unwrap().iter().map(|row| (row["cid"].as_str().unwrap().to_owned(), (row["rating"].clone(), row["one_star"].is_null()))).collect::<BTreeMap<_, _>>();
    let first = stars(&before);
    assert_eq!((&first["2"], &first["3"], &first["4"]), (&(json!([2, 1]), false), &(json!([3, 5]), true), &(json!([4, 5]), true)));

    shop.more["library"] = json!({"db": home});
    shop.lists.clear();
    shop.list("901", "One", "root", &[1, 2, 3, 4, 7]);
    shop.list("902", "Two", "root", &[5, 6, 8, 9]);
    shop.songs.get_mut(&5).unwrap()["rating"] = json!(1);
    shop.songs.get_mut(&6).unwrap()["rating"] = json!(4);
    moved(&mut shop, 1, 0.4);
    let engine_was = fs::read(&engine).unwrap();
    let done = shop.run(true).unwrap();
    assert_eq!((&done["done"], &done["new"], &done["removed"]), (&json!(true), &json!(3), &json!(0)), "{done}");
    assert_eq!(fs::read(&engine).unwrap(), engine_was);
    let after = imported(&shop, &tool);
    assert_eq!(after["history"], before["history"]);
    assert_eq!(after["ratings"]["issues"], json!([]), "{after}");
    let second = stars(&after);
    for id in ["2", "3", "4"] {
        assert_eq!(first[id], second[id], "song {id}");
    }
    assert_eq!((&second["5"], &second["6"]), (&(json!([1, 1]), true), &(json!([4, 4]), true)));
    assert_eq!(second.len(), 9);
    assert_eq!(shop.run(false).unwrap()["empty"], json!(true));
    shop.lists.pop();
    shop.run(true).unwrap();
    let last = imported(&shop, &tool);
    assert_eq!((&last["history"], &last["ratings"]["issues"]), (&before["history"], &json!([])));
}

#[test]
fn updates_on_the_formats_of_real_sticks() {
    let Some(places) = std::env::var_os("NU_UPDATE_VOLUMES") else { return };
    for place in std::env::split_paths(&places) {
        FUSE.set(None);
        wipe(&place);
        let mut shop = Shop::new(18);
        shop.stick = place.clone();
        let mut shop = arranged(shop, 18);
        shop.sync();
        let folder = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().file_name().to_string_lossy().into_owned();
        assert!(!folder.starts_with("folder-") && folder.len() == 36, "{folder}");
        fs::create_dir_all(place.join("Private")).unwrap();
        fs::write(place.join("Private/notes.txt"), b"notes").unwrap();
        fs::write(place.join("Private/._notes.txt"), [0, 5, 22, 7, 1]).unwrap();
        let plain = |seen: Seen| seen.into_iter().map(|(name, was)| (name, was.0)).collect::<BTreeMap<_, _>>();
        let before = plain(walk(&place));
        shop.add(19);
        shop.lists[1]["ids"].as_array_mut().unwrap().push(json!("19"));
        moved(&mut shop, 2, 0.4);
        picture(&shop.root.join("music/3/cover.jpg"), 252);
        shop.lists[2]["ids"].as_array_mut().unwrap().retain(|id| id != "18");
        let done = shop.sync();
        assert_eq!((&done["new"], &done["changed"], &done["removed"]), (&json!(1), &json!(2), &json!(1)));
        let after = plain(walk(&place));
        assert_eq!(after.iter().filter(|(name, was)| name.starts_with("Contents/") && before.get(*name) != Some(*was)).count(), 1);
        for name in ["Private/notes.txt", "Private/._notes.txt"] {
            assert_eq!(after[name], before[name]);
        }
        assert!(!after.keys().any(|name| name.contains("._") && !name.contains("Private")), "{:?}", after.keys().filter(|name| name.contains("._")).collect::<Vec<_>>());
        wipe(&place);
        let mut shop = Shop::new(6);
        shop.stick = place.clone();
        stops(arranged(shop, 6), if std::env::var_os("NU_LONG").is_some() { 3 } else { 11 });
        wipe(&place);
    }
}

#[test]
fn songs_that_cannot_go_are_named_and_the_rest_goes() {
    let mut shop = standard(8);
    fs::remove_file(shop.root.join("music/3/Song 3.wav")).unwrap();
    fs::write(shop.root.join("music/6/Song 6.wav"), b"not a sound").unwrap();
    let same = shop.songs[&1]["path"].clone();
    shop.songs.get_mut(&2).unwrap()["path"] = same;
    let done = shop.run(true).unwrap();
    assert_eq!((&done["done"], &done["new"]), (&json!(true), &json!(6)), "{done}");
    assert_eq!((&done["problems"]["missing"][0]["id"], &done["problems"]["audio"][0]["id"]), (&json!("3"), &json!("6")), "{done}");
    let found = Truth::read(&shop.stick);
    assert_eq!(found.lists[&("Folder".to_owned(), "One".to_owned())], ["Song 1", "Song 2", "Song 4"]);
    assert_eq!(shop.run(false).unwrap()["empty"], json!(true));
    wav(&shop.root.join("music/3/Song 3.wav"), 3);
    let done = shop.run(true).unwrap();
    assert_eq!(done["new"], json!(1));
    fs::remove_file(shop.root.join("music/4/Song 4.wav")).unwrap();
    let seen = shop.run(false).unwrap();
    assert_eq!((&seen["empty"], &seen["removed"]), (&json!(true), &json!(0)), "a song that is away here stays on the USB");
}
