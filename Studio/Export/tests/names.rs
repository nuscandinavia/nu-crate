use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use stick::{model::Cue, one};

fn opened(path: &Path) -> rusqlite::Connection {
    one::open(path, one::Mode::Read).unwrap()
}

fn wav(path: &Path) {
    let bytes = 44_100_u32 * 4 * 4;
    let mut wav = b"RIFF".to_vec();
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend([1, 0, 2, 0]);
    wav.extend(44_100_u32.to_le_bytes());
    wav.extend((44_100_u32 * 4).to_le_bytes());
    wav.extend([4, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(bytes.to_le_bytes());
    wav.extend((0..bytes / 2).flat_map(|i| (if i % 100 > 49 { -2000_i16 } else { 2000 }).to_le_bytes()));
    fs::write(path, wav).unwrap();
}

fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

fn named(file: &[u8]) -> Vec<(usize, usize, String)> {
    let mut rest = &file[word(file, 4)..];
    let mut out = vec![];
    while !rest.is_empty() {
        let size = word(rest, 8);
        let mut group = if &rest[..4] == b"PCO2" { &rest[word(rest, 4)..size] } else { &[][..] };
        while !group.is_empty() {
            assert_eq!(&group[..4], b"PCP2");
            let (length, words) = (word(group, 8), word(group, 40));
            assert_eq!((length, words % 2), (88 + words, 0));
            let units = group[44..44 + words].chunks_exact(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect::<Vec<_>>();
            assert!(units.is_empty() || units.last() == Some(&0) && !units[..units.len() - 1].contains(&0));
            out.push((word(group, 12), word(group, 20), String::from_utf16(&units[..units.len().saturating_sub(1)]).unwrap()));
            group = &group[length..];
        }
        rest = &rest[size..];
    }
    out.sort();
    out
}

type Rows = Vec<(usize, usize, String)>;

fn sent(root: &Path, name: &str, track: Value, edited: bool) -> (Rows, Rows) {
    let folder = root.join(name);
    fs::create_dir(&folder).unwrap();
    let mut request = json!({"destination": folder, "playlist": "Test", "categories": ["PLAYLIST"], "sorts": ["BPM"], "subColumn": "KEY", "tracks": [track]});
    if edited {
        request["edited"] = json!(["4321"]);
    }
    let mut child = Command::new(env!("CARGO_BIN_EXE_nu-studio-export")).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(&serde_json::to_vec(&request).unwrap()).unwrap();
    let done = child.wait_with_output().unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let one = opened(&folder.join("PIONEER/rekordbox/exportLibrary.db"));
    let mut modern = one.prepare("SELECT kind,inUsec/1000,cueComment FROM cue").unwrap()
        .query_map([], |row| Ok((row.get::<_, u32>(0)? as usize, row.get::<_, u32>(1)? as usize, row.get::<_, String>(2)?))).unwrap().map(Result::unwrap)
        .map(|(kind, at, name)| (match kind { 0 | 4 => 0, 1..=3 => kind, _ => kind - 1 }, at, name)).collect::<Vec<_>>();
    modern.sort();
    (named(&fs::read(analysis(&folder).with_extension("EXT")).unwrap()), modern)
}

fn analysis(folder: &Path) -> PathBuf {
    let one = opened(&folder.join("PIONEER/rekordbox/exportLibrary.db"));
    let place = one.query_row("SELECT analysisDataFilePath FROM content", [], |row| row.get::<_, String>(0)).unwrap();
    folder.join(place.trim_start_matches('/'))
}

#[test]
fn every_name_reaches_both_libraries_letter_by_letter() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    wav(&root.join("test.wav"));
    let long = "Lang tekst · 長い名前 · ".repeat(40);
    let cue = |kind: u8, at: u32, note: &str| Cue { kind, at, note: note.into(), ..Default::default() };
    let looped = |kind: u8, at: u32, note: &str| Cue { end: Some(at + 1000), beats: 2, per: 1, active: kind == 4, ..cue(kind, at, note) };
    let raw = [cue(1, 100, "Дроп"), cue(2, 200, "ドロップ"), looped(3, 300, "👩🏽‍🎤🔥"), cue(5, 400, "  spaces  "), cue(6, 500, "\"quote\" 'one' \\ /"), cue(7, 600, "two\nlines\tand"),
               cue(8, 700, "e\u{301} é ﷽"), cue(9, 800, &long), cue(0, 900, "الدخول"), cue(0, 1000, "x"), cue(0, 1100, ""), looped(0, 1200, "loop"), looped(4, 1500, "active")];
    let mut track = json!({"id": "4321", "path": root.join("test.wav"), "title": "Test fixture", "duration": 4.0, "bpm": 120.0, "first": 0.0});
    assert_eq!(sent(&root, "first", track.clone(), false), (vec![], vec![]));
    let more = json!({"anlz": analysis(&root.join("first")), "protected": true, "rawCues": raw,
        "hot": {"A": 0.1, "B": 0.2, "C": 0.3, "D": 0.4, "E": 0.5, "F": 0.6, "G": 0.7, "H": 0.8}, "memory": [0.9, 1.0, 1.1, 1.2]});
    track.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let slot = |kind: u8| match kind { 0 | 4 => 0, 1..=3 => usize::from(kind), _ => usize::from(kind) - 1 };
    let mut wanted = raw.iter().map(|cue| (slot(cue.kind), cue.at as usize, cue.note.clone())).collect::<Vec<_>>();
    wanted.sort();
    assert_eq!(sent(&root, "plain", track.clone(), false), (wanted.clone(), wanted.clone()));
    assert_eq!(sent(&root, "edited", track.clone(), true), (wanted.clone(), wanted.clone()));

    let mut moved = track.clone();
    moved["hot"]["C"] = json!(0.35);
    moved["cueNames"] = wanted.iter().map(|(slot, at, name)| json!({"kind": if (*slot, *at) == (0, 1500) { 4 } else { slot + usize::from(*slot > 3) }, "ms": if *slot == 3 { 350 } else { *at }, "name": name})).collect();
    let mut after = wanted.clone();
    after.iter_mut().filter(|cue| cue.0 == 3).for_each(|cue| cue.1 = 350);
    assert_eq!(sent(&root, "moved", moved, true), (after.clone(), after));

    let mut cut = track;
    cut["rawCues"][0]["comment"] = json!("one\u{0}two");
    let (old, new) = sent(&root, "cut", cut, false);
    assert!(old == new && old.iter().any(|cue| cue.2 == "one") && old.len() == wanted.len());
}
