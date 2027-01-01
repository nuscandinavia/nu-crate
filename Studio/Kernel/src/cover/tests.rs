use super::super::{front, write, Fault};
use crate::tagfile::swap::stamp;
use super::*;
use std::path::PathBuf;

struct Room(PathBuf);
impl Room {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("nu-cover-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Room(path)
    }
    fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, data).unwrap();
        path
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn picture(kind: u8, fill: u8, n: usize) -> Vec<u8> {
    let mut out = vec![0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 1, 0xff, kind, 0, 17, 8, 2, 0, 3, 0, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xda, 0, 2];
    out.extend(vec![fill; n]);
    out.extend([0xff, 0xd9]);
    out
}
fn safe(n: usize) -> [u8; 4] {
    [(n >> 21 & 127) as u8, (n >> 14 & 127) as u8, (n >> 7 & 127) as u8, (n & 127) as u8]
}
fn frame(v: u8, id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    match v {
        2 => out.extend(&(body.len() as u32).to_be_bytes()[1..]),
        3 => out.extend((body.len() as u32).to_be_bytes()),
        _ => out.extend(safe(body.len())),
    }
    if v > 2 {
        out.extend([0, 0]);
    }
    out.extend(body);
    out
}
fn art(v: u8, kind: u8, data: &[u8]) -> Vec<u8> {
    let mut body = vec![0];
    body.extend(if v == 2 { &b"JPG"[..] } else { &b"image/jpeg\0"[..] });
    body.extend([kind, b'x', 0]);
    body.extend(data);
    frame(v, if v == 2 { b"PIC" } else { b"APIC" }, &body)
}
fn tag(v: u8, frames: &[u8], pad: usize) -> Vec<u8> {
    let mut out = vec![b'I', b'D', b'3', v, 0, 0];
    out.extend(safe(frames.len() + pad));
    out.extend(frames);
    out.extend(vec![0; pad]);
    out
}
fn chunk(id: &[u8], data: &[u8], little: bool) -> Vec<u8> {
    let n = data.len() as u32;
    let mut out = id.to_vec();
    out.extend(if little { n.to_le_bytes() } else { n.to_be_bytes() });
    out.extend(data);
    if n % 2 == 1 {
        out.push(0);
    }
    out
}
fn iff(parts: &[Vec<u8>], little: bool) -> Vec<u8> {
    let body: Vec<u8> = parts.concat();
    let n = body.len() as u32 + 4;
    let mut out = if little { b"RIFF".to_vec() } else { b"FORM".to_vec() };
    out.extend(if little { n.to_le_bytes() } else { n.to_be_bytes() });
    out.extend(if little { b"WAVE" } else { b"AIFF" });
    out.extend(body);
    out
}
fn flac(blocks: &[(u8, Vec<u8>)], sound: &[u8]) -> Vec<u8> {
    let mut out = b"fLaC".to_vec();
    for (n, (kind, body)) in blocks.iter().enumerate() {
        let mut top = (body.len() as u32).to_be_bytes();
        top[0] = kind | if n + 1 == blocks.len() { 0x80 } else { 0 };
        out.extend(top);
        out.extend(body);
    }
    out.extend(sound);
    out
}
fn sound() -> Vec<u8> {
    (0..70_001u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect()
}
fn words(v: u8) -> Vec<u8> {
    let long = v > 2;
    [frame(v, if long { b"TIT2" } else { b"TT2" }, b"\0Song"), frame(v, if long { b"PRIV" } else { b"UFI" }, &[7; 300])].concat()
}

#[test]
fn every_kind_of_file_takes_the_cover_and_gives_the_old_one_back() {
    let room = Room::new("kinds");
    let (old, new) = (picture(0xc2, 3, 900), picture(0xc0, 9, 5001));
    let mut flat = 3u32.to_be_bytes().to_vec();
    flat.extend(10u32.to_be_bytes());
    flat.extend(b"image/jpeg");
    flat.extend([0; 20]);
    flat.extend((old.len() as u32).to_be_bytes());
    flat.extend(&old);
    let mut mp3 = vec![0xff, 0xfb, 0x90, 0x64];
    mp3.extend(sound());
    let mut files = vec![];
    for v in 2..=4 {
        let tagged = tag(v, &[words(v), art(v, 3, &old), art(v, 4, &picture(0xc0, 1, 50))].concat(), 0);
        for little in [false, true] {
            let id: &[u8] = if little { b"id3 " } else { b"ID3 " };
            let parts = [chunk(b"COMM", &[1; 18], little), chunk(b"SSND", &sound(), little)];
            files.push((format!("last-{v}-{little}"), iff(&[&parts[..], &[chunk(id, &tagged, little)]].concat(), little), true));
            files.push((format!("first-{v}-{little}"), iff(&[&[chunk(id, &tagged, little)], &parts[..]].concat(), little), true));
        }
        files.push((format!("mp3-{v}"), [tagged.clone(), mp3.clone()].concat(), true));
        files.push((format!("mp3-pad-{v}"), [tag(v, &[words(v), art(v, 3, &old)].concat(), 9000), mp3.clone()].concat(), false));
    }
    for little in [false, true] {
        files.push((format!("bare-{little}"), iff(&[chunk(b"COMM", &[1; 18], little), chunk(b"SSND", &sound(), little)], little), true));
    }
    files.push(("mp3-bare".into(), mp3.clone(), true));
    files.push(("flac".into(), flac(&[(0, vec![5; 34]), (4, vec![6; 80]), (6, flat), (1, vec![0; 400])], &sound()), false));
    files.push(("flac-bare".into(), flac(&[(0, vec![5; 34])], &sound()), true));
    for (name, data, exact) in &files {
        let path = room.file(name, data);
        let had = front(&path).unwrap();
        assert_eq!(had.is_some(), !name.contains("bare"), "{name}");
        write(&path, Some(&new)).unwrap_or_else(|e| panic!("{name} {e:?}"));
        assert_eq!(front(&path).unwrap().as_ref(), Some(&new), "{name}");
        assert_eq!(crate::art::embedded(&path).as_ref(), Some(&new), "{name}");
        let after = fs::read(&path).unwrap();
        let heard = sound();
        assert!(after.windows(heard.len()).any(|w| w == heard), "{name}");
        if !name.contains("bare") && !name.contains("flac") {
            assert!(after.windows(300).any(|w| w == [7; 300]) && after.windows(4).any(|w| w == b"Song"), "{name}");
        }
        if name.contains("pad") {
            assert_eq!(after.len(), data.len(), "{name}");
        }
        write(&path, had.as_deref()).unwrap();
        assert_eq!(front(&path).unwrap(), had, "{name}");
        if *exact && !name.contains("-2") && had.is_none() {
            assert_eq!(&fs::read(&path).unwrap(), data, "{name}");
        }
        assert_eq!(fs::read_dir(&room.0).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".nu")).count(), 0);
    }
}

#[test]
fn a_file_that_cannot_be_read_stays_as_it_is() {
    let room = Room::new("bad");
    let new = picture(0xc0, 9, 50);
    let cut = iff(&[chunk(b"SSND", &sound(), false)], false);
    let odd = tag(4, &[words(4), b"!!!!".to_vec(), vec![1; 40]].concat(), 0);
    let mut mp3 = odd.clone();
    mp3.extend([0xff, 0xfb, 0x90, 0x64]);
    mp3.extend(sound());
    for (name, data, fault) in [
        ("cut", [&cut[..200], &[0; 0]].concat(), Fault::Tag),
        ("odd", iff(&[chunk(b"SSND", &sound(), false), chunk(b"ID3 ", &odd, false)], false), Fault::Tag),
        ("mp3", mp3, Fault::Tag),
        ("m4a", [&[0, 0, 0, 24][..], b"ftypM4A isom", &[0; 400]].concat(), Fault::Kind),
        ("text", vec![b'a'; 100], Fault::Kind),
        ("short", vec![1; 5], Fault::Tag),
    ] {
        let path = room.file(name, &data);
        assert_eq!(write(&path, Some(&new)).unwrap_err(), fault, "{name}");
        assert_eq!(fs::read(&path).unwrap(), data, "{name}");
    }
    assert_eq!(write(&room.0.join("gone"), Some(&new)).unwrap_err(), Fault::Missing);
    let path = room.file("locked", &cut);
    let mut mode = fs::metadata(&path).unwrap().permissions();
    mode.set_readonly(true);
    fs::set_permissions(&path, mode).unwrap();
    assert_eq!(write(&path, Some(&new)).unwrap_err(), Fault::Denied);
    assert_eq!(write(&path, Some(b"no picture")).unwrap_err(), Fault::Image);
    assert_eq!(fs::read_dir(&room.0).unwrap().count(), 7);
}

#[test]
fn unsynchronized_tags_and_old_size_mistakes() {
    let room = Room::new("sync");
    let (old, new) = (picture(0xc2, 0xff, 300), picture(0xc0, 9, 3000));
    let stuff = |b: &[u8]| b.iter().flat_map(|&b| if b == 0xff { vec![0xff, 0] } else { vec![b] }).collect::<Vec<u8>>();
    let sounds = chunk(b"SSND", &sound(), false);
    let mut third = tag(3, &stuff(&[words(3), art(3, 3, &old)].concat()), 0);
    third[5] = 0x80;
    let mut fourth = [words(4), frame(4, b"APIC", &stuff(&art(4, 3, &old)[10..]))].concat();
    fourth = tag(4, &fourth, 0);
    fourth[5] = 0x80;
    let wrong = [frame(3, b"PRIV", &[7; 300]), art(3, 3, &old)].concat();
    for (name, tag, reads) in [("third", third, true), ("fourth", fourth, true), ("wrong", tag(4, &wrong, 0), true)] {
        let path = room.file(name, &iff(&[sounds.clone(), chunk(b"ID3 ", &tag, false)], false));
        assert_eq!(front(&path).unwrap().is_some(), reads, "{name}");
        write(&path, Some(&new)).unwrap();
        assert_eq!(crate::art::embedded(&path), Some(new.clone()), "{name}");
        assert!(fs::read(&path).unwrap().windows(300).any(|w| w == [7; 300]), "{name}");
        write(&path, Some(&old)).unwrap();
        assert_eq!(crate::art::embedded(&path), Some(old.clone()), "{name}");
    }
}

#[test]
fn the_file_keeps_its_dates_marks_and_rights() {
    use std::os::unix::fs::PermissionsExt;
    let room = Room::new("marks");
    let path = room.file("a.aiff", &iff(&[chunk(b"SSND", &sound(), false)], false));
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    assert!(std::process::Command::new("/usr/bin/xattr").args(["-w", "com.apple.metadata:test", "kept"]).arg(&path).status().unwrap().success());
    let old = fs::File::options().write(true).open(&path).unwrap();
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(90_000);
    old.set_modified(past).unwrap();
    let born = fs::metadata(&path).unwrap().created().unwrap();
    let (a, b) = write(&path, Some(&picture(0xc0, 9, 50))).unwrap();
    let info = fs::metadata(&path).unwrap();
    assert_eq!(info.permissions().mode() & 0o777, 0o640);
    assert_eq!(info.created().unwrap(), born);
    assert!(b.1 > a.1 && stamp(&path).unwrap() == b);
    let mark = std::process::Command::new("/usr/bin/xattr").args(["-p", "com.apple.metadata:test"]).arg(&path).output().unwrap();
    assert_eq!(mark.stdout, b"kept\n");
}

#[test]
fn only_baseline_pictures_pass() {
    assert_eq!(baseline(&picture(0xc0, 1, 9)), Some((768, 512, 3)));
    assert_eq!(baseline(&picture(0xc2, 1, 9)), None);
    assert_eq!(baseline(b"\x89PNG"), None);
    let all = picture(0xc0, 1, 9);
    (0..all.len()).for_each(|n| { baseline(&all[..n]); });
}

fn ask(folder: &Path, songs: &[(&str, &Path, &str, &Path)], resume: bool) -> serde_json::Value {
    let songs: Vec<_> = songs.iter().map(|(uuid, path, want, proof)| json!({"uuid": uuid, "path": path, "want": want, "proof": proof})).collect();
    serde_json::from_slice(&run(folder, json!({"songs": songs, "resume": resume}).to_string().as_bytes()).unwrap()).unwrap()
}

#[test]
fn covers_can_be_changed_twice_and_taken_back() {
    let room = Room::new("store");
    let shelf = room.0.join("covers");
    let first = picture(0xc2, 3, 900);
    let data = iff(&[chunk(b"SSND", &sound(), false), chunk(b"ID3 ", &tag(4, &[words(4), art(4, 3, &first)].concat(), 0), false)], false);
    let (path, bare) = (room.file("a.aiff", &data), room.file("b.aiff", &iff(&[chunk(b"SSND", &sound(), false)], false)));
    let proof = room.0.join("proof.json");
    let s = stamp(&path).unwrap();
    fs::write(&proof, format!("{{\"file\":[{},{},{}],\"plan\":{{\"ms\":8471.0}}}}", s.0, s.1, s.2)).unwrap();
    let a = keep(&shelf, &picture(0xc0, 5, 700)).unwrap();
    let b = keep(&shelf, &picture(0xc0, 6, 700)).unwrap();
    assert!(a != b && keep(&shelf, &picture(0xc0, 5, 700)).unwrap() == a);
    let none = Path::new("");
    let reply = ask(&shelf, &[("1", &path, &a, &proof), ("2", &bare, &a, none)], false);
    assert_eq!(reply, json!({"failed": [], "changed": [path, bare], "loose": []}));
    let s = stamp(&path).unwrap();
    assert_eq!(fs::read_to_string(&proof).unwrap(), format!("{{\"file\":[{},{},{}],\"plan\":{{\"ms\":8471.0}}}}", s.0, s.1, s.2));
    assert_eq!(ask(&shelf, &[("1", &path, &a, none)], false)["changed"], json!([]));
    ask(&shelf, &[("1", &path, &b, none)], false);
    assert_eq!(front(&path).unwrap(), Some(picture(0xc0, 6, 700)));
    ask(&shelf, &[("1", &path, "", none), ("2", &bare, "", none), ("3", &bare, "", none)], false);
    assert_eq!(front(&path).unwrap(), Some(first.clone()));
    assert_eq!(front(&bare).unwrap(), None);
    assert_eq!(fs::read(shelf.join("covers.json")).unwrap(), b"{}");

    ask(&shelf, &[("1", &path, &a, none)], false);
    write(&path, Some(&picture(0xc0, 77, 20))).unwrap();
    assert_eq!(ask(&shelf, &[("1", &path, "", none)], false)["changed"], json!([]));
    assert_eq!(front(&path).unwrap(), Some(picture(0xc0, 77, 20)));

    let gone = room.0.join("gone.aiff");
    let reply = ask(&shelf, &[("4", &gone, &a, none), ("5", &path, "no.jpg", none)], false);
    assert_eq!(reply["failed"], json!([{"path": gone, "fault": 1}, {"path": path, "fault": 6}]));
    assert_eq!(fs::read(shelf.join("covers.json")).unwrap(), b"{}");
}

#[test]
fn a_missed_replacement_resumes_only_over_our_previous_cover() {
    let room = Room::new("replace");
    let shelf = room.0.join("covers");
    let path = room.file("a.aiff", &iff(&[chunk(b"SSND", &sound(), false)], false));
    let none = Path::new("");
    let a = keep(&shelf, &picture(0xc0, 5, 700)).unwrap();
    let b = keep(&shelf, &picture(0xc0, 6, 700)).unwrap();
    assert_eq!(ask(&shelf, &[("1", &path, &a, none)], false)["changed"], json!([path]));
    let away = room.0.join("away");
    fs::rename(&path, &away).unwrap();
    assert_eq!(ask(&shelf, &[("1", &path, &b, none)], false)["failed"][0]["fault"], 1);
    fs::rename(&away, &path).unwrap();
    assert_eq!(ask(&shelf, &[("1", &path, &b, none)], true)["changed"], json!([path]));
    assert_eq!(front(&path).unwrap(), Some(picture(0xc0, 6, 700)));
    fs::copy(&path, &away).unwrap();
    assert_eq!(ask(&shelf, &[("1", &away, &a, none)], true)["failed"][0]["path"], json!(away));
    assert_eq!(fs::read(&away).unwrap(), fs::read(&path).unwrap());
    write(&path, Some(&picture(0xc0, 7, 700))).unwrap();
    assert_eq!(ask(&shelf, &[("1", &path, &a, none)], true)["failed"][0]["path"], json!(path));
    assert_eq!(front(&path).unwrap(), Some(picture(0xc0, 7, 700)));
}

#[test]
fn an_interrupted_change_is_finished_later_and_nothing_else_is_touched() {
    let room = Room::new("resume");
    let shelf = room.0.join("covers");
    let first = picture(0xc0, 3, 900);
    let data = iff(&[chunk(b"SSND", &sound(), false), chunk(b"ID3 ", &tag(4, &art(4, 3, &first), 0), false)], false);
    let path = room.file("a.aiff", &data);
    let (a, old) = (keep(&shelf, &picture(0xc0, 5, 700)).unwrap(), keep(&shelf, &first).unwrap());
    let none = Path::new("");
    let book = |open: bool| json!({"1": {"path": path, "original": old, "now": a, "was": "", "open": open}}).to_string();
    fs::write(shelf.join("covers.json"), book(false)).unwrap();
    assert_eq!(ask(&shelf, &[("1", &path, &a, none)], true)["changed"], json!([]));
    assert_eq!(ask(&shelf, &[], true)["loose"], json!(["1"]));
    fs::write(shelf.join("covers.json"), book(true)).unwrap();
    assert_eq!(ask(&shelf, &[("1", &path, &a, none)], true)["changed"], json!([path]));
    assert_eq!(front(&path).unwrap(), Some(picture(0xc0, 5, 700)));
    ask(&shelf, &[("1", &path, "", none)], false);
    assert_eq!(front(&path).unwrap(), Some(first));
}

#[test]
fn every_other_picture_stays_in_the_file() {
    let room = Room::new("several");
    let shelf = room.0.join("covers");
    let (front_one, front_two, other) = (picture(0xc2, 3, 900), picture(0xc0, 4, 800), picture(0xc0, 5, 700));
    let block = |kind: u32, data: &[u8]| {
        let mut out = kind.to_be_bytes().to_vec();
        out.extend(10u32.to_be_bytes());
        out.extend(b"image/jpeg");
        out.extend([0; 20]);
        out.extend((data.len() as u32).to_be_bytes());
        out.extend(data);
        (6, out)
    };
    let mut mp3 = vec![0xff, 0xfb, 0x90, 0x64];
    mp3.extend(sound());
    let mut files = vec![];
    for v in 2..=4 {
        let tagged = tag(v, &[words(v), art(v, 0, &other), art(v, 3, &front_one), art(v, 3, &front_two), art(v, 0, b"odd")].concat(), 0);
        files.push((format!("aiff-{v}"), iff(&[chunk(b"SSND", &sound(), false), chunk(b"ID3 ", &tagged, false)], false)));
        files.push((format!("mp3-{v}"), [tagged, mp3.clone()].concat()));
    }
    files.push(("flac".into(), flac(&[(0, vec![5; 34]), block(0, &other), block(3, &front_one), block(3, &front_two)], &sound())));
    let has = |path: &Path, data: &[u8]| fs::read(path).unwrap().windows(data.len()).filter(|w| *w == data).count();
    let (a, b) = (keep(&shelf, &picture(0xc0, 8, 600)).unwrap(), keep(&shelf, &picture(0xc0, 9, 600)).unwrap());
    for (n, (name, data)) in files.iter().enumerate() {
        let (path, uuid, none) = (room.file(name, data), n.to_string(), Path::new(""));
        assert_eq!(front(&path).unwrap().as_ref(), Some(&front_one), "{name}");
        for (want, fill) in [(&a, 8), (&b, 9)] {
            assert_eq!(ask(&shelf, &[(&uuid, &path, want, none)], false)["changed"], json!([path]), "{name}");
            assert_eq!(crate::art::embedded(&path), Some(picture(0xc0, fill, 600)), "{name}");
            assert_eq!([&front_one, &front_two, &other].map(|one| has(&path, one)), [0, 1, 1], "{name}");
        }
        assert_eq!(has(&path, &picture(0xc0, 8, 600)), 0, "{name}");
        ask(&shelf, &[(&uuid, &path, "", none)], false);
        assert_eq!(crate::art::embedded(&path).as_ref(), Some(&front_one), "{name}");
        assert_eq!([&front_one, &front_two, &other].map(|one| has(&path, one)), [1, 1, 1], "{name}");
        assert_eq!(has(&path, b"odd"), usize::from(name != "flac"), "{name}");
    }
    let path = room.file("late.aiff", &iff(&[chunk(b"SSND", &sound(), false)], false));
    ask(&shelf, &[("late", &path, &a, Path::new(""))], false);
    let ours = fs::read(&path).unwrap();
    assert!(ours.len() > 600);
    let added = iff(&[chunk(b"SSND", &sound(), false), chunk(b"ID3 ", &tag(3, &[art(3, 3, &picture(0xc0, 8, 600)), art(3, 0, &other)].concat(), 0), false)], false);
    fs::write(&path, added).unwrap();
    ask(&shelf, &[("late", &path, "", Path::new(""))], false);
    assert_eq!(([has(&path, &picture(0xc0, 8, 600)), has(&path, &other)], front(&path).unwrap()), ([0, 1], Some(other)));
}

