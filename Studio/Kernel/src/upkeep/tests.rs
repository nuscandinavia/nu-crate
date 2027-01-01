use super::book::{Book, Edit};
use super::carry::joined;
use super::files::{homes, look, words, Look};
use super::job::Job;
use super::pair::{compare, Verdict};
use super::scan::{run, Report, Request};
use super::shape;
use super::sound::{facts, Sound};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

const RATE: usize = 44_100;

struct Dice(u64);
impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 23) as f32 - 1.
    }
}

#[derive(Clone)]
struct Song {
    seed: u64,
    seconds: f64,
    late: usize,
    gain: f32,
    voice: bool,
    treble: f32,
    mute: Option<(f64, f64)>,
}

impl Song {
    fn new(seed: u64) -> Self {
        Self { seed, seconds: 24., late: 0, gain: 1., voice: true, treble: 0., mute: None }
    }

    fn play(&self) -> Vec<[f32; 2]> {
        let mut dice = Dice(self.seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let beat = RATE * 60 / (100 + (self.seed * 13 % 70) as usize);
        let notes: Vec<f32> = (0..64).map(|_| 55. * 2f32.powf(((dice.roll() + 1.) * 18.).floor() / 12.)).collect();
        let levels: Vec<f32> = (0..64).map(|_| 0.35 + 0.3 * (dice.roll() + 1.)).collect();
        let frames = (self.seconds * RATE as f64) as usize;
        let mut last = 0.;
        let mut all = vec![[0f32; 2]; self.late];
        for n in 0..frames {
            let (step, at) = (n / beat % 64, (n % beat) as f32 / RATE as f32);
            let time = n as f32 / RATE as f32;
            let turn = std::f32::consts::TAU * time;
            let kick = (std::f32::consts::TAU * 50. * at).sin() * (-at * 9.).exp() * levels[step];
            let bass = (turn * notes[step]).sin() * 0.25 * levels[(step + 7) % 64];
            let hat = dice.roll() * (-(at - 0.15).abs() * 40.).exp() * 0.25 * levels[(step + 13) % 64];
            let voice = if self.voice { (turn * notes[(step + 5) % 64] * 8.).sin() * 0.22 * (turn * 0.7).sin().max(0.) } else { 0. };
            let mix = kick + bass + hat + voice;
            let bright = mix + self.treble * (mix - last);
            last = mix;
            let muted = self.mute.is_some_and(|m| (m.0..m.1).contains(&(n as f64 / RATE as f64)));
            let level = if muted { 0. } else { self.gain * 0.7 };
            all.push([bright * level, (bright - hat * 0.5) * level]);
        }
        all
    }

    fn write(&self, path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let frames = self.play();
        let little = path.extension().unwrap() == "wav";
        let data: Vec<u8> = frames.iter().flatten().flat_map(|x| {
            let x = (x.clamp(-1., 1.) * 32767.) as i16;
            if little { x.to_le_bytes() } else { x.to_be_bytes() }
        }).collect();
        let mut out = Vec::new();
        if little {
            out.extend(b"RIFF");
            out.extend((36 + data.len() as u32).to_le_bytes());
            out.extend(b"WAVEfmt ");
            for part in [&16u32.to_le_bytes()[..], &1u16.to_le_bytes(), &2u16.to_le_bytes(), &44100u32.to_le_bytes(), &176_400u32.to_le_bytes(), &4u16.to_le_bytes(), &16u16.to_le_bytes(), b"data", &(data.len() as u32).to_le_bytes()] {
                out.extend(part);
            }
        } else {
            out.extend(b"FORM");
            out.extend((46 + data.len() as u32).to_be_bytes());
            out.extend(b"AIFFCOMM");
            for part in [&18u32.to_be_bytes()[..], &2u16.to_be_bytes(), &(frames.len() as u32).to_be_bytes(), &16u16.to_be_bytes(), &[0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0], b"SSND", &(8 + data.len() as u32).to_be_bytes(), &[0; 8]] {
                out.extend(part);
            }
        }
        out.extend(data);
        std::fs::write(path, out).unwrap();
    }

    fn sound(&self) -> Sound {
        let all = self.play();
        Sound { mid: all.iter().map(|x| (x[0] + x[1]) / 2.).collect(), side: all.iter().map(|x| (x[0] - x[1]) / 2.).collect() }
    }
}

fn pressed(from: &Path, to: &Path) {
    let done = std::process::Command::new("/usr/bin/afconvert").args(["-f", "m4af", "-d", "aac", "-b", "256000"]).args([from, to]).status().unwrap();
    assert!(done.success());
}

struct Room {
    at: PathBuf,
    tracks: Vec<Value>,
    facts: serde_json::Map<String, Value>,
    apart: Vec<String>,
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.at.parent().unwrap());
    }
}

impl Room {
    fn new(name: &str) -> Self {
        let at = std::fs::canonicalize(std::env::temp_dir()).unwrap().join(format!("nu-upkeep-{name}-{}/Music", std::process::id()));
        let _ = std::fs::remove_dir_all(at.parent().unwrap());
        std::fs::create_dir_all(&at).unwrap();
        Self { at, tracks: vec![], facts: Default::default(), apart: vec![] }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.at.join(name)
    }

    fn track(&mut self, id: &str, title: &str, name: &str, song: &Song) -> &mut Value {
        let path = self.path(name);
        if !path.exists() {
            song.write(&path);
        }
        let sound = Sound::read(&path).unwrap();
        let folder = self.path(&format!("anlz/{id}"));
        std::fs::create_dir_all(&folder).unwrap();
        let mut out = b"PMAI".to_vec();
        let cells = (sound.mid.len() as f64 / RATE as f64 * 150.).round() as u32;
        let detail = 24 + cells * 3;
        for n in [28u32, 28 + detail + 20 + 3600, 0, 0, 0, 0] {
            out.extend(n.to_be_bytes());
        }
        out.extend(b"PWV7");
        for n in [24, detail, 3, cells, 150 << 16] {
            out.extend(n.to_be_bytes());
        }
        out.resize(out.len() + cells as usize * 3, 0);
        out.extend(b"PWV6");
        for n in [20u32, 20 + 3600, 3, 1200] {
            out.extend(n.to_be_bytes());
        }
        out.extend(shape::bars(&sound).unwrap().iter().flatten());
        std::fs::write(folder.join("ANLZ0000.2EX"), out).unwrap();
        std::fs::write(folder.join("ANLZ0000.DAT"), b"x").unwrap();
        self.facts.insert(id.into(), json!({"s": std::fs::metadata(&path).unwrap().len()}));
        self.tracks.push(json!({"id": id, "title": title, "artist": "Someone, Other", "path": path, "duration": sound.mid.len() / RATE,
            "anlz": folder.join("ANLZ0000.DAT"), "released": "2026-01-01", "rating": 0, "protected": false, "hot": {}, "memory": []}));
        self.tracks.last_mut().unwrap()
    }

    fn request(&self) -> Request {
        std::fs::write(self.at.join("catalog.json"), json!({"tracks": self.tracks, "lists": [], "facts": self.facts}).to_string()).unwrap();
        Request {
            catalog: self.at.join("catalog.json"),
            cache: Some(self.at.join("cache.json")),
            edited: Default::default(),
            apart: self.apart.iter().cloned().collect(),
            more: Vec::new(),
        }
    }

    fn check(&self) -> Report {
        run(&self.request(), &Job::default()).unwrap().unwrap()
    }
}

fn verdict(a: &Song, b: &Song) -> Option<Verdict> {
    compare(&a.sound(), &b.sound()).map(|p| p.verdict())
}

#[test]
fn only_the_same_recording_is_the_same() {
    let song = Song::new(3);
    assert!(compare(&song.sound(), &song.sound()).unwrap().exact);
    let moved = compare(&song.sound(), &Song { late: 1000, ..song.clone() }.sound()).unwrap();
    assert_eq!((moved.verdict(), moved.offset), (Verdict::Same, 1000));
    let quiet = compare(&song.sound(), &Song { gain: 0.7, ..song.clone() }.sound()).unwrap();
    assert_eq!(quiet.verdict(), Verdict::Same);
    assert!((quiet.gain + 3.1).abs() < 0.1);
    assert_eq!(verdict(&song, &Song { treble: 1.5, ..song.clone() }), Some(Verdict::Master));
    let mut wide = song.sound();
    let turned: Vec<f32> = wide.mid.iter().skip(300).chain(std::iter::repeat_n(&0., 300)).map(|x| x * 0.4).collect();
    wide.side = turned;
    let mono = Sound { side: vec![0.; wide.mid.len()], mid: wide.mid.clone() };
    assert_eq!(compare(&wide, &mono).unwrap().verdict(), Verdict::Master);
    let mut pressed = song.sound();
    pressed.mid.iter_mut().chain(&mut pressed.side).for_each(|x| *x = (*x * 2.2).tanh() * 0.6);
    let pressed = compare(&song.sound(), &pressed).unwrap();
    assert_eq!(pressed.verdict(), Verdict::Master, "{pressed:?}");
    assert_eq!(verdict(&song, &Song { voice: false, ..song.clone() }), Some(Verdict::Other));
    assert_eq!(verdict(&song, &Song { mute: Some((8., 8.5)), ..song.clone() }), Some(Verdict::Other));
    assert!(matches!(verdict(&song, &Song { seconds: 18., ..song.clone() }), None | Some(Verdict::Other)));
    for other in 4..12 {
        assert!(matches!(verdict(&song, &Song::new(other)), None | Some(Verdict::Other)), "{other}");
    }
}

#[test]
fn a_file_tells_what_it_is() {
    let room = Room::new("facts");
    let song = Song::new(5);
    let (aiff, wav, m4a) = (room.path("a.aiff"), room.path("a.wav"), room.path("a.m4a"));
    song.write(&aiff);
    song.write(&wav);
    pressed(&wav, &m4a);
    let found = facts(&aiff).unwrap();
    assert_eq!((found.kind, found.bits, found.rate, found.kbps, found.seconds), (12, 16, 44100, 1411, 24.));
    assert_eq!(facts(&wav).unwrap().kind, 11);
    let small = facts(&m4a).unwrap();
    assert_eq!((small.kind, small.bits), (4, 16));
    assert!((small.seconds - 24.).abs() < 0.1 && (150..320).contains(&small.kbps), "{small:?}");
    let (x, y) = (Sound::read(&aiff).unwrap(), Sound::read(&m4a).unwrap());
    let same = compare(&x, &y).unwrap();
    assert_eq!(same.verdict(), Verdict::Same, "{same:?}");
    std::fs::write(room.path("bad.aiff"), b"FORMxxxx").unwrap();
    assert!(facts(&room.path("bad.aiff")).is_none() && facts(&room.path("none.aiff")).is_none());
}

#[test]
fn a_disk_that_is_away_is_one_line() {
    use std::os::unix::fs::PermissionsExt;
    let mut room = Room::new("away");
    let song = Song::new(6);
    room.track("1", "Here", "a.aiff", &song);
    for n in 0..500 {
        let mut row = room.tracks[0].clone();
        row["id"] = json!(format!("v{n}"));
        row["title"] = json!(format!("Song {n}"));
        row["path"] = json!(format!("/Volumes/NU TEST AWAY/Music/{n}.aiff"));
        room.tracks.push(row);
    }
    room.track("2", "Shut", "shut/b.aiff", &Song::new(7));
    room.track("3", "Empty", "c.aiff", &Song::new(8));
    std::fs::write(room.path("c.aiff"), b"").unwrap();
    let mut stream = room.tracks[0].clone();
    stream["id"] = json!("4");
    stream["title"] = json!("Stream");
    stream["path"] = json!("/v4/catalog/tracks/1/");
    room.tracks.push(stream);
    let shut = room.path("shut");
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0)).unwrap();
    let found = room.check();
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(found.volumes.iter().map(|v| (v.name.as_str(), v.count)).collect::<Vec<_>>(), [("NU TEST AWAY", 500)]);
    assert_eq!(found.unreadable, ["2", "3"]);
    assert!(found.missing.is_empty() && found.groups.is_empty());
    assert_eq!(look("/Volumes/NU TEST AWAY/x.aiff"), Look::Away("NU TEST AWAY".into()));
    assert_eq!(look(room.path("nothing.aiff").to_str().unwrap()), Look::Gone);
}

#[test]
fn a_moved_file_is_found_and_the_reason_is_told() {
    let mut room = Room::new("moved");
    let songs: Vec<Song> = (10..18).map(Song::new).collect();
    let names = ["same", "tags", "renamed", "format", "twice", "wrong", "gone", "taken"];
    for (n, name) in names.iter().enumerate() {
        room.track(name, &format!("Title {name}"), &format!("old/Artist - {name}.aiff"), &songs[n]);
    }
    let old = |n: &str| room.path(&format!("old/Artist - {n}.aiff"));
    let new = |n: &str| room.path(&format!("new/{n}"));
    std::fs::create_dir_all(new("a")).unwrap();
    std::fs::rename(old("same"), new("Artist - same.aiff")).unwrap();
    std::fs::rename(old("tags"), new("Artist - tags.aiff")).unwrap();
    let mut more = std::fs::read(new("Artist - tags.aiff")).unwrap();
    more.extend(b"ANNO\0\0\0\x04test");
    let size = more.len() as u32 - 8;
    more[4..8].copy_from_slice(&size.to_be_bytes());
    std::fs::write(new("Artist - tags.aiff"), more).unwrap();
    std::fs::rename(old("renamed"), new("track07.aiff")).unwrap();
    pressed(&old("format"), &new("Artist - format.m4a"));
    std::fs::copy(old("twice"), new("Artist - twice.aiff")).unwrap();
    std::fs::rename(old("twice"), new("a/Artist - twice.aiff")).unwrap();
    Song::new(40).write(&new("Artist - wrong.aiff"));
    for name in ["format", "wrong", "gone", "taken"] {
        std::fs::remove_file(old(name)).unwrap();
    }
    room.track("live", "Title live", "new/Artist - taken.aiff", &songs[7]);
    room.tracks.last_mut().unwrap()["artist"] = json!("Nobody else");
    let found = room.check();
    assert_eq!(found.missing.len(), 8);
    let of = |id: &str| found.missing.iter().find(|m| m.id == id).unwrap();
    let first = |id: &str| of(id).options.first().map(|o| (o.why.as_str(), o.fits, o.sure));
    assert_eq!(first("same"), Some(("Same name, length and size", true, true)));
    assert_eq!(first("tags"), Some(("Same name, length and sound", true, true)));
    assert_eq!(first("renamed"), Some(("Same length and sound, other name", true, true)));
    assert!(of("renamed").options[0].path.ends_with("track07.aiff"));
    assert_eq!(first("format"), Some(("Same name, length and sound, other format", true, false)));
    assert_eq!(of("twice").options.len(), 2);
    assert!(of("twice").options.iter().all(|o| o.fits && !o.sure));
    assert_eq!(first("wrong"), Some(("Same name, other sound", false, false)));
    assert_eq!((first("gone"), first("taken")), (None, None));
    let group = found.groups.iter().find(|g| g.tracks.iter().any(|t| t.id == "live")).unwrap();
    assert!(!group.sure && group.file == "live" && group.why.contains(&"A file is missing".to_owned()));
    let again = room.check();
    assert_eq!(json!(again.missing), json!(found.missing));
}

#[test]
fn an_unknown_length_is_not_a_reason() {
    let mut room = Room::new("unknown");
    room.track("lost", "Artist - lost", "old/Artist - lost.aiff", &Song::new(30));
    std::fs::create_dir_all(room.path("new")).unwrap();
    std::fs::rename(room.path("old/Artist - lost.aiff"), room.path("new/Artist - lost.aiff")).unwrap();
    for (id, seed) in [("one", 31), ("two", 32)] {
        room.track(id, "Untitled", &format!("{id}/x.aiff"), &Song::new(seed));
    }
    for track in &mut room.tracks {
        (track["duration"], track["anlz"], track["untitled"]) = (json!(0), json!(""), json!(true));
    }
    let found = room.check();
    let options = &found.missing[0].options;
    assert_eq!((options[0].why.as_str(), options[0].fits, options[0].sure), ("Same name and size", true, true));
    assert!(found.groups.is_empty());
}

#[test]
fn copies_are_grouped_and_the_best_parts_are_chosen() {
    let mut room = Room::new("twins");
    let song = Song::new(20);
    room.track("cues", "Night", "a.wav", &song)["hot"] = json!({"A": 1.0, "B": 2.0});
    room.track("plain", "Night", "b.aiff", &song)["rating"] = json!(5);
    let edited = Song::new(21);
    room.track("safe", "Day (Original Mix)", "c.aiff", &edited)["protected"] = json!(true);
    room.track("many", "Day", "d.aiff", &edited)["memory"] = json!([1, 2, 3]);
    let named = Song::new(22);
    room.track("x", "One", "e.aiff", &named);
    room.track("y", "Two", "f.aiff", &named);
    let voice = Song::new(23);
    room.track("full", "Song", "g.aiff", &voice);
    room.track("inst", "Song (Instrumental)", "h.aiff", &Song { voice: false, ..voice.clone() });
    let master = Song::new(24);
    room.track("old", "Loud", "i.aiff", &master)["hot"] = json!({"A": 1.0});
    room.track("new", "Loud", "j.aiff", &Song { treble: 1.5, ..master.clone() })["released"] = json!("2026-06-01");
    let late = Song::new(25);
    room.track("early", "Late", "k.wav", &late)["hot"] = json!({"A": 1.0});
    room.track("late", "Late", "l.aiff", &Song { late: 1200, ..late.clone() });
    let three = Song::new(26);
    for (n, id) in ["t1", "t2", "t3"].iter().enumerate() {
        room.track(id, "Three", &format!("m{n}.aiff"), &three);
    }
    const KEPT: [&str; 2] = ["cues", "old"];
    let found = room.check();
    let of = |id: &str| found.groups.iter().find(|g| g.tracks.iter().any(|t| t.id == id));
    assert_eq!(found.groups.len(), 6, "{:#?}", found.groups);
    let one = of("cues").unwrap();
    assert_eq!((one.sure, one.keep.as_str(), one.file.as_str(), one.why[0].as_str()), (true, "cues", KEPT[0], "The audio is identical"));
    let one = of("safe").unwrap();
    assert_eq!((one.sure, one.keep.as_str(), one.file.as_str()), (true, "safe", "safe"));
    assert_eq!((of("x").unwrap().sure, of("x").unwrap().why.as_slice()), (false, &["The titles differ".to_owned()][..]));
    assert!(of("full").is_none() && of("inst").is_none());
    let one = of("old").unwrap();
    assert_eq!((one.kind, one.sure, one.keep.as_str(), one.file.as_str()), (Verdict::Master, false, "old", KEPT[1]));
    let one = of("early").unwrap();
    assert_eq!((one.keep.as_str(), one.file.as_str()), ("early", "early"));
    assert!(one.sure);
    assert!((one.tracks[1].start.unwrap().abs() - 1200. / 44100.).abs() < 1e-3);
    let one = of("t1").unwrap();
    assert_eq!((one.sure, one.tracks.len(), one.keep.as_str()), (true, 3, "t3"));
    room.apart = vec!["cues plain".into(), "x y".into()];
    let again = room.check();
    assert_eq!((again.groups.len(), again.apart), (4, 2));
}

#[test]
fn a_second_look_uses_what_is_known() {
    let mut room = Room::new("cache");
    let song = Song::new(30);
    room.track("1", "Same", "a.aiff", &song);
    room.track("2", "Same", "b.aiff", &song);
    assert_eq!(room.check().groups.len(), 1);
    let cache = room.path("cache.json");
    let text = std::fs::read_to_string(&cache).unwrap().replace("\"exact\":true", "\"exact\":false").replace("\"least\":1.0", "\"least\":0.1");
    std::fs::write(&cache, text).unwrap();
    assert_eq!(room.check().groups.len(), 0);
    std::fs::remove_file(room.path("b.aiff")).unwrap();
    song.write(&room.path("b.aiff"));
    assert_eq!(room.check().groups.len(), 1);
    std::fs::write(&cache, "{half").unwrap();
    assert_eq!(room.check().groups.len(), 1);
    let kept = std::fs::read_dir(&room.at).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("cache.damaged")).count();
    assert_eq!(kept, 1);
}

#[test]
fn an_added_track_is_checked_but_never_called_a_duplicate() {
    let mut room = Room::new("guest");
    room.track("1", "Same", "a.aiff", &Song::new(41));
    room.track("2", "Same", "b.aiff", &Song::new(41));
    room.track("3", "Moved", "old/c.aiff", &Song::new(42));
    std::fs::create_dir_all(room.path("new")).unwrap();
    std::fs::rename(room.path("old/c.aiff"), room.path("new/c.aiff")).unwrap();
    let guests: Vec<Value> = room.tracks.drain(1..).collect();
    let mut request = room.request();
    request.more = serde_json::from_value(json!(guests)).unwrap();
    let found = run(&request, &Job::default()).unwrap().unwrap();
    assert_eq!((found.checked, found.groups.len(), found.missing.len()), (3, 0, 1));
    assert_eq!(found.missing[0].id, "3");
    assert!(found.missing[0].options[0].path.ends_with("new/c.aiff"));
    room.tracks.extend(guests);
    let mut request = room.request();
    request.more = serde_json::from_value(json!([room.tracks[1]])).unwrap();
    let found = run(&request, &Job::default()).unwrap().unwrap();
    assert_eq!((found.checked, found.groups.len()), (3, 1));
}

#[test]
fn it_stops_when_asked() {
    let mut room = Room::new("stop");
    room.track("1", "Same", "a.aiff", &Song::new(31));
    let job = Job::default();
    job.stop.store(true, Relaxed);
    assert!(run(&room.request(), &job).unwrap().is_none());
    std::fs::write(room.path("catalog.json"), "no").unwrap();
    let request = Request { catalog: room.path("catalog.json"), cache: None, edited: Default::default(), apart: Default::default(), more: Vec::new() };
    assert!(run(&request, &Job::default()).is_err());
}

#[test]
fn names_are_read_as_words() {
    assert_eq!(words("01 - Artist - Title"), ["artist", "title"]);
    assert_eq!(words("Artist_Title (1)"), ["artist", "title"]);
    assert_eq!(words("99 Problems"), ["99", "problems"]);
}

#[test]
fn a_folder_that_was_renamed_is_searched_from_above() {
    let room = Room::new("homes");
    let real = room.path("Contents/New");
    std::fs::create_dir_all(&real).unwrap();
    let old = room.path("Contents/Old/Deep/a.aiff");
    assert_eq!(homes([old.to_str().unwrap()].into_iter()), [room.path("Contents")]);
    assert_eq!(homes([real.join("b.aiff").to_str().unwrap()].into_iter()), [room.path("Contents")]);
}

#[test]
fn choices_are_remembered() {
    let room = Room::new("book");
    let path = room.path("book.json");
    let edit = |text: Value| Book::change(&path, serde_json::from_value::<Edit>(text).unwrap()).unwrap();
    assert_eq!(edit(json!({})).apart.len(), 0);
    assert!(!path.exists());
    std::fs::write(room.path("left.aiff"), b"x").unwrap();
    let left = room.path("left.aiff");
    let book = edit(json!({"apart": [["b", "a"]], "merged": [["1", "2"]], "left": [left, "/none"]}));
    assert_eq!((book.apart.len(), book.left.len(), book.now("1")), (1, 1, "2"));
    assert_eq!(edit(json!({"apart": [["a", "b"]]})).apart.len(), 1);
    let book = edit(json!({"together": true, "split": [["1", "2"]], "taken": [left]}));
    assert_eq!((book.apart.len(), book.merged.len(), book.left.len()), (0, 0, 0));
    std::fs::write(&path, "{").unwrap();
    assert_eq!(Book::load(&path).merged.len(), 0);
}

#[test]
fn equal_cues_stay_with_the_lossless_file() {
    let mut room = Room::new("tie");
    let song = Song::new(21);
    room.track("1", "One", "a.aiff", &song);
    pressed(&room.path("a.aiff"), &room.path("b.m4a"));
    room.track("2", "One", "b.m4a", &song);
    let found = room.check();
    let group = &found.groups[0];
    assert_eq!((group.keep.as_str(), group.file.as_str(), group.sure), ("1", "1", true), "{:?}", group.why);
}

#[test]
fn both_comments_stay_without_repeats() {
    let both = |keep: &str, others: &[&str]| joined(keep, others);
    let said = |text: &str| Some(text.to_owned());
    assert_eq!(both("Warm up", &["Late vocal"]), said("Warm up / Late vocal"));
    assert_eq!(both("Warm up", &["", "  ", "warm  UP"]), None);
    assert_eq!(both(" ", &["", " Late"]), said(" Late"));
    assert_eq!(both("", &[" "]), None);
    assert_eq!(both("Late vocal", &["vocal"]), None);
    assert_eq!(both("Vocal", &["Late vocal, long"]), said("Late vocal, long"));
    assert_eq!(both("Party starter", &["art"]), said("Party starter / art"));
    assert_eq!(both("A / B", &["B / C", "c / D"]), said("A / B / C / D"));
    assert_eq!(both("Warm up / Late vocal", &["Late vocal"]), None);
    assert_eq!(both("One / Two", &["One and Two"]), said("One and Two"));
    assert_eq!(both("Ære / 東京", &["ÆRE", "東京 / Ny"]), said("Ære / 東京 / Ny"));
    assert_eq!(both("!!!", &["check!"]), said("!!! / check!"));
    assert_eq!(both(" /* ROLL */", &[" /* ROLL / VOX */"]), said(" /* ROLL / VOX */"));
    assert_eq!(both(" /* ROLL */ Warm", &["/* DEEP / roll */ Late"]), said(" /* ROLL / DEEP */ Warm / Late"));
    assert_eq!(both("Warm", &[" /* ROLL */ Late"]), said("Warm / Late /* ROLL */"));
    assert_eq!(both("140 /* RAP */", &["Late"]), said("140 /* RAP */ Late"));
    assert_eq!(both(" /* ROLL */", &["roll"]), None);
    assert_eq!(both("/* open", &["Late"]), said("/* open / Late"));
}

fn told(report: &Report, id: &str) -> Vec<String> {
    let member = report.groups.iter().flat_map(|g| &g.tracks).find(|t| t.id == id).unwrap();
    member.adds.iter().map(|a| a.text.clone().map_or_else(|| format!("{} {}", a.name, a.from), |text| format!("{} {text}", a.name))).collect()
}

#[test]
fn details_the_kept_copy_lacks_come_from_the_others() {
    let mut room = Room::new("carry");
    let mut put = |id: &str, song: &Song, track: Value, facts: Value| {
        let row = room.track(id, "Same", &format!("{id}.aiff"), song);
        row.as_object_mut().unwrap().extend(track.as_object().unwrap().clone());
        room.facts[id].as_object_mut().unwrap().extend(facts.as_object().unwrap().clone());
    };
    let song = Song::new(50);
    put("bare", &song, json!({"hot": {"A": 1.0}, "released": "", "artist": " ", "color": 0, "genre": "  ", "comment": "Warm up"}), json!({"v": 1, "a": "2026-12-11"}));
    put("full", &song, json!({"color": 5, "genre": "House", "label": "Label", "album": "Album", "key": "8A", "comment": "Late vocal"}),
        json!({"a": "2026-03-03", "n": 4, "d": 1, "e": 2026, "w": "Writer", "x": "Mixer", "o": "First", "y": "Poet", "u": "Dub", "i": "AA0000000001"}));
    let song = Song::new(51);
    put("own", &song, json!({"hot": {"A": 1.0}, "color": 2, "genre": "Techno", "album": "One", "comment": "Warm up"}), json!({"a": "2025-01-01", "n": 1}));
    put("other", &song, json!({"color": 5, "genre": "House", "album": "Two", "released": "2024-05-05"}), json!({"a": "2025-01-02", "n": 7, "d": 2, "e": 2024}));
    let song = Song::new(52);
    put("album", &song, json!({"hot": {"A": 1.0}, "album": "ONE", "released": ""}), json!({"e": 2025, "a": "1970-01-01"}));
    put("wrong", &song, json!({"memory": [1.0], "album": "Two", "released": "2024-01-01"}), json!({"n": 9, "d": 9, "a": "1999-01-01"}));
    put("right", &song, json!({"album": "One", "released": "2025-07-07"}), json!({"n": 3, "d": 1, "a": "soon"}));
    let found = room.check();
    assert_eq!(found.groups.len(), 3);
    assert!(found.groups.iter().all(|g| g.sure), "{:?}", found.groups);
    assert_eq!(told(&found, "bare"), ["color full", "genre full", "label full", "artist full", "remixer full", "composer full", "original full", "lyricist full", "key full", "subtitle full",
        "isrc full", "cover full", "album full", "track full", "disc full", "released full", "year full", "added full", "comment Warm up / Late vocal"]);
    assert_eq!(told(&found, "full"), ["comment Late vocal / Warm up"]);
    assert_eq!(told(&found, "own"), [""; 0]);
    assert_eq!(told(&found, "other"), ["added own", "comment Warm up"]);
    assert_eq!(told(&found, "album"), ["track right", "disc right", "released right"]);
    assert_eq!(told(&found, "wrong"), ["cover x"; 0]);
}

#[test]
fn saved_loops_are_not_lost() {
    let mut room = Room::new("loops");
    let looped = json!([{"loop_time_ms": null}, {"loop_time_ms": 4000}]);
    let mut put = |id: &str, song: &Song, protected: bool, cues: usize, raw: Option<&Value>, rating: u8| {
        let row = room.track(id, "Same", &format!("{id}.aiff"), song);
        row["memory"] = json!((0..cues).collect::<Vec<_>>());
        row["protected"] = json!(protected);
        row["rating"] = json!(rating);
        if let Some(raw) = raw {
            row["rawCues"] = raw.clone();
        }
    };
    let (even, more, none) = (Song::new(60), Song::new(61), Song::new(62));
    put("loop", &even, true, 2, Some(&looped), 0);
    put("note", &even, true, 2, Some(&json!([{"loop_time_ms": null}])), 5);
    put("few", &more, true, 2, Some(&looped), 0);
    put("many", &more, true, 5, None, 0);
    put("empty", &none, false, 0, None, 5);
    put("only", &none, true, 1, Some(&looped), 0);
    let found = room.check();
    let of = |id: &str| found.groups.iter().find(|g| g.tracks.iter().any(|t| t.id == id)).unwrap();
    assert_eq!((of("loop").keep.as_str(), of("loop").sure), ("loop", true));
    assert_eq!((of("many").keep.as_str(), of("many").sure, of("many").why.as_slice()), ("many", false, &["The other copy has saved loops".to_owned()][..]));
    assert_eq!((of("only").keep.as_str(), of("only").sure), ("only", true));
}

#[test]
fn warm_missing_waveforms_match_cold_reports() {
    use std::fs;
    let mut room = Room::new("warm-shapes");
    let song = Song::new(55);
    for id in ["left", "lost", "right", "other"] {
        room.track(id, "Same", &format!("songs/{id}.wav"), &song);
    }
    room.tracks[1]["duration"] = json!(23.25);
    room.tracks[1]["hot"] = json!({"A": 0.1});
    room.tracks[2]["comment"] = json!("Extra");
    room.tracks[3]["duration"] = json!(24.5);
    for id in ["lost", "other"] {
        fs::remove_file(room.path(&format!("songs/{id}.wav"))).unwrap();
    }
    room.track("shut", "Shut", "songs/shut.wav", &song);
    fs::write(room.path("songs/shut.wav"), b"").unwrap();
    room.track("guest", "Guest", "songs/guest.wav", &Song::new(80))["duration"] = json!(23.4);
    fs::rename(room.path("songs/guest.wav"), room.path("songs/renamed.wav")).unwrap();
    let guest = room.tracks.pop().unwrap();
    let mut req = room.request();
    req.more = serde_json::from_value(json!([guest])).unwrap();
    let run_once = |r: &Request| run(r, &Job::default()).unwrap().unwrap();
    let cache = req.cache.as_ref().unwrap();
    let cold = run_once(&req);
    assert_eq!(cold.unreadable, ["shut"]);
    assert_eq!(cold.missing.iter().map(|x| &*x.id).collect::<Vec<_>>(), ["lost", "other", "guest"]);
    assert!(cold.missing[2].options.iter().any(|o| o.fits && o.sure && o.path.ends_with("/renamed.wav")));
    assert_eq!(cold.groups.len(), 1);
    assert_eq!(cold.groups[0].tracks.len(), 4);
    assert_eq!(cold.groups[0].keep, "lost");
    let saved = fs::read(cache).unwrap();
    assert_eq!(serde_json::to_vec(&cold).unwrap(), serde_json::to_vec(&run_once(&req)).unwrap());
    assert_eq!(fs::read(cache).unwrap(), saved);
    let stopped = Job::default();
    stopped.stop.store(true, Relaxed);
    assert!(run(&req, &stopped).unwrap().is_none());
    assert_eq!(fs::read(cache).unwrap(), saved);
    let mut no_cache = room.request();
    no_cache.more = req.more.clone();
    no_cache.cache = None;
    let compare = || {
        let before = serde_json::to_vec(&run_once(&no_cache)).unwrap();
        assert_eq!(serde_json::to_vec(&run_once(&req)).unwrap(), before);
        assert_eq!(serde_json::to_vec(&run_once(&req)).unwrap(), before);
    };
    fs::write(room.path("anlz/lost/ANLZ0000.2EX"), b"truncated").unwrap();
    compare();
    assert_eq!(run_once(&req).groups[0].tracks.len(), 3);
    fs::copy(room.path("songs/left.wav"), room.path("songs/other.wav")).unwrap();
    compare();
    let mut duplicate = room.tracks[0].clone();
    duplicate["id"] = json!("right");
    duplicate["path"] = json!(room.path("songs/another-lost.wav"));
    room.tracks.push(duplicate);
    let mut dup = room.request();
    dup.more = req.more.clone();
    run_once(&dup);
    let current = fs::read(cache).unwrap();
    let mut data: Value = serde_json::from_slice(&current).unwrap();
    data["near"][1] = json!([["left","right"],["right","left"],["right","right"],["shut","right"],["unknown","left"]]);
    fs::write(cache, data.to_string()).unwrap();
    let group = run_once(&dup);
    assert_eq!(group.groups.len(), 1);
    assert_eq!(group.groups[0].tracks.iter().map(|t| (t.id.as_str(), t.here)).collect::<Vec<_>>(), [("left", true), ("right", false)]);
}

