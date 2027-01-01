use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
};

struct Shop {
    _room: tempfile::TempDir,
    root: PathBuf,
    sticks: Vec<PathBuf>,
    tracks: Vec<Value>,
}

fn tone(path: &Path, seconds: u32, seed: u32) {
    let bytes = 44100 * 4 * seconds;
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(bytes + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 2, 0]);
    wav.extend_from_slice(&44100u32.to_le_bytes());
    wav.extend_from_slice(&(44100u32 * 4).to_le_bytes());
    wav.extend_from_slice(&[4, 0, 16, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    let mut state = seed.wrapping_mul(2_654_435_769) | 1;
    for _ in 0..bytes / 4 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        wav.extend_from_slice(&state.to_le_bytes());
    }
    fs::write(path, wav).unwrap();
}

impl Shop {
    fn new(sticks: usize) -> Self {
        let room = tempfile::tempdir_in("target").unwrap();
        let root = room.path().canonicalize().unwrap();
        let tracks = (1..=6).map(|id: u32| {
            let path = root.join(format!("song {id}.wav"));
            tone(&path, 40, id);
            json!({"id":id.to_string(),"path":path,"title":format!("Song {id}"),"artist":"Studio","duration":40.0,"bpm":120.0,"first":1.0,"rating":3,"color":0,"hot":{"A":0.5},"memory":[0.5]})
        }).collect();
        let sticks = (0..sticks).map(|n| {
            let place = root.join(format!("USB {n}"));
            fs::create_dir(&place).unwrap();
            place
        }).collect();
        fs::create_dir(root.join("record")).unwrap();
        Self { _room: room, root, sticks, tracks }
    }
    fn order(&self) -> Value {
        let ids = self.tracks.iter().map(|track| track["id"].clone()).collect::<Vec<_>>();
        let lists = json!([{"id":"901","name":"Night","parent":"root","order":1,"kind":0,"ids":ids,"unavailable":false}]);
        let drives = self.sticks.iter().map(|place| json!({"destination":place,"record":self.root.join("record"),"permit":true,"lists":lists,"songs":ids})).collect::<Vec<_>>();
        json!({"tracks":self.tracks,"drives":drives})
    }
    fn start(&self) -> Child {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nu-studio-export")).arg("--together").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.as_mut().unwrap().write_all(format!("{}\n", self.order()).as_bytes()).unwrap();
        child
    }
    fn run(&self, until: impl Fn(&Value) -> bool, act: impl Fn(&mut Child)) -> (BTreeMap<u64, Value>, Value) {
        let mut child = self.start();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let (mut done, mut last, mut acted) = (BTreeMap::new(), Value::Null, false);
        for line in lines {
            last = serde_json::from_str(&line.unwrap()).unwrap();
            if last["done"].is_object() {
                done.insert(last["drive"].as_u64().unwrap(), last["done"].clone());
            }
            if !acted && until(&last) {
                acted = true;
                act(&mut child);
            }
        }
        child.wait().unwrap();
        (done, last)
    }
    fn full(&self) {
        let (done, last) = self.run(|_| false, |_| {});
        assert_eq!(last, json!({"drives":self.sticks.len()}));
        assert_eq!(done.len(), self.sticks.len());
        for answer in done.values() {
            assert_eq!(answer["done"], json!(true), "{answer}");
        }
        for place in &self.sticks {
            assert_eq!(self.songs(place), 6);
            assert!(ours(place).is_empty(), "{:?}", ours(place));
        }
    }
    fn songs(&self, place: &Path) -> usize {
        files(&place.join("Contents")).iter().filter(|path| self.tracks.iter().any(|track| fs::read(track["path"].as_str().unwrap()).unwrap() == fs::read(path).unwrap())).count()
    }
    fn recover(&self, place: &Path) -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nu-studio-export")).arg("--recover").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(json!({"destination":place,"record":self.root.join("record"),"permit":true}).to_string().as_bytes()).unwrap();
        serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
    }
}

fn files(root: &Path) -> Vec<PathBuf> {
    let (mut out, mut open) = (vec![], vec![root.to_path_buf()]);
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry.path().is_dir() { open.push(entry.path()) } else { out.push(entry.path()) }
        }
    }
    out
}

fn ours(place: &Path) -> Vec<PathBuf> {
    files(place).into_iter().filter(|path| path.components().any(|part| part.as_os_str().to_string_lossy().starts_with(".nu-crate"))).collect()
}

fn writing(line: &Value) -> bool {
    line["stage"] == "writing" && line["part"].as_f64().unwrap_or(0.0) > 0.0
}

#[test]
fn cancel_stops_all_and_each_drive_stays_whole() {
    let shop = Shop::new(3);
    let (done, last) = shop.run(writing, |child| drop(child.stdin.take()));
    assert_eq!((done.len(), last), (3, json!({"drives":3})));
    for (drive, answer) in &done {
        let place = &shop.sticks[*drive as usize];
        assert!(ours(place).is_empty(), "{:?}", ours(place));
        if answer["done"] == json!(true) {
            assert_eq!(shop.songs(place), 6);
        } else {
            assert_eq!(answer["canceled"], json!(true), "{answer}");
            assert!(files(place).is_empty(), "{:?}", files(place));
        }
    }
    assert!(done.values().any(|answer| answer["canceled"] == json!(true)));
    shop.full();
}

#[test]
fn a_cancel_in_the_middle_of_a_song_leaves_nothing() {
    let shop = Shop::new(2);
    let mut canceled = 0;
    for _ in 0..8 {
        let (done, _) = shop.run(writing, |child| drop(child.stdin.take()));
        for (drive, answer) in done {
            let place = &shop.sticks[drive as usize];
            assert!(ours(place).is_empty(), "{answer} {:?}", ours(place));
            canceled += usize::from(answer["canceled"] == json!(true) && files(place).is_empty());
        }
    }
    assert!(canceled > 3, "{canceled}");
    shop.full();
}

#[test]
fn a_crash_in_the_middle_leaves_drives_that_can_be_mended() {
    let shop = Shop::new(2);
    shop.run(writing, |child| child.kill().unwrap());
    for place in &shop.sticks {
        let answer = shop.recover(place);
        assert!(answer["error"].is_null(), "{answer}");
        assert!(ours(place).is_empty(), "{:?}", ours(place));
    }
    shop.full();
}

#[test]
fn nothing_to_do_and_bad_orders_are_told() {
    let mut shop = Shop::new(2);
    shop.full();
    let (done, _) = shop.run(|_| false, |_| {});
    assert!(done.values().all(|answer| answer["empty"] == json!(true) || answer["done"] == json!(true)), "{done:?}");
    let sticks = std::mem::take(&mut shop.sticks);
    let (done, last) = shop.run(|_| false, |_| {});
    assert!(done.is_empty() && last["error"].is_string(), "{last}");
    shop.sticks = vec![sticks[0].clone(), shop.root.join("not here")];
    let (done, _) = shop.run(|_| false, |_| {});
    assert_eq!((done[&0]["error"].is_null(), done[&1]["error"].is_string()), (true, true), "{done:?}");
}
