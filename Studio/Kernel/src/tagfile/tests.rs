use super::super::swap::tests::FAIL;
use super::super::{info, read, Vorbis};
use super::*;
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
use std::process::Command;
use std::time::Instant;

static ALONE: Mutex<()> = Mutex::new(());

struct Den(PathBuf);
impl Den {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("nu-tagfile-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("Data/filetags")).unwrap();
        Den(path)
    }
    fn file(&self, name: &str, data: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, data).unwrap();
        path
    }
    fn desk(&self) -> PathBuf {
        self.0.join("Data/filetags")
    }
    fn ask(&self, request: Value) -> Value {
        run(&self.desk(), &serde_json::to_vec(&request).unwrap()).unwrap()
    }
    fn write(&self, uuid: &str, path: &Path, was: Value, now: Value) -> Value {
        self.ask(json!({"do": "write", "songs": [{"uuid": uuid, "path": path, "was": was, "now": now}]}))
    }
    fn spares(&self) -> usize {
        fs::read_dir(&self.0).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(".nu")).count()
    }
}
impl Drop for Den {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn safe(n: usize) -> [u8; 4] {
    crate::cover::safe(n)
}
fn frame(v: u8, id: &str, body: &[u8]) -> Vec<u8> {
    let mut out = id.as_bytes().to_vec();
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
fn words(v: u8, id: &str, text: &str) -> Vec<u8> {
    let mut body = vec![if v == 4 { 3 } else if text.is_ascii() { 0 } else { 1 }];
    if body[0] == 1 {
        body.extend([0xff, 0xfe]);
        body.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    } else {
        body.extend(text.as_bytes());
    }
    frame(v, id, &body)
}
fn picture(v: u8, n: usize) -> Vec<u8> {
    let mut body = vec![0];
    body.extend(if v == 2 { &b"JPG"[..] } else { &b"image/jpeg\0"[..] });
    body.extend([3, 0, 0xff, 0xd8, 0xff, 0xe0]);
    body.extend((0..n).map(|n| if n % 7 == 0 { 0xff } else { (n % 251) as u8 }));
    frame(v, if v == 2 { "PIC" } else { "APIC" }, &body)
}
fn some(v: u8) -> Vec<u8> {
    let id = |long: &'static str, short: &'static str| if v == 2 { short } else { long };
    [
        words(v, id("TIT2", "TT2"), "Old Title"),
        frame(v, id("PRIV", "UFI"), &[7; 300]),
        words(v, id("TPE1", "TP1"), "Old Artist"),
        frame(v, id("COMM", "COM"), b"\0engiTunNORM\0 0001"),
        frame(v, id("COMM", "COM"), b"\0eng\0/* A / B */"),
        words(v, id("TKEY", "TKE"), "Fm"),
        frame(v, id("TXXX", "TXX"), b"\0INITIALKEY\0Fm"),
        frame(v, id("TXXX", "TXX"), b"\0CATALOGNUMBER\0NU 001"),
        if v == 4 { [words(4, "TDRC", "2026-11-06"), words(4, "TDRL", "2026-11-06")].concat() } else { [words(v, id("TYER", "TYE"), "2026"), words(v, id("TDAT", "TDA"), "0611")].concat() },
        picture(v, 5000),
        frame(v, id("GEOB", "GEO"), &[9; 777]),
    ].concat()
}
fn head(v: u8, flags: u8, n: usize) -> Vec<u8> {
    let mut out = vec![b'I', b'D', b'3', v, 0, flags];
    out.extend(safe(n));
    out
}
fn tag(v: u8, pad: usize) -> Vec<u8> {
    let frames = some(v);
    [head(v, 0, frames.len() + pad), frames, vec![0; pad]].concat()
}
fn stuffed(b: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    for (n, &c) in b.iter().enumerate() {
        out.push(c);
        if c == 0xff && b.get(n + 1).is_none_or(|&next| next == 0 || next >= 0xe0) {
            out.push(0);
        }
    }
    out
}
fn sound(n: u32) -> Vec<u8> {
    (0..n).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect()
}
fn chunk(id: &[u8], data: &[u8], little: bool) -> Vec<u8> {
    let n = data.len() as u32;
    let mut out = id.to_vec();
    out.extend(if little { n.to_le_bytes() } else { n.to_be_bytes() });
    out.extend(data);
    out.extend(vec![0; (n % 2) as usize]);
    out
}
fn iff(parts: &[Vec<u8>], little: bool) -> Vec<u8> {
    let body = parts.concat();
    let n = body.len() as u32 + 4;
    let mut out = if little { b"RIFF".to_vec() } else { b"FORM".to_vec() };
    out.extend(if little { n.to_le_bytes() } else { n.to_be_bytes() });
    out.extend(if little { b"WAVE" } else { b"AIFF" });
    out.extend(body);
    out
}
fn common(little: bool) -> Vec<u8> {
    if little {
        chunk(b"fmt ", &[1, 0, 2, 0, 0x44, 0xac, 0, 0, 0x10, 0xb1, 2, 0, 4, 0, 16, 0], true)
    } else {
        chunk(b"COMM", &[0, 2, 0, 0, 0x44, 0x5c, 0, 16, 0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0], false)
    }
}
fn pcm(little: bool, n: u32) -> Vec<u8> {
    chunk(if little { b"data" } else { b"SSND" }, &sound(n), little)
}
fn list(rows: &[(&str, &str)]) -> Vec<u8> {
    let mut out = b"INFO".to_vec();
    for (id, text) in rows {
        out.extend(chunk(id.as_bytes(), &[text.as_bytes(), &[0]].concat(), true));
    }
    chunk(b"LIST", &out, true)
}
fn vorbis(rows: &[&str]) -> Vec<u8> {
    let mut out = 3u32.to_le_bytes().to_vec();
    out.extend(b"ref");
    out.extend((rows.len() as u32).to_le_bytes());
    for row in rows {
        out.extend((row.len() as u32).to_le_bytes());
        out.extend(row.as_bytes());
    }
    out
}
fn flac(blocks: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"fLaC".to_vec();
    for (n, (kind, body)) in blocks.iter().enumerate() {
        let mut top = (body.len() as u32).to_be_bytes();
        top[0] = kind | if n + 1 == blocks.len() { 0x80 } else { 0 };
        out.extend(top);
        out.extend(body);
    }
    out.extend(sound(70_001));
    out
}
fn stream() -> Vec<u8> {
    let mut out = vec![0; 34];
    out[10..18].copy_from_slice(&(44_100u64 << 44 | 1 << 41 | 15 << 36 | 441_000).to_be_bytes());
    out
}
fn mpeg() -> Vec<u8> {
    let mut out = vec![];
    for n in 0..150u32 {
        out.extend([0xff, 0xfb, 0x90, 0x64]);
        out.extend(sound(413).iter().map(|c| c.wrapping_add(n as u8) & 0x7f));
    }
    out
}
fn old(title: &str, artist: &str, comment: &str) -> Vec<u8> {
    let mut out = b"TAG".to_vec();
    out.resize(128, 0);
    out[3..3 + title.len()].copy_from_slice(title.as_bytes());
    out[33..33 + artist.len()].copy_from_slice(artist.as_bytes());
    out[93..97].copy_from_slice(b"2026");
    out[97..97 + comment.len()].copy_from_slice(comment.as_bytes());
    out[126] = 4;
    out[127] = 18;
    out
}
fn atom(name: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend(name);
    out.extend(body);
    out
}
fn item(name: &[u8], text: &str) -> Vec<u8> {
    atom(name, &atom(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0], text.as_bytes()].concat()))
}
fn own(name: &str, text: &str) -> Vec<u8> {
    let part = |id: &[u8], value: &str| atom(id, &[&[0; 4], value.as_bytes()].concat());
    atom(b"----", &[part(b"mean", "com.apple.iTunes"), part(b"name", name), atom(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0], text.as_bytes()].concat())].concat())
}
fn movie(first: bool, wide: bool, tagged: bool, spare: usize, gap: usize) -> Vec<u8> {
    let ftyp = atom(b"ftyp", b"M4A \0\0\0\0M4A mp42");
    let heard = sound(40_000);
    let build = |start: u64| {
        let offsets: Vec<u8> = (0..40u64).flat_map(|n| { let at = start + n * 1000; if wide { at.to_be_bytes().to_vec() } else { (at as u32).to_be_bytes().to_vec() } }).collect();
        let table = atom(if wide { b"co64" } else { b"stco" }, &[&[0, 0, 0, 0, 0, 0, 0, 40], &offsets[..]].concat());
        let entry = atom(b"mp4a", &[&[0; 16][..], &[0, 2, 0, 16, 0, 0, 0, 0, 0xac, 0x44, 0, 0]].concat());
        let stsd = atom(b"stsd", &[&[0, 0, 0, 0, 0, 0, 0, 1], &entry[..]].concat());
        let minf = atom(b"minf", &atom(b"stbl", &[stsd, table].concat()));
        let mdhd = atom(b"mdhd", &[&[0; 12][..], &44_100u32.to_be_bytes(), &441_000u32.to_be_bytes(), &[0; 4]].concat());
        let hdlr = atom(b"hdlr", &[&[0; 8][..], b"soun", &[0; 13]].concat());
        let trak = atom(b"trak", &atom(b"mdia", &[mdhd, hdlr, minf].concat()));
        let mut parts = vec![atom(b"mvhd", &[0; 100]), trak];
        if tagged {
            let rows = [item(b"\xa9nam", "Old Title"), item(b"\xa9ART", "Old Artist"), own("initialkey", "Fm"), own("CATALOG", "NU 001"), item(b"\xa9day", "2026-11-06"),
                atom(b"covr", &atom(b"data", &[&[0, 0, 0, 13, 0, 0, 0, 0, 0xff, 0xd8, 0xff], &[5; 3000][..]].concat()))].concat();
            let mut meta = vec![0; 4];
            meta.extend(atom(b"hdlr", b"\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0"));
            meta.extend(atom(b"ilst", &rows));
            if spare > 0 {
                meta.extend(atom(b"free", &vec![0; spare - 8]));
            }
            parts.push(atom(b"udta", &[atom(b"name", b"kept"), atom(b"meta", &meta)].concat()));
        }
        atom(b"moov", &parts.concat())
    };
    let space = if gap > 0 { atom(b"free", &vec![0; gap - 8]) } else { vec![] };
    if first {
        let start = ftyp.len() + build(0).len() + space.len() + 8;
        [ftyp, build(start as u64), space, atom(b"mdat", &heard)].concat()
    } else {
        let start = ftyp.len() + 8;
        [ftyp, atom(b"mdat", &heard), build(start as u64)].concat()
    }
}

fn every() -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<(String, Vec<u8>)> = vec![];
    for little in [false, true] {
        let ending = if little { "wav" } else { "aiff" };
        let id: &[u8] = if little { b"id3 " } else { b"ID3 " };
        for v in 2..=4 {
            for pad in [0, 200, 3001] {
                let tag = chunk(id, &tag(v, pad), little);
                all.push((format!("last-{v}-{pad}.{ending}"), iff(&[common(little), pcm(little, 70_001), tag.clone()], little)));
                all.push((format!("first-{v}-{pad}.{ending}"), iff(&[tag.clone(), common(little), chunk(b"XTRA", &[3; 41], little), pcm(little, 70_000)], little)));
                all.push((format!("middle-{v}-{pad}.{ending}"), iff(&[pcm(little, 70_001), tag.clone(), common(little), chunk(b"LGWV", &[3; 41], little)], little)));
            }
        }
        all.push((format!("bare.{ending}"), iff(&[common(little), pcm(little, 70_001)], little)));
        let mut cut = iff(&[common(little), pcm(little, 70_001)], little);
        cut.pop();
        all.push((format!("unpadded.{ending}"), cut));
        let mut cut = iff(&[common(little), pcm(little, 70_000), chunk(id, &[tag(4, 0), vec![0]].concat(), little)], little);
        if cut.len() % 2 == 0 && tag(4, 1).len() % 2 == 1 {
            cut.pop();
        }
        all.push((format!("unpadded-tag.{ending}"), cut));
        all.push((format!("after.{ending}"), [iff(&[common(little), pcm(little, 70_000), chunk(id, &tag(3, 0), little)], little), vec![0xab; 77]].concat()));
        all.push((format!("empty-chunk.{ending}"), iff(&[common(little), pcm(little, 70_000), chunk(id, &[], little)], little)));
    }
    let info = list(&[("INAM", "Old Title"), ("ISFT", "Recorder"), ("IART", "Old Artist"), ("ICRD", "2026-11-06"), ("ICMT", "odd")]);
    all.push(("info.wav".into(), iff(&[common(true), info.clone(), pcm(true, 70_001)], true)));
    all.push(("info-last.wav".into(), iff(&[common(true), pcm(true, 70_001), info.clone()], true)));
    all.push(("info-both.wav".into(), iff(&[common(true), pcm(true, 70_001), info.clone(), chunk(b"ID3 ", &tag(3, 10), true)], true)));
    for v in 2..=4 {
        for pad in [0, 5, 4000] {
            all.push((format!("{v}-{pad}.mp3"), [tag(v, pad), mpeg()].concat()));
        }
    }
    all.push(("two.mp3".into(), [tag(3, 50), mpeg(), old("Old Title", "Old Artist", "note")].concat()));
    all.push(("one.mp3".into(), [mpeg(), old("Old Title", "Old Artist", "note")].concat()));
    all.push(("none.mp3".into(), mpeg()));
    let frames = some(4);
    let mut foot = head(4, 0x10, frames.len());
    foot[..3].copy_from_slice(b"3DI");
    all.push(("footer.mp3".into(), [head(4, 0x10, frames.len()), frames.clone(), foot, mpeg()].concat()));
    let loose = stuffed(&some(3));
    all.push(("sync-3.mp3".into(), [head(3, 0x80, loose.len()), loose, mpeg()].concat()));
    let loose = stuffed(&some(2));
    all.push(("sync-2.mp3".into(), [head(2, 0x80, loose.len()), loose, mpeg()].concat()));
    let big = words(4, "TIT2", "Old Title");
    let mut image = picture(4, 900)[10..].to_vec();
    image = stuffed(&image);
    let mut part = b"APIC".to_vec();
    part.extend(safe(image.len()));
    part.extend([0, 2]);
    part.extend(&image);
    let body = [big, part].concat();
    all.push(("sync-4.mp3".into(), [head(4, 0x80, body.len() + 30), body, vec![0; 30], mpeg()].concat()));
    let body = [vec![0, 0, 0, 6, 0, 0, 0, 0, 0, 0], some(3)].concat();
    all.push(("extended-3.mp3".into(), [head(3, 0x40, body.len()), body, mpeg()].concat()));
    let body = [vec![0, 0, 0, 6, 1, 0], some(4)].concat();
    all.push(("extended-4.mp3".into(), [head(4, 0x40, body.len()), body, mpeg()].concat()));
    let mut wrong = words(4, "TIT2", "Old Title");
    let image = picture(3, 5000);
    wrong.extend(image);
    all.push(("sizes-4.mp3".into(), [head(4, 0, wrong.len()), wrong, mpeg()].concat()));
    let rows = ["TITLE=Old Title", "encoder=x", "artist=Old Artist", "ARTIST=Second", "INITIALKEY=Fm", "DATE=2026-11-06", "CATALOGNUMBER=NU 001"];
    let art = (6, vec![1; 4000]);
    all.push(("padded.flac".into(), flac(&[(0, stream()), (4, vorbis(&rows)), art.clone(), (1, vec![0; 900])])));
    all.push(("tight.flac".into(), flac(&[(0, stream()), (1, vec![0; 4]), art.clone(), (4, vorbis(&rows))])));
    all.push(("plain.flac".into(), flac(&[(0, stream())])));
    all.push(("other.flac".into(), flac(&[(0, stream()), (3, vec![1; 36])])));
    all.push(("tagged.flac".into(), [tag(3, 0), flac(&[(0, stream()), (4, vorbis(&rows))])].concat()));
    for (name, data) in [
        ("last", movie(false, false, true, 0, 0)), ("last-free", movie(false, false, true, 600, 0)), ("first", movie(true, false, true, 0, 0)), ("first-free", movie(true, false, true, 600, 0)),
        ("first-tight", movie(true, false, true, 9, 0)), ("first-gap", movie(true, false, true, 0, 900)), ("first-wide", movie(true, true, true, 0, 0)), ("bare", movie(true, false, false, 0, 0)), ("bare-last", movie(false, true, false, 0, 0)),
    ] {
        all.push((format!("{name}.m4a"), data));
    }
    all
}

const WAS: &str = r#"{"title":"Old Title","artist":"Old Artist","genre":"","key":"4A","released":"2026-11-06","comment":""}"#;

#[test]
fn a_stale_temp_link_does_not_change_an_unrelated_file() {
    let den = Den::new("part");
    let song = den.file("other.mp3", b"stay");
    let file = den.desk().join("pending.json");
    std::os::unix::fs::symlink(&song, file.with_extension("part")).unwrap();
    put(&file, b"new").unwrap();
    assert_eq!(fs::read(song).unwrap(), b"stay");
    assert_eq!(fs::read(file).unwrap(), b"new");
}

#[test]
fn unreadable_undo_history_blocks_a_tag_change() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let den = Den::new("undo-history");
    let original = [tag(4, 0), mpeg()].concat();
    let path = den.file("a.mp3", &original);
    let history = Pile::place(&den.desk(), "u").unwrap();
    fs::create_dir_all(history.parent().unwrap()).unwrap();
    for data in [b"{".as_slice(), b"{\"schema\":99,\"entries\":[]}\n"] {
        fs::write(&history, data).unwrap();
        let result = den.write("u", &path, with(json!({})), with(json!({"title":"New"})));
        assert_eq!(result["failed"][0]["fault"], Fault::History as i32);
        assert_eq!(fs::read(&history).unwrap(), data);
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

fn with(changes: Value) -> Value {
    let mut all: Value = serde_json::from_str(WAS).unwrap();
    all.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
    all
}

fn heard(name: &str, data: &[u8]) -> Vec<u8> {
    if name.ends_with("mp3") {
        return mpeg();
    }
    let n = if name.ends_with("m4a") { 40_000 } else if name.ends_with("flac") || data.windows(4).any(|w| w == 70_001u32.to_be_bytes() || w == 70_001u32.to_le_bytes()) { 70_001 } else { 70_000 };
    sound(n)
}
fn holds(data: &[u8], part: &[u8]) -> bool {
    data.windows(part.len()).any(|w| w == part)
}

#[test]
fn every_kind_of_file_takes_edits_and_gives_every_byte_back() {
    let den = Den::new("every");
    for (name, data) in every() {
        let path = den.file(&name, &data);
        let first = fs::metadata(&path).unwrap();
        let before = read(&path).unwrap_or_else(|e| panic!("{name} {e}"));
        let one = with(json!({"title": "Náme – 新しい", "genre": "TECHNO", "key": "8A"}));
        let reply = den.write(&name.replace('.', "-"), &path, with(json!({})), one.clone());
        assert_eq!(reply, json!({"changed": [name.replace('.', "-")], "failed": []}), "{name}");
        let after = fs::read(&path).unwrap();
        let now = read(&path).unwrap();
        assert_eq!((now.title.as_str(), now.genre.as_str(), now.key.as_str()), ("Náme – 新しい", "TECHNO", "8A"), "{name}");
        assert_eq!((now.artist.as_str(), now.seconds, now.cover, now.released.as_str(), now.comment.as_str()), (before.artist.as_str(), before.seconds, before.cover, before.released.as_str(), before.comment.as_str()), "{name}");
        assert!(holds(&after, &heard(&name, &data)), "{name}");
        for part in [&[7u8; 300][..], &[9; 777], b"NU 001", b"iTunNORM", b"CATALOG", b"Recorder", &[3; 41], &[0xab; 77], b"kept", &[1; 4000], &[5; 3000]] {
            assert_eq!(holds(&data, part), holds(&after, part), "{name}");
        }
        assert!(name == "tagged.flac" || !holds(&after, b"Fm\0TXXX") && !(holds(&data, b"INITIALKEY\0Fm") && holds(&after, b"INITIALKEY\0Fm")), "{name}");
        let two = with(json!({"title": "Short", "genre": "TECHNO", "key": "8A", "artist": "", "released": "2025-01-31", "comment": "Hello, wörld"}));
        den.write(&name.replace('.', "-"), &path, one.clone(), two.clone());
        let now = read(&path).unwrap();
        assert_eq!((now.title.as_str(), now.artist.as_str()), ("Short", ""), "{name}");
        assert!(now.comment.ends_with("Hello, wörld") && now.comment.starts_with("/* A") == before.comment.starts_with("/* A"), "{name} {}", now.comment);
        assert!(now.released == "2025-01-31" || now.date == "2025-01-31", "{name} {} {}", now.released, now.date);
        assert!(holds(&fs::read(&path).unwrap(), &heard(&name, &data)), "{name}");
        den.write(&name.replace('.', "-"), &path, two.clone(), one.clone());
        assert_eq!(fs::read(&path).unwrap(), after, "{name}");
        den.write(&name.replace('.', "-"), &path, one, with(json!({})));
        assert_eq!(fs::read(&path).unwrap(), data, "{name}");
        let last = fs::metadata(&path).unwrap();
        assert_eq!((last.mtime(), last.mtime_nsec(), last.mode()), (first.mtime(), first.mtime_nsec(), first.mode()), "{name}");
        assert!(!den.desk().join("undo").join(format!("{}.old", name.replace('.', "-"))).exists());
    }
    assert_eq!(den.spares(), 0);
}

#[test]
fn several_edits_at_once_go_back_in_one_step_or_two() {
    let den = Den::new("chain");
    for (name, data) in every() {
        let path = den.file(&name, &data);
        let steps = [with(json!({})), with(json!({"title": "A"})), with(json!({"title": "A", "artist": "Bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"})), with(json!({"title": "A", "artist": "C", "key": ""}))];
        for pair in steps.windows(2) {
            den.write("u1", &path, pair[0].clone(), pair[1].clone());
        }
        den.write("u1", &path, steps[3].clone(), steps[0].clone());
        assert_eq!(fs::read(&path).unwrap(), data, "{name}");
        den.write("u1", &path, steps[0].clone(), steps[2].clone());
        den.write("u1", &path, steps[2].clone(), steps[1].clone());
        assert_eq!((read(&path).unwrap().title.as_str(), read(&path).unwrap().artist), ("A", read(den.file("old", &data)).unwrap().artist), "{name}");
        den.write("u1", &path, steps[1].clone(), steps[0].clone());
        assert_eq!(read(&path).unwrap().title, read(den.file("old", &data)).unwrap().title, "{name}");
    }
}

#[test]
fn a_pending_write_uses_only_approved_values_after_reopening() {
    let den = Den::new("approved");
    let path = den.file("a.mp3", &[tag(4, 0), mpeg()].concat());
    let old = read(&path).unwrap().comment;
    let row = json!({"was": {"title": "Old Title"}, "want": {"title": "Allowed"}, "path": path, "fault": 0});
    den.ask(json!({"do": "note", "songs": [{"uuid": "u", "pending": row}]}));
    let pending = den.ask(json!({"do": "open"}))["u"].clone();
    assert_eq!(pending, row);
    let retry = |pending: Value, title: &str| den.ask(json!({"do": "write", "songs": [{
        "uuid": "u", "path": path, "pending": pending, "now": with(json!({"title": title, "comment": "Private"}))
    }]}));
    let data = fs::read(&path).unwrap();
    for rejected in [json!({"was": {"title": "Old Title"}}), json!({"path": "elsewhere", "was": row["was"], "want": row["want"]})] {
        assert_eq!(retry(rejected, "Allowed")["failed"][0]["fault"], 9);
    }
    assert_eq!(retry(pending.clone(), "Different")["failed"][0]["fault"], 9);
    assert_eq!(fs::read(&path).unwrap(), data);
    assert_eq!(retry(pending, "Allowed")["changed"], json!(["u"]));
    let after = read(&path).unwrap();
    assert_eq!((after.title, after.comment), ("Allowed".to_owned(), old));
}

#[test]
fn a_pending_write_cannot_revert_other_fields_from_history() {
    let den = Den::new("limited");
    let path = den.file("a.mp3", &[tag(4, 0), mpeg()].concat());
    let first = with(json!({}));
    let second = with(json!({"title": "New title"}));
    let third = with(json!({"title": "New title", "comment": "Keep me"}));
    den.write("u", &path, first.clone(), second.clone());
    den.write("u", &path, second.clone(), third);
    let before = read(&path).unwrap().comment;
    assert!(before.contains("Keep me"));
    den.write("u", &path, second, first);
    assert_eq!(read(&path).unwrap().comment, before);
}

#[test]
fn another_program_in_between_keeps_its_own_tags() {
    let den = Den::new("between");
    let path = den.file("a.aiff", &iff(&[common(false), pcm(false, 5000), chunk(b"ID3 ", &tag(4, 0), false)], false));
    let mut file: Value = with(json!({"title": "App title"}));
    den.write("u", &path, file.clone(), with(json!({"title": "New"})));
    let other = Song { uuid: "other".into(), path: path.to_str().unwrap().into(), fill: [("album".to_owned(), "Elsewhere".to_owned())].into(), ..Song::default() };
    assert!(Desk { folder: &den.0.join("elsewhere"), step: "" }.settle(&other).unwrap());
    den.write("u", &path, with(json!({"title": "New"})), file.take());
    let now = read(&path).unwrap();
    assert_eq!((now.title.as_str(), now.album.as_str()), ("Old Title", "Elsewhere"));
}

#[test]
fn taking_a_step_back_leaves_what_another_program_wrote_since() {
    let den = Den::new("since");
    for (name, data) in every() {
        let path = den.file(&name, &data);
        let ask = |act: &str, step: &str, fill: Value| den.ask(json!({"do": act, "step": step, "songs": [{"uuid": "u", "path": path, "was": with(json!({})), "now": with(json!({})), "fill": fill}]}));
        let first = read(&path).unwrap();
        assert_eq!(ask("write", "s1", json!({"title": "Mine", "album": "Mine", "year": "2024"}))["failed"], json!([]), "{name}");
        let other = Song { uuid: "other".into(), path: path.to_str().unwrap().into(), fill: [("album".to_owned(), "Elsewhere".to_owned())].into(), exact: vec!["album".into()], ..Song::default() };
        assert!(Desk { folder: &den.0.join("elsewhere"), step: "" }.settle(&other).unwrap(), "{name}");
        assert_eq!(ask("undo", "s1", json!({}))["failed"], json!([]), "{name}");
        let now = read(&path).unwrap();
        assert_eq!((now.title.as_str(), now.album.as_str(), now.year), (first.title.as_str(), "Elsewhere", first.year), "{name}");
        ask("undo", "s1", json!({}));
        assert_eq!(read(&path).unwrap().album, "Elsewhere", "{name}");
        let _ = fs::remove_dir_all(den.desk().join("undo"));
    }
}

#[test]
fn writing_everything_only_touches_what_differs() {
    let den = Den::new("fill");
    let ask = |path: &Path, step: &str, fill: Value, exact: Value| den.ask(json!({"do": "write", "step": step, "songs": [{"uuid": "u", "path": path, "was": with(json!({})), "now": with(json!({})), "fill": fill, "exact": exact}]}));
    let same = json!({"title": "Old Title", "artist": "old artist", "key": "4A", "released": "2026-11-05", "genre": ""});
    for (name, data) in every().into_iter().filter(|(name, _)| ["last-4-0.aiff", "last-3-0.wav", "info-both.wav", "3-0.mp3", "padded.flac", "first.m4a"].contains(&name.as_str())) {
        let path = den.file(&name, &data);
        let flat = if name.ends_with("flac") { json!({"title": "Old Title", "key": "4A", "released": "2026-11-05"}) } else if name.contains("3-0") || name.contains("both") { json!({"title": "Old Title", "artist": "old artist", "key": "4A", "genre": ""}) } else { same.clone() };
        assert_eq!(ask(&path, "s1", flat.clone(), json!([]))["changed"], json!([]), "{name}");
        assert_eq!(fs::read(&path).unwrap(), data);
        assert_eq!(ask(&path, "s1", flat, json!(["key"]))["changed"], json!(["u"]), "{name}");
        assert_eq!(read(&path).unwrap().key, "4A", "{name}");
        let all = json!({"title": "T", "artist": "A", "album": "B", "albumartist": "C", "genre": "D", "year": "2024", "track": "3", "disc": "2", "bpm": "127.5", "key": "1A", "label": "E",
            "remixer": "F", "composer": "G", "originalartist": "H", "lyricist": "I", "isrc": "NOX012600001", "subtitle": "J", "comment": "K", "released": "2025-02-03"});
        assert_eq!(ask(&path, "s2", all, json!([]))["failed"], json!([]), "{name}");
        let now = read(&path).unwrap();
        assert_eq!([&now.title, &now.artist, &now.album, &now.album_artist, &now.genre, &now.key, &now.label, &now.remixer, &now.composer, &now.original_artist, &now.lyricist, &now.isrc, &now.subtitle],
            ["T", "A", "B", "C", "D", "1A", "E", "F", "G", "H", "I", "NOX012600001", "J"], "{name}");
        assert_eq!((now.track, now.disc, now.year), (3, 2, if name.ends_with("aiff") { 2024 } else { now.year }), "{name}");
        assert!((now.bpm - 127.5).abs() < 0.6 && now.comment.ends_with('K'), "{name} {} {}", now.bpm, now.comment);
        den.ask(json!({"do": "undo", "step": "s2", "songs": [{"uuid": "u", "path": path}]}));
        assert_eq!(read(&path).unwrap().title, "Old Title", "{name}");
        den.ask(json!({"do": "undo", "step": "s1", "songs": [{"uuid": "u", "path": path}]}));
        assert_eq!(fs::read(&path).unwrap(), data, "{name}");
        den.write("u", &path, with(json!({})), with(json!({"title": "Later"})));
        ask(&path, "s3", json!({"album": "Z"}), json!([]));
        den.write("u", &path, with(json!({"title": "Later"})), with(json!({"title": "Latest"})));
        den.ask(json!({"do": "undo", "step": "s3", "songs": [{"uuid": "u", "path": path}]}));
        let now = read(&path).unwrap();
        assert_eq!((now.title.as_str(), now.album.as_str()), ("Latest", read(den.file("old", &data)).unwrap().album.as_str()), "{name}");
        let _ = fs::remove_dir_all(den.desk().join("undo"));
    }
}

#[test]
fn further_tags_go_in_come_out_and_come_back() {
    let den = Den::new("further");
    let empty = json!({"title": "Old Title", "released": "", "album": "", "albumartist": "", "label": "", "remixer": "", "originalartist": "", "composer": "", "lyricist": "",
        "subtitle": "", "isrc": "", "year": "", "track": "", "disc": ""});
    let plus = |base: &Value, more: Value| {
        let mut next = base.clone();
        next.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        next
    };
    for (name, data) in every() {
        let path = den.file(&name, &data);
        let first = read(&path).unwrap();
        let full = plus(&empty, json!({"album": "Næste", "albumartist": "Various", "label": "Own", "remixer": "R", "originalartist": "O", "composer": "C", "lyricist": "L",
            "subtitle": "VIP", "isrc": "NOX012600001", "year": "1999", "track": "7", "disc": "2"}));
        let reply = den.write("u", &path, empty.clone(), full.clone());
        assert_eq!(reply["failed"], json!([]), "{name}");
        let now = read(&path).unwrap();
        assert_eq!([&now.album, &now.album_artist, &now.label, &now.remixer, &now.original_artist, &now.composer, &now.lyricist, &now.subtitle, &now.isrc],
            ["Næste", "Various", "Own", "R", "O", "C", "L", "VIP", "NOX012600001"], "{name}");
        assert_eq!((now.year, now.track, now.disc), (1999, 7, 2), "{name}");
        assert_eq!((&now.title, &now.artist, &now.genre, &now.comment, &now.key), (&first.title, &first.artist, &first.genre, &first.comment, &first.key), "{name}");
        let reply = den.write("u", &path, full.clone(), empty.clone());
        assert_eq!((&reply["failed"], fs::read(&path).unwrap() == data), (&json!([]), true), "{name}");

        den.write("u", &path, empty.clone(), full.clone());
        let _ = fs::remove_dir_all(den.desk().join("undo"));
        let reply = den.write("u", &path, full.clone(), empty.clone());
        assert_eq!(reply["failed"], json!([]), "{name}");
        let now = read(&path).unwrap();
        assert_eq!([&now.album, &now.album_artist, &now.label, &now.remixer, &now.original_artist, &now.composer, &now.lyricist, &now.subtitle, &now.isrc], [""; 9], "{name}");
        assert_eq!((now.year, now.track, now.disc, &now.title), (0, 0, 0, &first.title), "{name}");
    }
}

#[test]
fn a_year_never_takes_the_release_date_along() {
    let den = Den::new("years");
    let named = |released: &str, year: &str| json!({"title": "T", "released": released, "year": year});
    for (name, data) in every() {
        let path = den.file(&name, &data);
        let start = read(&path).unwrap();
        den.write("u", &path, named(&start.released, ""), named("2021-05-01", "2021"));
        let single = name.ends_with(".m4a") || name.starts_with("2-") || name.contains("-2-") || name == "sync-2.mp3";
        let shown = || {
            let now = read(&path).unwrap();
            (if now.released.is_empty() { now.date } else { now.released }, now.year)
        };
        assert_eq!(shown(), ("2021-05-01".to_owned(), 2021), "{name}");
        den.write("u", &path, named("2021-05-01", "2021"), named("2021-05-01", "2019"));
        assert_eq!(shown(), ("2021-05-01".to_owned(), if single { 2021 } else { 2019 }), "{name}");
        den.write("u", &path, named("2021-05-01", "2019"), named("2022-06-02", "2022"));
        assert_eq!(shown(), ("2022-06-02".to_owned(), 2022), "{name}");
        den.write("u", &path, named("2022-06-02", "2022"), named("2022-06-02", ""));
        assert_eq!(shown().0, "2022-06-02", "{name}");
    }
}

#[test]
fn damaged_locked_and_missing_files_stay_as_they_are() {
    let den = Den::new("bad");
    let good = iff(&[common(false), pcm(false, 5000), chunk(b"ID3 ", &tag(4, 0), false)], false);
    let junk = [head(3, 0, 40), b"!!!!".to_vec(), vec![1; 36]].concat();
    let sealed = [head(3, 0, 21), b"TIT2\0\0\0\x0b\0\x80".to_vec(), vec![1; 11]].concat();
    let mut fragment = movie(true, false, true, 0, 0);
    fragment.extend(atom(b"moof", &[0; 20]));
    let mut torn = b"RF64".to_vec();
    torn.extend(&iff(&[common(true), pcm(true, 500)], true)[4..]);
    for (name, data, fault) in [
        ("empty.aiff", vec![], Fault::Tag),
        ("short.mp3", vec![1; 5], Fault::Tag),
        ("cut.aiff", good[..4000].to_vec(), Fault::Tag),
        ("silent.aiff", iff(&[common(false)], false), Fault::Tag),
        ("junk.aiff", iff(&[common(false), pcm(false, 500), chunk(b"ID3 ", &junk, false)], false), Fault::Tag),
        ("junk.mp3", [junk.clone(), mpeg()].concat(), Fault::Tag),
        ("sealed.mp3", [sealed, mpeg()].concat(), Fault::Tag),
        ("cut.flac", flac(&[(0, stream()), (4, vorbis(&["TITLE=x"]))])[..60].to_vec(), Fault::Tag),
        ("wrong.flac", flac(&[(0, stream()), (4, vec![0xff; 40])]), Fault::Tag),
        ("cut.m4a", movie(true, false, true, 0, 0)[..9000].to_vec(), Fault::Tag),
        ("live.m4a", fragment, Fault::Kind),
        ("big.wav", torn, Fault::Kind),
        ("notes.txt", vec![b'a'; 200], Fault::Kind),
    ] {
        let path = den.file(name, &data);
        let reply = den.write("u", &path, with(json!({})), with(json!({"title": "New"})));
        assert_eq!(reply, json!({"changed": [], "failed": [{"uuid": "u", "path": path, "fault": fault as i32}]}), "{name}");
        assert_eq!(fs::read(&path).unwrap(), data, "{name}");
    }
    let fault = |path: &Path| den.write("u", path, with(json!({})), with(json!({"title": "New"})))["failed"][0]["fault"].as_i64().unwrap();
    assert_eq!(fault(&den.0.join("gone.aiff")), Fault::Missing as i64);
    assert_eq!(fault(&den.0.join("gone/gone.aiff")), Fault::Missing as i64);
    let path = den.file("locked.aiff", &good);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    assert_eq!(fault(&path), Fault::Denied as i64);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(Command::new("/usr/bin/chflags").arg("uchg").arg(&path).status().unwrap().success());
    assert_eq!(fault(&path), Fault::Denied as i64);
    assert!(Command::new("/usr/bin/chflags").arg("nouchg").arg(&path).status().unwrap().success());
    let shut = den.0.join("shut");
    fs::create_dir_all(&shut).unwrap();
    fs::write(shut.join("a.aiff"), &good).unwrap();
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o555)).unwrap();
    assert_eq!(fault(&shut.join("a.aiff")), Fault::Denied as i64);
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(fs::read(shut.join("a.aiff")).unwrap(), good);
    assert_eq!(den.spares(), 0);
}

const STEPS: [&str; 7] = ["plan", "made", "half", "written", "safe", "last", "done"];

#[test]
fn a_failure_at_any_step_leaves_the_old_file() {
    let den = Den::new("fail");
    for (name, data) in every().into_iter().filter(|(name, _)| ["first-3-0.aiff", "last-4-0.aiff", "info.wav", "3-0.mp3", "tight.flac", "first.m4a"].contains(&name.as_str())) {
        let path = den.file(&name, &data);
        for stop in STEPS {
            FAIL.with(|fail| *fail.borrow_mut() = stop.into());
            let reply = den.write("u", &path, with(json!({})), with(json!({"title": "New"})));
            FAIL.with(|fail| fail.borrow_mut().clear());
            assert_eq!(reply["failed"][0]["fault"], Fault::Disk as i32, "{name} {stop}");
            assert_eq!(fs::read(&path).unwrap() == data, stop != "done", "{name} {stop}");
            assert_eq!(den.spares(), 0, "{name} {stop}");
        }
        den.write("u", &path, with(json!({"title": "New"})), with(json!({})));
        assert_eq!(fs::read(&path).unwrap(), data, "{name}");
    }
}

#[test]
fn child_that_stops() {
    let Ok(folder) = std::env::var("NU_TAGFILE_ROOM") else { return };
    let request = fs::read(Path::new(&folder).join("request.json")).unwrap();
    let _ = run(&Path::new(&folder).join("Data/filetags"), &request);
}

#[test]
fn a_stop_at_any_step_leaves_the_old_or_the_new_file() {
    let _alone = ALONE.lock().unwrap_or_else(|held| held.into_inner());
    let den = Den::new("stop");
    let me = std::env::current_exe().unwrap();
    for (name, data) in every().into_iter().filter(|(name, _)| ["first-3-0.aiff", "last-4-0.aiff", "last-3-200.wav", "4-0.mp3", "padded.flac", "first.m4a"].contains(&name.as_str())) {
        let path = den.file(&name, &data);
        let (was, now) = (with(json!({})), with(json!({"title": "New", "comment": "Written"})));
        let request = json!({"do": "write", "songs": [{"uuid": "u", "path": path, "was": was, "now": now}]});
        fs::write(den.0.join("request.json"), request.to_string()).unwrap();
        den.ask(json!({"do": "note", "songs": [{"uuid": "u", "path": "", "was": was}]}));
        den.write("u", &path, was.clone(), now.clone());
        let new = fs::read(&path).unwrap();
        den.write("u", &path, now.clone(), was.clone());
        for stop in STEPS {
            let status = Command::new(&me).args(["--exact", "tagfile::store::tests::child_that_stops"]).env("NU_TAGFILE_STOP", stop).env("NU_TAGFILE_ROOM", &den.0).output().unwrap().status;
            assert!(!status.success(), "{name} {stop}");
            let found = fs::read(&path).unwrap();
            assert_eq!(found == new, stop == "done", "{name} {stop}");
            assert_eq!(found == data, stop != "done", "{name} {stop}");
            assert_eq!(den.ask(json!({"do": "open"}))["u"]["was"], was);
            assert_eq!((den.spares(), den.desk().join("busy").exists()), (0, false), "{name} {stop}");
            assert_eq!(den.write("u", &path, was.clone(), now.clone())["failed"], json!([]), "{name} {stop}");
            assert_eq!(fs::read(&path).unwrap(), new, "{name} {stop}");
            den.ask(json!({"do": "close", "songs": [{"uuid": "x", "path": path}]}));
            assert_eq!(den.spares(), 0, "{name} {stop}");
            den.write("u", &path, now.clone(), was.clone());
            assert_eq!(fs::read(&path).unwrap(), data, "{name} {stop}");
        }
        den.ask(json!({"do": "close", "songs": [{"uuid": "u", "path": path}]}));
        assert_eq!(den.ask(json!({"do": "open"})), json!({}));
    }
}

#[test]
fn large_files_are_quick_and_whole() {
    let den = Den::new("large");
    for first in [false, true] {
        let path = den.0.join(format!("large-{first}.aiff"));
        let file = File::create_new(&path).unwrap();
        let (n, own) = (260u32 << 20, chunk(b"ID3 ", &tag(4, 0), false));
        let total = 12 + 26 + 8 + n as u64 + own.len() as u64;
        file.set_len(total).unwrap();
        let mut top = [&b"FORM"[..], &((total - 8) as u32).to_be_bytes(), b"AIFF"].concat();
        if first {
            top.extend(&own);
        }
        top.extend(common(false));
        top.extend(b"SSND");
        top.extend(n.to_be_bytes());
        file.write_all_at(&top, 0).unwrap();
        for n in 0..260u64 {
            file.write_all_at(&[(n as u8).wrapping_add(1); 64], top.len() as u64 + (n << 20) + 77).unwrap();
        }
        if !first {
            file.write_all_at(&own, top.len() as u64 + n as u64).unwrap();
        }
        let sum = |path: &Path| fs::read(path).unwrap().chunks(8).fold(0u64, |h, c| (h ^ c.iter().fold(0, |n, b| n << 8 | u64::from(*b))).wrapping_mul(0x100_0000_01b3));
        let before = sum(&path);
        let clock = Instant::now();
        assert_eq!(den.write("u", &path, with(json!({})), with(json!({"title": "A much longer title than before"})))["failed"], json!([]));
        println!("260 MB, tag first {first}: {:?}", clock.elapsed());
        assert_eq!(read(&path).unwrap().title, "A much longer title than before");
        den.write("u", &path, with(json!({"title": "A much longer title than before"})), with(json!({})));
        assert_eq!(sum(&path), before);
    }
}

#[test]
fn stamps_and_waiting_edits_follow() {
    let _alone = ALONE.lock().unwrap_or_else(|held| held.into_inner());
    let den = Den::new("follow");
    let path = den.file("a.aiff", &iff(&[common(false), pcm(false, 5000), chunk(b"ID3 ", &tag(4, 0), false)], false));
    let proof = den.0.join("proof.json");
    let shape = |s: Stamp| format!("{{\"file\":[{},{},{}],\"x\":1}}", s.0, s.1, s.2);
    let seal = |t: Trace| format!("{{\"tracks\":{{\"1\":{{\"stamp\":[{},{},{},{},{}],\"revision\":\"r\"}}}}}}", t[0], t[1], t[2], t[3], t[4]);
    let data = den.0.join("Data/intervals.json");
    fs::write(&proof, shape(stamp(&path).unwrap())).unwrap();
    fs::write(&data, seal(trace(&path).unwrap())).unwrap();
    Command::new("/usr/bin/xattr").args(["-w", "com.apple.metadata:test", "kept"]).arg(&path).status().unwrap();
    fs::write(&data, seal(trace(&path).unwrap())).unwrap();
    let born = fs::metadata(&path).unwrap().created().unwrap();
    for n in 0..3 {
        let (was, now) = (with(json!({"title": format!("T{n}")})), with(json!({"title": format!("T{}", n + 1)})));
        den.ask(json!({"do": "write", "songs": [{"uuid": "u", "path": path, "proof": proof, "was": was, "now": now}]}));
        assert_eq!(fs::read_to_string(&proof).unwrap(), shape(stamp(&path).unwrap()));
    }
    for _ in 0..20 {
        den.ask(json!({"do": "close", "songs": []}));
        if fs::read_to_string(&data).unwrap() == seal(trace(&path).unwrap()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert_eq!(fs::read_to_string(&data).unwrap(), seal(trace(&path).unwrap()));
    assert_eq!(Command::new("/usr/bin/xattr").args(["-p", "com.apple.metadata:test"]).arg(&path).output().unwrap().stdout, b"kept\n");
    assert_eq!(fs::metadata(&path).unwrap().created().unwrap(), born);

    den.ask(json!({"do": "note", "songs": [{"uuid": "a", "path": "", "was": {"title": "1"}}, {"uuid": "b", "path": "", "was": {"key": "1A"}}]}));
    den.ask(json!({"do": "note", "songs": [{"uuid": "a", "path": "", "was": {"title": "2", "genre": "x"}}]}));
    den.ask(json!({"do": "close", "songs": [{"uuid": "b", "path": "", "fault": 1}]}));
    assert_eq!(den.ask(json!({"do": "open"})), json!({"a": {"was": {"title": "1", "genre": "x"}, "fault": 0}, "b": {"was": {"key": "1A"}, "fault": 1}}));
    fs::write(den.desk().join("pending.json"), b"{\"schema\":1,\"songs\":").unwrap();
    assert_eq!(den.ask(json!({"do": "open"})), json!({}));
    assert!(den.desk().join("pending.damaged-1.json").exists());
    assert!(run(&den.desk(), b"{\"do\":\"dance\"}").is_err());
    let odd = den.ask(json!({"do": "write", "songs": [{"uuid": "../x", "path": path, "was": {"title": "a"}, "now": {"title": "b"}}]}));
    assert_eq!(odd["failed"][0]["fault"], Fault::Disk as i32);
}

#[test]
fn reading_back_takes_only_what_the_file_has() {
    let den = Den::new("reload");
    let one = den.file("a.aiff", &iff(&[common(false), pcm(false, 5000), chunk(b"ID3 ", &tag(4, 0), false)], false));
    let two = den.file("b.mp3", &[head(3, 0, 13 + 22), frame(3, "POPM", &[0, 255, 0]), frame(3, "TKEY", b"\0no key set."), mpeg()].concat());
    let ask = |path: &Path, now: Value| den.ask(json!({"do": "reload", "songs": [{"uuid": "u", "path": path, "now": now}]}));
    let set = |reply: Value| reply["songs"][0]["set"].clone();
    assert_eq!(set(ask(&one, json!({}))), json!({"title": "Old Title", "artist": "Old Artist", "key": "Fm", "released": "2026-11-06", "year": "2026", "comment": "/* A / B */"}));
    assert_eq!(set(ask(&one, json!({"title": "Old Title", "artist": "Old Artist", "key": "4A", "released": "2026-11-05", "year": "2026", "comment": "mine"}))), json!({"released": "2026-11-06", "comment": "mine /* A / B */"}));
    assert_eq!(set(ask(&one, json!({"title": "Old Title", "artist": "Old Artist", "key": "4A", "released": "2026-11-06", "year": "2026", "comment": "mine /* A / B */"}))), json!({}));
    assert_eq!(set(ask(&one, json!({"title": "Old Title", "artist": "Old Artist", "key": "4A", "released": "2026-11-06", "year": "2026", "comment": "/* C */"}))), json!({"comment": "/* A / B */"}));
    assert_eq!(set(ask(&two, json!({"title": "Kept"}))), json!({"rating": "5"}));
    let low = den.file("c.mp3", &[head(3, 0, 13), frame(3, "POPM", &[0, 51, 0]), mpeg()].concat());
    assert_eq!(set(ask(&low, json!({"title": "Kept"}))), json!({"rating": "1"}));
    let gone = ask(&den.0.join("gone.mp3"), json!({}));
    assert_eq!((gone["songs"].clone(), gone["failed"][0]["reason"].clone()), (json!([]), json!("The track file was not found.")));
}

#[test]
fn facts_come_from_the_snapshot_and_old_undo_goes() {
    let den = Den::new("facts");
    let catalog = den.file("catalog.json", br#"{"tracks":[{"id":"1"}],"lists":[],"facts":{"1":{"a":"2026","w":" Someone ","x":"Other","n":3,"d":0,"e":2024,"v":1,"i":""},"2":{"y":"L"}}}"#);
    assert_eq!(den.ask(json!({"do": "facts", "catalog": catalog, "songs": [{"uuid": "1"}, {"uuid": "3"}]})), json!({"facts": {"1": {"composer": "Someone", "remixer": "Other", "track": "3", "year": "2024"}}}));
    let request = json!({"do": "facts", "catalog": den.0.join("gone.json"), "songs": []});
    assert!(run(&den.desk(), &serde_json::to_vec(&request).unwrap()).is_err());
    let undo = den.desk().join("undo");
    fs::create_dir_all(&undo).unwrap();
    let ago = |days: u64| std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
    for (name, days) in [("a.old", 91), ("b.old", 80), ("c.txt", 91)] {
        let file = File::create(undo.join(name)).unwrap();
        file.set_modified(ago(days)).unwrap();
    }
    den.ask(json!({"do": "open"}));
    assert_eq!((undo.join("a.old").exists(), undo.join("b.old").exists(), undo.join("c.txt").exists()), (false, true, true));
}

#[test]
fn the_reader_knows_every_tag() {
    let den = Den::new("reader");
    let rated = |owner: &str, n: u8| [head(3, 0, 11 + owner.len() + 1), frame(3, "POPM", &[owner.as_bytes(), &[0, n]].concat()), mpeg()].concat();
    for (owner, n, stars) in [("", 0, 0), ("", 51, 1), ("", 102, 2), ("", 153, 3), ("", 204, 4), ("", 255, 5), ("Windows Media Player 9 Series", 1, 1), ("Windows Media Player 9 Series", 64, 2), ("Windows Media Player 9 Series", 128, 3), ("Windows Media Player 9 Series", 196, 4), ("traktor@native-instruments.de", 153, 3)] {
        assert_eq!(read(den.file("r.mp3", &rated(owner, n))).unwrap().rating, stars, "{owner} {n}");
    }
    let one = read(den.file("one.mp3", &[mpeg(), old("Old Title", "Old Artist", "note")].concat())).unwrap();
    assert_eq!((one.title.as_str(), one.artist.as_str(), one.track, one.genre.as_str(), one.date.as_str()), ("Old Title", "Old Artist", 4, "Techno", "2026"));
    for (name, data) in every() {
        let now = read(den.file(&name, &data)).unwrap();
        let bare = ["bare", "none", "plain", "other", "unpadded.", "empty"].iter().any(|part| name.starts_with(part));
        assert_eq!(now.title, if bare { "" } else { "Old Title" }, "{name}");
        assert!(now.seconds > 0.0 && now.channels == 2 && now.sample_rate == 44_100, "{name} {now:?}");
    }
    assert!(read(den.file("empty.aiff", &[])).is_err());
    assert!(read(den.0.join("gone.aiff")).is_err());
    assert_eq!(info(b"INFOINAM\xff\xff\xff\xffabc"), vec![]);
    assert!(Vorbis::parse(&[0xff; 12]).is_none());
}

#[test]
fn a_plain_140_is_a_genre_and_not_a_number_from_the_old_list() {
    let found = ["140", "17", "(17)", "(140)", "140 / Deep Dubstep / Grime", "DUB"].map(super::genre);
    assert_eq!(found, ["140", "Rock", "Rock", "Contemporary Christian", "140 / Deep Dubstep / Grime", "DUB"]);
}
