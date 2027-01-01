use super::files::{day, find, key, number, unique};
use super::look::{camelot, look, Ask};
use super::store::{rewrite, Added, FILE};
use super::twin::{plain, twins};
use crate::arrive::tests as sounds;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub struct Room(PathBuf);

impl Room {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nu-added-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
    fn at(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
    fn put(&self, name: &str, bytes: &[u8]) -> String {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn id3(frames: &[(&str, &str)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (name, text) in frames {
        let mut data = vec![3];
        data.extend(text.as_bytes());
        body.extend(name.as_bytes());
        body.extend((data.len() as u32).to_be_bytes());
        body.extend([0, 0]);
        body.extend(data);
    }
    let n = body.len() as u32;
    let mut out = b"ID3\x03\0\0".to_vec();
    out.extend([(n >> 21 & 127) as u8, (n >> 14 & 127) as u8, (n >> 7 & 127) as u8, (n & 127) as u8]);
    out.extend(body);
    out
}

fn aiff(seconds: u32, frames: &[(&str, &str)]) -> Vec<u8> {
    let count = seconds * 8000;
    let mut form = b"AIFF".to_vec();
    let mut chunk = |name: &[u8], data: Vec<u8>| {
        form.extend(name);
        form.extend((data.len() as u32).to_be_bytes());
        form.extend(&data);
        if data.len() % 2 == 1 {
            form.push(0);
        }
    };
    let mut comm = 1u16.to_be_bytes().to_vec();
    comm.extend(count.to_be_bytes());
    comm.extend(16u16.to_be_bytes());
    comm.extend([0x40, 0x0b, 0xfa, 0, 0, 0, 0, 0, 0, 0]);
    chunk(b"COMM", comm);
    if !frames.is_empty() {
        chunk(b"ID3 ", id3(frames));
    }
    let mut sound = vec![0; 8];
    sound.resize(8 + count as usize * 2, 0);
    chunk(b"SSND", sound);
    let mut out = b"FORM".to_vec();
    out.extend((form.len() as u32).to_be_bytes());
    out.extend(form);
    out
}

fn wav(seconds: u32) -> Vec<u8> {
    let bytes = seconds * 16000;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    out.extend(8000u32.to_le_bytes());
    out.extend(16000u32.to_le_bytes());
    out.extend([2, 0, 16, 0]);
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.resize(out.len() + bytes as usize, 0);
    out
}

fn ask(all: &mut Added, request: Value) -> Value {
    let reply: Value = serde_json::from_slice(all.ask(&serde_json::to_vec(&request).unwrap())).unwrap();
    assert!(reply.get("error").is_none(), "{reply}");
    reply["ok"].clone()
}

fn refused(all: &mut Added, request: Value) -> String {
    let reply: Value = serde_json::from_slice(all.ask(&serde_json::to_vec(&request).unwrap())).unwrap();
    reply["error"].as_str().unwrap_or("").to_owned()
}

fn song(id: &str, uuid: &str, path: &str) -> Value {
    json!({"song": {"id": id, "uuid": uuid, "path": path, "title": "One", "artist": "A", "album": "", "genre": "UKG", "key": "8A", "bpm": 0.0, "first": 0.0,
        "duration": 200.0, "rating": 0, "color": 0, "released": "2026-05-01", "comment": "", "label": "L"}, "facts": {"a": "2026-12-24", "e": 2026}, "extra": {"albumArtist": "B", "kind": "AIFF"}})
}

fn found(files: Vec<String>, songs: Value) -> Value {
    look(&serde_json::from_value::<Ask>(json!({"files": files, "songs": songs})).unwrap())
}

#[test]
fn a_tagged_file_arrives_with_everything_in_it() {
    let room = Room::new("tags");
    let path = room.put("Some file.aiff", &aiff(3, &[("TIT2", "Night Ride"), ("TPE1", "Someone"), ("TALB", "Rides"), ("TCON", "Techno"), ("TBPM", "132"), ("TKEY", "Am"), ("TPUB", "Label"), ("TDRL", "2026-05-01"), ("TRCK", "4/9")]));
    let got = found(vec![path.clone()], json!([]));
    let item = &got["items"][0];
    let song = &item["song"];
    assert_eq!((&item["state"], &item["kind"]), (&json!("new"), &json!("AIFF")));
    for (field, wanted) in [("title", json!("Night Ride")), ("artist", json!("Someone")), ("album", json!("Rides")), ("genre", json!("Techno")), ("bpm", json!(132.0)),
        ("key", json!("8A")), ("label", json!("Label")), ("released", json!("2026-05-01")), ("path", json!(path)), ("duration", json!(3.0)), ("anlz", json!(""))] {
        assert_eq!(song[field], wanted, "{field}");
    }
    assert_eq!((&item["facts"]["n"], &item["facts"]["r"], &item["facts"]["t"]), (&json!(4), &json!(8000), &json!(16)));
    assert_eq!(item["facts"]["a"], json!(day(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64)));
    assert_eq!(song["uuid"].as_str().unwrap().len(), 36);
}

#[test]
fn no_title_gives_the_file_name_and_a_rating_is_read_from_the_tags() {
    let room = Room::new("bare");
    let got = found(vec![room.put("Zoë – 01 Næt.wav", &wav(2)), room.put("star.aiff", &aiff(2, &[("TIT2", "Star")]))], json!([]));
    assert_eq!(got["items"][0]["song"]["title"], "Zoë – 01 Næt");
    assert_eq!(got["items"][0]["song"]["artist"], "");
    assert_eq!(got["items"][1]["song"]["rating"], 0);
    let low = crate::tagfile::Tags { rating: 1, seconds: 2.0, ..Default::default() };
    let rating = super::look::dress("/low.mp3", &low, "1", "u", "2026-01-01").0["rating"].clone();
    assert_eq!(rating, 1);
}

#[test]
fn folders_lists_and_other_files() {
    let room = Room::new("folder");
    for name in ["Set/10 c.wav", "Set/2 b.wav", "Set/1 a.wav", "Set/Inner/4 d.wav"] {
        room.put(name, &wav(2));
    }
    room.put("Set/cover.jpg", b"x");
    room.put("Set/.hidden.wav", b"x");
    room.put("Set/talk.ogg", b"x");
    room.put("Empty/readme.txt", b"x");
    let list = room.put("Friday.m3u8", format!("#EXTM3U\n#EXTINF:1,x\nSet/2 b.wav\r\nfile://{}\nSet/gone.wav\n", room.at("Set/1 a.wav").replace(' ', "%20")).as_bytes());
    let other = room.put("notes.txt", b"x");
    let got = found(vec![room.at("Set"), room.at("Empty"), list, other], json!([]));
    let names: Vec<&str> = got["items"].as_array().unwrap().iter().map(|i| i["song"]["title"].as_str().unwrap()).collect();
    assert_eq!(names, ["1 a", "2 b", "10 c", "4 d"]);
    assert_eq!(got["groups"], json!([{"name": "Set", "list": false, "items": [0, 1, 2, 3]}, {"name": "Friday", "list": true, "items": [1, 0]}]));
    let bad: Vec<(&str, &str)> = got["refused"].as_array().unwrap().iter().map(|r| (r["name"].as_str().unwrap(), r["why"].as_str().unwrap())).collect();
    assert_eq!(bad, [("talk.ogg", "kind"), ("gone.wav", "missing"), ("notes.txt", "kind")]);
}

#[test]
fn a_known_file_is_found_and_a_known_recording_is_told() {
    let room = Room::new("known");
    let tags = [("TIT2", "Café"), ("TPE1", "Someone")];
    let here = room.put("a.aiff", &aiff(3, &tags));
    let copy = room.put("b/a copy.aiff", &aiff(3, &tags));
    let long = room.put("c.aiff", &aiff(9, &tags));
    let songs = json!([["5", here, "CAFE\u{301}", "someone", 3.0], ["6", "/gone/x.mp3", "x", "y", 5.0]]);
    let got = found(vec![here.clone(), copy.clone(), copy.clone(), long], songs);
    let items = got["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!((&items[0]["state"], &items[0]["id"]), (&json!("here"), &json!("5")));
    assert_eq!((&items[1]["state"], &items[1]["id"], &items[1]["theirs"]), (&json!("like"), &json!("5"), &json!("AIFF")));
    assert_eq!(items[2]["state"], "new");
    let again = found(vec![room.put("x.wav", &wav(3)), room.put("d/x.aiff", &aiff(3, &[]))], json!([]));
    assert_eq!((&again["items"][0]["state"], &again["items"][0]["of"], &again["items"][0]["theirs"]), (&json!("like"), &json!(1), &json!("AIFF")));
    assert_eq!(again["items"][1]["state"], "new");
}

#[test]
fn case_variants_need_a_matching_file() {
    let room = Room::new("case");
    let upper = room.put("SET.wav", &wav(2));
    let lower = room.at("set.wav");
    let separate = !Path::new(&lower).exists();
    if separate {
        room.put("set.wav", &wav(5));
    }
    let both = found(vec![upper.clone(), lower.clone()], json!([]));
    assert_eq!(both["items"].as_array().unwrap().len(), if separate { 2 } else { 1 });
    let known = json!([["1", upper, "", "", 2.0], ["2", lower, "", "", 5.0]]);
    assert_eq!(found(vec![upper.clone()], known)["items"][0]["id"], "1");
    let one = found(vec![lower], json!([["1", upper, "", "", 2.0]]));
    assert_eq!(one["items"][0]["state"], if separate { "new" } else { "here" });
}

#[test]
fn broken_files_say_why() {
    let room = Room::new("broken");
    let got = found(vec![room.put("a.aiff", b"nothing here at all"), room.put("b.mp3", b""), room.at("c.wav")], json!([]));
    assert_eq!(got["items"], json!([]));
    assert_eq!(got["refused"].as_array().unwrap().len(), 3);
}

#[test]
fn numbers_names_and_keys() {
    assert!((0..2000).all(|_| {
        let n: u32 = number(|_| false).parse().unwrap();
        (100_000..1 << 28).contains(&n)
    }));
    let id = unique();
    assert_eq!((id.len(), &id[14..15]), (36, "4"));
    assert_eq!(key("/A/É.aiff"), key("/a/E\u{301}.AIFF"));
    assert_eq!(["Am", "8A", "C", "1m", "Gbmaj", "odd", ""].map(camelot), ["8A", "8A", "8B", "8A", "2B", "odd", ""]);
    assert!(find(&[]).paths.is_empty());
}

#[test]
fn songs_stay_until_rekordbox_has_them() {
    let room = Room::new("stay");
    let mut all = Added::open(Some(room.0.clone()), true);
    let step = ask(&mut all, json!({"do": "drop", "songs": [song("10", "u10", "/a.aiff"), song("11", "u11", "/b.aiff")]}));
    assert!(step.as_u64().unwrap() > 1_700_000_000);
    let mut all = Added::open(Some(room.0.clone()), true);
    let place = |all: &mut Added, more: Value| {
        let mut request = json!({"do": "place", "fresh": true});
        request.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let got = ask(all, request);
        (got["songs"].as_array().unwrap().iter().map(|s| s["song"]["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), got)
    };
    assert_eq!(place(&mut all, json!({})).0, ["10", "11"]);
    ask(&mut all, json!({"do": "sent", "songs": ["10"], "lists": []}));
    assert_eq!(ask(&mut all, json!({"do": "plan", "songs": true}))["left"], 1);
    assert_eq!(place(&mut all, json!({"known": {"10": "u10"}})).0, ["11"]);
    ask(&mut all, json!({"do": "restored"}));
    assert_eq!(place(&mut all, json!({"known": {"10": "u10"}})).0, ["11"]);
    assert_eq!(place(&mut all, json!({})).0, ["10", "11"]);
    let (_, got) = place(&mut all, json!({"paths": {"10": ["77", "u77"]}}));
    assert_eq!(got["moves"][0]["to"], "77");
    assert_eq!(got["songs"].as_array().unwrap().len(), 1);
    ask(&mut all, json!({"do": "moved", "from": "10", "to": "77"}));
    assert_eq!(place(&mut all, json!({})).0, ["11"]);
    let (shown, got) = place(&mut all, json!({"known": {"11": "other"}}));
    assert!(shown.is_empty());
    let to = got["moves"][0]["to"].as_str().unwrap().to_owned();
    assert_eq!((got["moves"][0]["own"].as_bool(), to != "11"), (Some(true), true));
    let (_, twice) = place(&mut all, json!({"known": {"11": "other"}}));
    assert_eq!(twice["moves"][0]["to"], json!(to));
    ask(&mut all, json!({"do": "moved", "from": "11", "to": to, "own": true}));
    assert_eq!(place(&mut all, json!({"known": {"11": "other"}})).0, [to]);
}

#[test]
fn places_in_lists_follow_and_settle() {
    let room = Room::new("puts");
    let mut all = Added::open(Some(room.0.clone()), true);
    let ids = json!(["a", "b", "c", "a"]);
    let (one, two) = (room.0.join("a.aiff"), room.0.join("b.aiff"));
    std::fs::write(&one, "x").unwrap();
    std::fs::write(&two, "x").unwrap();
    ask(&mut all, json!({"do": "drop", "songs": [song("10", "u10", one.to_str().unwrap()), song("11", "u11", two.to_str().unwrap())], "puts": [{"list": "p", "ids": ids, "at": 1, "tracks": ["10", "a", "11"]}]}));
    let place = |all: &mut Added, ids: Value, fresh: bool| ask(all, json!({"do": "place", "fresh": fresh, "lists": {"p": ids}}))["lists"]["p"].clone();
    assert_eq!(place(&mut all, ids.clone(), true), json!(["a", "10", "a", "11", "b", "c", "a"]));
    assert_eq!(place(&mut all, json!(["x", "a", "b", "c", "a"]), true), json!(["x", "a", "10", "a", "11", "b", "c", "a"]));
    assert_eq!(place(&mut all, json!(["z"]), false), json!(["z", "10", "a", "11"]));
    let plan = ask(&mut all, json!({"do": "plan", "puts": true, "lists": {"p": ids}}));
    assert_eq!(plan["lists"][0]["now"], json!(["a", "a", "b", "c", "a"]));
    ask(&mut all, json!({"do": "scans", "found": [{"id": "10", "bpm": 128.0, "first": 0.25, "anlz": "/x/ANLZ0000.DAT"}, {"id": "11", "failed": true}]}));
    let plan = ask(&mut all, json!({"do": "plan", "songs": true, "puts": true, "lists": {"p": ids}, "hidden": ["11"]}));
    assert_eq!((plan["lists"][0]["now"].clone(), plan["songs"][0]["song"]["bpm"].clone(), plan["left"].clone()), (json!(["a", "10", "a", "b", "c", "a"]), json!(128.0), json!(0)));
    for (sure, doubt) in [(json!(false), json!(128.0)), (json!(true), Value::Null), (Value::Null, Value::Null)] {
        ask(&mut all, json!({"do": "scans", "found": [{"id": "10", "bpm": 128.0, "first": 0.25, "sure": sure, "anlz": "/x/ANLZ0000.DAT"}]}));
        assert_eq!(ask(&mut all, json!({"do": "state"}))["songs"][0]["doubt"], doubt);
    }
    std::fs::remove_file(&one).unwrap();
    let plan = ask(&mut all, json!({"do": "plan", "songs": true, "puts": true, "lists": {"p": ids}}));
    assert_eq!((plan["lost"].clone(), plan["songs"][0]["song"]["id"].clone(), plan["lists"][0]["now"].clone()), (json!(1), json!("11"), json!(["a", "a", "11", "b", "c", "a"])));
    ask(&mut all, json!({"do": "sent", "songs": ["10", "11"], "lists": ["p"]}));
    let now = json!(["a", "10", "a", "11", "b", "c", "a"]);
    assert_eq!(place(&mut all, now.clone(), true), Value::Null);
    ask(&mut all, json!({"do": "restored"}));
    assert_eq!(place(&mut all, now, true), Value::Null);
    assert_eq!(place(&mut all, ids.clone(), true), json!(["a", "10", "a", "11", "b", "c", "a"]));
}

#[test]
fn undo_takes_everything_of_one_drop_back() {
    let room = Room::new("undo");
    std::fs::create_dir_all(room.0.join("added").join("0".repeat(36))).unwrap();
    let mut all = Added::open(Some(room.0.clone()), true);
    let first = ask(&mut all, json!({"do": "drop", "songs": [song("10", "u10", "/a.aiff")], "own": [{"list": "mine", "tracks": ["10", "a"]}], "made": ["new"]}));
    let second = ask(&mut all, json!({"do": "drop", "songs": [song("11", "u11", "/b.aiff")], "puts": [{"list": "p", "ids": ["a"], "at": 9, "tracks": ["11", "a", "10"]}]}));
    assert!(second.as_u64() > first.as_u64());
    let mut all = Added::open(Some(room.0.clone()), true);
    assert_eq!(ask(&mut all, json!({"do": "step"}))["id"], second);
    let back = ask(&mut all, json!({"do": "undo"}));
    assert_eq!((&back["songs"], &back["lists"]), (&json!(["11"]), &json!({"p": ["10", "a", "11"]})));
    assert!(!room.0.join("added").join("0".repeat(36)).exists());
    ask(&mut all, json!({"do": "sent", "songs": ["10"]}));
    assert!(refused(&mut all, json!({"do": "undo", "step": first})).contains("Rekordbox already has these tracks"));
    ask(&mut all, json!({"do": "restored"}));
    let back = ask(&mut all, json!({"do": "undo", "own": ["mine", "new"]}));
    assert_eq!((&back["songs"], &back["made"], &back["own"][0]["tracks"]), (&json!(["10"]), &json!(["new"]), &json!(["10", "a"])));
    assert_eq!(ask(&mut all, json!({"do": "undo"}))["done"], false);
}

#[test]
fn a_damaged_or_newer_file_is_never_lost() {
    let room = Room::new("damage");
    room.put(FILE, b"{\"version\":1,\"songs\":[{\"song\":");
    let mut all = Added::open(Some(room.0.clone()), true);
    assert!(ask(&mut all, json!({"do": "state"}))["note"].as_str().unwrap().contains("was damaged"));
    assert_eq!(std::fs::read_dir(&room.0).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("damaged")).count(), 1);
    ask(&mut all, json!({"do": "drop", "songs": [song("10", "u10", "/a.aiff")]}));
    room.put(FILE, b"{\"version\":2,\"songs\":[]}");
    let mut all = Added::open(Some(room.0.clone()), true);
    assert_eq!(refused(&mut all, json!({"do": "drop", "songs": [song("12", "u12", "/a.aiff")]})), "A newer NU CRATE saved the list of added tracks. Update NU CRATE to change it.");
    assert_eq!(std::fs::read(room.0.join(FILE)).unwrap(), b"{\"version\":2,\"songs\":[]}");
    let mut quiet = Added::open(None, true);
    ask(&mut quiet, json!({"do": "drop", "songs": [song("10", "u10", "/a.aiff")]}));
    assert_eq!(ask(&mut quiet, json!({"do": "place", "fresh": true}))["songs"].as_array().unwrap().len(), 1);
}

#[test]
fn every_file_follows_a_new_number() {
    let room = Room::new("rewrite");
    room.put("playlists.json", br#"[{"id":"x","name":"123456 mix","ids":["123456","1234567","123456"]}]"#);
    room.put("covers/covers.json", br#"{"uuid-a":{"track":"123456"}}"#);
    room.put("plays.log", b"1700000000 123456\n1700000001 1234567\n1700000002 123456\n");
    room.put("changes.json", br#"[{"original":{"id":"123456"}}]"#);
    let pairs = vec![("123456".to_owned(), "77".to_owned()), ("uuid-a".to_owned(), "uuid-b".to_owned())];
    assert_eq!(rewrite(&room.0, &pairs).unwrap(), 3);
    let read = |name: &str| std::fs::read_to_string(room.0.join(name)).unwrap();
    assert_eq!(read("playlists.json"), r#"[{"id":"x","name":"123456 mix","ids":["77","1234567","77"]}]"#);
    assert_eq!(read("covers/covers.json"), r#"{"uuid-b":{"track":"77"}}"#);
    assert_eq!(read("plays.log"), "1700000000 77\n1700000001 1234567\n1700000002 77\n");
    assert!(read("changes.json").contains("\"123456\""));
    assert_eq!(rewrite(&room.0, &pairs).unwrap(), 0);
    assert!(Path::new(&room.at("plays.log")).exists());
}

#[test]
fn a_batch_grows_one_step_and_is_undone_at_once() {
    let mut all = Added::open(None, true);
    let first = ask(&mut all, json!({"do": "drop", "songs": [song("1", "a", "/a.aiff"), song("2", "b", "/b.aiff")], "made": ["L"], "own": [{"list": "L", "tracks": ["1", "2"]}], "into": 0}));
    let again = ask(&mut all, json!({"do": "drop", "songs": [song("2", "b", "/b.aiff"), song("3", "c", "/c.aiff")], "own": [{"list": "L", "tracks": ["3"]}], "into": first}));
    assert_eq!(first, again);
    let late = ask(&mut all, json!({"do": "drop", "songs": [song("3", "c", "/c.aiff")], "into": 0}));
    assert_eq!(first, late);
    assert!(!refused(&mut all, json!({"do": "drop", "songs": [song("3", "c", "/c.aiff")]})).is_empty());
    let back = ask(&mut all, json!({"do": "undo", "step": first, "own": ["L"]}));
    assert_eq!(back["songs"], json!(["1", "2", "3"]));
    assert_eq!(back["own"].as_array().unwrap().len(), 2);
    assert!(ask(&mut all, json!({"do": "state"}))["songs"].as_array().unwrap().is_empty());
}

#[test]
fn a_converted_copy_is_the_same_song() {
    let room = Room::new("twin");
    let (sound, other) = (sounds::song(3, 30.0), sounds::song(4, 30.0));
    let at = |name: &str, frames: &[[f32; 2]]| {
        let path = room.at(name);
        sounds::wav(Path::new(&path), frames);
        path
    };
    let mine = at("IMPORT/One x Two [OWN EDIT].wav", &sound);
    let converted = at("IMPORT/One x Two [OWN EDIT] [5d3c91a0].wav", &sound);
    let namesake = at("Else/One x Two [OWN EDIT].wav", &other);
    let late = at("IMPORT/Late.wav", &[vec![[0.0; 2]; 4410], sound[..sound.len() - 4410].to_vec()].concat());
    let ask = |theirs: Value| twins(&serde_json::from_value(json!({"mine": [["9", "", mine, "One x Two [OWN EDIT]", 30.0]], "theirs": theirs})).unwrap());
    let right = json!(["5", "u5", converted, "One x Two [OWN EDIT]", 30.0]);
    assert_eq!(ask(json!([["4", "u4", namesake, "One x Two [OWN EDIT]", 30.0], right])), [("9".into(), "5".into(), "u5".into())]);
    assert_eq!(ask(json!([["5", "u5", converted, "Another name", 31.0]])).len(), 1);
    assert!(ask(json!([["5", "u5", converted, "One x Two [OWN EDIT]", 34.0]])).is_empty());
    assert!(ask(json!([["6", "u6", late, "One x Two [OWN EDIT]", 30.0]])).is_empty());
    assert!(ask(json!([["7", "u7", room.at("gone.wav"), "One x Two [OWN EDIT]", 30.0]])).is_empty());
    assert!(ask(json!([["8", "u8", mine, "One x Two [OWN EDIT]", 30.0]])).is_empty());
}

#[test]
fn only_a_copy_mark_leaves_a_name() {
    for (path, name) in [("/a/One [OWN EDIT] [5d3c91a0].aiff", "one [own edit]"), ("/a/One (2).aiff", "one"), ("/a/One (2) [0a1b2c3d].wav", "one"), ("/a/One (Dub Mix).aiff", "one (dub mix)"), ("/a/[5d3c91a0].aiff", "[5d3c91a0]"), ("/a/One [2024].aiff", "one [2024]")] {
        assert_eq!(plain(path), name);
    }
}

#[test]
fn tracks_of_several_publishes_wait_again() {
    let room = Room::new("turns");
    let mut all = Added::open(Some(room.0.clone()), true);
    let mut cuts = crate::removal::Removals::open(Some(room.0.clone()), true);
    let mut cut = |ask: Value| assert!(serde_json::from_slice::<Value>(cuts.ask(ask.to_string().as_bytes())).unwrap().get("ok").is_some());
    let place = |all: &mut Added, known: Value, ids: &[&str]| {
        let got = ask(all, json!({"do": "place", "fresh": true, "known": known, "lists": {"p": ids}}));
        (got["songs"].as_array().unwrap().iter().map(|s| s["song"]["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), got["lists"]["p"].clone())
    };
    let anlz = room.put("kept/ANLZ0000.DAT", b"x");
    ask(&mut all, json!({"do": "drop", "songs": [song("10", "u10", "/a.aiff"), song("11", "u11", "/b.aiff")], "puts": [{"list": "p", "ids": ["a", "b"], "at": 1, "tracks": ["10", "11"]}]}));
    ask(&mut all, json!({"do": "scans", "found": [{"id": "10", "bpm": 128.0, "first": 0.25, "anlz": anlz}, {"id": "11", "bpm": 128.0, "first": 0.25, "anlz": room.at("gone.DAT")}]}));
    ask(&mut all, json!({"do": "sent", "songs": ["10", "11"], "lists": ["p"], "turn": crate::turns::tests::begin(&room.0, 10)}));
    let one = json!({"10": "u10", "11": "u11"});
    assert_eq!(place(&mut all, one.clone(), &["a", "10", "11", "b"]), (vec![], Value::Null));
    ask(&mut all, json!({"do": "drop", "songs": [song("12", "u12", "/c.aiff")], "puts": [{"list": "p", "ids": ["a", "10", "11", "b"], "at": 4, "tracks": ["12"]}]}));
    cut(json!({"do": "cut", "list": "p", "spots": [2], "ids": ["a", "10", "11", "b"]}));
    let turn = crate::turns::tests::begin(&room.0, 20);
    cut(json!({"do": "sent", "songs": [], "lists": ["p"], "turn": turn}));
    ask(&mut all, json!({"do": "sent", "songs": ["12"], "lists": ["p"], "turn": turn}));
    let two = json!({"10": "u10", "11": "u11", "12": "u12"});
    let later = ["a", "10", "b", "12"];
    assert_eq!(place(&mut all, two.clone(), &later), (vec![], Value::Null));
    cut(json!({"do": "place", "fresh": true, "known": two, "lists": {"p": later}}));
    let ways = crate::turns::tests::back(&room.0, 5, 30);
    ask(&mut all, ways.clone());
    let mut all = Added::open(Some(room.0.clone()), true);
    ask(&mut all, ways);
    assert_eq!(place(&mut all, json!({}), &["a", "b"]), (vec!["10".to_owned(), "11".into(), "12".into()], json!(["a", "10", "b", "12"])));
    let state = ask(&mut all, json!({"do": "state"}));
    assert_eq!((state["songs"][0]["scan"].clone(), state["songs"][1]["scan"].clone()), (json!("done"), json!("waiting")));
    ask(&mut all, crate::turns::tests::back(&room.0, 15, 40));
    assert_eq!(place(&mut all, one, &["a", "10", "11", "b"]).0, ["12"]);
    ask(&mut all, crate::turns::tests::back(&room.0, 29, 50));
    assert_eq!(place(&mut all, two, &later), (vec![], Value::Null));
}

#[test]
fn a_track_removed_after_its_publish_does_not_come_back() {
    let room = Room::new("left");
    let mut all = Added::open(Some(room.0.clone()), true);
    ask(&mut all, json!({"do": "drop", "songs": [song("10", "u10", "/a.aiff"), song("11", "u11", "/b.aiff"), song("12", "u12", "/c.aiff")]}));
    ask(&mut all, json!({"do": "sent", "songs": ["10", "11", "12"], "turn": crate::turns::tests::begin(&room.0, 10)}));
    let gone = |id: &str| json!({"id": id, "uuid": format!("u{id}"), "path": "/x"});
    ask(&mut all, json!({"do": "place", "fresh": true, "known": {"10": "u10", "11": "u11", "12": "u12"}}));
    let turn = crate::turns::tests::begin(&room.0, 20);
    room.put(&format!("published/{turn}-removed.json"), json!([[gone("10")], []]).to_string().as_bytes());
    room.put("removed.json", json!({"version": 1, "songs": [gone("11")], "cuts": [], "steps": []}).to_string().as_bytes());
    ask(&mut all, json!({"do": "place", "fresh": true, "known": {"11": "u11", "12": "u12"}}));
    ask(&mut all, crate::turns::tests::back(&room.0, 5, 30));
    let ids: Vec<Value> = ask(&mut all, json!({"do": "state"}))["songs"].as_array().unwrap().iter().map(|s| s["id"].clone()).collect();
    assert_eq!(ids, [json!("12")]);
    assert_eq!(rewrite(&room.0, &[("12".into(), "99".into())]).unwrap(), 0);
    let text = |turn: &str| std::fs::read_to_string(room.0.join(format!("published/{turn}-added.json"))).unwrap();
    assert!(text("10000").contains("\"99\"") && !text("10000").contains("\"12\""));
}
