use super::engine::Engine;
use super::files::{seen, HIDDEN};
use crate::tagfile::{read as tagged, write as tag};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const RATE: usize = 44_100;
static COUNT: AtomicUsize = AtomicUsize::new(0);

pub fn count(wanted: usize) -> bool {
    COUNT.fetch_add(1, Ordering::Relaxed) + 1 == wanted
}
thread_local!(static LEFT: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) });
pub fn left() -> Option<u64> {
    LEFT.get()
}

struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

pub fn song(seed: u64, seconds: f64) -> Vec<[f32; 2]> {
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let beat = RATE * 60 / (100 + (seed * 13 % 70) as usize);
    let notes: Vec<f32> = (0..64).map(|_| 55.0 * 2f32.powf(((dice.roll() + 1.0) * 18.0).floor() / 12.0)).collect();
    let levels: Vec<f32> = (0..64).map(|_| 0.35 + 0.3 * (dice.roll() + 1.0)).collect();
    (0..(seconds * RATE as f64) as usize)
        .map(|n| {
            let (step, at) = (n / beat % 64, (n % beat) as f32 / RATE as f32);
            let turn = std::f32::consts::TAU * n as f32 / RATE as f32;
            let kick = (std::f32::consts::TAU * 50.0 * at).sin() * (-at * 9.0).exp() * levels[step];
            let bass = (turn * notes[step]).sin() * 0.25 * levels[(step + 7) % 64];
            let hat = dice.roll() * (-(at - 0.15).abs() * 40.0).exp() * 0.25 * levels[(step + 13) % 64];
            let voice = (turn * notes[(step + 5) % 64] * 8.0).sin() * 0.22 * (turn * 0.7).sin().max(0.0);
            let mix = (kick + bass + hat + voice) * 0.7;
            [mix, mix - hat * 0.35]
        })
        .collect()
}

pub fn wav(path: &Path, frames: &[[f32; 2]]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let size = frames.len() as u32 * 4;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend([1, 0, 2, 0]);
    out.extend(44_100u32.to_le_bytes());
    out.extend(176_400u32.to_le_bytes());
    out.extend([4, 0, 16, 0]);
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(frames.iter().flatten().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes()));
    std::fs::write(path, out).unwrap();
}

fn pressed(from: &Path, to: &Path) {
    let done = Command::new("/usr/bin/afconvert").args(["-f", "m4af", "-d", "aac", "-b", "256000"]).args([from, to]).status().unwrap();
    assert!(done.success());
}

struct Room {
    at: PathBuf,
    engine: Engine,
    library: Vec<Value>,
    moved: bool,
}

impl Room {
    fn new(name: &str) -> Self {
        let at = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("nu-arrive-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        Self::at(&at)
    }

    fn at(at: &Path) -> Self {
        for part in ["in", "home", "data", "trash"] {
            std::fs::create_dir_all(at.join(part)).unwrap();
        }
        let tool = at.join("tool");
        let mut engine = Engine::open(Some(at.join("data")), tool.exists().then_some(tool));
        engine.quiet = 0.0;
        let library = std::fs::read(at.join("library.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { at: at.to_owned(), engine, library, moved: false }
    }

    fn incoming(&self, name: &str) -> PathBuf {
        self.at.join("in").join(name)
    }

    fn ask(&mut self, ask: &Value) -> Value {
        let answer: Value = serde_json::from_slice(&self.engine.ask(ask.to_string().as_bytes())).unwrap();
        assert!(answer["error"].is_null(), "{answer}");
        answer["ok"].clone()
    }

    fn on(&mut self, more: Value) {
        let mut rules = json!({"on": true, "folders": [{"path": self.at.join("in")}], "home": self.at.join("home")});
        for (name, value) in more.as_object().unwrap() {
            rules[name] = value.clone();
        }
        self.ask(&json!({"do": "rules", "rules": rules}));
        std::thread::sleep(std::time::Duration::from_millis(15));
    }

    fn save(&self) {
        std::fs::write(self.at.join("library.part"), serde_json::to_vec(&self.library).unwrap()).unwrap();
        std::fs::rename(self.at.join("library.part"), self.at.join("library.json")).unwrap();
    }

    fn bin(&mut self, list: &Value) {
        let mut done = Vec::new();
        for one in list.as_array().into_iter().flatten() {
            let from = PathBuf::from(one["path"].as_str().unwrap());
            let to = self.at.join("trash").join(format!("{}-{}", one["key"], from.file_name().unwrap().to_string_lossy()));
            std::fs::rename(&from, &to).unwrap();
            done.push(json!([one["key"], to]));
        }
        if !done.is_empty() {
            self.ask(&json!({"do": "binned", "list": done}));
        }
    }

    fn take(&mut self, ready: &Value) {
        let mut keys = Vec::new();
        for one in ready.as_array().unwrap() {
            let song = &one["fresh"]["song"];
            if let Some(id) = one["swap"].as_str() {
                let row = self.library.iter_mut().find(|r| r[0] == id).unwrap();
                row[1] = song["path"].clone();
                self.save();
                self.ask(&json!({"do": "swapped", "key": one["key"], "done": true}));
                continue;
            }
            if !self.library.iter().any(|r| r[0] == song["id"]) {
                self.library.push(json!([song["id"], song["path"], song["title"], song["artist"], song["duration"], ""]));
            }
            keys.push(one["key"].clone());
        }
        self.save();
        super::engine::stop("added");
        self.ask(&json!({"do": "in", "keys": keys, "step": 77}));
    }

    fn run(&mut self) -> usize {
        for turn in 0..4000 {
            let reply = self.ask(&json!({"do": "turn"}));
            if reply["needs"] == "library" {
                let songs = self.library.clone();
                self.ask(&json!({"do": "library", "songs": songs}));
            } else if reply["ready"].is_array() {
                self.take(&reply["ready"]);
            } else if reply["bin"].as_array().is_some_and(|b| !b.is_empty()) {
                self.bin(&reply["bin"].clone());
            } else if reply["wait"].as_f64() != Some(0.0) {
                if reply["idle"] == true || reply["busy"]["pending"] != 0 {
                    return turn;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
                if turn > 200 && !self.moved {
                    return turn;
                }
            }
        }
        panic!("never settled");
    }

    fn undo(&mut self) -> Value {
        let ids: Vec<Value> = self.library.iter().map(|r| r[0].clone()).collect();
        let done = self.ask(&json!({"do": "back", "step": 77, "songs": ids}));
        self.library.clear();
        self.save();
        self.bin(&done["bin"]);
        done
    }

    fn files(&self, part: &str) -> Vec<String> {
        let base = self.at.join(part);
        let mut all = Vec::new();
        let mut open = vec![base.clone()];
        while let Some(folder) = open.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                if entry.path().is_dir() {
                    open.push(entry.path());
                } else {
                    all.push(entry.path().strip_prefix(&base).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        all.sort();
        all
    }

    fn names(&self) -> Vec<String> {
        let mut all: Vec<String> = self.library.iter().map(|r| format!("{} | {}", r[3].as_str().unwrap(), r[2].as_str().unwrap())).collect();
        all.sort();
        all
    }

    fn told(&mut self) -> BTreeMap<String, String> {
        let state = self.ask(&json!({"do": "state"}));
        state["waiting"].as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap().to_owned(), r["why"].as_str().unwrap().to_owned())).collect()
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        if !self.moved && !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.at);
        }
    }
}

fn named(path: &Path, seed: u64, title: &str, artist: &str) {
    wav(path, &song(seed, if title.is_empty() { 70.0 } else { 30.0 }));
    dressed(path, title, artist);
}

fn dressed(path: &Path, title: &str, artist: &str) {
    let folder = path.parent().unwrap().join(".tags");
    let done = tag(&folder, "write", "x", "made", path.to_str().unwrap(), json!({}), json!({"title": title, "artist": artist, "genre": "House"}));
    assert!(done);
    std::fs::remove_dir_all(folder).unwrap();
}

fn zipped(to: &Path, files: &[(&str, Vec<u8>)]) {
    let mut out = zip::ZipWriter::new(std::fs::File::create(to).unwrap());
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in files {
        out.start_file(*name, how).unwrap();
        out.write_all(data).unwrap();
    }
    out.finish().unwrap();
}

fn made(seed: u64, title: &str, artist: &str) -> Vec<u8> {
    static TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let turn = TURN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("nu-arrive-made-{}-{seed}-{turn}/x.wav", std::process::id()));
    named(&path, seed, title, artist);
    let data = std::fs::read(&path).unwrap();
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    data
}

fn picture() -> Vec<u8> {
    let mut row = Vec::new();
    for y in 0..64u8 {
        row.push(0);
        for x in 0..64u8 {
            row.extend([x * 4, y * 4, 90]);
        }
    }
    let crc = |data: &[u8]| !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }));
    let part = |name: &[u8], data: &[u8]| [&(data.len() as u32).to_be_bytes()[..], name, data, &crc(&[name, data].concat()).to_be_bytes()].concat();
    let adler = row.iter().fold((1u32, 0u32), |(a, b), x| ((a + u32::from(*x)) % 65_521, (b + (a + u32::from(*x)) % 65_521) % 65_521));
    let mut data = vec![0x78, 1, 1];
    data.extend((row.len() as u16).to_le_bytes());
    data.extend((!(row.len() as u16)).to_le_bytes());
    data.extend(&row);
    data.extend((adler.1 << 16 | adler.0).to_be_bytes());
    [b"\x89PNG\r\n\x1a\n".to_vec(), part(b"IHDR", &[0, 0, 0, 64, 0, 0, 0, 64, 8, 2, 0, 0, 0]), part(b"IDAT", &data), part(b"IEND", &[])].concat()
}

#[test]
fn only_new_files_come_in_and_only_once() {
    let mut room = Room::new("new");
    named(&room.incoming("Old - Before.wav"), 1, "Before", "Old");
    std::thread::sleep(std::time::Duration::from_millis(15));
    room.on(json!({}));
    room.run();
    assert!(room.library.is_empty());
    named(&room.incoming("a.wav"), 2, "Paper Harbor (Original Mix)", "Lune Atlas");
    named(&room.incoming("Deep/er/b.wav"), 3, "Glass", "Nora Vale");
    room.run();
    assert_eq!(room.names(), ["Lune Atlas | Paper Harbor", "Nora Vale | Glass"]);
    assert_eq!(room.files("in"), ["Deep/er/b.wav", "Old - Before.wav", "a.wav"]);
    assert_eq!(tagged(room.incoming("a.wav")).unwrap().title, "Paper Harbor");
    for _ in 0..3 {
        room.run();
    }
    let at = room.at.clone();
    room.moved = true;
    drop(room);
    let mut room = Room::at(&at);
    named(&room.incoming("c.wav"), 4, "Slow Tide", "Nora Vale");
    room.run();
    assert_eq!(room.library.len(), 3);
}

#[test]
fn a_download_in_progress_waits() {
    let mut room = Room::new("half");
    room.on(json!({}));
    let data = made(5, "Paper Harbor", "Lune Atlas");
    let part = room.incoming("Unconfirmed 1234.crdownload");
    std::fs::write(&part, &data[..data.len() / 2]).unwrap();
    std::fs::write(room.incoming("fox.wav"), b"").unwrap();
    std::fs::write(room.incoming("fox.wav.part"), &data[..1000]).unwrap();
    std::fs::write(room.incoming("grow.wav"), &data[..data.len() / 3]).unwrap();
    std::fs::create_dir_all(room.incoming("safari.wav.download")).unwrap();
    std::fs::write(room.incoming("safari.wav.download/safari.wav"), &data).unwrap();
    room.run();
    assert!(room.library.is_empty());
    let reply = room.ask(&json!({"do": "turn"}));
    assert_eq!(reply["busy"]["pending"], 5);
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&part, &data).unwrap();
    std::fs::rename(&part, room.incoming("done.wav")).unwrap();
    std::fs::write(room.incoming("grow.wav"), made(6, "Glass", "Nora Vale")).unwrap();
    std::fs::remove_file(room.incoming("fox.wav.part")).unwrap();
    std::fs::write(room.incoming("fox.wav"), made(7, "Slow Tide", "Nora Vale")).unwrap();
    std::fs::rename(room.incoming("safari.wav.download/safari.wav"), room.incoming("safari.wav")).unwrap();
    std::fs::remove_dir(room.incoming("safari.wav.download")).unwrap();
    room.run();
    assert_eq!(room.names(), ["Lune Atlas | Paper Harbor", "Nora Vale | Glass", "Nora Vale | Slow Tide"]);
    assert_eq!(room.told().values().collect::<Vec<_>>(), ["double"]);
}

#[test]
fn things_that_are_no_songs_stay_out() {
    let mut room = Room::new("rest");
    room.on(json!({}));
    for n in 0..12 {
        wav(&room.incoming(&format!("Drum Pack/Kick {n}.wav")), &song(100 + n, 2.0));
    }
    named(&room.incoming("Drum Pack/Demo.wav"), 130, "Demo", "Label");
    wav(&room.incoming("idea.wav"), &song(131, 20.0));
    wav(&room.incoming("New Recording 12.wav"), &song(132, 70.0));
    for part in ["Vocals", "Drums", "Bass", "Other"] {
        wav(&room.incoming(&format!("Stems/Song ({part}).wav")), &song(133, 65.0));
    }
    wav(&room.incoming("quiet.wav"), &vec![[0.0; 2]; RATE * 70]);
    std::fs::write(room.incoming("broken.mp3"), vec![7; 5000]).unwrap();
    std::fs::write(room.incoming("film.mov"), vec![7; 5000]).unwrap();
    std::fs::write(room.incoming("paper.pdf"), vec![7; 5000]).unwrap();
    named(&room.incoming("real.wav"), 134, "Paper Harbor", "Lune Atlas");
    room.run();
    assert_eq!(room.names(), ["Lune Atlas | Paper Harbor"]);
    let told = room.told();
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    told.values().for_each(|why| *kinds.entry(why).or_default() += 1);
    assert_eq!(kinds, BTreeMap::from([("memo", 1), ("samples", 13), ("short", 1), ("silent", 1), ("stems", 4), ("unreadable", 1)]));
    let state = room.ask(&json!({"do": "state"}));
    let key = state["waiting"].as_array().unwrap().iter().find(|r| r["name"] == "idea.wav").unwrap()["key"].clone();
    room.ask(&json!({"do": "again", "keys": [key]}));
    room.run();
    assert_eq!(room.library.len(), 2);
}

#[test]
fn speech_is_not_music() {
    let mut room = Room::new("speech");
    room.on(json!({}));
    let words = "This is a long talk about nothing in particular. We go on for a while, then we stop. And then, after a short pause, we begin again with another thought. ".repeat(9);
    let raw = room.at.join("talk.aiff");
    assert!(Command::new("/usr/bin/say").arg("-o").arg(&raw).arg(&words).status().unwrap().success());
    std::fs::rename(&raw, room.incoming("episode.aiff")).unwrap();
    wav(&room.incoming("sketch.wav"), &song(9, 70.0));
    room.run();
    assert_eq!(room.told(), BTreeMap::from([("episode.aiff".into(), "speech".into())]));
    assert_eq!(room.library.len(), 1);
}

#[test]
fn a_zip_cannot_expand_far_beyond_its_size() {
    use super::unpack::{limit, open, Stop};
    assert_eq!(limit(12 << 30), 60 << 30);
    assert_eq!(limit(u64::MAX), 60 << 30);
    let room = Room::new("ratio");
    let zip = room.incoming("small.zip");
    let mut out = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
    let how = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    out.start_file("long.wav", how).unwrap();
    out.write_all(&vec![0; 4 << 20]).unwrap();
    out.finish().unwrap();
    assert_eq!(open(&zip, &room.at.join("out")), Err(Stop::Large));
    assert!(!room.at.join("out/long.wav").exists());
    let outer = room.incoming("outer.zip");
    zipped(&outer, &[("small.zip", std::fs::read(zip).unwrap())]);
    assert_eq!(open(&outer, &room.at.join("nested")), Err(Stop::Large));
    zipped(&outer, &[("normal.wav", vec![0; 4 << 20])]);
    assert_eq!(open(&outer, &room.at.join("large")), Ok(1));
}

#[test]
fn a_zip_is_unpacked_with_its_cover() {
    let mut room = Room::new("zip");
    room.on(json!({}));
    let one = made(10, "", "");
    zipped(&room.incoming("Lune Atlas - Tidal Rooms.zip"), &[("Lune Atlas - Tidal Rooms - 01 Paper Harbor.wav", one), ("Lune Atlas - Tidal Rooms - 02 Glass.wav", made(11, "", "")), ("cover.png", picture()), ("__MACOSX/._x.wav", vec![1; 9]), ("notes.txt", vec![1; 9])]);
    room.run();
    assert_eq!(room.names(), ["Lune Atlas | Glass", "Lune Atlas | Paper Harbor"]);
    let path = room.incoming("Lune Atlas - Tidal Rooms/Lune Atlas - Tidal Rooms - 01 Paper Harbor.wav");
    let tags = tagged(&path).unwrap();
    assert!(tags.cover);
    assert_eq!((tags.album.as_str(), tags.track), ("Tidal Rooms", 1));
    assert_eq!(room.files("in").len(), 4);
    room.undo();
    assert_eq!(room.files("in"), ["Lune Atlas - Tidal Rooms.zip"]);
    room.run();
    assert!(room.library.is_empty());
}

#[test]
fn a_bad_zip_does_no_harm() {
    let mut room = Room::new("badzip");
    room.on(json!({}));
    let one = made(12, "Paper Harbor", "Lune Atlas");
    zipped(&room.incoming("evil.zip"), &[("../../escape.wav", one.clone()), ("/etc/absolute.wav", one.clone()), ("ok/../fine.wav", one.clone()), ("a/song.wav", one.clone())]);
    let mut half = std::fs::read(room.incoming("evil.zip")).unwrap();
    half.truncate(half.len() / 2);
    zipped(&room.incoming("papers.zip"), &[("letter.pdf", vec![1; 99])]);
    zipped(&room.incoming("flip.zip"), &[("a.wav", one)]);
    let mut flip = std::fs::read(room.incoming("flip.zip")).unwrap();
    let middle = flip.len() / 2;
    flip[middle] ^= 0xff;
    std::fs::write(room.incoming("flip.zip"), flip).unwrap();
    room.run();
    assert_eq!(room.library.len(), 1);
    assert!(!room.at.join("escape.wav").exists() && !room.at.parent().unwrap().join("escape.wav").exists());
    assert_eq!(room.told(), BTreeMap::from([("flip.zip".into(), "broken".into())]));
    assert!(room.files("in").iter().all(|f| !f.contains(HIDDEN)));
}

#[test]
fn the_same_sound_comes_in_once() {
    let mut room = Room::new("twin");
    room.on(json!({"tidy": true}));
    let wavs = room.at.join("raw.wav");
    wav(&wavs, &song(20, 70.0));
    dressed(&wavs, "Paper Harbor", "Lune Atlas");
    pressed(&wavs, &room.incoming("something else.m4a"));
    room.run();
    assert_eq!(room.library.len(), 1);
    std::fs::rename(&wavs, room.incoming("ph_master.wav")).unwrap();
    named(&room.incoming("other.wav"), 21, "Paper Harbor", "Lune Atlas");
    room.run();
    assert_eq!(room.library.len(), 2);
    let state = room.ask(&json!({"do": "state"}));
    let row = &state["waiting"][0];
    assert_eq!((row["why"].as_str(), row["twin"]["better"].as_bool()), (Some("double"), Some(true)), "{row}");
    assert_eq!(row["twin"]["id"], room.library[0][0]);
    room.ask(&json!({"do": "swap", "key": row["key"]}));
    room.run();
    assert_eq!(room.library.len(), 2);
    assert!(room.library[0][1].as_str().unwrap().ends_with(".wav"));
    assert_eq!(room.files("home").len(), 3);
    let back = room.ask(&json!({"do": "swapped", "key": row["key"], "done": false}));
    assert!(back["bin"].as_array().unwrap().is_empty());
    assert!(room.incoming("ph_master.wav").exists());
    assert_eq!(room.told(), BTreeMap::from([("ph_master.wav".into(), "double".into())]));
}

#[test]
fn songs_move_into_the_music_folder_and_back() {
    let mut room = Room::new("tidy");
    room.on(json!({"tidy": true, "template": "{genre}/{artist} - {title}"}));
    for n in 0..3 {
        named(&room.incoming(&format!("{n}.wav")), 30 + n, "Paper Harbor", "Lune Atlas");
    }
    let before: Vec<Vec<u8>> = (0..3).map(|n| std::fs::read(room.incoming(&format!("{n}.wav"))).unwrap()).collect();
    room.run();
    let files = room.files("home");
    assert_eq!(files.len(), 3, "{files:?}");
    assert!(files.contains(&"House/Lune Atlas - Paper Harbor.wav".to_owned()) && files.iter().all(|f| !f.contains("(1)") && !f.contains("(2)")), "{files:?}");
    assert!(room.files("in").is_empty());
    room.undo();
    assert!(room.files("home").is_empty() && !room.at.join("home/House").exists());
    for (n, data) in before.iter().enumerate() {
        assert!(std::fs::read(room.incoming(&format!("{n}.wav"))).unwrap() == *data);
    }
    room.run();
    assert!(room.library.is_empty());
}

#[test]
fn a_zip_is_tidied_and_undone() {
    let mut room = Room::new("ziptidy");
    room.on(json!({"tidy": true, "clear": true}));
    zipped(&room.incoming("Set.zip"), &[("a.wav", made(40, "Paper Harbor", "Lune Atlas")), ("sub/b.wav", made(41, "Glass", "Nora Vale"))]);
    room.run();
    assert_eq!(room.files("home"), ["Lune Atlas - Paper Harbor.wav", "Nora Vale - Glass.wav"]);
    assert_eq!(room.files("in").len(), 0);
    assert_eq!(room.files("trash").len(), 1);
    room.undo();
    assert_eq!(room.files("in"), ["Set.zip"]);
    assert!(room.files("home").is_empty());
}

#[test]
fn a_file_put_in_the_place_of_a_copy_is_never_thrown_away() {
    let mut room = Room::new("replaced");
    room.on(json!({"tidy": true, "clear": true}));
    zipped(&room.incoming("Set.zip"), &[("a.wav", made(44, "Paper Harbor", "Lune Atlas")), ("b.wav", made(45, "Glass", "Nora Vale"))]);
    room.run();
    let own = room.at.join("home").join("Lune Atlas - Paper Harbor.wav");
    std::fs::remove_file(&own).unwrap();
    wav(&own, &song(46, 40.0));
    let bytes = std::fs::read(&own).unwrap();
    room.undo();
    assert_eq!(room.files("home"), ["Lune Atlas - Paper Harbor.wav"]);
    assert_eq!(std::fs::read(&own).unwrap(), bytes);
}

#[test]
fn a_full_disk_waits_and_goes_on_by_itself() {
    let mut room = Room::new("full");
    room.on(json!({"tidy": true}));
    zipped(&room.incoming("Set.zip"), &[("a.wav", made(42, "Paper Harbor", "Lune Atlas"))]);
    LEFT.set(Some(1000));
    room.run();
    assert_eq!(room.told().values().collect::<Vec<_>>(), ["full"]);
    assert!(room.files("home").is_empty() && room.library.is_empty());
    LEFT.set(None);
    room.run();
    assert_eq!(room.library.len(), 1);
}

#[test]
fn a_missing_drive_waits() {
    let mut room = Room::new("away");
    room.on(json!({"tidy": true, "home": "/Volumes/No Such Drive 77/Music"}));
    named(&room.incoming("a.wav"), 43, "Paper Harbor", "Lune Atlas");
    for _ in 0..12 {
        let reply = room.ask(&json!({"do": "turn"}));
        if reply["needs"] == "library" {
            room.ask(&json!({"do": "library", "songs": []}));
        }
    }
    let state = room.ask(&json!({"do": "state"}));
    assert_eq!(state["hold"], json!(["away", "No Such Drive 77"]));
    assert!(room.incoming("a.wav").exists() && !Path::new("/Volumes/No Such Drive 77").exists());
    let home = room.at.join("home");
    room.on(json!({"tidy": true, "home": home}));
    room.run();
    assert_eq!(room.library.len(), 1);
}

fn tool(at: &Path) {
    let script = "#!/bin/bash\nread -r ask || true\nfrom=$(/usr/bin/plutil -extract from raw - <<<\"$ask\")\nto=$(/usr/bin/plutil -extract to raw - <<<\"$ask\")\n/usr/bin/afconvert -f AIFF -d BEI16 \"$from\" \"$to\" && echo '{\"done\":true}'\n";
    std::fs::create_dir_all(at).unwrap();
    std::fs::write(at.join("tool"), script).unwrap();
    assert!(Command::new("/bin/chmod").arg("+x").arg(at.join("tool")).status().unwrap().success());
}

#[test]
fn a_song_is_converted_and_keeps_its_original() {
    let at = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("nu-arrive-turn-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    tool(&at);
    let mut room = Room::at(&at);
    room.on(json!({"tidy": true, "turn": "aiff", "clear": true}));
    named(&room.incoming("a.wav"), 44, "Paper Harbor", "Lune Atlas");
    room.run();
    assert!(room.files("trash").is_empty());
    assert_eq!((room.files("home"), room.files("in")), (vec!["Lune Atlas - Paper Harbor.aiff".to_owned()], vec!["a.wav".to_owned()]));
    let tags = tagged(room.at.join("home/Lune Atlas - Paper Harbor.aiff")).unwrap();
    assert_eq!((tags.title.as_str(), tags.artist.as_str(), tags.genre.as_str()), ("Paper Harbor", "Lune Atlas", "House"));
    room.undo();
    assert_eq!((room.files("home").len(), room.files("in")), (0, vec!["a.wav".to_owned()]));
}

#[test]
fn a_missing_converter_is_told() {
    let mut room = Room::new("noturn");
    room.on(json!({"tidy": true, "turn": "aiff"}));
    named(&room.incoming("a.wav"), 45, "Paper Harbor", "Lune Atlas");
    room.run();
    assert_eq!(room.told().values().collect::<Vec<_>>(), ["turn"]);
    assert_eq!((room.files("home").len(), room.files("in")), (0, vec!["a.wav".to_owned()]));
}

fn sounds(at: &Path) -> Vec<String> {
    let mut all = Vec::new();
    for part in ["in", "home", "trash"] {
        let mut open = vec![at.join(part)];
        while let Some(folder) = open.pop() {
            for path in std::fs::read_dir(folder).unwrap().flatten().map(|e| e.path()) {
                if path.is_dir() {
                    open.push(path);
                } else if part != "trash" || path.extension().is_some_and(|e| e == "wav") {
                    all.push(format!("{part}/{}", path.file_name().unwrap().to_string_lossy()));
                }
            }
        }
    }
    all.sort();
    all
}

#[test]
fn child() {
    let Ok(at) = std::env::var("NU_ARRIVE_ROOM") else { return };
    let mut room = Room::at(Path::new(&at));
    room.moved = true;
    if std::env::var("NU_ARRIVE_BACK").is_ok() {
        room.undo();
    } else {
        room.run();
    }
}

fn killed(name: &str, stops: &[&str], more: &Value, apart: bool, turned: bool, back: bool) {
    let seed = std::env::temp_dir().join(format!("nu-arrive-seed-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&seed).unwrap();
    named(&seed.join("one.wav"), 50, "Paper Harbor", "Lune Atlas");
    named(&seed.join("two.wav"), 51, "Glass", "Nora Vale");
    zipped(&seed.join("Set.zip"), &[("x/three.wav", made(52, "Slow Tide", "Nora Vale")), ("four.wav", made(53, "Undertow", "KAIRO")), ("cover.png", picture())]);
    let exe = std::env::current_exe().unwrap();
    let mut wrong = Vec::new();
    let mut reached = 0;
    for stop in stops {
        for turn in [1, 2, 3] {
            let at = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("nu-arrive-{name}-{}-{turn}-{}", stop.replace(' ', "-"), std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            if turned {
                tool(&at);
            }
            let mut room = Room::at(&at);
            room.on(more.clone());
            for file in ["one.wav", "two.wav", "Set.zip"] {
                std::fs::copy(seed.join(file), room.incoming(file)).unwrap();
            }
            if back {
                room.run();
            }
            room.moved = true;
            drop(room);
            let child = |stop: Option<&str>, back: bool| {
                let mut run = Command::new(&exe);
                run.args(["arrive::tests::child", "--exact"]).env("NU_ARRIVE_ROOM", &at);
                if let Some(stop) = stop {
                    run.env("NU_ARRIVE_STOP", format!("{stop}:{turn}"));
                }
                if apart {
                    run.env("NU_ARRIVE_APART", "1");
                }
                if back {
                    run.env("NU_ARRIVE_BACK", "1");
                }
                run.output().unwrap()
            };
            let first = child(Some(stop), back);
            let hit = first.status.code() == Some(9);
            reached += usize::from(hit);
            assert!(hit || first.status.success(), "{stop} {:?} {}", first.status.signal(), String::from_utf8_lossy(&first.stdout));
            let second = child(None, false);
            assert!(second.status.success(), "{stop}:{turn} {}", String::from_utf8_lossy(&second.stdout));
            let mut room = Room::at(&at);
            room.moved = true;
            let all = sounds(&at);
            let loose = std::fs::read_dir(at.join("in")).unwrap().chain(std::fs::read_dir(at.join("home")).unwrap()).flatten().any(|e| e.file_name().to_string_lossy().starts_with(HIDDEN));
            let songs: HashSet<&str> = room.library.iter().map(|r| r[1].as_str().unwrap()).collect();
            let alive = room.library.iter().all(|r| Path::new(r[1].as_str().unwrap()).is_file());
            let good = if back {
                let stay = ["Set.zip", "one.wav", "two.wav"].iter().all(|f| at.join("in").join(f).is_file());
                let same = ["one.wav", "two.wav"].iter().all(|f| std::fs::read(at.join("in").join(f)).ok() == std::fs::read(seed.join(f)).ok());
                stay && same
            } else {
                let once = room.names() == ["KAIRO | Undertow", "Lune Atlas | Paper Harbor", "Nora Vale | Glass", "Nora Vale | Slow Tide"];
                once && songs.len() == 4 && alive && room.told().is_empty()
            };
            if !good || loose {
                wrong.push(format!("{stop}:{turn} hit {hit} loose {loose} library {:?} files {all:?} told {:?}", room.names(), room.told()));
            }
            drop(room);
            let _ = std::fs::remove_dir_all(&at);
        }
    }
    let _ = std::fs::remove_dir_all(&seed);
    println!("{name}: {reached} kills");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(reached >= stops.len(), "only {reached} kills for {} steps", stops.len());
}

const COMING: [&str; 17] = ["found", "read", "sorted", "heard", "opening", "unpacking", "unpacked", "measured", "spread", "going", "moved", "placed", "tagged", "covered", "ready", "added", "in"];

#[test]
fn a_crash_while_moving_loses_nothing() {
    killed("move", &COMING, &json!({"tidy": true}), false, false, false);
}

#[test]
fn a_crash_while_staying_loses_nothing() {
    killed("stay", &["found", "heard", "opening", "unpacking", "measured", "shown", "spread", "going", "placed", "tagged", "ready", "added"], &json!({}), false, false, false);
}

#[test]
fn a_crash_while_copying_to_another_drive_loses_nothing() {
    killed("copy", &["going", "half", "copied", "noted", "moved", "placed", "covered", "added"], &json!({"tidy": true}), true, false, false);
}

#[test]
fn a_crash_while_converting_loses_nothing() {
    killed("turn", &["going", "copied", "noted", "moved", "placed", "tagged", "added"], &json!({"tidy": true, "turn": "aiff"}), false, true, false);
}

#[test]
fn a_crash_while_going_back_loses_nothing() {
    killed("back", &["backing", "back cover", "back tags", "back moved", "back done"], &json!({"tidy": true}), false, false, true);
}

#[test]
fn the_journal_survives_a_torn_line() {
    let mut room = Room::new("torn");
    room.on(json!({}));
    named(&room.incoming("a.wav"), 60, "Paper Harbor", "Lune Atlas");
    room.run();
    let log = room.at.join("data/arrivals.log");
    let mut file = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
    file.write_all(b"{\"item\":{\"key\":9,\"st").unwrap();
    let at = room.at.clone();
    room.moved = true;
    drop(room);
    let mut room = Room::at(&at);
    named(&room.incoming("b.wav"), 61, "Glass", "Nora Vale");
    room.run();
    assert_eq!(room.library.len(), 2);
    assert!(seen(&log).unwrap().size < 20_000);
}

#[test]
fn a_file_open_elsewhere_stays_whole() {
    let mut room = Room::new("open");
    room.on(json!({"tidy": true}));
    let path = room.incoming("a.wav");
    named(&path, 63, "Paper Harbor", "Lune Atlas");
    let was = std::fs::read(&path).unwrap();
    let mut held = std::fs::File::open(&path).unwrap();
    room.run();
    assert_eq!(room.files("home"), ["Lune Atlas - Paper Harbor.wav"]);
    let mut seen = Vec::new();
    std::io::Read::read_to_end(&mut held, &mut seen).unwrap();
    assert!(seen == was);
}

#[test]
fn a_batch_can_be_taken_back_while_it_runs() {
    let mut room = Room::new("early");
    room.on(json!({"tidy": true}));
    for n in 0..20 {
        named(&room.incoming(&format!("{n:02}.wav")), 200 + n, &format!("Song {n}"), "Lune Atlas");
    }
    let before = room.files("in");
    while room.library.is_empty() {
        let reply = room.ask(&json!({"do": "turn"}));
        if reply["needs"] == "library" {
            room.ask(&json!({"do": "library", "songs": []}));
        } else if reply["ready"].is_array() {
            room.take(&reply["ready"]);
        }
    }
    assert!(room.library.len() < 20);
    room.undo();
    assert_eq!(room.files("in"), before);
    assert!(room.files("home").is_empty());
    room.run();
    assert!(room.library.is_empty() && room.files("in") == before);
}

