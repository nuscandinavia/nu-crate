use super::disk::*;
use super::store::*;
use serde_json::{json, Value};
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

struct Room(PathBuf);

impl Room {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let room = std::env::temp_dir().join(format!("nu-removal-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(room.join("home/Music")).unwrap();
        std::fs::create_dir_all(room.join("trash")).unwrap();
        std::fs::create_dir_all(room.join("app/Studio")).unwrap();
        Self(room.canonicalize().unwrap())
    }
    fn at(&self, path: &str) -> String {
        self.0.join(path).to_string_lossy().into_owned()
    }
    fn put(&self, path: &str) -> String {
        let at = self.0.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(&at, path).unwrap();
        at.to_string_lossy().into_owned()
    }
    fn ground(&self) -> Ground {
        Ground { home: self.0.join("home"), app: vec![self.0.join("app/Studio")], shut: vec![] }
    }
    fn plan(&self, songs: &[&str], others: &[&str]) -> Plan {
        let all = |list: &[&str]| list.iter().map(|p| if p.starts_with('/') { (*p).to_owned() } else { self.at(p) }).collect();
        plan(&super::disk::Ask { songs: all(songs), others: all(others), ground: self.ground(), ..Default::default() })
    }
    fn goes(&self, folder: &str, files: &[&str]) -> bool {
        self.put(&format!("{folder}/One Song.aiff"));
        for file in files {
            self.put(&format!("{folder}/{file}"));
        }
        let plan = self.plan(&[&format!("{folder}/One Song.aiff")], &[]);
        assert_eq!(plan.files.len(), 1, "{folder}");
        !plan.folders.is_empty()
    }
    fn has(&self, path: &str) -> bool {
        self.0.join(path).symlink_metadata().is_ok()
    }
    fn trash(&self, path: &str) -> Option<String> {
        let from = Path::new(path);
        let name = from.file_name().unwrap().to_string_lossy().into_owned();
        let to = (0..).map(|n| self.0.join("trash").join(format!("{n} {name}"))).find(|to| !to.exists()).unwrap();
        std::fs::rename(from, &to).ok().map(|()| to.to_string_lossy().into_owned())
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/chflags").args(["-R", "nouchg"]).arg(&self.0).status();
        let _ = Command::new("/bin/chmod").args(["-R", "u+rwx"]).arg(&self.0).status();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ask(all: &mut Removals, ask: Value) -> Value {
    serde_json::from_slice(all.ask(ask.to_string().as_bytes())).unwrap()
}
fn ok(all: &mut Removals, what: Value) -> Value {
    let reply = ask(all, what.clone());
    assert!(reply.get("ok").is_some(), "{what} {reply}");
    reply["ok"].clone()
}
fn gone(id: &str, path: &str) -> Value {
    json!({"id": id, "uuid": format!("u{id}"), "path": path})
}
fn run(room: &Room, all: &mut Removals, step: &Value, stop: impl Fn(&str) -> bool) -> Value {
    loop {
        let next = ok(all, json!({"do": "next", "step": step, "ground": room.ground()}));
        if let Some(end) = next.get("end") {
            return end.clone();
        }
        let path = next["path"].as_str().unwrap();
        let to = if stop(path) { None } else { room.trash(path) };
        ok(all, json!({"do": "moved", "step": step, "path": path, "to": to}));
    }
}
fn delete(room: &Room, all: &mut Removals, paths: &[&str], stop: impl Fn(&str) -> bool) -> (Value, Value) {
    let plan = room.plan(paths, &[]);
    let songs: Vec<Value> = paths.iter().enumerate().map(|(n, p)| gone(&n.to_string(), &room.at(p))).collect();
    let step = ok(all, json!({"do": "songs", "songs": songs, "disk": plan}));
    let end = run(room, all, &step, stop);
    (step, end)
}

#[test]
fn a_folder_with_only_a_cover_goes() {
    let room = Room::new();
    for (n, files) in [
        &[][..], &["cover.jpg"], &["Cover.JPG", ".DS_Store"], &["folder.png"], &["front.jpeg", "back.jpeg"], &["Artwork.tiff"], &["album.webp"],
        &["AlbumArtSmall.jpg", "AlbumArt_{4C2A}_Large.jpg", "Thumbs.db", "desktop.ini"], &["One Song.jpg"], &["one song.png", "cover.jpg"],
        &["cover.heic"], &["cover.jpg", "._cover.jpg", "folder.jpg"],
    ].iter().enumerate() {
        assert!(room.goes(&format!("home/Music/Album {n}"), files), "{files:?}");
    }
    assert!(room.goes("home/Music/Night Shift", &["night shift.jpg", "cover.jpg"]));
}

#[test]
fn album_art_belongs_to_its_own_folder() {
    let room = Room::new();
    let song = room.put("home/Music/One/a.aiff");
    let other = room.put("home/Music/Two/b.aiff");
    room.put("home/Music/One/Night Shift.jpg");
    room.put("home/Music/Two/night shift.jpg");
    let plan = plan(&serde_json::from_value(json!({
        "songs": [song, other], "albums": { (song.clone()): "Night Shift" }, "ground": room.ground()
    })).unwrap());
    assert_eq!(plan.folders.len(), 1);
    assert_eq!(plan.folders[0].path, room.at("home/Music/One"));
    let mut all = Removals::open(None, false);
    let step = ok(&mut all, json!({"do": "songs", "songs": [gone("1", &song), gone("2", &other)], "disk": plan}));
    assert_eq!(run(&room, &mut all, &step, |_| false), json!({"files": 2, "folders": 1, "kept": 0}));
    assert!(!room.has("home/Music/One") && room.has("home/Music/Two/night shift.jpg"));
}

#[test]
fn anything_else_keeps_the_folder() {
    let room = Room::new();
    for (n, files) in [
        &["info.txt"][..], &["scan 1.jpg", "scan 2.jpg"], &["Other Song.aiff"], &["cover.jpg", "album.nfo"], &["Scans/page.jpg"], &["cover.pdf"],
        &["portrait.jpg"], &["AlbumArthur.png"], &["R-12345-6789.jpeg"], &["R-12345-6789.jpeg", "cover.jpg", "._cover.jpg", "folder.jpg"],
        &["cover"], &[".hidden"], &["cover.jpg", "list.m3u"], &["cover.jpg.txt"], &["Icon\r"], &["cover.psd"], &["song.asd"], &["cover (1).jpg", "cover (2).jpg"], &["IMG_4021.HEIC"], &["DSC00123.jpg"], &["Screenshot 2026-12-01 at 10.00.00.png", "cover.jpg"],
    ].iter().enumerate() {
        assert!(!room.goes(&format!("home/Music/Album {n}"), files), "{files:?}");
    }
    std::fs::create_dir_all(room.0.join("home/Music/Album 99/empty")).unwrap();
    assert!(!room.goes("home/Music/Album 99", &["cover.jpg"]));
}

#[test]
fn names_may_hold_anything() {
    let room = Room::new();
    let (nfc, nfd) = ("Caf\u{e9} \u{c5}lesund", "Cafe\u{301} A\u{30a}lesund");
    assert!(room.goes("home/Music/Bj\u{f8}rk - Vol.  2 (Deluxe) [24-bit] ♫", &["cover.jpg"]));
    assert!(room.goes("home/Music/ leading and trailing ", &["cover.jpg"]));
    room.put(&format!("home/Music/{nfd}/{nfd}.aiff"));
    room.put(&format!("home/Music/{nfd}/{nfc}.jpg"));
    room.put(&format!("home/Music/{nfd}/other.jpg"));
    let plan = room.plan(&[&format!("home/Music/{nfc}/{nfc}.aiff"), &format!("home/Music/{nfd}/{nfd}.aiff")], &[]);
    assert_eq!((plan.files.len(), plan.folders.len()), (1, 0), "{plan:?}");
    let shared = room.plan(&[&format!("home/Music/{nfd}/{nfd}.aiff")], &[&format!("HOME/music/{nfc}/{nfc}.AIFF")]);
    assert_eq!((shared.files.len(), shared.folders.len(), shared.stays[0].1), (0, 0, Stay::Shared));
    assert_eq!((plain("É"), plain("e\u{301}")), (plain("e\u{301}"), plain("\u{e9}")));
    assert_ne!(plain("é"), plain("e"));
}

#[test]
fn several_songs_are_judged_together() {
    let room = Room::new();
    for name in ["a", "b", "c"] {
        room.put(&format!("home/Music/Album/{name}.aiff"));
    }
    room.put("home/Music/Album/cover.jpg");
    assert!(room.plan(&["home/Music/Album/a.aiff", "home/Music/Album/b.aiff"], &[]).folders.is_empty());
    let all = ["home/Music/Album/a.aiff", "home/Music/Album/b.aiff", "home/Music/Album/c.aiff"];
    assert_eq!(room.plan(&all, &[]).folders.len(), 1);
    let kept = room.plan(&all, &["home/Music/Album/c.aiff"]);
    assert_eq!((kept.files.len(), kept.folders.len()), (2, 0));
    room.put("home/Music/Album/a.jpg");
    room.put("home/Music/Album/b.jpg");
    assert_eq!(room.plan(&all, &[]).folders.len(), 1);
}

#[test]
fn some_folders_never_go() {
    let room = Room::new();
    for folder in ["home", "home/Desktop", "home/Downloads", "home/Documents", "home/Music", "home/Movies", "home/Pictures", "home/Library", "home/Public",
                   "home/Music/Contents", "home/Music/Contents/IMPORT", "home/Music/Contents/COLLECTION", "home/Music/Contents/COLLECTION/dec 26",
                   "home/Music/Contents/COLLECTION/anything", "home/Music/Contents/IMPORT/Dec 26", "home/Music/december 2026", "home/Music/2026-12",
                   "home/Library/Mobile Documents", "home/Library/Mobile Documents/com~apple~CloudDocs", "home/Library/Mobile Documents/com~other/Documents",
                   "home/Library/Mobile Documents/com~apple~CloudDocs/Desktop", "home/Library/CloudStorage/Dropbox", "home/Library/Caches/x", "home/Dropbox",
                   "home/Google Drive", "home/OneDrive - Home", "home/Music/Set.band", "home/Music/Live.logicx", "home/Music/Live.logicx/Media/Audio",
                   "app", "app/Studio", "home/music/contents/collection/JAN 27"] {
        assert!(!room.goes(folder, &["cover.jpg"]), "{folder}");
    }
    for folder in ["home/Music/Contents/IMPORT/Album", "home/Music/Contents/COLLECTION/dec 26/Artist - Album", "home/Desktop/Album", "home/Downloads/Some EP",
                   "home/Library/Mobile Documents/com~apple~CloudDocs/Music/Album", "home/Library/CloudStorage/Dropbox/Album", "app/Studio/Album"] {
        assert!(room.goes(folder, &["cover.jpg"]), "{folder}");
    }
    let ground = room.ground();
    for folder in ["/", "/Users", "/tmp", "/Volumes", "/Volumes/USB", "/nowhere/at/all", "/private/tmp", "/System/Library"] {
        assert!(ground.kept(Path::new(folder)), "{folder}");
    }
    assert!(Ground::default().kept(&room.0.join("home/Downloads/Some EP")));
    assert!(["dec 26", "DEC 26", "jan 2027", "2026 dec", "2026-12"].iter().all(|n| month(n)) && !["Album 26", "26", "dec", "2026", "Best of 90s"].iter().any(|n| month(n)));
}

#[test]
fn links_and_aliases() {
    let room = Room::new();
    let real = room.put("home/Music/Real/song.aiff");
    std::fs::create_dir_all(room.0.join("home/Music/Links")).unwrap();
    symlink(&real, room.0.join("home/Music/Links/song.aiff")).unwrap();
    let link = room.plan(&["home/Music/Links/song.aiff"], &["home/Music/Real/song.aiff"]);
    assert_eq!((link.files.len(), link.folders.len()), (1, 1), "{link:?}");
    assert_eq!(room.plan(&["home/Music/Real/song.aiff"], &["home/Music/Links/song.aiff"]).stays[0].1, Stay::Shared);
    let mut all = Removals::open(None, false);
    delete(&room, &mut all, &["home/Music/Links/song.aiff"], |_| false);
    assert!(room.has("home/Music/Real/song.aiff") && !room.has("home/Music/Links"));

    symlink(room.0.join("home/Music/Real"), room.0.join("home/Music/Way")).unwrap();
    let way = room.plan(&["home/Music/Way/song.aiff"], &[]);
    assert_eq!((way.files.len(), way.folders.len()), (1, 0), "{way:?}");
    assert_eq!(room.plan(&["home/Music/Way/song.aiff"], &["home/Music/Real/song.aiff"]).stays[0].1, Stay::Shared);
    symlink("cover.jpg", room.0.join("home/Music/Real/cover.jpg")).unwrap();
    assert!(room.plan(&["home/Music/Real/song.aiff"], &[]).folders.is_empty());

    room.put("home/Music/Twice/a.aiff");
    std::fs::hard_link(room.0.join("home/Music/Twice/a.aiff"), room.0.join("home/Music/Real/b.aiff")).unwrap();
    assert_eq!(room.plan(&["home/Music/Twice/a.aiff"], &["home/Music/Real/b.aiff"]).files.len(), 1);
}

#[test]
fn what_cannot_go_stays() {
    let room = Room::new();
    let why = |path: &str| room.plan(&[path], &[]).stays.first().map(|(_, why)| *why);
    room.put("home/Music/Album/song.aiff");
    std::fs::create_dir_all(room.0.join("home/Music/Album/dir.aiff")).unwrap();
    assert_eq!(why("home/Music/Album/none.aiff"), Some(Stay::Missing));
    assert_eq!(why("home/Music/Album/song.aiff/none.aiff"), Some(Stay::Missing));
    assert_eq!(why("home/Music/Album/dir.aiff"), Some(Stay::Other));
    assert_eq!(why("home/Music/Album/../Album/song.aiff"), Some(Stay::Other));
    let rough = plan(&super::disk::Ask { songs: ["song.aiff", "", "/", "/a\0b"].map(String::from).to_vec(), ground: room.ground(), ..Default::default() });
    assert!(rough.files.is_empty() && rough.stays.iter().all(|(_, why)| *why == Stay::Other) && rough.stays.len() == 4);

    let locked = room.put("home/Music/Locked/song.aiff");
    assert!(Command::new("/usr/bin/chflags").args(["uchg", &locked]).status().unwrap().success());
    assert_eq!(why("home/Music/Locked/song.aiff"), Some(Stay::Locked));
    room.put("home/Music/Closed/song.aiff");
    std::fs::set_permissions(room.0.join("home/Music/Closed"), std::fs::Permissions::from_mode(0o555)).unwrap();
    assert_eq!(why("home/Music/Closed/song.aiff"), Some(Stay::Locked));
    room.put("home/Music/Outer/Album/song.aiff");
    std::fs::set_permissions(room.0.join("home/Music/Outer"), std::fs::Permissions::from_mode(0o555)).unwrap();
    let inner = room.plan(&["home/Music/Outer/Album/song.aiff"], &[]);
    assert_eq!((inner.files.len(), inner.folders.len()), (1, 0));

    let mut ground = room.ground();
    ground.shut = vec![room.0.join("home/Music/Album")];
    let shut = plan(&super::disk::Ask { songs: vec![room.at("home/Music/Album/song.aiff")], ground, ..Default::default() });
    assert_eq!((shut.files.len(), shut.stays[0].1), (0, Stay::Volume));
}

#[test]
fn files_go_and_come_back() {
    let room = Room::new();
    for file in ["One/a.aiff", "One/cover.jpg", "Two/b.aiff", "Two/c.aiff", "Two/notes.txt"] {
        room.put(&format!("home/Music/{file}"));
    }
    let folder = room.0.join("app");
    let mut all = Removals::open(Some(folder.clone()), true);
    let (_, end) = delete(&room, &mut all, &["home/Music/One/a.aiff", "home/Music/Two/b.aiff", "home/Music/Two/none.aiff"], |_| false);
    assert_eq!(end, json!({"files": 2, "folders": 1, "kept": 0}));
    assert!(!room.has("home/Music/One") && !room.has("home/Music/Two/b.aiff") && room.has("home/Music/Two/c.aiff") && room.has("home/Music/Two/notes.txt"));
    drop(all);
    let mut again = Removals::open(Some(folder), true);
    assert_eq!(ok(&mut again, json!({"do": "state"}))["songs"].as_array().unwrap().len(), 3);
    let back = ok(&mut again, json!({"do": "undo"}));
    assert_eq!((&back["files"], &back["lost"], back["songs"].as_array().unwrap().len()), (&json!(2), &json!(0), 3), "{back}");
    for file in ["One/a.aiff", "One/cover.jpg", "Two/b.aiff"] {
        assert_eq!(std::fs::read_to_string(room.0.join("home/Music").join(file)).unwrap(), format!("home/Music/{file}"));
    }
    assert_eq!(ok(&mut again, json!({"do": "undo"}))["done"], json!(false));
}

#[test]
fn a_failure_keeps_the_rest_and_stays_undoable() {
    let room = Room::new();
    for file in ["One/a.aiff", "One/b.aiff", "One/cover.jpg", "Two/c.aiff"] {
        room.put(&format!("home/Music/{file}"));
    }
    let mut all = Removals::open(Some(room.0.join("app")), true);
    let (_, end) = delete(&room, &mut all, &["home/Music/One/a.aiff", "home/Music/One/b.aiff", "home/Music/Two/c.aiff"], |path| path.ends_with("b.aiff"));
    assert_eq!(end, json!({"files": 2, "folders": 1, "kept": 1}));
    assert!(room.has("home/Music/One/b.aiff") && room.has("home/Music/One/cover.jpg") && !room.has("home/Music/Two"));
    assert_eq!(ok(&mut all, json!({"do": "undo"}))["files"], json!(2));
    assert!(["One/a.aiff", "One/b.aiff", "Two/c.aiff"].iter().all(|f| room.has(&format!("home/Music/{f}"))));
}

#[test]
fn a_file_that_changed_since_the_plan_stays() {
    let room = Room::new();
    for file in ["One/a.aiff", "One/b.aiff", "Two/c.aiff"] {
        room.put(&format!("home/Music/{file}"));
    }
    let plan = room.plan(&["home/Music/One/a.aiff", "home/Music/One/b.aiff", "home/Music/Two/c.aiff"], &[]);
    assert_eq!(plan.folders.len(), 2);
    std::fs::write(room.0.join("home/Music/One/a.aiff"), "something else entirely").unwrap();
    std::fs::remove_file(room.0.join("home/Music/One/b.aiff")).unwrap();
    std::fs::create_dir(room.0.join("home/Music/One/b.aiff")).unwrap();
    let mut all = Removals::open(None, false);
    let step = ok(&mut all, json!({"do": "songs", "songs": [gone("1", "x")], "disk": plan}));
    room.put("home/Music/Two/new.jpg");
    assert_eq!(run(&room, &mut all, &step, |_| false), json!({"files": 1, "folders": 0, "kept": 2}));
    assert!(room.has("home/Music/One/a.aiff") && room.has("home/Music/One/b.aiff") && room.has("home/Music/Two/new.jpg"));
}

#[test]
fn a_late_picture_cannot_match_a_song_from_another_folder() {
    let room = Room::new();
    room.put("home/Music/One/Guest.wav");
    room.put("home/Music/Two/Host.wav");
    let mut all = Removals::open(None, false);
    let (_, end) = delete(&room, &mut all, &["home/Music/One/Guest.wav", "home/Music/Two/Host.wav"], |path| {
        if path.ends_with("Host.wav") {
            room.put("home/Music/Two/Guest.jpg");
        }
        false
    });
    assert_eq!(end, json!({"files": 2, "folders": 1, "kept": 0}));
    assert!(room.has("home/Music/Two/Guest.jpg"));
}

#[test]
fn undo_never_writes_over_a_file() {
    let room = Room::new();
    for file in ["One/a.aiff", "One/cover.jpg", "Two/b.aiff", "Two/x.aiff", "Three/c.aiff"] {
        room.put(&format!("home/Music/{file}"));
    }
    let mut all = Removals::open(Some(room.0.join("app")), true);
    delete(&room, &mut all, &["home/Music/One/a.aiff", "home/Music/Two/b.aiff", "home/Music/Three/c.aiff"], |_| false);
    std::fs::write(room.0.join("home/Music/Two/b.aiff"), "new").unwrap();
    for entry in std::fs::read_dir(room.0.join("trash")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with("c.aiff")) {
        std::fs::remove_file(entry.path()).unwrap();
    }
    let back = ok(&mut all, json!({"do": "undo"}));
    assert_eq!((&back["files"], &back["taken"], &back["lost"]), (&json!(1), &json!(1), &json!(1)), "{back}");
    assert_eq!(std::fs::read_to_string(room.0.join("home/Music/Two/b.aiff")).unwrap(), "new");
    assert!(room.has("home/Music/One/cover.jpg"));
}

#[test]
fn a_trash_that_cannot_be_read_is_told_and_loses_nothing() {
    let room = Room::new();
    let files = ["One/a.aiff", "One/cover.jpg", "Two/b.aiff", "Two/x.aiff"];
    for file in files {
        room.put(&format!("home/Music/{file}"));
    }
    let bin = room.0.join("trash");
    let set = |mode: u32| std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(mode)).unwrap();
    let mut all = Removals::open(Some(room.0.join("app")), true);
    let songs = ["home/Music/One/a.aiff", "home/Music/Two/b.aiff"];
    let step = ok(&mut all, json!({"do": "songs", "songs": songs.iter().enumerate().map(|(n, p)| gone(&n.to_string(), &room.at(p))).collect::<Vec<_>>(), "disk": room.plan(&songs, &[])}));
    let end = loop {
        let next = ok(&mut all, json!({"do": "next", "step": step, "ground": room.ground()}));
        let Some(path) = next["path"].as_str() else { break next["end"].clone() };
        set(0o700);
        let to = room.trash(path);
        set(0);
        ok(&mut all, json!({"do": "moved", "step": step, "path": path, "to": to}));
    };
    assert_eq!(end, json!({"files": 2, "folders": 1, "kept": 0}));
    let mut again = Removals::open(Some(room.0.join("app")), true);
    let kept = std::fs::read(room.0.join("app").join(FILE)).unwrap();
    let back = ok(&mut again, json!({"do": "undo"}));
    assert_eq!((&back["files"], &back["lost"], &back["refused"]), (&json!(0), &json!(0), &json!(2)), "{back}");
    assert!(!room.has("home/Music/One") && room.has("home/Music/Two/x.aiff"));
    set(0o700);
    std::fs::write(room.0.join("app").join(FILE), kept).unwrap();
    let mut third = Removals::open(Some(room.0.join("app")), true);
    let back = ok(&mut third, json!({"do": "undo"}));
    assert_eq!((&back["files"], &back["refused"]), (&json!(2), &json!(0)), "{back}");
    assert!(files.iter().all(|file| room.has(&format!("home/Music/{file}"))));
}

#[test]
fn entries_are_found_again() {
    let list = |text: &str| text.split_whitespace().map(String::from).collect::<Vec<_>>();
    let start = list("a b c b d b");
    for (cut, now, want) in [
        (vec![1], "a b c b d b", Some(vec![1])), (vec![3], "a b c b d b", Some(vec![3])), (vec![1, 5], "a b c b d b", Some(vec![1, 5])),
        (vec![2], "c a b b d b", Some(vec![0])), (vec![2], "a b b d", None), (vec![2], "a c b c b", Some(vec![3])), (vec![2], "x b c b d b", Some(vec![2])),
        (vec![3], "a b c b d b e", Some(vec![3])), (vec![3], "z a b c b d b", Some(vec![4])), (vec![3], "a b d b c", None), (vec![3], "c b d a b b", Some(vec![1])),
        (vec![3], "c b d x c b d", None), (vec![0], "b c b d b", None), (vec![0, 1], "e a b c b d b", Some(vec![1, 2])),
    ] {
        let mut all = Removals::open(None, false);
        ok(&mut all, json!({"do": "cut", "list": "7", "spots": cut, "ids": start}));
        let found = ok(&mut all, json!({"do": "place", "lists": {"7": list(now)}, "fresh": true}));
        assert_eq!(found["spots"], want.map_or_else(|| json!({}), |want| json!({"7": want})), "{cut:?} {now}");
        assert_eq!(ok(&mut all, json!({"do": "place", "lists": {"7": list(now)}, "fresh": true}))["spots"], found["spots"]);
    }
}

#[test]
fn entries_come_back_and_survive_a_restart() {
    let room = Room::new();
    let ids = ["a", "b", "a", "c"];
    let mut all = Removals::open(Some(room.0.clone()), true);
    ok(&mut all, json!({"do": "cut", "list": "7", "spots": [2], "ids": ids}));
    ok(&mut all, json!({"do": "cut", "list": "7", "spots": [0, 2, 9], "ids": ids}));
    let mut again = Removals::open(Some(room.0.clone()), true);
    let place = json!({"do": "place", "lists": {"7": ids}});
    assert_eq!(ok(&mut again, place.clone())["spots"], json!({"7": [0, 2]}));
    let plan = ok(&mut again, json!({"do": "plan", "songs": true, "cuts": true, "lists": {"7": ids}}));
    assert_eq!(plan, json!({"version": 1, "songs": [], "lists": [{"id": "7", "was": ids, "drop": [0, 2]}]}));
    assert_eq!(ok(&mut again, json!({"do": "undo"}))["spots"], json!({"7": [0]}));
    assert_eq!(ok(&mut again, place.clone())["spots"], json!({"7": [2]}));
    assert_eq!(ok(&mut again, json!({"do": "undo"}))["spots"], json!({"7": [2]}));
    assert_eq!(ok(&mut again, place)["spots"], json!({}));
    assert!(ask(&mut again, json!({"do": "cut", "list": "7", "spots": [8], "ids": ids})).get("error").is_some());
    assert_eq!(std::fs::metadata(room.0.join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_publish_settles_and_a_restore_brings_back() {
    let mut all = Removals::open(None, false);
    let known = json!({"1": "u1", "2": "u2"});
    let step = ok(&mut all, json!({"do": "songs", "songs": [gone("1", "/a"), gone("2", "/b")]}));
    ok(&mut all, json!({"do": "cut", "list": "7", "spots": [0], "ids": ["x", "y"]}));
    let place = |fresh: bool, known: &Value, ids: &[&str]| json!({"do": "place", "known": known, "lists": {"7": ids}, "fresh": fresh});
    assert_eq!(ok(&mut all, json!({"do": "plan", "songs": true, "cuts": false, "known": known, "lists": {"7": ["x", "y"]}})),
               json!({"version": 1, "songs": [{"id": "1", "uuid": "u1"}, {"id": "2", "uuid": "u2"}], "lists": []}));
    ok(&mut all, json!({"do": "sent", "songs": ["1", "2"], "lists": ["7"]}));
    assert!(ask(&mut all, json!({"do": "undo", "step": step})).get("error").is_some());
    assert_eq!(ok(&mut all, json!({"do": "undo"}))["done"], json!(false));
    let hidden = ok(&mut all, place(false, &known, &["x", "y"]));
    assert_eq!((hidden["songs"].as_array().unwrap().len(), &hidden["spots"]), (2, &json!({"7": [0]})));
    let after = ok(&mut all, place(true, &json!({}), &["y"]));
    assert_eq!((&after["songs"], &after["spots"]), (&json!([]), &json!({})));
    ok(&mut all, json!({"do": "restored"}));
    let again = ok(&mut all, place(true, &known, &["x", "y"]));
    assert_eq!((again["songs"].as_array().unwrap().len(), &again["spots"]), (2, &json!({"7": [0]})));
    assert_eq!(ok(&mut all, json!({"do": "undo", "step": step}))["songs"], json!(["1", "2"]));
    let other = ok(&mut all, place(true, &json!({"1": "different"}), &["x", "y"]));
    assert_eq!(other["songs"], json!([]));
}

#[test]
fn own_lists_are_remembered_for_undo() {
    let room = Room::new();
    let mut all = Removals::open(Some(room.0.clone()), true);
    ok(&mut all, json!({"do": "own", "list": "mine", "items": [[1, "b"], [4, "b"]]}));
    let mut all = Removals::open(Some(room.0.clone()), true);
    assert_eq!(ok(&mut all, json!({"do": "undo", "own": ["other"]}))["done"], json!(false));
    assert_eq!(ok(&mut all, json!({"do": "undo", "own": ["mine"]}))["own"], json!({"list": "mine", "items": [[1, "b"], [4, "b"]]}));
}

#[test]
fn a_damaged_or_newer_file_is_kept() {
    for (n, bytes) in ["{\"version\":1,\"songs\":[", "", "[]", "{\"version\":1,\"songs\":3}"].iter().enumerate() {
        let room = Room::new();
        std::fs::write(room.0.join(FILE), bytes).unwrap();
        let mut all = Removals::open(Some(room.0.clone()), true);
        assert!(ok(&mut all, json!({"do": "state"}))["note"].as_str().unwrap().contains("damaged"), "{n}");
        ok(&mut all, json!({"do": "songs", "songs": [gone("1", "/a")]}));
        let kept: Vec<String> = std::fs::read_dir(&room.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("removed.damaged-")).collect();
        assert!(kept.len() == 1 && std::fs::read_to_string(room.0.join(&kept[0])).unwrap() == *bytes);
        assert_eq!(ok(&mut Removals::open(Some(room.0.clone()), true), json!({"do": "state"}))["songs"], json!(["1"]));
    }
    let room = Room::new();
    let newer = "{\"version\":2,\"songs\":[],\"cuts\":[],\"steps\":[]}";
    std::fs::write(room.0.join(FILE), newer).unwrap();
    let mut all = Removals::open(Some(room.0.clone()), true);
    assert!(ask(&mut all, json!({"do": "songs", "songs": [gone("1", "/a")]})).get("error").is_some());
    assert_eq!(std::fs::read_to_string(room.0.join(FILE)).unwrap(), newer);
}

#[test]
fn two_copies_of_the_app_keep_each_others_removals() {
    let room = Room::new();
    let (mut a, mut b) = (Removals::open(Some(room.0.clone()), true), Removals::open(Some(room.0.clone()), true));
    ok(&mut a, json!({"do": "songs", "songs": [gone("1", "/a")]}));
    ok(&mut b, json!({"do": "songs", "songs": [gone("2", "/b")]}));
    assert_eq!(ok(&mut a, json!({"do": "state"}))["songs"], json!(["1", "2"]));
    assert!(ask(&mut a, json!({"do": "songs", "songs": [gone("2", "/b")]})).get("error").is_some());
}

#[test]
fn a_big_collection_is_planned_quickly() {
    let room = Room::new();
    let others: Vec<String> = (0..12_500).map(|n| room.at(&format!("home/Music/Album {}/{n}.aiff", n / 10))).collect();
    for n in 0..200 {
        room.put(&format!("home/Music/Mine {n}/song.aiff"));
    }
    let songs: Vec<String> = (0..200).map(|n| room.at(&format!("home/Music/Mine {n}/song.aiff"))).collect();
    let start = std::time::Instant::now();
    let plan = plan(&super::disk::Ask { songs, others, ground: room.ground(), ..Default::default() });
    println!("200 of 12700 songs planned in {:?}", start.elapsed());
    assert_eq!((plan.files.len(), plan.folders.len()), (200, 200));
}

#[test]
fn an_unpublished_removal_can_be_taken_back_by_adding_the_file_again() {
    let folder = std::env::temp_dir().join(format!("nu-removal-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut all = Removals::open(Some(folder.clone()), true);
    let mut ask = |request: Value| -> Value { serde_json::from_slice::<Value>(all.ask(&serde_json::to_vec(&request).unwrap())).unwrap()["ok"].clone() };
    let step = ask(json!({"do": "songs", "songs": [{"id": "1", "uuid": "a", "path": "/a"}, {"id": "2", "uuid": "b", "path": "/b"}]}));
    assert_eq!(ask(json!({"do": "last"})), step);
    assert_eq!(ask(json!({"do": "state"}))["kept"], json!(["1", "2"]));
    ask(json!({"do": "back", "ids": ["1"]}));
    assert_eq!(ask(json!({"do": "state"}))["songs"], json!(["2"]));
    assert_eq!(ask(json!({"do": "undo"}))["songs"], json!(["2"]));
    assert_eq!(ask(json!({"do": "last"})), json!(0));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn undo_leaves_reused_trash_names_alone() {
    let room = Room::new();
    let song = "home/Music/a.aiff";
    room.put(song);
    let mut all = Removals::open(Some(room.0.join("app")), true);
    delete(&room, &mut all, &[song], |_| false);
    let bin = room.0.join("trash/0 a.aiff");
    std::fs::rename(&bin, room.0.join("elsewhere")).unwrap();
    std::fs::write(&bin, vec![0; song.len()]).unwrap();
    let back = ok(&mut all, json!({"do": "undo"}));
    assert_eq!(back["lost"], 1);
    assert!(bin.exists() && !room.has(song));
}

#[test]
fn finishing_trash_keeps_another_copys_changes() {
    let room = Room::new();
    let mut a = Removals::open(Some(room.0.join("app")), true);
    let mut b = Removals::open(Some(room.0.join("app")), true);
    let path = room.put("home/Music/a.aiff");
    let step = ok(&mut a, json!({"do": "songs", "songs": [gone("1", &path)], "disk": room.plan(&[&path], &[])}));
    let to = room.trash(&path);
    ok(&mut a, json!({"do": "moved", "step": step, "path": path, "to": to}));
    ok(&mut b, json!({"do": "songs", "songs": [gone("2", "b")]}));
    run(&room, &mut a, &step, |_| false);
    let mut again = Removals::open(Some(room.0.join("app")), true);
    assert_eq!(ok(&mut again, json!({"do": "state"}))["songs"], json!(["1", "2"]));
    assert_eq!(ok(&mut again, json!({"do": "undo", "step": step}))["files"], 1);
}

#[test]
fn removals_of_several_publishes_wait_again() {
    let room = crate::turns::tests::Room::new("removal");
    let mut all = Removals::open(Some(room.0.clone()), true);
    let place = |fresh: bool, known: Value, ids: &[&str]| json!({"do": "place", "known": known, "lists": {"7": ids}, "fresh": fresh});
    let publish = |all: &mut Removals, now: i64, songs: Value, left: Value, ids: &[&str]| {
        let turn = crate::turns::tests::begin(&room.0, now);
        ok(all, json!({"do": "sent", "songs": songs, "lists": ["7"], "turn": turn}));
        ok(all, place(true, left, ids));
    };
    let first = ["a", "b", "a", "c", "a", "d"];
    ok(&mut all, json!({"do": "songs", "songs": [gone("1", "/a")]}));
    ok(&mut all, json!({"do": "cut", "list": "7", "spots": [1, 2], "ids": first}));
    publish(&mut all, 10, json!(["1"]), json!({"2": "u2"}), &["a", "c", "a", "d"]);
    ok(&mut all, json!({"do": "songs", "songs": [gone("2", "/b")]}));
    ok(&mut all, json!({"do": "cut", "list": "7", "spots": [2], "ids": ["a", "c", "a", "d"]}));
    publish(&mut all, 20, json!(["2"]), json!({}), &["a", "c", "d"]);
    ok(&mut all, json!({"do": "cut", "list": "7", "spots": [1], "ids": ["a", "c", "d"]}));
    let both = json!({"1": "u1", "2": "u2"});
    let ways = crate::turns::tests::back(&room.0, 5, 30);
    ok(&mut all, ways.clone());
    ok(&mut all, ways);
    ok(&mut all, place(false, both.clone(), &first));
    let mut all = Removals::open(Some(room.0.clone()), true);
    let now = ok(&mut all, place(true, both.clone(), &first));
    assert_eq!((now["songs"].as_array().unwrap().len(), &now["spots"]), (2, &json!({"7": [1, 2, 3, 4]})));
    ok(&mut all, crate::turns::tests::back(&room.0, 15, 40));
    let now = ok(&mut all, place(true, json!({"2": "u2"}), &["a", "c", "a", "d"]));
    assert_eq!((&now["songs"], &now["spots"]), (&json!(["2"]), &json!({"7": [1, 2]})));
    ok(&mut all, crate::turns::tests::back(&room.0, 29, 50));
    let now = ok(&mut all, place(true, json!({}), &["a", "c", "d"]));
    assert_eq!((&now["songs"], &now["spots"]), (&json!([]), &json!({"7": [1]})));
}
