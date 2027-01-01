use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use stick::{anlz, library, look, model::{Look, Slot}, one};

fn opened(path: &Path) -> rusqlite::Connection {
    one::open(path, one::Mode::Read).unwrap()
}

fn fixture(root: &Path) -> Value {
    let track = root.join("test.wav");
    let bytes = 44100u32 * 4 * 4;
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
    for i in 0..bytes / 4 {
        let v = if i % 100 > 49 { -2000i16 } else { 2000i16 };
        for _ in 0..2 {
            wav.extend_from_slice(&v.to_le_bytes());
        }
    }
    fs::write(&track, wav).unwrap();
    let folder = root.join("staged");
    fs::create_dir(&folder).unwrap();
    json!({"destination":folder,"playlist":"Test","categories":["PLAYLIST","BPM","KEY"],"sorts":["BPM","KEY"],"subColumn":"KEY",
        "tracks":[{"id":"4321","path":track,"title":"Test fixture","artist":"Studio","duration":4.0,"bpm":120.0,"first":1.0,
        "rating":4,"color":7,"hot":{"B":0.5,"C":1.0,"H":3.0},"memory":[0.5,1.0,3.0],"pinkHot":["B"],"pinkMemory":[1.0]}]})
}

fn invoke(request: &Value) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nu-studio-export"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(request).unwrap())
        .unwrap();
    child.wait_with_output().unwrap()
}

// Test the fixture bytes independently of our own readers. A symmetric
// reader/writer error must not turn a wrong phase or cue color into a pass.
fn word(bytes: &[u8], start: usize) -> usize {
    u32::from_be_bytes(bytes[start..start + 4].try_into().unwrap()) as usize
}

fn sections<'a>(file: &'a [u8], tag: &[u8; 4]) -> Vec<&'a [u8]> {
    assert_eq!(&file[..4], b"PMAI");
    assert_eq!(file.len(), word(file, 8));
    let mut rest = &file[word(file, 4)..];
    let mut found = vec![];
    while !rest.is_empty() {
        let header = word(rest, 4);
        let size = word(rest, 8);
        assert!(header >= 12 && header <= size);
        if &rest[..4] == tag {
            found.push(&rest[header..size]);
        }
        rest = &rest[size..];
    }
    found
}

fn check_fixture_bytes(path: &Path, audio: &str) {
    let dat = fs::read(path).unwrap();
    let ext = fs::read(path.with_extension("EXT")).unwrap();
    let two = fs::read(path.with_extension("2EX")).unwrap();
    let location: Vec<u8> = audio
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_be_bytes)
        .collect();
    assert_eq!(sections(&dat, b"PPTH"), vec![location.as_slice()]);
    let grid = sections(&dat, b"PQTZ");
    assert_eq!(grid.len(), 1);
    assert_eq!(grid[0].len(), 8 * 8);
    for (i, point) in grid[0].chunks_exact(8).enumerate() {
        assert_eq!(&point[..2], &[0, [3, 4, 1, 2][i % 4]]);
        assert_eq!(&point[2..4], &12000_u16.to_be_bytes());
        assert_eq!(word(point, 4), i * 500);
    }
    let mut points = vec![];
    for mut group in sections(&ext, b"PCO2") {
        while !group.is_empty() {
            assert_eq!(&group[..4], b"PCP2");
            assert_eq!(word(group, 8), 88); // No comments on this fixture
            points.push((word(group, 12), word(group, 20), group[28], group[44]));
            group = &group[88..];
        }
    }
    points.sort_unstable();
    assert_eq!(
        points,
        [
            (0, 500, 7, 0),
            (0, 1000, 1, 0),
            (0, 3000, 7, 0),
            (2, 500, 0, 45),
            (3, 1000, 0, 1),
            (8, 3000, 0, 1)
        ]
    );
    assert!(!sections(&two, b"PWV7")[0].is_empty());
}

#[test]
fn verify_dual_catalog_and_readback() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    req["tracks"][0].as_object_mut().unwrap().extend(json!({"album":"One","albumArtist":"Various","remixer":"R","composer":"C","lyricist":"L","originalArtist":"O",
        "subtitle":"VIP","isrc":"NOX012600001","year":1999,"track":3,"disc":2,"released":"2001-05-06"}).as_object().unwrap().clone());
    let receipt = invoke(&req);
    assert!(
        receipt.status.success(),
        "{}",
        String::from_utf8_lossy(&receipt.stderr)
    );
    let dest = root.join("staged");
    assert!(!dest.join("PIONEER/rbxport").exists());
    assert_eq!(dest.read_dir().unwrap().count(), 2);
    let db = dest.join("PIONEER/rekordbox");
    let bytes = fs::read(db.join("export.pdb")).unwrap();
    let track = &library::read(&bytes).unwrap().songs[0];
    assert_eq!(track.content, 4321);
    assert_eq!(
        fs::read(dest.join(track.path.trim_start_matches('/'))).unwrap(),
        fs::read(root.join("test.wav")).unwrap()
    );
    let dat = dest.join(track.analysis.trim_start_matches('/'));
    check_fixture_bytes(&dat, &track.path);
    let beats = anlz::File::read(&fs::read(&dat).unwrap()).unwrap().beats().unwrap();
    assert_eq!((beats[0].at, beats[0].count), (0, 3));
    let cues = anlz::File::read(&fs::read(dat.with_extension("EXT")).unwrap()).unwrap().strict_cues().unwrap();
    assert_eq!(cues.len(), 6);
    assert!(cues.iter().any(|q| q.slot() == 8 && q.at == 3000));
    assert!(cues.iter().any(|q| q.slot() == 2 && q.at == 500 && q.code == 45));
    assert!(cues.iter().any(|q| q.plain() && q.at == 1000 && q.shade == 1));
    let one = opened(&db.join("exportLibrary.db"));
    assert_eq!(one.query_row("SELECT COUNT(*) FROM cue", [], |row| row.get::<_, u32>(0)).unwrap(), 6);
    let further = one.query_row("SELECT (SELECT group_concat(name) FROM (SELECT a.name FROM artist a JOIN album l ON l.album_id=c.album_id WHERE a.artist_id IN (l.artist_id,c.artist_id_remixer,c.artist_id_composer,c.artist_id_lyricist,c.artist_id_originalArtist) ORDER BY a.name)),c.subtitle||c.isrc||c.releaseYear||'/'||c.trackNo||'/'||c.discNo||c.releaseDate FROM content c", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).unwrap();
    assert_eq!(further, ("C,L,O,R,Various".to_owned(), "VIPNOX0126000011999/3/22001-05-06".to_owned()));
    assert_eq!((track.year, track.track, track.disc), (1999, 3, 2));
    let cat=one.query_row("SELECT group_concat(menuItem_id) FROM (SELECT * FROM category WHERE isVisible=1 ORDER BY sequenceNo)",[],|r|r.get::<_,String>(0)).unwrap();
    assert_eq!(cat, "17,5,11");
    assert!(!invoke(&req).status.success());
    assert_eq!(fs::read(db.join("export.pdb")).unwrap(), bytes);
}

#[test]
fn chosen_cue_colors_reach_the_players() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    req["tracks"][0]["cueColors"] = json!({"hot":{"B":42,"H":22},"memory":[{"at":0.5,"color":4},{"at":3.0,"color":0}]});
    let receipt = invoke(&req);
    assert!(receipt.status.success(), "{}", String::from_utf8_lossy(&receipt.stderr));
    let dest = root.join("staged");
    let bytes = fs::read(dest.join("PIONEER/rekordbox/export.pdb")).unwrap();
    let track = &library::read(&bytes).unwrap().songs[0];
    let ext = fs::read(dest.join(track.analysis.trim_start_matches('/')).with_extension("EXT")).unwrap();
    let mut points = vec![];
    for mut group in sections(&ext, b"PCO2") {
        while !group.is_empty() {
            points.push((word(group, 12), word(group, 20), group[28], group[44], [group[45], group[46], group[47]]));
            group = &group[88..];
        }
    }
    points.sort_unstable();
    assert_eq!(points.iter().map(|p| (p.0, p.1, p.2, p.3)).collect::<Vec<_>>(),
        [(0, 500, 4, 0), (0, 1000, 1, 0), (0, 3000, 0, 0), (2, 500, 0, 42), (3, 1000, 0, 1), (8, 3000, 0, 22)]);
    assert_eq!((points[3].4, points[4].4, points[5].4), ([0xff, 0, 0], [0, 0, 0xff], [0x1a, 0xff, 0]));
    let one = opened(&dest.join("PIONEER/rekordbox/exportLibrary.db"));
    let codes = one.query_row("SELECT group_concat(colorTableIndex) FROM (SELECT * FROM cue WHERE kind>0 ORDER BY kind)", [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(codes, "42,1,22");
}

#[test]
fn my_tags_reach_both_libraries_also_the_ones_not_yet_published() {
    let root = tempfile::tempdir().unwrap();
    let mut request = fixture(root.path());
    let file = root.path().join("smart.json");
    fs::write(&file, serde_json::to_vec(&json!({
        "tracks": [["4321", 0, 0, 0, [11, 12, -11]]],
        "usb": {"db": 77, "tags": [[10, 0, 1, "Mood", 1], [11, 10, 1, "Dark", 0], [12, 10, 2, "Warm", 0]]}
    })).unwrap()).unwrap();
    let there = |request: &Value| {
        let out = invoke(request);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let folder = Path::new(request["destination"].as_str().unwrap()).join("PIONEER/rekordbox");
        let one = opened(&folder.join("exportLibrary.db"));
        let mut query = one.prepare("SELECT t.name FROM myTag_content JOIN myTag t USING(myTag_id) ORDER BY 1").unwrap();
        let names = query.query_map([], |row| row.get::<_, String>(0)).unwrap().map(|name| name.unwrap()).collect::<Vec<_>>();
        let old = fs::read(folder.join("exportExt.pdb")).unwrap();
        for name in ["Mood", "Dark", "Warm", "Late"] {
            let known = old.windows(name.len()).any(|part| part == name.as_bytes());
            assert_eq!(known, name != "Late" || !request["library"]["tags"].is_null(), "{name}");
        }
        names
    };
    request["library"] = json!({"db": 0, "file": file});
    assert_eq!(there(&request), ["Dark", "Warm"]);
    let second = root.path().join("second");
    fs::create_dir(&second).unwrap();
    request["destination"] = json!(second);
    request["library"] = json!({"db": 0, "file": file, "links": {"4321": [[13], [12]]}, "tags": [
        {"id": 10, "seq": 1, "name": "Mood", "attribute": 1, "parent": 0}, {"id": 11, "seq": 2, "name": "Dark", "attribute": 0, "parent": 10},
        {"id": 12, "seq": 3, "name": "Warm", "attribute": 0, "parent": 10}, {"id": 13, "seq": 1, "name": "Late", "attribute": 0, "parent": 10}
    ]});
    assert_eq!(there(&request), ["Dark", "Late"]);
}

#[test]
fn saved_loops_reach_both_catalogs_and_the_analysis_files() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    req["tracks"][0]["cueLoops"] = json!({"hot":{"C":{"end":3.0,"beats":4.0}},"memory":[{"at":0.5,"end":0.9,"beats":0}],"active":{"at":1.0,"end":2.0,"beats":2.0}});
    let receipt = invoke(&req);
    assert!(receipt.status.success(), "{}", String::from_utf8_lossy(&receipt.stderr));
    let dest = root.join("staged");
    let bytes = fs::read(dest.join("PIONEER/rekordbox/export.pdb")).unwrap();
    let dat = dest.join(library::read(&bytes).unwrap().songs[0].analysis.trim_start_matches('/'));
    let half = |bytes: &[u8], at: usize| u16::from_be_bytes(bytes[at..at + 2].try_into().unwrap());
    let mut modern = vec![];
    for mut group in sections(&fs::read(dat.with_extension("EXT")).unwrap(), b"PCO2") {
        while !group.is_empty() {
            modern.push((word(group, 12), group[16], word(group, 20), word(group, 24) as u32, half(group, 36), half(group, 38)));
            group = &group[88..];
        }
    }
    modern.sort_unstable();
    assert_eq!(modern, [(0, 1, 1000, u32::MAX, 0, 0), (0, 1, 3000, u32::MAX, 0, 0), (0, 2, 500, 900, 0, 0), (0, 2, 1000, 2000, 2, 1), (2, 1, 500, u32::MAX, 0, 0),
                        (3, 2, 1000, 3000, 4, 1), (8, 1, 3000, u32::MAX, 0, 0)]);
    let mut old = vec![];
    for mut group in sections(&fs::read(&dat).unwrap(), b"PCOB") {
        while !group.is_empty() {
            old.push((word(group, 12), word(group, 16), group[28], word(group, 32), word(group, 36) as u32));
            group = &group[56..];
        }
    }
    old.sort_unstable();
    assert_eq!(old, [(0, 0, 1, 1000, u32::MAX), (0, 0, 1, 3000, u32::MAX), (0, 0, 2, 500, 900), (0, 4, 2, 1000, 2000), (2, 0, 1, 500, u32::MAX), (3, 0, 2, 1000, 3000)]);
    let one = opened(&dest.join("PIONEER/rekordbox/exportLibrary.db"));
    let rows = one.query_row("SELECT group_concat(kind||':'||inUsec||':'||outUsec||':'||isActiveLoop||':'||beatLoopNumerator||':'||beatLoopDenominator) FROM (SELECT * FROM cue WHERE outUsec>0 ORDER BY kind)", [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(rows, "0:500000:900000:0:0:0,3:1000000:3000000:0:4:1,4:1000000:2000000:1:2:1");
}

#[test]
fn reject_invalid_inputs_and_target_alias() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let req = fixture(&root);
    for (field, val) in [
        ("usbIdentity", json!("fake")),
        ("categories", json!(["KEY", "KEY"])),
        ("sorts", json!(["Unknown"])),
        ("tracks", json!([])),
    ] {
        let mut bad = req.clone();
        bad[field] = val;
        assert!(!invoke(&bad).status.success());
    }
    let folder = root.join("staged");
    let alias = root.join("alias");
    std::os::unix::fs::symlink(&folder, &alias).unwrap();
    let mut bad = req;
    bad["destination"] = json!(alias);
    assert!(!invoke(&bad).status.success());
    assert_eq!(folder.read_dir().unwrap().count(), 0);
}

fn listing(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_nu-studio-export"))
        .arg("--list")
        .arg(root)
        .output()
        .unwrap()
}

fn inspect(root: &Path) -> Value {
    let result = listing(root);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    serde_json::from_slice(&result.stdout).unwrap()
}

fn selection(root: &Path) -> Value {
    let mut req = fixture(root);
    req.as_object_mut().unwrap().remove("playlist");
    let second = root.join("second.wav");
    fs::copy(root.join("test.wav"), &second).unwrap();
    let mut duplicate = req["tracks"][0].clone();
    duplicate["id"] = json!("12");
    duplicate["title"] = json!("Another");
    duplicate["path"] = json!(second);
    req["tracks"].as_array_mut().unwrap().push(duplicate);
    req["lists"] = json!([
        {"id":"33","name":"Mix","parent":"4012345678","order":4,"kind":4,"ids":["12","4321","12"]},
        {"id":"4012345678","name":"2026","parent":"root","order":3,"kind":1,"ids":["ignore"]},
        {"id":"15","name":"Mix","parent":"4012345678","order":2,"kind":0,"ids":["4321","12"]},
        {"id":"16","name":"  ","parent":"root","order":5,"kind":0,"ids":["4321","4321"]},
        {"id":"LOCAL-77","name":"Empty","parent":"root","order":8,"kind":0,"ids":[]}
    ]);
    req
}

#[test]
fn several_ordered_playlists_with_shared_audio_and_read_only_fallbacks() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let req = selection(&root);
    let dest = root.join("staged");
    assert_eq!(inspect(&dest)["format"], "Empty");
    let result = invoke(&req);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let receipt: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(receipt["playlists"], 4);
    assert_eq!(receipt["tracks"], 2);
    assert_eq!(receipt["analysisFiles"], 6);
    let db = dest.join("PIONEER/rekordbox");
    let one = db.join("exportLibrary.db");
    let legacy = db.join("export.pdb");
    let before = [fs::read(&one).unwrap(), fs::read(&legacy).unwrap()];
    let modified = db.metadata().unwrap().modified().unwrap();
    let dual = inspect(&dest);
    assert_eq!(dual["format"], "Device Library + OneLibrary");
    assert_eq!(dual["tracks"], 2);
    assert_eq!(dual["warnings"], json!([]));
    let rows = dual["lists"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    let row = |id: &str| rows.iter().find(|r| r["id"] == id).unwrap();
    assert_eq!(row("4012345678")["kind"], 1);
    assert_eq!(row("15")["order"], 0);
    assert_eq!(row("33")["order"], 1);
    assert_eq!(row("33")["parent"], "4012345678");
    assert_eq!(row("33")["ids"], json!(["12", "4321", "12"]));
    assert_eq!(row("15")["ids"], json!(["4321", "12"]));
    assert_eq!(row("16")["ids"], json!(["4321", "4321"]));
    assert_eq!(row("16")["name"], "  ");
    assert_eq!(db.metadata().unwrap().modified().unwrap(), modified);
    assert_eq!(
        [fs::read(&one).unwrap(), fs::read(&legacy).unwrap()],
        before
    );
    // Exercise each independent reader, including an active database.
    let parked = root.join("parked");
    fs::rename(&legacy, &parked).unwrap();
    let single = inspect(&dest);
    assert_eq!(single["format"], "OneLibrary");
    assert_eq!(single["lists"], dual["lists"]);
    let wal = db.join("exportLibrary.db-wal");
    fs::write(&wal, b"busy").unwrap();
    assert!(!listing(&dest).status.success());
    fs::rename(&parked, &legacy).unwrap();
    let busy = inspect(&dest);
    assert_eq!(busy["format"], "Device Library");
    assert_eq!(busy["warnings"].as_array().unwrap().len(), 1);
    assert_eq!(fs::read(&wal).unwrap(), b"busy");
    fs::remove_file(&wal).unwrap();
    fs::rename(&one, &parked).unwrap();
    let single = inspect(&dest);
    assert_eq!(single["format"], "Device Library");
    assert_eq!(single["lists"], dual["lists"]);
    std::os::unix::fs::symlink(&parked, &one).unwrap();
    assert!(!listing(&dest).status.success());
    assert!(!invoke(&req).status.success());
}

#[test]
fn lists_player_catalogs_without_opening_sync_core_as_a_database() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let req = fixture(&root);
    assert!(invoke(&req).status.success());
    let dest = root.join("staged");
    let db = dest.join("PIONEER/rekordbox");
    let expected = inspect(&dest);
    let core = db.join("exportSyncCore.db");
    let bytes = b"deliberately invalid database";
    fs::write(&core, bytes).unwrap();
    let modified = db.metadata().unwrap().modified().unwrap();
    let listed = inspect(&dest);
    assert_eq!(listed["format"], expected["format"]);
    assert_eq!(listed["lists"], expected["lists"]);
    assert!(listed["warnings"][0].as_str().unwrap().contains("SyncCore"));
    assert_eq!(db.metadata().unwrap().modified().unwrap(), modified);
    assert!(!invoke(&req).status.success());
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = db.join(format!("exportSyncCore.db{suffix}"));
        fs::write(&sidecar, b"test").unwrap();
        let found = inspect(&dest);
        assert_eq!(found["lists"], expected["lists"]);
        assert!(found["warnings"][0].as_str().unwrap().contains("sidecar"));
        assert_eq!(fs::read(&sidecar).unwrap(), b"test");
        fs::remove_file(&sidecar).unwrap();
        std::os::unix::fs::symlink(&core, &sidecar).unwrap();
        assert!(!listing(&dest).status.success());
        fs::remove_file(&sidecar).unwrap();
    }
    assert_eq!(fs::read(&core).unwrap(), bytes);
    fs::remove_file(&core).unwrap();
    std::os::unix::fs::symlink(db.join("export.pdb"), &core).unwrap();
    assert!(!listing(&dest).status.success());
    fs::remove_file(&core).unwrap();
    fs::write(db.join("exportSyncCore.db-wal"), []).unwrap();
    let partial = inspect(&dest);
    assert!(partial["warnings"][0].as_str().unwrap().contains("without"));
}

#[test]
fn sync_core_alone_never_counts_as_empty_or_as_a_player_catalog() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let db = root.join("PIONEER/rekordbox");
    fs::create_dir_all(&db).unwrap();
    for name in ["exportSyncCore.db", "exportSyncCore.db-journal"] {
        let path = db.join(name);
        fs::write(&path, []).unwrap();
        let result = listing(&root);
        assert!(!result.status.success());
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(message.contains("SyncCore") && message.contains("export.pdb"));
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn rejects_orphans_cycles_ambiguous_ids_and_unselected_audio() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let req = selection(&root);
    for (i, field, value) in [
        (0, "parent", json!("missing")),
        (1, "parent", json!("4012345678")),
        (2, "id", json!("33")),
        (0, "ids", json!(["77"])),
        (0, "unavailable", json!(true)),
    ] {
        let mut bad = req.clone();
        bad["lists"][i][field] = value;
        assert!(!invoke(&bad).status.success());
    }
    let mut bad = req;
    bad["lists"] = json!([bad["lists"][3]]);
    assert!(!invoke(&bad).status.success());
    let dest = root.join("staged");
    assert_eq!(dest.read_dir().unwrap().count(), 0);
    std::os::unix::fs::symlink(&root, dest.join("PIONEER")).unwrap();
    assert!(!listing(&dest).status.success());
}

#[test]
fn warns_on_disagreement_and_never_merges_catalogs() {
    use std::os::unix::fs::PermissionsExt;
    let a = tempfile::tempdir_in("target").unwrap();
    let b = tempfile::tempdir_in("target").unwrap();
    let first = a.path().canonicalize().unwrap();
    let second = b.path().canonicalize().unwrap();
    assert!(invoke(&fixture(&first)).status.success());
    let mut other = fixture(&second);
    other["playlist"] = json!("Other");
    assert!(invoke(&other).status.success());
    let dest = first.join("staged");
    assert_eq!(dest.metadata().unwrap().permissions().mode() & 0o077, 0);
    let leaf = "PIONEER/rekordbox/export.pdb";
    fs::copy(second.join("staged").join(leaf), dest.join(leaf)).unwrap();
    let found = inspect(&dest);
    assert_eq!(found["format"], "OneLibrary");
    assert_eq!(found["lists"][0]["name"], "Test");
    assert_eq!(found["lists"].as_array().unwrap().len(), 1);
    assert_eq!(found["warnings"].as_array().unwrap().len(), 1);
}

fn run(arg: &str, input: &[u8]) -> Value {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nu-studio-export"))
        .arg(arg)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    serde_json::from_slice(&out.stdout).unwrap()
}

fn convert(source: &Path, name: &str, kind: [&str; 2]) -> std::path::PathBuf {
    let out = source.with_file_name(name);
    let done = Command::new("/usr/bin/afconvert")
        .args(["-f", kind[0], "-d", kind[1]])
        .args([source, &out])
        .status()
        .unwrap();
    assert!(done.success());
    out
}

fn files(root: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(folder) = open.pop() {
        for entry in folder.read_dir().unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                out.insert(name.into_owned(), fs::read(&path).unwrap());
            }
        }
    }
    out
}

#[test]
fn player_files_are_the_only_addition() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    assert!(invoke(&req).status.success());
    let plain = files(&root.join("staged"));
    assert!(!plain.keys().any(|name| name.ends_with("SETTING.DAT")));
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    req["destination"] = json!(other);
    req["display"] =
        json!({"waveform":"threeBand","playhead":"center","key":"alphanumeric","overview":"full"});
    let result = invoke(&req);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let mut found = files(&other);
    let display = found.remove("PIONEER/DEVSETTING.DAT").unwrap();
    assert_eq!(display.len(), 140);
    assert_eq!(&display[113..118], [2, 4, 1, 2, 1]);
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        plain.keys().collect::<Vec<_>>()
    );
    let mut bad = req;
    bad["destination"] = json!(root.join("staged"));
    bad["display"]["waveform"] = json!("green");
    assert!(!invoke(&bad).status.success());
}

#[test]
fn converts_only_what_older_players_cannot_read() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    let wav = root.join("test.wav");
    for (id, name, kind) in [
        ("11", "tone.flac", ["flac", "flac"]),
        ("12", "tone.m4a", ["m4af", "alac"]),
        ("13", "tone.aiff", ["AIFF", "BEI24@48000"]),
    ] {
        let mut track = req["tracks"][0].clone();
        track["id"] = json!(id);
        track["title"] = json!(name);
        track["path"] = json!(convert(&wav, name, kind));
        req["tracks"].as_array_mut().unwrap().push(track);
    }
    let report = run("--check", req.to_string().as_bytes());
    let limited = report["problems"]["limited"].as_array().unwrap();
    assert_eq!(
        limited.iter().map(|p| &p["id"]).collect::<Vec<_>>(),
        ["11", "12"]
    );
    assert_eq!(report["problems"].as_object().unwrap().len(), 1);
    req["tracks"][0]["title"] = json!(" ");
    assert!(invoke(&req).status.success());
    let kinds = |folder: &Path| {
        files(folder)
            .into_keys()
            .filter(|name| name.starts_with("Contents"))
            .map(|name| name.rsplit('.').next().unwrap().to_owned())
            .collect::<std::collections::BTreeSet<_>>()
    };
    assert_eq!(
        kinds(&root.join("staged")).into_iter().collect::<Vec<_>>(),
        ["aiff", "flac", "m4a", "wav"]
    );
    let other = root.join("other");
    fs::create_dir(&other).unwrap();
    req["destination"] = json!(other);
    req["convert"] = json!(true);
    let result = invoke(&req);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        kinds(&other).into_iter().collect::<Vec<_>>(),
        ["aiff", "wav"]
    );
    let there = files(&other);
    let names = there
        .iter()
        .filter(|(name, _)| name.starts_with("Contents"))
        .map(|(name, _)| name.rsplit('/').next().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(names, ["test.wav", "tone-2.aiff", "tone-3.aiff", "tone.aiff"]);
    let original = there.iter().find(|(name, _)| name.ends_with("/tone.aiff"));
    assert_eq!(*original.unwrap().1, fs::read(root.join("tone.aiff")).unwrap());
}

#[test]
fn readiness_names_each_problem_without_writing() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    let base = req["tracks"][0].clone();
    let copy = |name: &str| {
        let path = root.join(name);
        fs::copy(root.join("test.wav"), &path).unwrap();
        path
    };
    fs::write(root.join("broken.wav"), b"not audio").unwrap();
    for (id, field, value, path) in [
        ("2", "title", json!("Gone"), root.join("gone.wav")),
        ("3", "title", json!("Broken"), root.join("broken.wav")),
        ("4", "first", Value::Null, copy("4.wav")),
        ("5", "memory", json!([9.0]), copy("5.wav")),
        ("6", "title", json!("Twice"), root.join("test.wav")),
        ("7", "duration", json!(30.0), copy("7.wav")),
    ] {
        let mut track = base.clone();
        track["id"] = json!(id);
        track["path"] = json!(path);
        track[field] = value;
        if id == "5" {
            track["pinkMemory"] = json!([]);
        }
        req["tracks"].as_array_mut().unwrap().push(track);
    }
    let mut bare = base.clone();
    bare["id"] = json!("8");
    bare["path"] = json!(copy("8.wav"));
    for (field, value) in [
        ("hot", json!({})),
        ("memory", json!([])),
        ("pinkHot", json!([])),
        ("pinkMemory", json!([])),
    ] {
        bare[field] = value;
    }
    req["tracks"].as_array_mut().unwrap().push(bare);
    let report = run("--check", req.to_string().as_bytes());
    let ids = |kind: &str| {
        report["problems"][kind]
            .as_array()
            .unwrap_or_else(|| panic!("{kind} missing in {report}"))
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(ids("missing"), ["2"]);
    assert_eq!(ids("audio"), ["3", "7"]);
    assert_eq!(ids("grid"), ["4"]);
    assert_eq!(ids("cues"), ["5"]);
    assert_eq!(ids("duplicate"), ["6"]);
    assert_eq!(ids("bare"), ["8"]);
    assert_eq!(report["problems"].as_object().unwrap().len(), 6);
    assert!(report["bytes"].as_u64().unwrap() > 705_600);
    assert_eq!(root.join("staged").read_dir().unwrap().count(), 0);
}

#[test]
fn watch_reports_progress_and_a_cancel_leaves_nothing() {
    use std::io::{BufRead, BufReader};
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let req = fixture(&root);
    let watch = |cancel: bool| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_nu-studio-export"))
            .arg("--watch")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{req}").unwrap();
        let input = (!cancel).then_some(input);
        let lines = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap())
            .collect::<Vec<_>>();
        drop(input);
        assert!(child.wait().unwrap().success());
        lines
    };
    let before = root.read_dir().unwrap().count();
    let last = watch(true).pop().unwrap();
    assert_eq!(last["canceled"], true);
    assert_eq!(last["partial"], false);
    assert_eq!(root.read_dir().unwrap().count(), before);
    assert_eq!(root.join("staged").read_dir().unwrap().count(), 0);
    let lines = watch(false);
    assert_eq!(lines.last().unwrap()["verified"], true);
    let parts = lines
        .iter()
        .filter_map(|line| line["part"].as_f64())
        .collect::<Vec<_>>();
    assert!(parts.len() > 2 && parts.is_sorted());
    assert_eq!(lines[0]["stage"], "preparing");
}

#[test]
fn copies_saved_player_settings_only_when_intact() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let tool = |path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_nu-studio-export"))
            .arg("--settings")
            .arg(path)
            .output()
            .unwrap()
    };
    let stick = root.join("stick");
    fs::create_dir_all(stick.join("PIONEER")).unwrap();
    assert!(!tool(&stick).status.success());
    let mut data = vec![0x60, 0, 0, 0];
    for name in ["PIONEER", "rekordbox", "0.001"] {
        let mut field = [0_u8; 32];
        field[..name.len()].copy_from_slice(name.as_bytes());
        data.extend(field);
    }
    data.extend([40, 0, 0, 0]);
    data.extend([
        0x78, 0x56, 0x34, 0x12, 2, 0, 0, 0, 0x81, 0x83, 0x81, 0x88, 0x81, 1, 0x82, 0x81, 0x81, 1, 1,
        1, 0x82, 0x80, 0x81, 0x81, 0x80, 0x80, 0x80, 0, 0, 0x81, 0, 0, 0x81, 0x81, 0x81, 0x81, 0x81,
        0x80, 0, 0, 0xd4, 0x8e, 0, 0,
    ]);
    let file = stick.join("PIONEER/MYSETTING.DAT");
    fs::write(&file, &data).unwrap();
    let found: Value = serde_json::from_slice(&tool(&stick).stdout).unwrap();
    assert_eq!(found["name"], "stick");
    let mut req = fixture(&root);
    req["playerFiles"] = found["files"].clone();
    assert!(invoke(&req).status.success());
    assert_eq!(
        fs::read(root.join("staged/PIONEER/MYSETTING.DAT")).unwrap(),
        data
    );
    data[112] = 0x80;
    fs::write(&file, &data).unwrap();
    assert!(!tool(&stick).status.success());
}

fn setting(brand: &str, version: &str, body: &[u8], size: usize, whole: bool) -> Vec<u8> {
    let mut data = vec![0x60, 0, 0, 0];
    for name in [brand, "rekordbox", version] {
        let mut field = [0_u8; 32];
        field[..name.len()].copy_from_slice(name.as_bytes());
        data.extend(field);
    }
    data.extend((size as u32).to_le_bytes());
    data.extend(body);
    data.resize(104 + size, 0);
    let sum = data[if whole { 0 } else { 104 }..].iter().fold(0_u16, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ (0x1021 * (crc >> 15));
        }
        crc
    });
    data.extend(sum.to_le_bytes());
    data.extend([0, 0]);
    data
}

#[test]
fn settings_from_rekordbox_travel_byte_for_byte() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    assert!(invoke(&req).status.success());
    let plain = files(&root.join("staged"));
    let given = [
        ("DEVSETTING.DAT", setting("PIONEER DJ", "7.0.2", &[0x78, 0x56, 0x34, 0x12, 1, 0, 0, 0, 1, 1, 1, 1, 2, 1, 9, 8, 7], 32, false)),
        ("MYSETTING.DAT", setting("PIONEER", "0.001", &[0x78, 0x56, 0x34, 0x12, 2, 0, 0, 0, 0x80, 0xee], 40, false)),
        ("MYSETTING2.DAT", setting("PIONEER", "0.001", &[0x81, 0x80, 0x83, 0x83, 0x81, 0, 0x80], 40, false)),
        ("DJMMYSETTING.DAT", setting("PioneerDJ", "1.000", &[0x78, 0x56, 0x34, 0x12, 1, 0, 0, 0, 0x20], 52, true)),
    ];
    let hex = |data: &[u8]| data.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let profile = root.join("djprofile.nxs");
    fs::write(&profile, setting("PioneerDJ", "1.000", b"made up", 52, true)).unwrap();
    for (n, whole) in [true, false].into_iter().enumerate() {
        let other = root.join(format!("other{n}"));
        fs::create_dir(&other).unwrap();
        req["destination"] = json!(other);
        req["playerFiles"] = given.iter().map(|(name, data)| (name.to_string(), json!(hex(data)))).collect::<serde_json::Map<_, _>>().into();
        req["profile"] = json!(profile);
        if !whole {
            fs::write(&profile, "damaged").unwrap();
        }
        let result = invoke(&req);
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        let mut found = files(&other);
        for (name, data) in &given {
            assert_eq!(found.remove(&format!("PIONEER/{name}")).as_ref(), Some(data), "{name}");
        }
        assert_eq!(found.remove("PIONEER/djprofile.nxs").is_some_and(|data| data == fs::read(&profile).unwrap()), whole);
        assert_eq!(found.keys().collect::<Vec<_>>(), plain.keys().collect::<Vec<_>>());
        for (name, data) in &plain {
            assert!(name.ends_with(".db") || name.ends_with("DAT") || name.ends_with("EXT") || name.ends_with("2EX") || found[name] == *data, "{name}");
        }
    }
}

#[test]
fn background_and_color_names_reach_both_libraries() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    let names = ["Warm up", "Peak", "Æther", "D", "", "F", "G", "Closing"];
    req["background"] = json!(5);
    req["colorNames"] = json!(names);
    let result = invoke(&req);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let folder = root.join("staged/PIONEER/rekordbox");
    let one = one::look(&opened(&folder.join("exportLibrary.db"))).unwrap();
    assert_eq!((one.background, one.colors.each_ref().map(String::as_str)), (5, names));
    let pdb = fs::read(folder.join("export.pdb")).unwrap();
    let rows = pdb.windows(12).filter(|row| row[..4] == [0x80, 2, 0, 0] && row[8] == 0 && row[9] == 5 && row[10..] == [0, 0]);
    assert_eq!(rows.count(), 1);
    assert!(pdb.windows(4).any(|part| part == b"Peak"));
    for (field, value) in [("background", json!(9)), ("colorNames", json!(["One"])), ("colorNames", json!(["\n", "", "", "", "", "", "", ""]))] {
        let other = root.join("bad");
        let _ = fs::create_dir(&other);
        let mut bad = req.clone();
        bad["destination"] = json!(other);
        bad[field] = value;
        assert!(!invoke(&bad).status.success());
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    }
}

#[test]
fn every_menu_item_can_be_shown_on_a_stick() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    let known = Look::default();
    let names = |slots: &[Slot]| slots.iter().rev().map(|slot| look::name(slot.item).unwrap()).collect::<Vec<_>>();
    let (cats, sorts) = (names(&known.menus), names(&known.sorts));
    assert_eq!((cats.len(), sorts.len()), (22, 17));
    req["categories"] = json!(cats);
    req["sorts"] = json!(sorts);
    req["subColumn"] = json!("DJ PLAY COUNT");
    let result = invoke(&req);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let found = one::look(&opened(&root.join("staged/PIONEER/rekordbox/exportLibrary.db"))).unwrap();
    let shown = |slots: Vec<Slot>| {
        let mut slots = slots.into_iter().filter(|slot| slot.shown).collect::<Vec<_>>();
        slots.sort_by_key(|slot| slot.order);
        slots.into_iter().map(|slot| look::name(slot.item).unwrap()).collect::<Vec<_>>()
    };
    assert_eq!(found.column.and_then(look::name), Some("DJ PLAY COUNT"));
    assert_eq!((shown(found.menus), shown(found.sorts)), (cats, sorts));
}

#[test]
fn audio_that_shares_an_analysis_folder_is_staged_once() {
    let tmp = tempfile::tempdir_in("target").unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let mut req = fixture(&root);
    let mut tracks = vec![];
    for (id, name) in [("4321", "414.wav"), ("4322", "7030.wav"), ("4323", "a.wav")] {
        let path = root.join(name);
        fs::copy(root.join("test.wav"), &path).unwrap();
        let mut track = req["tracks"][0].clone();
        track["id"] = json!(id);
        track["path"] = json!(path);
        tracks.push(track);
    }
    req["tracks"] = json!(tracks);
    let out = invoke(&req);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let folder = root.join("staged/Contents/Studio/UnknownAlbum");
    let names = fs::read_dir(folder).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.iter().any(|name| name.starts_with("7030-")), "{names:?}");
}

#[test]
fn a_folder_another_run_is_writing_to_is_left_alone() {
    let room = tempfile::tempdir_in("target").unwrap();
    let request = fixture(&room.path().canonicalize().unwrap());
    let folder = fs::File::open(request["destination"].as_str().unwrap()).unwrap();
    rustix::fs::flock(&folder, rustix::fs::FlockOperation::LockExclusive).unwrap();
    let done = invoke(&request);
    assert!(!done.status.success() && String::from_utf8_lossy(&done.stderr).contains("already writing"), "{done:?}");
    assert_eq!(fs::read_dir(request["destination"].as_str().unwrap()).unwrap().count(), 0);
    drop(folder);
    assert!(invoke(&request).status.success());
}
