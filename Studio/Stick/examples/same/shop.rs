use crate::{
    plain,
    side::{differs, mask, Side},
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use stick::{
    library,
    model::Library,
    one::{self, Mode},
};

pub struct Shop {
    pub music: PathBuf,
    pub sides: Vec<Side>,
    pub songs: BTreeMap<u32, Value>,
    pub lists: Vec<Value>,
    pub loose: Vec<u32>,
    pub more: Value,
    show: bool,
    timed: bool,
    step: usize,
    done: usize,
    stops: BTreeSet<String>,
    asked: usize,
    wrong: Vec<String>,
    better: Vec<(&'static str, &'static str)>,
    plain: usize,
    stayed: usize,
    times: [f64; 2],
}

const MOST: usize = 12;
pub const DAT: &str = "PIONEER/rekordbox/export.pdb";
const EXT: &str = "PIONEER/rekordbox/exportExt.pdb";
pub const ONE: &str = "PIONEER/rekordbox/exportLibrary.db";

pub fn sound(path: &Path, seed: u32, rate: u32, bits: u16) {
    noise(path, seed, rate, bits, rate / 10 * 12);
}

fn noise(path: &Path, seed: u32, rate: u32, bits: u16, frames: u32) {
    let wide = u32::from(bits / 8);
    let bytes = frames * 2 * wide;
    let mut data = Vec::with_capacity(bytes as usize + 44);
    data.extend(b"RIFF");
    data.extend((bytes + 36).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16_u32.to_le_bytes());
    data.extend([1, 0, 2, 0]);
    data.extend(rate.to_le_bytes());
    data.extend((rate * 2 * wide).to_le_bytes());
    data.extend(((2 * wide) as u16).to_le_bytes());
    data.extend(bits.to_le_bytes());
    data.extend(b"data");
    data.extend(bytes.to_le_bytes());
    let mut state = seed.wrapping_mul(2_654_435_761).max(1);
    for at in 0..frames {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let loud = if at % 22_050 < 2_000 { 9_000 } else { 900 };
        let value = (state % (2 * loud)) as i32 - loud as i32;
        let value = if bits == 24 { value * 256 + (state >> 24) as i32 } else { value };
        for _ in 0..2 {
            data.extend(&value.to_le_bytes()[..wide as usize]);
        }
    }
    fs::write(path, data).unwrap();
    let day = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000 + u64::from(seed) * 100 + u64::from(rate / 1000) + u64::from(bits));
    fs::File::options().write(true).open(path).unwrap().set_modified(day).unwrap();
}

pub fn aiff(path: &Path, seed: u32) {
    sound(path, seed, 44_100, 16);
    let data = fs::read(path).unwrap().split_off(44);
    let mut out = b"FORM".to_vec();
    out.extend((data.len() as u32 + 46).to_be_bytes());
    out.extend(b"AIFFCOMM\0\0\0\x12\0\x02");
    out.extend((data.len() as u32 / 4).to_be_bytes());
    out.extend([0, 16, 0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    out.extend(b"SSND");
    out.extend((data.len() as u32 + 8).to_be_bytes());
    out.extend([0; 8]);
    out.extend(data.chunks(2).flat_map(|pair| [pair[1], pair[0]]));
    fs::write(path, out).unwrap();
}

pub fn picture(path: &Path, shade: u8) {
    let mut data = vec![0xff, 0xd8, 0xff, 0xe0, 0, 16];
    data.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    data.extend([0xff, 0xfe, 0, 4, shade, shade, 0xff, 0xd9]);
    fs::write(path, data).unwrap();
}

pub fn apart<T: std::borrow::Borrow<Side>>(sides: &[T; 2], folder: &str) -> Vec<String> {
    let [a, b] = [&sides[0], &sides[1]].map(|side| side.borrow().tree(folder));
    let (mut out, mut alone) = (vec![], vec![]);
    for name in a.keys().chain(b.keys()).filter(|name| !name.contains("/backup/")).collect::<BTreeSet<_>>() {
        match (a.get(name), b.get(name)) {
            (Some(a), Some(b)) => out.extend(differs(a, b).map(|what| format!("{name}: {what}"))),
            (a, _) => alone.push(format!("{name} is only on side {}", if a.is_some() { "a" } else { "b" })),
        }
    }
    if !alone.is_empty() {
        let more = alone.len().saturating_sub(MOST);
        alone.truncate(MOST);
        out.push(format!(":\n{}{}", alone.join("\n"), if more > 0 { format!("\nand {more} more") } else { String::new() }));
    }
    out
}

pub fn rewrite(side: &Side, change: &dyn Fn(&mut Library)) {
    let [main, extra] = [DAT, EXT].map(|name| side.out().join(name));
    let bytes = fs::read(&main).unwrap();
    let day = library::about(&bytes).unwrap().unwrap().day;
    let mut library = library::read(&bytes).unwrap();
    if let Ok(found) = fs::read(&extra).map(|bytes| library::tags(&bytes).unwrap()) {
        (library.tags, library.owner) = (found.tags, found.owner);
        for (song, tag) in found.songs {
            library.songs.iter_mut().find(|own| own.id == song).into_iter().for_each(|own| own.tags.push(tag));
        }
    }
    change(&mut library);
    let books = library::write(&library, &day).unwrap();
    fs::write(&main, books.main).unwrap();
    fs::write(&extra, books.tags).unwrap();
}

impl Shop {
    pub fn new(room: &Path, tools: &[PathBuf; 2], show: bool, timed: bool) -> Self {
        fs::create_dir_all(room).unwrap();
        let room = room.canonicalize().unwrap();
        assert!(fs::read_dir(&room).unwrap().next().is_none(), "{} is not empty", room.display());
        let sides = ["a", "b"].iter().zip(tools).filter(|(_, tool)| tool.as_os_str() != "-").map(|(name, tool)| {
            let side = Side { tool: tool.canonicalize().unwrap(), root: room.join(name) };
            fs::create_dir_all(side.out()).unwrap();
            fs::create_dir_all(side.root.join("record")).unwrap();
            side
        }).collect();
        let music = room.join("music");
        fs::create_dir_all(&music).unwrap();
        Self { music, sides, songs: BTreeMap::new(), lists: vec![], loose: vec![], more: json!({}), show, timed, step: 0, done: 0, stops: BTreeSet::new(), asked: 0, wrong: vec![], better: vec![], plain: 0, stayed: 0, times: [0.; 2] }
    }

    pub fn better(&mut self, place: &'static str, why: &'static str) {
        self.better.push((place, why));
    }

    pub fn right(&self) -> bool {
        self.wrong.is_empty()
    }

    pub fn close(mut self, name: &str) -> usize {
        for (place, why) in &self.better {
            let before = self.wrong.len();
            self.wrong.retain(|text| !text.lines().next().is_some_and(|line| line.contains(place)));
            println!("    better on purpose, {} times in {place}: {why}", before - self.wrong.len());
        }
        if self.plain > 0 {
            println!("    better on purpose, {} times: a converted song has its plain name in a fresh export", self.plain);
        }
        if self.stayed > 0 {
            println!("    better on purpose, {} times: a file that was changed from outside stays when its song leaves or gets its sound again", self.stayed);
        }
        let count = self.wrong.len();
        println!("{} {name}  {:.2} s, {:.2} s, {} of {} done", if count == 0 { "ok " } else { "BAD" }, self.times[0], self.times[1], self.done, self.asked);
        for text in &self.stops {
            println!("    both stopped: {}", text.chars().take(400).collect::<String>());
        }
        for text in &self.wrong {
            println!("    {}", text.chars().take(1200).collect::<String>().replace('\n', "\n    "));
        }
        count
    }

    pub fn add(&mut self, id: u32) {
        let folder = self.music.join(id.to_string());
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join(format!("Song {id}.wav"));
        if !file.exists() {
            sound(&file, id, 44_100, 16);
            picture(&folder.join("cover.jpg"), (id % 250) as u8);
        }
        self.songs.insert(id, json!({
            "id": id.to_string(), "path": file, "title": format!("Song {id}"), "artist": format!("Artist {}", id % 7), "album": format!("Record {}", id % 5),
            "genre": "Test", "key": "8A", "label": "Label", "comment": "", "duration": 1.2, "bpm": 120.0, "first": 0.0, "rating": id % 6, "color": id % 9,
            "hot": {"A": 0.25, "C": 0.75}, "memory": [0.25, 0.5], "pinkHot": ["C"], "pinkMemory": [0.5]
        }));
    }

    pub fn long(&mut self, id: u32, seconds: u32) {
        self.add(id);
        let (file, first) = (self.file(id), self.music.join("long.wav"));
        if !first.exists() {
            noise(&first, 1, 44_100, 16, 44_100 * seconds);
        }
        fs::copy(first, &file).unwrap();
        let own = fs::OpenOptions::new().write(true).open(&file).unwrap();
        std::os::unix::fs::FileExt::write_all_at(&own, &[id as u8; 4096], 1 << 20).unwrap();
        self.set(id, "duration", json!(seconds));
    }

    fn file(&self, id: u32) -> PathBuf {
        PathBuf::from(self.songs[&id]["path"].as_str().unwrap())
    }

    pub fn paint(&self, shade: u8) -> PathBuf {
        let path = self.music.join(format!("cover-{shade}.jpg"));
        picture(&path, shade);
        path
    }

    pub fn hear(&self, id: u32, seed: u32) {
        sound(&self.file(id), seed, 44_100, 16);
    }

    pub fn shape(&self, id: u32, rate: u32, bits: u16) {
        sound(&self.file(id), id, rate, bits);
    }

    pub fn name(&mut self, id: u32, name: &str) {
        let from = self.file(id);
        let to = from.with_file_name(name);
        if name.ends_with(".aiff") { aiff(&to, id) } else { fs::rename(from, &to).unwrap() }
        self.set(id, "path", json!(to));
    }

    pub fn cue(&mut self, id: u32, hot: Value, memory: Value) {
        for (key, value) in [("hot", hot), ("memory", memory), ("pinkHot", json!([])), ("pinkMemory", json!([]))] {
            self.set(id, key, value);
        }
    }

    pub fn set(&mut self, id: u32, key: &str, value: Value) {
        self.songs.get_mut(&id).unwrap()[key] = value;
    }

    pub fn drop(&mut self, id: u32, key: &str) {
        self.songs.get_mut(&id).unwrap().as_object_mut().unwrap().remove(key);
    }

    pub fn list(&mut self, id: &str, name: &str, parent: &str, songs: &[u32]) {
        let order = self.lists.len();
        self.lists.push(json!({"id": id, "name": name, "parent": parent, "order": order, "kind": 0, "ids": songs.iter().map(u32::to_string).collect::<Vec<_>>()}));
    }

    pub fn folder(&mut self, id: &str, name: &str, parent: &str) {
        let order = self.lists.len();
        self.lists.push(json!({"id": id, "name": name, "parent": parent, "order": order, "kind": 1}));
    }

    fn used(&self) -> BTreeSet<u32> {
        let listed = self.lists.iter().flat_map(|list| list["ids"].as_array().cloned().unwrap_or_default());
        listed.filter_map(|id| id.as_str()?.parse().ok()).chain(self.loose.iter().copied()).collect()
    }

    fn order(&self, fresh: bool) -> String {
        let used = self.used();
        let mut order = json!({
            "destination": "ROOM/out", "lists": self.lists, "deviceName": "Test stick", "categories": ["PLAYLIST", "BPM", "KEY"], "sorts": ["BPM", "KEY"], "subColumn": "KEY",
            "library": {"db": 77, "tags": null}, "tracks": used.iter().filter_map(|id| self.songs.get(id)).collect::<Vec<_>>()
        });
        if !fresh {
            order["record"] = json!("ROOM/record");
        }
        for (name, value) in self.more.as_object().unwrap() {
            order[name] = value.clone();
        }
        order.to_string()
    }

    pub fn fresh(&mut self) {
        let order = self.order(true);
        self.both("--watch", Some(&order), None);
    }

    pub fn fresh_before(&mut self) {
        let order = self.order(true);
        self.step += 1;
        for side in &self.sides {
            Side { tool: self.sides[0].tool.clone(), root: side.root.clone() }.run("--watch", Some(&order), None, false);
        }
        self.compare("--watch");
    }

    pub fn update(&mut self) -> Value {
        let order = self.order(false);
        self.both("--preview", Some(&order), None);
        self.both("--update", Some(&order), None)
    }

    pub fn send(&mut self, path: &Path) {
        let order = fs::read_to_string(path).unwrap();
        let word = if order.contains("\"record\"") { "--update" } else { "--watch" };
        self.both(word, Some(order.trim_end()), None);
    }

    pub fn read(&mut self, word: &str) {
        self.both(word, None, Some("out"));
    }

    pub fn visit(&mut self, empty: bool) {
        let order = json!({"destination": "ROOM/out", "record": "ROOM/record", "db": self.more["library"]["db"].as_u64().unwrap_or(77), "lists": self.lists, "empty": empty});
        self.both("--stick", Some(&order.to_string()), None);
        let order = json!({"destination": "ROOM/out", "record": "ROOM/record", "permit": true});
        self.both("--recover", Some(&order.to_string()), None);
    }

    fn both(&mut self, word: &str, order: Option<&str>, path: Option<&str>) -> Value {
        self.step += 1;
        if self.show && matches!(word, "--watch" | "--update") {
            println!("order {}\nlists {}", self.more, json!(self.lists));
            self.used().iter().filter_map(|id| self.songs.get(id)).for_each(|song| println!("wanted {song}"));
        }
        let mut answers = vec![];
        for (at, side) in self.sides.iter().enumerate() {
            let folder = path.map(|path| side.root.join(path));
            let mut answer = side.run(word, order, folder.as_deref(), self.timed);
            if self.timed {
                println!("step {} {word}, {}: {:.2} s, {:.0} MB", self.step, if at == 0 { "one" } else { "two" }, answer.seconds, answer.memory as f64 / 1e6);
            }
            self.times[at] += answer.seconds;
            if self.show {
                println!("--- {} {word} {}", self.step, serde_json::to_string_pretty(&answer.value).unwrap());
            }
            mask(&mut answer.value);
            answers.push(answer);
        }
        if let [_, b] = &mut answers[..] {
            self.stays(&mut b.value);
        }
        if let [a, b] = &mut answers[..] {
            for key in ["failed", "error"] {
                if let (Some(old), Some(new)) = (a.value[key].as_str().map(str::to_owned), b.value[key].as_str().map(str::to_owned)) {
                    if old != new {
                        self.stops.insert(format!("other words, {}\n    {}", old.chars().take(150).collect::<String>(), new.chars().take(150).collect::<String>()));
                        b.value[key] = json!(old);
                    }
                }
            }
            let (a, b) = (&*a, &*b);
            let [x, y] = [a, b].map(|answer| serde_json::to_string_pretty(&answer.value).unwrap());
            if let Some(what) = differs(&x, &y) {
                let failed = [a, b].map(|answer| answer.value["failed"].as_str().or(answer.value["error"].as_str()).unwrap_or_default().to_owned());
                self.wrong.push(format!("step {} {word}, answer: {what}{}", self.step, failed.map(|text| if text.is_empty() { text } else { format!("\nfailed: {text}") }).concat()));
            }
            if a.stages != b.stages {
                self.wrong.push(format!("step {} {word}, stages: {:?} {:?}", self.step, a.stages, b.stages));
            }
        }
        if word == "--watch" {
            match plain::settle(&self.sides, &serde_json::from_str(order.unwrap_or_default()).unwrap_or_default()) {
                Ok(count) => self.plain += count,
                Err(text) => self.wrong.push(format!("step {} {word}, {text}", self.step)),
            }
        }
        self.compare(word);
        if matches!(word, "--watch" | "--update") {
            self.asked += 1;
            self.stops.extend(answers[0].value["failed"].as_str().or(answers[0].value["error"].as_str()).map(str::to_owned));
            self.done += usize::from(answers[0].value["done"] == json!(true) || answers[0].value["failed"].is_null() && answers[0].value["error"].is_null());
        }
        answers.swap_remove(0).value
    }

    fn stays(&mut self, answer: &mut Value) {
        let Some(names) = answer.as_object_mut().and_then(|map| map.remove("stays")) else { return };
        answer.as_object_mut().into_iter().for_each(|map| { map.remove("note"); });
        for name in names.as_array().into_iter().flatten().filter_map(Value::as_str) {
            let [old, new] = [0, 1].map(|at| self.sides[at].out().join(name));
            if old.exists() || !new.is_file() {
                self.wrong.push(format!("step {}, {name} is named as a file that stays", self.step));
                continue;
            }
            self.stayed += 1;
            fs::remove_file(&new).unwrap();
            let floor = ["", "Contents", "PIONEER/USBANLZ", "PIONEER/Artwork"].map(|name| self.sides[1].out().join(name));
            new.ancestors().skip(1).take_while(|folder| !floor.iter().any(|kept| kept == folder) && fs::remove_dir(folder).is_ok()).for_each(drop);
        }
    }

    fn compare(&mut self, word: &str) {
        for folder in ["out", "record"] {
            if self.show && folder == "out" && matches!(word, "--update" | "--watch") {
                self.told(&self.sides[0].tree(folder));
            }
            if let [a, b] = &self.sides[..] {
                self.wrong.extend(apart(&[a, b], folder).into_iter().map(|text| format!("step {} {word}, {folder}{}{text}", self.step, if text.starts_with(':') { "" } else { "/" })));
            }
        }
    }

    fn told(&self, tree: &BTreeMap<String, String>) {
        let files = tree.keys().filter(|name| !name.ends_with('/') && (name.starts_with("Contents") || name.contains("Artwork") && !name.contains("_m") && name.contains("/a")));
        files.for_each(|name| println!("{name}  {}", tree[name].chars().take(8).collect::<String>()));
        if let Ok(bytes) = fs::read(self.sides[0].out().join(DAT)) {
            let found = library::read(&bytes).unwrap();
            for song in &found.songs {
                println!("{} | {} | {} | {} | {} | cover {} | {} {} Hz {} bit {} kbps {} bytes {} s | {}/{} | {} {}", song.id, song.title, song.artist, song.path, song.analysis, song.cover, song.kind, song.rate, song.bits, song.bitrate, song.size, song.seconds, song.rating, song.color, song.owner, song.content);
            }
            found.lists.iter().for_each(|list| println!("{list:?}"));
            found.sessions.iter().for_each(|list| println!("{list:?}"));
        }
        if let Some(text) = tree.get(ONE) {
            for part in text.split("\n\n").filter(|part| ["album]", "artist]", "cue]", "content]", "history]", "history_content]", "myTag_content]"].iter().any(|name| part.starts_with(&format!("[{name}"))) && part.lines().count() > 1) {
                part.trim_end().lines().for_each(|line| println!("{}", line.replace("null", "-")));
            }
        }
    }

    pub fn sql(&self, text: &str) {
        for side in &self.sides {
            one::open(&side.out().join(ONE), Mode::Change).unwrap().execute_batch(text).unwrap();
        }
    }

    fn whole(&self, name: &str) -> bool {
        self.sides.iter().all(|side| side.out().join(name).exists())
    }

    pub fn touch(&self, text: &str) {
        if self.whole(ONE) {
            self.sql(text);
        }
    }

    pub fn change(&self, change: impl Fn(&mut Library)) {
        if self.whole(DAT) {
            self.old(change);
        }
    }

    pub fn lose(&self, path: &str) {
        if self.sides.iter().all(|side| side.root.join(path).exists()) {
            self.remove(path);
        }
    }

    pub fn foreign(&self) -> Vec<u32> {
        let used = self.used();
        let found = fs::read(self.sides[0].out().join(DAT)).ok().and_then(|bytes| library::read(&bytes).ok()).unwrap_or_default();
        found.songs.iter().filter(|song| !used.iter().any(|id| u64::from(*id) == song.content)).map(|song| song.id).collect()
    }

    pub fn study(&mut self, id: u32) {
        let out = self.sides[0].out();
        let Ok(bytes) = fs::read(out.join(DAT)) else { return };
        let found = library::read(&bytes).unwrap();
        let Some(song) = found.songs.iter().find(|song| song.content == u64::from(id) && !song.analysis.is_empty()) else { return };
        let to = self.music.join(id.to_string());
        for end in ["DAT", "EXT", "2EX"] {
            let from = out.join(song.analysis.trim_start_matches('/')).with_extension(end);
            if from.exists() {
                fs::copy(from, to.join(format!("ANLZ0000.{end}"))).unwrap();
            }
        }
        self.set(id, "anlz", json!(to.join("ANLZ0000.DAT")));
    }

    pub fn mar(&self, at: usize) {
        let tree = self.sides[0].tree("out");
        let names = tree.keys().filter(|name| !name.ends_with('/') && ["Contents", "PIONEER/USBANLZ", "PIONEER/Artwork"].iter().any(|start| name.starts_with(start))).collect::<Vec<_>>();
        let Some(name) = names.get(at % names.len().max(1)) else { return };
        if at % 2 == 0 {
            self.lose(&format!("out/{name}"));
        } else {
            self.each(|side| {
                let path = side.out().join(name);
                if let Ok(mut bytes) = fs::read(&path) {
                    let end = bytes.len();
                    bytes.truncate(end - end / 3);
                    fs::write(path, bytes).unwrap();
                }
            });
        }
    }

    pub fn old(&self, change: impl Fn(&mut Library)) {
        self.sides.iter().for_each(|side| rewrite(side, &change));
    }

    pub fn each(&self, change: impl Fn(&Side)) {
        self.sides.iter().for_each(change);
    }

    pub fn remove(&self, path: &str) {
        for side in &self.sides {
            let path = side.root.join(path);
            if path.is_dir() { fs::remove_dir_all(path).unwrap() } else { fs::remove_file(path).unwrap() }
        }
    }
}
