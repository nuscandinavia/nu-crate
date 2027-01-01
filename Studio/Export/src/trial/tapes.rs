use super::*;
use crate::tapes;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Gig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    stick: PathBuf,
    folder: PathBuf,
}

const EVENING: u64 = 1_790_000_000;

fn sound(seed: u8, size: usize) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    out.extend((size as u32 + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend([16, 0, 0, 0, 1, 0, 2, 0, 0x44, 0xac, 0, 0, 0x10, 0xb1, 2, 0, 4, 0, 16, 0]);
    out.extend(b"data");
    out.extend((size as u32).to_le_bytes());
    out.extend((0..size).map(|at| (at as u8).wrapping_mul(31).wrapping_add(seed).wrapping_add((at / 251) as u8)));
    out
}

impl Gig {
    fn new() -> Self {
        let dir = tempfile::tempdir_in("target").unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (stick, folder) = (root.join("MY USB"), root.join("Recordings"));
        fs::create_dir(&stick).unwrap();
        Self { _dir: dir, root, stick, folder }
    }

    fn put(&self, name: &str, data: &[u8], time: u64) -> PathBuf {
        let path = self.stick.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        let time = UNIX_EPOCH + Duration::from_secs(time);
        use std::os::darwin::fs::FileTimesExt;
        fs::File::options().write(true).open(&path).unwrap().set_times(fs::FileTimes::new().set_created(time).set_modified(time)).unwrap();
        path
    }

    fn run(&self, go: bool) -> Value {
        let found = tapes::run(&serde_json::from_value(json!({"destination": self.stick, "folder": self.folder, "record": self.root.join("data"), "go": go})).unwrap(), false);
        let rest = |folder: &Path| fs::read_dir(folder).into_iter().flatten().filter(|entry| entry.as_ref().unwrap().file_name().to_string_lossy().contains(".part")).count();
        assert_eq!((rest(&self.folder), rest(&self.root.join("data"))), (0, 0));
        found
    }

    fn made(&self) -> Vec<String> {
        let mut out = fs::read_dir(&self.folder).into_iter().flatten().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
        out.sort();
        out
    }
}

fn count(found: &Value, name: &str) -> usize {
    found[name].as_array().map_or(0, Vec::len)
}

fn stamp(time: u64) -> String {
    ::stick::files::minute(time as i64)
}

#[test]
fn recordings_of_every_player_are_listed_and_copied_once() {
    let gig = Gig::new();
    let first = gig.put("PIONEER REC/REC001.WAV", &sound(1, 400_000), EVENING);
    gig.put("PIONEER REC/REC002.WAV", &sound(2, 300_000), EVENING + 7200);
    gig.put("sessions/Live/Deep/Down/set.wav", &sound(3, 200_000), EVENING + 90_000);
    gig.put("Sessions/Live/Deep/Down/Under/far.wav", &sound(4, 200_000), EVENING);
    gig.put("Contents/track.wav", &sound(5, 200_000), EVENING);
    gig.put("PIONEER REC/._REC001.WAV", &sound(6, 200_000), EVENING);
    gig.put("PIONEER REC/notes.txt", b"notes", EVENING);
    std::os::unix::fs::symlink(gig.stick.join("Contents/track.wav"), gig.stick.join("PIONEER REC/link.wav")).unwrap();
    std::os::unix::fs::symlink(gig.stick.join("Contents"), gig.stick.join("PIONEER_REC")).unwrap();
    let before = walk_plain(&gig.stick);
    let seen = gig.run(false);
    assert_eq!((count(&seen, "new"), count(&seen, "made"), count(&seen, "left")), (3, 0, 0), "{seen:#}");
    assert_eq!((&seen["new"][0]["name"], &seen["new"][0]["bytes"], &seen["new"][0]["at"]), (&json!("PIONEER REC/REC001.WAV"), &json!(400_044), &json!(EVENING)));
    assert_eq!(seen["new"][0]["seconds"], json!(2.268));
    assert!(!gig.folder.exists() && !gig.root.join("data").exists());
    let done = gig.run(true);
    assert_eq!((count(&done, "made"), count(&done, "left")), (3, 0), "{done:#}");
    let name = |time: u64| format!("MY USB {}.wav", stamp(time));
    assert_eq!(gig.made(), [name(EVENING), name(EVENING + 7200), name(EVENING + 90_000)]);
    let copy = gig.folder.join(name(EVENING));
    assert_eq!((fs::read(&copy).unwrap(), done["made"][0]["path"].as_str().unwrap()), (sound(1, 400_000), copy.to_str().unwrap()));
    assert_eq!(fs::metadata(&copy).unwrap().modified().unwrap(), UNIX_EPOCH + Duration::from_secs(EVENING));
    assert_eq!((count(&gig.run(false), "new"), count(&gig.run(true), "made")), (0, 0));
    fs::remove_file(&copy).unwrap();
    fs::rename(gig.folder.join(name(EVENING + 7200)), gig.root.join("moved.wav")).unwrap();
    fs::rename(&first, gig.stick.join("PIONEER REC/My set.WAV")).unwrap();
    assert_eq!((count(&gig.run(false), "new"), count(&gig.run(true), "made")), (0, 0));
    fs::rename(gig.stick.join("PIONEER REC/My set.WAV"), first).unwrap();
    assert!(before == walk_plain(&gig.stick));
}

fn walk_plain(root: &Path) -> BTreeMap<PathBuf, (u64, i64)> {
    let mut out = BTreeMap::new();
    let mut open = vec![root.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let meta = entry.as_ref().unwrap().path().symlink_metadata().unwrap();
            if meta.is_dir() {
                open.push(entry.unwrap().path());
            } else {
                out.insert(entry.unwrap().path(), (meta.len(), meta.mtime()));
            }
        }
    }
    out
}

#[test]
fn two_sets_of_one_minute_and_a_file_of_the_user_get_their_own_names() {
    let gig = Gig::new();
    gig.put("PIONEER REC/A.WAV", &sound(1, 100_000), EVENING);
    gig.put("PIONEER REC/B.WAV", &sound(2, 100_000), EVENING + 1);
    gig.put("PIONEER REC/C.WAV", &sound(3, 100_000), EVENING + 3600 * 5);
    let name = |time: u64, more: &str| format!("MY USB {}{more}.wav", stamp(time));
    fs::create_dir(&gig.folder).unwrap();
    fs::write(gig.folder.join(name(EVENING, "")), b"mine").unwrap();
    let done = gig.run(true);
    assert_eq!(count(&done, "made"), 3, "{done:#}");
    let mut names = vec![name(EVENING, ""), name(EVENING, " (2)"), name(EVENING, " (3)"), name(EVENING + 3600 * 5, "")];
    names.sort();
    assert_eq!(gig.made(), names);
    assert_eq!(fs::read(gig.folder.join(name(EVENING, ""))).unwrap(), b"mine");
}

#[test]
fn the_same_sound_is_copied_once() {
    let gig = Gig::new();
    gig.put("PIONEER REC/A.WAV", &sound(1, 100_000), EVENING);
    gig.put("Sessions/A copy.wav", &sound(1, 100_000), EVENING + 900);
    let seen = gig.run(false);
    assert_eq!((count(&seen, "new"), count(&seen, "left")), (1, 1), "{seen:#}");
    let done = gig.run(true);
    assert_eq!((count(&done, "made"), &done["left"][0]["name"], &done["left"][0]["why"]), (1, &json!("Sessions/A copy.wav"), &json!("The same recording is on this USB twice")), "{done:#}");
    let done = gig.run(true);
    assert_eq!((count(&done, "made"), count(&done, "left")), (0, 0));
    gig.put("Sessions/Later.wav", &sound(1, 100_000), EVENING + 7);
    assert_eq!(count(&gig.run(false), "new"), 1);
    let done = gig.run(true);
    assert_eq!((count(&done, "made"), &done["left"][0]["why"]), (0, &json!("This recording was already copied")));
    assert_eq!(count(&gig.run(false), "new"), 0);

    let other = Gig::new();
    other.put("PIONEER REC/A.WAV", &sound(9, 100_000), EVENING);
    fs::create_dir(&other.folder).unwrap();
    fs::write(other.folder.join("From before.wav"), sound(9, 100_000)).unwrap();
    let done = other.run(true);
    assert_eq!((count(&done, "made"), &done["left"][0]["why"], other.made().len()), (0, &json!("This recording was already copied"), 1));
    assert_eq!(count(&other.run(false), "new"), 0);
}

#[test]
fn a_clock_change_or_another_time_zone_makes_nothing_new() {
    let gig = Gig::new();
    let path = gig.put("PIONEER REC/A.WAV", &sound(1, 100_000), EVENING);
    gig.run(true);
    for by in [3600, 9 * 3600, 5 * 3600 + 1800] {
        fs::File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(EVENING - by)).unwrap();
        assert_eq!(count(&gig.run(false), "new"), 0);
    }
}

#[test]
fn a_growing_or_broken_file_waits() {
    let gig = Gig::new();
    let data = sound(1, 300_000);
    gig.put("PIONEER REC/A.WAV", &data[..200_000], EVENING);
    gig.put("PIONEER REC/B.WAV", &sound(2, 300_000), EVENING);
    gig.put("PIONEER REC/C.WAV", b"", EVENING);
    gig.put("PIONEER REC/D.MP3", &[0; 5000], EVENING);
    let seen = gig.run(false);
    assert_eq!((count(&seen, "new"), count(&seen, "left")), (1, 3), "{seen:#}");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let growing = gig.put("PIONEER REC/E.WAV", &data, now);
    let size = data.len() as u64;
    let work = std::thread::spawn(move || {
        for n in 1..=30 {
            std::thread::sleep(Duration::from_millis(100));
            fs::File::options().append(true).open(&growing).unwrap().set_len(size + n * 1000).unwrap();
        }
    });
    let done = gig.run(true);
    assert_eq!((count(&done, "made"), count(&done, "left")), (1, 4), "{done:#}");
    assert!(done["left"].as_array().unwrap().contains(&json!({"name": "PIONEER REC/E.WAV", "why": "Still being recorded"})), "{done:#}");
    work.join().unwrap();
    gig.put("PIONEER REC/A.WAV", &data, EVENING);
    assert_eq!(count(&gig.run(true), "made"), 2);
}

fn crc(data: &[u8], wide: u32, poly: u32) -> u32 {
    let (top, mask) = (1 << (wide - 1), (1_u64 << wide) as u32 - 1);
    data.iter().fold(0, |sum, byte| (0..8).fold(sum ^ u32::from(*byte) << (wide - 8), |sum, _| if sum & top != 0 { sum << 1 ^ poly } else { sum << 1 }) & mask)
}

fn flac(frames: u8, total: u64) -> Vec<u8> {
    let mut out = b"fLaC".to_vec();
    out.extend([0x80, 0, 0, 34, 0x10, 0, 0x10, 0, 0, 0, 0, 0, 0, 0]);
    out.extend((44_100_u64 << 44 | 1 << 41 | 15 << 36 | total).to_be_bytes());
    out.extend([0; 16]);
    for number in 0..frames {
        let mut frame = vec![0xff, 0xf8, 0xc9, 0x18, number];
        frame.push(crc(&frame, 8, 0x07) as u8);
        frame.extend([0, number, 1, 0, number, 2]);
        let sum = crc(&frame, 16, 0x8005) as u16;
        frame.extend(sum.to_be_bytes());
        out.extend(frame);
    }
    out
}

fn aiff(frames: u32) -> Vec<u8> {
    let bytes = frames * 4;
    let mut out = b"FORM".to_vec();
    out.extend((bytes + 46).to_be_bytes());
    out.extend(b"AIFFCOMM\0\0\0\x12\0\x02");
    out.extend(frames.to_be_bytes());
    out.extend([0, 16, 0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    out.extend(b"SSND");
    out.extend((bytes + 8).to_be_bytes());
    out.extend([0; 8]);
    out.extend((0..bytes).map(|at| (at * 7) as u8));
    out
}

fn field(mut data: Vec<u8>, at: usize, value: u32) -> Vec<u8> {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    data
}

fn wide(size: usize, told: u64) -> Vec<u8> {
    let plain = sound(9, size);
    let mut out = b"RF64\xff\xff\xff\xffWAVEds64".to_vec();
    out.extend(28_u32.to_le_bytes());
    for value in [size as u64 + 72, told, size as u64 / 4] {
        out.extend(value.to_le_bytes());
    }
    out.extend([0; 4]);
    out.extend(&plain[12..40]);
    out.extend([0xff; 4]);
    out.extend(&plain[44..]);
    out
}

fn paged(sizes: &[usize]) -> Vec<u8> {
    let mut out = vec![];
    for size in sizes {
        out.extend(b"OggS");
        out.extend([0; 22]);
        out.push((size / 255 + 1) as u8);
        out.extend(vec![255; size / 255]);
        out.push((size % 255) as u8);
        out.extend(vec![7; *size]);
    }
    out
}

fn boxes(parts: &[(&[u8; 4], usize)]) -> Vec<u8> {
    let mut out = vec![];
    for (name, size) in parts {
        out.extend((*size as u32 + 8).to_be_bytes());
        out.extend(*name);
        out.extend(vec![1; *size]);
    }
    out
}

#[test]
fn a_recording_that_was_cut_gets_no_finished_name() {
    let good = sound(3, 352_800);
    let cut = |data: &[u8], size: usize| data[..size].to_vec();
    let short = field(cut(&good, 1044), 4, 1036);
    let mp3 = [vec![0xff, 0xfb, 0x90, 0x00], vec![0; 413]].concat().repeat(8);
    let adts = [vec![0xff, 0xf1, 0x50, 0x80, 0x0c, 0x9f, 0xfc], vec![1; 93]].concat().repeat(8);
    let song = boxes(&[(b"ftyp", 24), (b"moov", 300), (b"mdat", 5000)]);
    let whole = [
        ("good.wav", good.clone()), ("open data.wav", field(sound(4, 352_800), 40, 0)), ("streamed.wav", field(sound(5, 352_800), 40, u32::MAX)),
        ("wide.wav", wide(300_000, 300_000)), ("wide open.wav", wide(299_000, 0)), ("known.flac", flac(20, 20 * 4096)), ("streamed.flac", flac(21, 0)),
        ("good.aiff", aiff(30_000)), ("good.ogg", paged(&[3000, 4000])), ("good.m4a", song.clone()), ("good.mp3", mp3.clone()), ("tagged.mp3", [b"ID3\x04\0\0\0\0\0\x0aabcdefghij".to_vec(), mp3].concat()), ("good.aac", adts),
    ];
    let bad = [
        ("cut.wav", short), ("no data.wav", field(cut(&good, 44), 40, 0)), ("open.wav", field(field(good.clone(), 4, 0), 40, 0)), ("no sound.wav", field([&good[..36], &[7; 5000]].concat(), 4, 5028)),
        ("wide cut.wav", cut(&wide(300_000, 300_000), 200_000)), ("zero.flac", [b"fLaC".to_vec(), vec![0; 80]].concat()), ("cut.flac", cut(&flac(20, 20 * 4096), 42 + 14 * 12)),
        ("half.flac", cut(&flac(20, 0), 42 + 14 * 12 + 5)), ("cut.aiff", { let mut data = cut(&aiff(30_000), 50_000); data[4..8].copy_from_slice(&49_992_u32.to_be_bytes()); data }),
        ("cut.ogg", cut(&paged(&[3000, 4000]), 5000)), ("cut.m4a", cut(&song, 3000)), ("no index.m4a", boxes(&[(b"ftyp", 24), (b"mdat", 5000)])), ("zero.mp3", [b"ID3\x04\0\0\0\0\0\0".to_vec(), vec![0; 5000]].concat()), ("zero.aac", [vec![0xff, 0xf1], vec![0; 5000]].concat()),
    ];
    let gig = Gig::new();
    for (at, (name, data)) in whole.iter().chain(&bad).enumerate() {
        gig.put(&format!("PIONEER REC/{name}"), data, EVENING + 60 * at as u64);
    }
    let names = |found: &Value| found["left"].as_array().unwrap().iter().map(|left| left["name"].as_str().unwrap().rsplit('/').next().unwrap().to_owned()).collect::<BTreeSet<_>>();
    let expected = bad.iter().map(|(name, _)| (*name).to_owned()).collect::<BTreeSet<_>>();
    let seen = gig.run(false);
    assert_eq!((names(&seen), count(&seen, "new")), (expected.clone(), whole.len()), "{seen:#}");
    let done = gig.run(true);
    assert_eq!((names(&done), count(&done, "made"), gig.made().len()), (expected.clone(), whole.len(), whole.len()), "{done:#}");
    assert!(done["left"].as_array().unwrap().iter().all(|left| ["Not a finished recording", "This recording was cut off"].contains(&left["why"].as_str().unwrap())), "{done:#}");
    for (name, data) in &bad {
        assert_eq!(&fs::read(gig.stick.join("PIONEER REC").join(name)).unwrap(), data);
    }
    assert_eq!(names(&gig.run(true)), expected);
}

#[test]
fn a_time_that_cannot_be_right_is_not_told() {
    let gig = Gig::new();
    gig.put("PIONEER REC/REC007.WAV", &sound(1, 100_000), 315_532_800);
    let done = gig.run(true);
    assert_eq!((&done["made"][0]["at"], gig.made()), (&Value::Null, vec!["MY USB REC007.wav".to_owned()]));
    assert_eq!(count(&gig.run(false), "new"), 0);
}

#[test]
fn a_folder_that_is_missing_or_on_the_usb_is_refused() {
    let gig = Gig::new();
    gig.put("PIONEER REC/A.WAV", &sound(1, 100_000), EVENING);
    let run = |folder: &Path| tapes::run(&serde_json::from_value(json!({"destination": gig.stick, "folder": folder, "record": gig.root.join("data"), "go": true})).unwrap(), false);
    assert_eq!(run(&gig.root.join("no/such")) ["kind"], json!("folder"));
    assert_eq!(run(Path::new("/Volumes/not there/Recordings"))["kind"], json!("folder"));
    assert_eq!(run(&gig.stick.join("Recordings"))["error"], json!("Choose a folder for recordings that is not on this USB"));
    assert!(!gig.stick.join("Recordings").exists());
    fs::remove_dir_all(&gig.stick).unwrap();
    assert_eq!(run(&gig.folder)["kind"], json!("unplugged"));
}
