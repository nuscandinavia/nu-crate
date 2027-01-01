use super::*;
use std::time::{Duration, SystemTime};

struct Room(PathBuf);
impl Room {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("nu-keep-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn put(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn get(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap_or_default()
    }
    fn names(&self) -> Vec<String> {
        all(&self.0.join(HOME)).unwrap()
    }
    fn full(name: &str) -> Self {
        let room = Self::new(name);
        for (name, text) in FULL {
            room.put(name, text);
        }
        room
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const MINE: [(&str, &str); 14] = [
    ("changes.json", "[1]"), ("playlists.json", "[2]"), ("plays.log", "1 a\n"), ("my-tags.json", "{}"), ("ZK_Split_Qwerty.mappings", "x"),
    ("changes.damaged-5.json", "{"), ("covers/covers.json", "{}"), ("covers/a.jpg", "jpg"), ("added/one/ANLZ0000.DAT", "a"), ("controllers/desk.json", "{}"),
    ("filetags/pending.json", "{}"), ("usb/1-2/choice.json", "{}"), ("analysis/results.json", "{}"), ("analysis/lessons.json", "{}"),
];
const FULL: [(&str, &str); 28] = [
    MINE[0], MINE[1], MINE[2], MINE[3], MINE[4], MINE[5], MINE[6], MINE[7], MINE[8], MINE[9], MINE[10], MINE[11], MINE[12], MINE[13],
    ("catalog.json", "{}"), ("catalog.source.json", "{}"), ("order.bin", "o"), ("history.json", "{}"), ("loudness.bin", "l"), ("resume.json", "{}"),
    (".changes.json.lock", ""), (".playlists.json-7", "half"), ("filetags/undo/a.old", "big"), ("analysis/measurements.sqlite", "big"), ("analysis/proof/x.json", "p"),
    ("usb/1-2/state.json", "{}"), ("usb/1-2/backup/1/export.pdb", "big"), ("resume.damaged-4.json", "{"),
];

const A: &str = "2026-12-01 10.00.00";
const B: &str = "2026-12-02 10.00.00";
const C: &str = "2026-12-03 10.00.00";

#[test]
fn a_backup_holds_what_cannot_be_made_again() {
    let room = Room::full("holds");
    make(&room.0, A, "<plist/>", false).unwrap();
    let folder = room.0.join(HOME).join(A);
    let mut want: Vec<_> = MINE.iter().map(|m| m.0.to_owned()).collect();
    want.sort();
    assert_eq!(list(&folder).unwrap().into_iter().collect::<Vec<_>>(), want);
    let mut there = BTreeSet::new();
    for (name, kind) in entries(&folder).unwrap() {
        if kind.is_dir() { walk(&folder, &name, &mut there).unwrap() } else { there.insert(name); }
    }
    want.extend([NOTE.to_owned(), SETTINGS.to_owned()]);
    want.sort();
    assert_eq!(there.into_iter().collect::<Vec<_>>(), want);
    assert!(MINE.iter().all(|(name, text)| fs::read_to_string(folder.join(name)).unwrap() == *text));
    assert!(make(&room.0, A, "", false).is_err() && make(&room.0, "../x", "", false).is_err());
    assert_eq!(fs::read_dir(room.0.join(HOME)).unwrap().count(), 1);
    assert_eq!(fs::metadata(room.0.join(HOME)).unwrap().mode() & 0o777, 0o700);
}

#[test]
fn nothing_new_makes_no_new_one() {
    let room = Room::full("same");
    assert!(daily(&room.0, A, "s").unwrap());
    assert!(!daily(&room.0, B, "s").unwrap());
    room.put("catalog.json", "{\"new\":1}");
    room.put("analysis/measurements.sqlite", "more");
    assert!(!daily(&room.0, B, "s").unwrap());
    let path = room.0.join("changes.json");
    File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() + Duration::from_secs(9)).unwrap();
    assert!(!daily(&room.0, B, "s").unwrap());
    room.put("changes.json", "[3]");
    assert!(daily(&room.0, B, "s").unwrap());
    assert!(daily(&room.0, C, "other").unwrap());
    fs::remove_file(room.0.join("covers/a.jpg")).unwrap();
    assert!(daily(&room.0, "2026-12-04 10.00.00", "other").unwrap());
    make(&room.0, "2026-12-05 10.00.00", "other", false).unwrap();
    assert!(!daily(&room.0, "2026-12-06 10.00.00", "other").unwrap());
}

#[test]
fn seven_days_and_four_weeks_stay() {
    let room = Room::full("thin");
    let mut mine = Vec::new();
    for n in 0..90 {
        let (month, date) = match n { 0..=29 => (9, n + 1), 30..=60 => (10, n - 29), _ => (11, n - 60) };
        room.put("changes.json", &format!("[{n}]"));
        let name = format!("2026-{month:02}-{date:02} 10.00.00");
        assert!(daily(&room.0, &name, "").unwrap());
        if n % 40 == 5 {
            let own = name.replace("10.00.00", "11.00.00");
            make(&room.0, &own, "", false).unwrap();
            mine.push(own);
        }
    }
    let names = room.names();
    assert!(mine.iter().all(|name| names.contains(name)) && mine.len() == 3);
    let automatic: Vec<_> = names.into_iter().filter(|name| !mine.contains(name)).map(|name| name[5..10].to_owned()).collect();
    assert_eq!(automatic, ["11-29", "11-28", "11-27", "11-26", "11-25", "11-24", "11-23", "11-22", "11-15", "11-08", "11-01"]);
}

#[test]
fn a_long_break_loses_nothing() {
    let days: Vec<String> = ["2026-12-20", "2026-08-09", "2026-08-08", "2026-08-07", "2026-08-06", "2026-08-05", "2026-08-04", "2026-08-02", "2026-07-26"]
        .iter().map(|d| format!("{d} 10.00.00")).collect();
    assert!(spare(&days).is_empty());
    let twice = [B.to_owned(), "2026-12-02 09.00.00".to_owned()];
    assert_eq!(spare(&twice), [&twice[1]]);
}

#[test]
fn a_backup_comes_back_and_the_present_state_stays() {
    let room = Room::full("back");
    make(&room.0, A, "old", false).unwrap();
    room.put("changes.json", "[9]");
    room.put("removed.json", "{}");
    room.put("covers/b.jpg", "new");
    room.put("catalog.json", "{\"now\":1}");
    room.put("resume.json", "{\"now\":1}");
    fs::remove_file(room.0.join("playlists.json")).unwrap();
    assert!(finish(&room.0, B, "now").unwrap().is_none());
    begin(&room.0, A).unwrap();
    assert_eq!(finish(&room.0, B, "now").unwrap().unwrap(), (A.to_owned(), "old".to_owned()));
    for (name, text) in MINE {
        assert_eq!(room.get(name), text, "{name}");
    }
    assert!(!room.0.join("removed.json").exists() && !room.0.join("covers/b.jpg").exists());
    assert_eq!((room.get("catalog.json"), room.get("resume.json")), ("{\"now\":1}".into(), "{\"now\":1}".into()));
    let kept = room.0.join(HOME).join(B);
    assert_eq!(fs::read_to_string(kept.join("changes.json")).unwrap(), "[9]");
    assert_eq!(fs::read_to_string(kept.join(SETTINGS)).unwrap(), "now");
    assert!(kept.join("removed.json").exists() && kept.join("covers/b.jpg").exists() && !note(&kept).unwrap().auto);

    room.put("changes.json", "half way");
    assert_eq!(finish(&room.0, C, "later").unwrap().unwrap().0, A);
    assert_eq!((room.get("changes.json"), room.names().len()), ("[1]".into(), 2));
    fs::remove_file(room.0.join(HOME).join(ORDER)).unwrap();
    begin(&room.0, B).unwrap();
    finish(&room.0, B, "x").unwrap().unwrap();
    assert_eq!((room.get("changes.json"), room.get("covers/b.jpg")), ("[9]".into(), "new".into()));
    assert_eq!(room.names()[0], "2026-12-02 10.00.01");
}

#[test]
fn a_backup_from_before_brings_back_what_it_has() {
    let room = Room::full("before");
    let old = room.0.join(HOME).join(A);
    fs::create_dir_all(&old).unwrap();
    for (name, text) in [("changes.json", "[0]"), ("history.json", "old"), (".changes.json.lock", "")] {
        fs::write(old.join(name), text).unwrap();
    }
    begin(&room.0, A).unwrap();
    assert_eq!(finish(&room.0, B, "").unwrap().unwrap().1, "");
    assert_eq!((room.get("changes.json"), room.get("history.json"), room.get("covers/a.jpg")), ("[0]".into(), "{}".into(), "jpg".into()));
    assert!(!room.0.join("playlists.json").exists());
}

#[test]
fn a_restore_that_fails_changes_nothing() {
    let room = Room::full("fails");
    assert!(begin(&room.0, A).is_err() && begin(&room.0, "..").is_err());
    make(&room.0, A, "", false).unwrap();
    begin(&room.0, A).unwrap();
    fs::remove_dir_all(room.0.join(HOME).join(A)).unwrap();
    assert!(finish(&room.0, B, "").is_err() && finish(&room.0, B, "").unwrap().is_none());
    make(&room.0, A, "", false).unwrap();
    room.put("changes.json", "[9]");
    begin(&room.0, A).unwrap();
    fs::remove_file(room.0.join("my-tags.json")).unwrap();
    room.put("my-tags.json/x", "a folder in the way");
    assert!(finish(&room.0, B, "").is_err());
    assert_eq!(room.get("changes.json"), "[9]");
    assert!(finish(&room.0, C, "").unwrap().is_none());
    room.put("Backups/.restore.json", "{broken");
    assert!(finish(&room.0, C, "").unwrap().is_none() && room.get("changes.json") == "[9]");
}

#[test]
fn a_cut_off_backup_is_never_seen() {
    let room = Room::full("cut");
    room.put(&format!("{HOME}/{DRAFT}77/changes.json"), "[1");
    room.put(&format!("{HOME}/{GONE}{A}/changes.json"), "[1]");
    assert!(room.names().is_empty());
    assert!(daily(&room.0, B, "").unwrap());
    assert_eq!(fs::read_dir(room.0.join(HOME)).unwrap().count(), 1);
}

#[test]
fn a_locked_folder_is_said() {
    let room = Room::full("locked");
    fs::create_dir_all(room.0.join(HOME)).unwrap();
    let ask = |act: &str| {
        let text = json!({"do": act, "data": room.0, "name": A}).to_string();
        let mut size = 0;
        let found = unsafe { nu_keep(text.as_ptr(), text.len(), &mut size) };
        let bytes = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(found, size)) };
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    fs::set_permissions(room.0.join("covers"), Permissions::from_mode(0)).unwrap();
    assert_eq!(ask("daily"), json!({"error": "The data folder is locked."}));
    assert_eq!(fs::read_dir(room.0.join(HOME)).unwrap().count(), 0);
    fs::set_permissions(room.0.join("covers"), Permissions::from_mode(0o700)).unwrap();
    assert_eq!((ask("daily"), ask("finish"), ask("begin")), (json!({"made": true}), json!({}), json!({"made": true})));
    assert_eq!((ask("finish")["name"].as_str(), ask("done")["made"].as_bool()), (Some(A), Some(true)));
}

#[test]
fn a_newer_or_broken_backup_cannot_erase_edits() {
    for note in ["{", r#"{"version":2,"auto":true}"#] {
        let room = Room::full("unknown");
        room.put(&format!("{HOME}/{A}/{NOTE}"), note);
        let tried = begin(&room.0, A).and_then(|()| finish(&room.0, B, ""));
        assert!(tried.is_err());
        assert_eq!(room.get(JOURNAL), "[1]");
    }
}

#[test]
fn a_backup_with_a_missing_or_short_file_is_refused() {
    let room = Room::full("inventory");
    make(&room.0, A, "", false).unwrap();
    let folder = room.0.join(HOME).join(A);
    let held = note(&folder).unwrap().files.unwrap();
    assert_eq!(held.keys().cloned().collect::<BTreeSet<_>>(), list(&folder).unwrap());
    room.put("changes.json", "[9]");
    for spoil in [Some("["), None] {
        fs::remove_file(folder.join(JOURNAL)).unwrap();
        if let Some(text) = spoil {
            fs::write(folder.join(JOURNAL), text).unwrap();
        }
        begin(&room.0, A).unwrap();
        assert_eq!(finish(&room.0, B, "").unwrap_err().kind(), ErrorKind::InvalidData);
        assert_eq!(room.get("changes.json"), "[9]");
        assert!(finish(&room.0, C, "").unwrap().is_none());
        if spoil.is_none() { break }
        fs::remove_dir_all(room.0.join(HOME).join(B)).unwrap();
    }
}

#[test]
fn a_restore_that_cannot_go_back_is_tried_again() {
    let room = Room::full("again");
    make(&room.0, A, "", false).unwrap();
    room.put("changes.json", "[9]");
    begin(&room.0, A).unwrap();
    let covers = room.0.join("covers");
    fs::set_permissions(&covers, Permissions::from_mode(0o500)).unwrap();
    assert!(finish(&room.0, B, "").is_err());
    fs::set_permissions(&covers, Permissions::from_mode(0o700)).unwrap();
    assert_eq!(finish(&room.0, C, "").unwrap().unwrap().0, A);
    assert_eq!((room.get("changes.json"), room.names().len()), ("[1]".into(), 2));
    assert_eq!(fs::read_to_string(room.0.join(HOME).join(B).join("changes.json")).unwrap(), "[9]");
}
