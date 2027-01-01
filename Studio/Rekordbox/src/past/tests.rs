use super::*;
use crate::area::put;
use crate::guard;
use std::collections::BTreeMap;
use std::process::{Command, Stdio};

const NOBODY: &str = "nobody-is-called-this";
const SONGS: usize = 6;
static NEXT: AtomicUsize = AtomicUsize::new(0);

struct World {
    root: PathBuf,
}

struct Out {
    code: i32,
    events: Vec<Value>,
    told: String,
}

impl Out {
    fn last(&self) -> &Value {
        self.events.last().unwrap_or(&Value::Null)
    }
    fn reason(&self) -> &str {
        self.last().text("reason")
    }
    fn is(&self, event: &str) -> bool {
        self.last().text("event") == event
    }
}

type Files = BTreeMap<String, String>;

fn walk(root: &Path, at: &Path, out: &mut Files) {
    for item in fs::read_dir(at).into_iter().flatten().flatten() {
        let path = item.path();
        if path.is_dir() {
            walk(root, &path, out);
        } else if !path.ends_with("master.db-shm") {
            let data = fs::read(&path).unwrap();
            if !(data.is_empty() && path.ends_with("master.db-wal")) {
                out.insert(path.strip_prefix(root).unwrap().to_string_lossy().into_owned(), hash::md5(&data));
            }
        }
    }
}

fn part(tag: &[u8; 4], head: &[u8], body: &[u8]) -> Vec<u8> {
    let size = |n: usize| (n as u32).to_be_bytes();
    [&tag[..], &size(12 + head.len()), &size(12 + head.len() + body.len()), head, body].concat()
}

fn anlz(seed: u8) -> Vec<u8> {
    let grid = part(b"PQTZ", &[&[0u8; 8][..], &1u32.to_be_bytes()].concat(), &[0, 1, 46, 224, 0, 0, 0, seed]);
    let body = [grid, part(b"PWAV", &[0; 8], &[seed; 40])].concat();
    [&b"PMAI"[..], &28u32.to_be_bytes(), &((28 + body.len()) as u32).to_be_bytes(), &[0; 16], &body].concat()
}

fn place(song: usize, end: &str) -> String {
    format!("/PIONEER/USBANLZ/P00{song}/0000000{song}/ANLZ0000.{end}")
}

impl World {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("nu-past-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&root);
        for name in ["lib", "backups", "room"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let world = World { root: root.canonicalize().unwrap() };
        world.fill();
        world
    }

    fn lib(&self) -> PathBuf {
        self.root.join("lib")
    }

    fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    fn fill(&self) {
        let con = db::create(&self.lib().join("master.db"), [7; 16]);
        for item in layout::KNOWN.iter().chain(layout::READ) {
            let cols: Vec<String> = layout::all(item).iter().enumerate().map(|(n, col)| match *col {
                "ID" | "registry_id" | "DBID" if n == 0 => format!("{col} varchar(255) primary key"),
                "rb_local_deleted" => format!("{col} integer default 0"),
                _ => col.to_string(),
            }).collect();
            con.execute_batch(&format!("create table {} ({})", item.0, cols.join(","))).unwrap();
        }
        let at = "2026-05-01 12:00:00.000 +00:00";
        let run = |sql: String| con.execute_batch(&sql).unwrap();
        run(format!("insert into agentRegistry (registry_id, int_1, created_at, updated_at) values ('localUpdateCount', 100, '{at}', '{at}')"));
        run(format!("insert into djmdProperty (DBID, DBVersion, created_at, updated_at) values ('1700000001', '6000', '{at}', '{at}')"));
        for n in 0..SONGS {
            run(format!(
                "insert into djmdContent (ID, UUID, Title, FolderPath, FileNameL, BPM, Length, AnalysisDataPath, AnalysisUpdated, rb_local_usn, created_at, updated_at) values ('{}', 'uuid-{n}', 'Song {n}', '/Volumes/Made Up/{n}.aiff', '{n}.aiff', 12000, 200, '{}', '1', {n}, '{at}', '{at}')",
                1000 + n, place(n, "DAT")
            ));
            for end in ["DAT", "EXT"] {
                let data = anlz(n as u8 + if end == "EXT" { 100 } else { 0 });
                let path = self.lib().join(format!("share{}", place(n, end)));
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, &data).unwrap();
                run(format!("insert into contentFile (ID, UUID, ContentID, Path, Hash, Size, created_at, updated_at) values ('f{n}{end}', 'f{n}{end}', '{}', '{}', '{}', {}, '{at}', '{at}')", 1000 + n, place(n, end), hash::md5(&data), data.len()));
            }
        }
        for (id, kind) in [("1", 1), ("2", 0), ("3", 4)] {
            run(format!("insert into djmdPlaylist (ID, UUID, Seq, Name, Attribute, ParentID, created_at, updated_at) values ('{id}', 'list-{id}', {id}, 'List {id}', {kind}, 'root', '{at}', '{at}')"));
        }
        run("pragma wal_checkpoint(truncate)".into());
        drop(con);
        for tail in ["wal", "shm"] {
            let _ = fs::remove_file(self.lib().join(format!("master.db-{tail}")));
        }
        self.tree("first");
    }

    fn tree(&self, word: &str) {
        fs::write(self.lib().join(FILES[2]), format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n<MASTER_PLAYLIST Version=\"3.0.0\"><PLAYLISTS/><!--{word}--></MASTER_PLAYLIST>\n")).unwrap();
    }

    fn job(&self, job: Value) -> Command {
        let mut job = job;
        job["library"] = self.lib().to_string_lossy().into();
        job["backups"] = self.backups().to_string_lossy().into();
        let mut command = Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "past::tests::child", "--nocapture", "--test-threads=1"]);
        command.env("NU_JOB", job.to_string()).env("NU_ROOM", self.root.join("room")).env("NU_REKORDBOX", NOBODY).env("HOME", self.root.join("room")).env_remove("NU_FAULT");
        command
    }

    fn run(&self, job: Value, fault: &str) -> Out {
        let mut command = self.job(job);
        if !fault.is_empty() {
            command.env("NU_FAULT", fault);
        }
        let out = command.output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let events = text.lines().filter_map(|line| serde_json::from_str(&line[line.find("{\"event\"")?..]).ok()).collect();
        Out { code: out.status.code().unwrap_or(-9), events, told: String::from_utf8_lossy(&out.stderr).into_owned() }
    }

    fn restore(&self, name: &str) -> Out {
        self.run(json!({"do": "restore", "name": name}), "")
    }

    fn list(&self) -> Vec<Value> {
        let out = self.run(json!({"do": "list"}), "");
        assert!(out.is("backups"), "{:?} {}", out.events, out.told);
        out.last().list("list").to_vec()
    }

    fn sql(&self, sql: &str) {
        let con = db::open(&self.lib().join("master.db")).unwrap();
        con.execute_batch(sql).unwrap();
    }

    fn one(&self, sql: &str) -> String {
        db::one(&db::look(&self.lib().join("master.db")).unwrap(), sql, &[]).unwrap().text()
    }

    fn turn(&self) {
        self.sql("update agentRegistry set int_1=int_1+1, updated_at=strftime('%Y-%m-%d %H:%M:%f') where registry_id='localUpdateCount'");
    }

    fn publish(&self, song: usize, title: &str, first: Option<u32>) -> String {
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let old = self.one(&format!("select Title from djmdContent where ID='{}'", 1000 + song));
        let mut write = json!({"title": [old, title]});
        if let Some(first) = first {
            let bpm: u32 = self.one(&format!("select BPM from djmdContent where ID='{}'", 1000 + song)).parse().unwrap();
            write["bpm"] = json!([bpm, 12000 + first]);
            write["beats"] = (0..20).map(|n| json!([n % 4 + 1, first + n * 500])).collect::<Vec<_>>().into();
        }
        let plan = json!({"schema": 1, "blocked": [], "lists": [], "tracks": [{"id": (1000 + song).to_string(), "uuid": format!("uuid-{song}"), "path": format!("/Volumes/Made Up/{song}.aiff"),
            "anlz": self.lib().join(format!("share{}", place(song, "DAT"))).to_string_lossy(), "groups": ["title"], "careful": null, "write": write}]});
        let file = self.root.join("plan.json");
        fs::write(&file, plan.to_string()).unwrap();
        let out = self.run(json!({"do": "publish", "plan": file.to_string_lossy()}), "");
        assert!(out.is("done") && out.last().number("tracks") == Some(1), "{:?} {}", out.events, out.told);
        Path::new(out.last().text("backup")).file_name().unwrap().to_string_lossy().into_owned()
    }

    fn files(&self) -> Files {
        let mut out = Files::new();
        walk(&self.lib(), &self.lib(), &mut out);
        out
    }

    fn held(&self) -> Files {
        let mut out = Files::new();
        walk(&self.backups(), &self.backups(), &mut out);
        out.retain(|name, _| !name.starts_with(".publish.lock"));
        out
    }

    fn names(&self, tag: &str) -> Vec<String> {
        backup::named(&self.backups()).into_iter().filter(|item| item.1 == tag).map(|item| item.0).collect()
    }

    fn note(&self) -> Value {
        read(&self.backups(), RESTORED)
    }

    fn clean(&self) -> bool {
        let left = |files: &Files| files.keys().any(|name| name.ends_with(".nu"));
        !left(&self.files()) && !left(&self.held()) && !self.backups().join(PENDING).exists() && fs::read_dir(self.root.join("room")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with("nu-publish-"))
    }

    fn twin(&self) -> World {
        let root = std::env::temp_dir().join(format!("nu-past-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&root);
        assert!(Command::new("/bin/cp").arg("-cRp").arg(&self.root).arg(&root).status().unwrap().success());
        World { root: root.canonicalize().unwrap() }
    }

    fn again(&self, start: &World) {
        for name in ["lib", "backups", "room"] {
            let _ = fs::remove_dir_all(self.root.join(name));
            assert!(Command::new("/bin/cp").arg("-cRp").arg(start.root.join(name)).arg(self.root.join(name)).status().unwrap().success());
        }
        for (_, _, path) in backup::named(&self.backups()) {
            if let Some(mut all) = backup::manifest(&path) {
                all["rb_dir"] = self.lib().to_string_lossy().into();
                fs::write(path.join("manifest.json"), all.to_string()).unwrap();
            }
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn child() {
    let Ok(job) = std::env::var("NU_JOB") else { return };
    let job: Value = serde_json::from_str(&job).unwrap();
    let (library, backups) = (PathBuf::from(job.text("library")), PathBuf::from(job.text("backups")));
    let done = match job.text("do") {
        "restore" => restore(job.text("name"), &library, Some(&backups)),
        "list" => list(&library, Some(&backups)),
        "publish" => crate::tracks::write(Path::new(job.text("plan")), &library, Some(&backups)),
        "undo" => crate::tracks::restore(&library, Some(&backups)),
        "sleep" => {
            println!("{{\"event\": \"asleep\"}}");
            std::thread::sleep(std::time::Duration::from_secs(60));
            Ok(())
        }
        _ => unreachable!(),
    };
    std::process::exit(guard::finish(done))
}

fn differ(a: &Files, b: &Files) -> Vec<String> {
    a.keys().chain(b.keys()).filter(|name| a.get(*name) != b.get(*name)).cloned().collect::<HashSet<_>>().into_iter().collect()
}

#[test]
fn going_back_over_several_publishes_and_forward_again() {
    let world = World::new();
    let start = world.files();
    let one = world.publish(0, "One", Some(10));
    let first = world.files();
    let two = world.publish(1, "Two", Some(20));
    let second = world.files();
    let three = world.publish(0, "Three", Some(30));
    world.sql("update djmdContent set Rating=5 where ID='1002'");
    world.turn();
    world.tree("changed in Rekordbox");
    let third = world.files();

    let rows = world.list();
    assert_eq!(rows.iter().map(|row| row.text("name")).collect::<Vec<_>>(), [&three, &two, &one]);
    assert!(rows.iter().all(|row| row["state"] == "ready" && row["reason"] == "Before publishing" && row["current"] == false && row["tracks"] == SONGS && row["lists"] == 2 && row["wrote"]["tracks"] == 1), "{rows:?}");

    let out = world.restore(&two);
    assert!(out.code == 0 && out.is("back") && out.last()["lost"] == 0, "{:?} {}", out.events, out.told);
    assert_eq!(differ(&world.files(), &first), Vec::<String>::new());
    assert!(world.clean() && !world.backups().join(LAST).exists());
    let kept = out.last().text("kept").to_owned();
    let note = world.note();
    assert!(note.list("notes").len() == 1 && note["notes"][0]["to"] == two.as_str() && note["notes"][0]["kept"] == kept.as_str());
    let (since, at) = (note["notes"][0]["since"].as_f64().unwrap(), note["notes"][0]["at"].as_f64().unwrap());
    assert!(since < at && at - since < 600.0);

    let rows = world.list();
    assert_eq!(note["notes"][0]["last"], three.as_str());
    assert_eq!(rows[0].text("name"), kept);
    assert_eq!((rows[0].text("reason"), rows[0].text("state")), ("Before restoring a backup", "ready"));
    assert_eq!(rows.iter().filter(|row| row["current"] == true).map(|row| row.text("name")).collect::<Vec<_>>(), [&two]);
    assert_eq!(world.restore(&two).reason(), SAME);

    let out = world.restore(&one);
    assert!(out.is("back"), "{:?}", out.events);
    assert_eq!(differ(&world.files(), &start), Vec::<String>::new());
    assert_eq!(world.note().list("notes").iter().map(|note| note.text("last")).collect::<Vec<_>>(), [three.as_str(), ""]);

    let out = world.restore(&three);
    assert!(out.is("back"), "{:?}", out.events);
    assert_eq!(differ(&world.files(), &second), Vec::<String>::new());

    let out = world.restore(&kept);
    assert!(out.is("back"), "{:?}", out.events);
    assert_eq!(differ(&world.files(), &third), Vec::<String>::new());
    assert!(world.clean());

    let four = world.publish(3, "Four", Some(40));
    assert!(world.restore(&kept).is("back"));
    assert_eq!(world.note().list("notes").last().unwrap()["last"], four.as_str());
    assert_eq!(world.restore(&world.names(TAG).pop().unwrap()).last()["event"], "back");
    assert_eq!(world.restore(&four).last()["event"], "back");
    assert_eq!(differ(&world.files(), &third), Vec::<String>::new());
}

#[test]
fn a_library_with_an_open_log_goes_back_too() {
    let world = World::new();
    let one = world.publish(0, "One", None);
    let con = db::open(&world.lib().join("master.db")).unwrap();
    con.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
    con.execute_batch("update djmdContent set Rating=3; update agentRegistry set int_1=int_1+6, updated_at='x' where registry_id='localUpdateCount'").unwrap();
    drop(con);
    assert!(world.files().contains_key("master.db-wal"));
    let before = world.files();
    let out = world.restore(&one);
    assert!(out.is("back"), "{:?}", out.events);
    assert!(!world.files().contains_key("master.db-wal"));
    assert_eq!((world.one("select Title from djmdContent where ID='1000'"), world.one("select count(*) from djmdContent where Rating=3")), ("Song 0".into(), "0".into()));
    let kept = out.last().text("kept").to_owned();
    let rows = world.list();
    assert!(rows[0]["name"] == kept.as_str() && rows[0]["state"] == "ready" && rows[0]["tracks"] == SONGS, "{:?}", rows[0]);
    assert!(world.restore(&kept).is("back"));
    assert_eq!(differ(&world.files(), &before), Vec::<String>::new());
    assert_eq!(world.one("select count(*) from djmdContent where Rating=3"), SONGS.to_string());
    let rows = world.list();
    assert_eq!(rows.iter().filter(|row| row["current"] == true).map(|row| row.text("name")).collect::<Vec<_>>(), [&kept]);
}

fn copy(world: &World, from: &str, stamp: &str, tag: &str) -> PathBuf {
    let to = world.backups().join(format!("{stamp}-{tag}"));
    assert!(Command::new("/bin/cp").arg("-cRp").arg(world.backups().join(from)).arg(&to).status().unwrap().success());
    let _ = fs::remove_file(to.join("receipt.json"));
    let mut all = backup::manifest(&to).unwrap();
    all["created"] = format!("{}-{}-{}T{}:{}:{}", &stamp[..4], &stamp[4..6], &stamp[6..8], &stamp[9..11], &stamp[11..13], &stamp[13..15]).into();
    fs::write(to.join("manifest.json"), all.to_string()).unwrap();
    to
}

fn retold(folder: &Path, change: impl FnOnce(&mut Value)) {
    let mut all = backup::manifest(folder).unwrap();
    change(&mut all);
    fs::write(folder.join("manifest.json"), all.to_string()).unwrap();
}

fn rewritten(folder: &Path, sql: &str) {
    let con = db::open(&folder.join("master.db")).unwrap();
    con.execute_batch(sql).unwrap();
    con.execute_batch("pragma wal_checkpoint(truncate)").unwrap();
    drop(con);
    let sum = hash::sha256_file(&folder.join("master.db")).unwrap();
    retold(folder, |all| all["files"]["master.db"] = sum.into());
}

#[test]
fn what_cannot_go_back_is_refused_and_changes_nothing() {
    let world = World::new();
    let one = world.publish(0, "One", Some(10));
    world.publish(1, "Two", None);
    let made = |n: usize, tag: &str| copy(&world, &one, &format!("20260601-12000{n}"), tag);

    let thinned = made(0, "before-old-tool");
    fs::remove_file(thinned.join("master.db")).unwrap();
    retold(&thinned, |all| all["thinned"] = "2026-07-01T12:00:00".into());
    let short = made(1, "publish");
    fs::remove_dir_all(short.join("files")).unwrap();
    let changed = made(2, "publish");
    let mut data = fs::read(changed.join("master.db")).unwrap();
    data[9000] ^= 1;
    fs::write(changed.join("master.db"), data).unwrap();
    let swapped = made(3, "publish");
    let file = swapped.join("files/share").join(&place(0, "DAT")[1..]);
    fs::write(&file, b"else").unwrap();
    let torn = made(4, "publish");
    fs::write(torn.join("manifest.json"), b"{").unwrap();
    let other = made(5, "publish");
    retold(&other, |all| all["rb_dir"] = "/Volumes/Made Up/Library".into());
    let owner = made(6, "publish");
    rewritten(&owner, "update djmdProperty set DBID='1700000002'");
    let newer = made(7, "publish");
    rewritten(&newer, "update djmdProperty set DBVersion='7000'");
    let older = made(8, "publish");
    rewritten(&older, "update djmdProperty set DBVersion='5000'");
    let column = made(9, "publish");
    rewritten(&column, "alter table djmdContent add column Mystery text");
    rewritten(&copy(&world, &one, "20260601-120011", "publish"), "insert into agentRegistry (registry_id, int_1) values ('lastUpdateCount', 44)");
    let outside = copy(&world, &one, "20260601-120010", "publish");
    retold(&outside, |all| {
        let sum = all["extra"].as_object().unwrap().values().next().unwrap().clone();
        all["extra"] = json!({"share/../../escape": sum});
    });

    let (files, held) = (world.files(), world.held());
    let cases = [
        ("20260101-000000-publish", LOST), ("", LOST), ("..", LOST), ("../lib", LOST), ("/etc", LOST), (".publish.lock", LOST),
        ("20260601-120000-before-old-tool", PART), ("20260601-120001-publish", PART), ("20260601-120002-publish", HURT), ("20260601-120003-publish", HURT), ("20260601-120004-publish", HURT),
        ("20260601-120005-publish", OTHER), ("20260601-120006-publish", OTHER), ("20260601-120007-publish", NEWER), ("20260601-120008-publish", OLDER), ("20260601-120009-publish", NEWER),
        ("20260601-120010-publish", PART), ("20260601-120011-publish", SYNCED),
    ];
    for (name, why) in cases {
        let out = world.restore(name);
        assert_eq!((out.code, out.reason()), (2, why), "{name}");
        assert!(differ(&world.files(), &files).is_empty() && differ(&world.held(), &held).is_empty() && world.clean(), "{name}");
    }

    let states: BTreeMap<String, String> = world.list().iter().map(|row| (row.text("name").into(), row.text("state").into())).collect();
    let state = |name: &str| states.get(name).map(String::as_str);
    assert_eq!(state("20260601-120000-before-old-tool"), Some("thinned"));
    assert_eq!(state("20260601-120001-publish"), Some("incomplete"));
    assert_eq!((state("20260601-120004-publish"), state("20260601-120005-publish"), state("20260601-120006-publish")), (None, None, None));
    assert_eq!((state("20260601-120007-publish"), state("20260601-120008-publish")), (Some("newer"), Some("older")));
    assert_eq!((state(&one), state("20260601-120011-publish")), (Some("ready"), Some("synced")));
    assert_eq!(world.list().iter().find(|row| row["state"] == "thinned").unwrap()["reason"], "Before old tool");
}

#[test]
fn the_library_itself_can_be_in_the_way() {
    let world = World::new();
    let one = world.publish(0, "One", Some(10));
    let held = world.held();
    let refused = |world: &World, why: &str| {
        let files = world.files();
        let out = world.restore(&one);
        assert!(out.code == 2 && out.reason() == why, "{:?}", out.events);
        assert!(differ(&world.files(), &files).is_empty() && differ(&world.held(), &held).is_empty() && world.clean());
    };
    let kept = world.files();
    let bytes = fs::read(world.lib().join("master.db")).unwrap();
    let back = || fs::write(world.lib().join("master.db"), &bytes).unwrap();

    world.sql("insert into agentRegistry (registry_id, int_1) values ('lastUpdateCount', 44)");
    refused(&world, CLOUD);
    assert_eq!(world.run(json!({"do": "list"}), "").last()["cloud"], true);
    world.sql("update agentRegistry set int_1=0 where registry_id='lastUpdateCount'");
    assert_eq!(world.run(json!({"do": "list"}), "").last()["cloud"], false);
    back();
    world.sql("alter table djmdContent add column Mystery text");
    refused(&world, GROWN);
    back();
    world.sql("update djmdProperty set DBID='1700000002'");
    refused(&world, OTHER);
    back();
    assert_eq!(differ(&world.files(), &kept), Vec::<String>::new());

    let named = |name: &str| {
        let path = world.root.join(name);
        fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
        let mut command = world.job(json!({"do": "sleep"}));
        let mut own = Command::new(&path);
        own.args(command.get_args()).envs(command.get_envs().filter_map(|(k, v)| Some((k, v?)))).stdout(Stdio::piped());
        let mut run = own.spawn().unwrap();
        let mut line = String::new();
        let mut reader = std::io::BufReader::new(run.stdout.take().unwrap());
        while !line.contains("asleep") {
            line.clear();
            assert!(std::io::BufRead::read_line(&mut reader, &mut line).unwrap() > 0);
        }
        command.env("NU_REKORDBOX", name);
        run
    };
    for (name, why) in [("madeupdj", "Quit Rekordbox first, then restore the backup."), ("madeupdjAgent", "A part of Rekordbox still runs in the background. Quit “rekordboxAgent” in Activity Monitor, then restore the backup.")] {
        let mut run = named(name);
        let mut command = world.job(json!({"do": "restore", "name": one}));
        let out = command.env("NU_REKORDBOX", name).output().unwrap();
        run.kill().unwrap();
        run.wait().unwrap();
        assert!(String::from_utf8_lossy(&out.stdout).contains(why), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(differ(&world.files(), &kept).is_empty());
    }

    let lock = fs::File::open(world.lib()).unwrap();
    assert_eq!(unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&lock), libc::LOCK_EX | libc::LOCK_NB) }, 0);
    refused(&world, "Another change to Rekordbox is being written.");
    drop(lock);

    let open = fs::File::open(world.lib().join("master.db")).unwrap();
    let out = world.restore(&one);
    assert!(out.reason().contains("is using the Rekordbox library") || out.reason().contains("Another program is using"), "{:?}", out.events);
    drop(open);
    fs::write(world.lib().join("master.db-journal"), b"left").unwrap();
    refused(&world, "Rekordbox has an unfinished transaction. Open Rekordbox, quit it and try again.");
    fs::remove_file(world.lib().join("master.db-journal")).unwrap();
    assert!(world.restore(&one).is("back"));
}

#[test]
fn a_damaged_library_can_be_put_right() {
    let world = World::new();
    let one = world.publish(0, "One", Some(10));
    let two = world.publish(1, "Two", Some(20));
    let first = {
        let twin = world.twin();
        twin.again(&world);
        assert!(twin.restore(&two).is("back"));
        twin.files()
    };
    let whole = fs::read(world.lib().join("master.db")).unwrap();
    for (name, broken) in [("start", 0..4096), ("middle", 8000..60000), ("tables", 4096..8192), ("rows", 200_000..230_000)] {
        let mut data = whole.clone();
        let end = broken.end.min(data.len());
        data[broken.start.min(end)..end].fill(9);
        fs::write(world.lib().join("master.db"), &data).unwrap();
        let hurt = world.files();
        let out = world.restore(&two);
        assert!(out.is("back"), "{name} {:?}", out.events);
        assert_eq!(differ(&world.files(), &first), Vec::<String>::new(), "{name}");
        let kept = out.last().text("kept").to_owned();
        if name == "start" {
            assert_eq!(world.list().iter().find(|row| row["name"] == kept.as_str()).unwrap()["state"], "damaged");
        }
        let out = world.restore(&kept);
        assert!(out.reason() == HURT, "{name} {:?}", out.events);
        assert_eq!(hurt["master.db"], hash::md5(&data));
    }
    fs::write(world.lib().join("master.db"), b"").unwrap();
    assert!(world.restore(&one).is("back"));
}

#[test]
fn a_change_that_was_cut_off_is_dealt_with_first() {
    let world = World::new();
    let one = world.publish(0, "One", Some(10));
    let two = world.publish(1, "Two", Some(20));
    let start = world.files();
    let plan = json!({"schema": 1, "blocked": [], "lists": [], "tracks": [{"id": "1002", "uuid": "uuid-2", "path": "/Volumes/Made Up/2.aiff", "anlz": "", "groups": ["title"], "careful": null, "write": {"title": ["Song 2", "Cut"]}}]});
    fs::write(world.root.join("plan.json"), plan.to_string()).unwrap();
    let job = json!({"do": "publish", "plan": world.root.join("plan.json").to_string_lossy()});
    let kill = |job: &Value| {
        let out = world.run(job.clone(), "kill:marked>committed");
        assert!(out.code == -9 && world.backups().join(PENDING).is_file(), "{:?}", out.events);
    };
    kill(&job);
    let out = world.restore(&one);
    assert_eq!((out.code, out.reason()), (2, Mended::Write.word()));
    assert_eq!(differ(&world.files(), &start), Vec::<String>::new());
    assert!(world.note().is_null());

    let out = world.run(job.clone(), "kill:proven>put done");
    let cut = Path::new(read(&world.backups(), PENDING).text("backup")).to_path_buf();
    assert!(out.code == -9 && cut.join("receipt.json").is_file(), "{:?}", out.events);
    assert_eq!(world.restore(&one).reason(), Mended::Write.word());
    assert!(cut.join("master.db").is_file() && !cut.join("receipt.json").exists());
    assert_eq!(differ(&world.files(), &start), Vec::<String>::new());

    kill(&job);
    let cut = Path::new(read(&world.backups(), PENDING).text("backup")).to_path_buf();
    fs::remove_file(cut.join("master.db")).unwrap();
    let mut data = fs::read(world.lib().join("master.db")).unwrap();
    data[4096..12000].fill(3);
    fs::write(world.lib().join("master.db"), data).unwrap();
    let _ = fs::remove_file(world.lib().join("master.db-wal"));
    let out = world.restore(&two);
    assert!(out.is("back"), "{:?}", out.events);
    assert_eq!(world.one("select Title from djmdContent where ID='1001'"), "Song 1");
}

fn steps(world: &World, name: &str) -> Vec<String> {
    let out = world.run(json!({"do": "restore", "name": name}), "count");
    assert!(out.is("back"), "{:?} {}", out.events, out.told);
    out.told.lines().filter(|line| line.starts_with(|c: char| c.is_ascii_digit())).filter_map(|line| line.split_once(' ')).map(|(_, name)| name.to_owned()).collect()
}

fn ground() -> (World, World, String, Files, Files) {
    let start = World::new();
    start.publish(0, "One", Some(10));
    let two = start.publish(1, "Two", Some(20));
    start.publish(0, "Three", Some(30));
    let con = db::open(&start.lib().join("master.db")).unwrap();
    con.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true).unwrap();
    con.execute_batch("update djmdContent set Rating=3; update agentRegistry set int_1=int_1+6 where registry_id='localUpdateCount'").unwrap();
    drop(con);
    let _ = fs::remove_file(start.lib().join("master.db-shm"));
    let before = start.files();
    let world = start.twin();
    world.again(&start);
    assert!(world.restore(&two).is("back"));
    let after = world.files();
    assert!(before.contains_key("master.db-wal") && differ(&before, &after).len() > 3);
    world.again(&start);
    (start, world, two, before, after)
}

#[test]
fn a_stop_at_every_step_ends_whole() {
    let (start, world, name, before, after) = ground();
    let steps = steps(&world, &name);
    let mark = steps.iter().position(|step| step == "marked").unwrap() + 1;
    assert!(steps.len() - mark > 15, "{steps:?}");
    let plan = fs::read_to_string(start.root.join("plan.json")).unwrap().replace(&*start.lib().to_string_lossy(), &world.lib().to_string_lossy());
    fs::write(world.root.join("plan.json"), plan).unwrap();
    let (mut touched, mut twice) = (0, 0);
    for n in 1..=steps.len() {
        let at = format!("{n} {}", steps[n - 1]);
        world.again(&start);
        let out = world.run(json!({"do": "restore", "name": name}), &format!("kill:{n}"));
        assert_eq!(out.code, -9, "{at}");
        let left = world.backups().join(PENDING).is_file();
        let now = world.files();
        if !left && n < mark {
            assert!(differ(&now, &before).is_empty(), "{at}");
            let out = world.restore(&name);
            assert!(out.is("back"), "{at} {:?}", out.events);
        } else {
            touched += usize::from(!differ(&now, &before).is_empty());
            if n % 3 == 0 {
                twice += usize::from(world.run(json!({"do": "undo"}), &format!("kill:{}", 2 + n % 17)).code == -9);
            }
            let still = world.backups().join(PENDING).is_file();
            let out = match n % 3 {
                0 => world.run(json!({"do": "undo"}), ""),
                1 => world.restore(&name),
                _ => world.run(json!({"do": "publish", "plan": world.root.join("plan.json").to_string_lossy()}), ""),
            };
            assert!(out.is("back") || out.is("undone") || out.reason() == Mended::Back.word() || !still, "{at} {:?}", out.events);
        }
        assert!(differ(&world.files(), &after).is_empty() || !left && n > mark && n % 3 == 2, "{at} {:?}", differ(&world.files(), &after));
        assert!(world.note().list("notes").iter().any(|note| note.text("to") == name), "{at}");
        assert!(world.clean(), "{at}");
        let kept = world.names(TAG);
        assert!((1..=1 + usize::from(n < mark)).contains(&kept.len()) && world.names("publish").contains(&name), "{at} {kept:?}");
        assert!(kept.iter().all(|kept| backup::whole(&world.backups().join(kept)).is_ok()), "{at}");
    }
    assert!(touched > 5 && twice > 2, "{touched} {twice}");
}

#[test]
fn an_error_at_every_step_leaves_the_library_as_it_was() {
    let (start, world, name, before, after) = ground();
    let steps = steps(&world, &name);
    let last = steps.iter().position(|step| step == "last gone").unwrap() + 1;
    for n in 1..=steps.len() {
        let at = format!("{n} {}", steps[n - 1]);
        world.again(&start);
        let held = world.held();
        let out = world.run(json!({"do": "restore", "name": name}), &format!("error:{n}"));
        let now = world.files();
        if n >= last {
            assert!(out.code == 2 && differ(&now, &after).is_empty(), "{at} {:?}", out.events);
            let out = world.restore(&name);
            assert!(out.is("back") || out.reason() == SAME, "{at} {:?}", out.events);
            assert!(world.clean() && world.note().list("notes").len() == 1, "{at}");
            continue;
        }
        if out.is("back") {
            assert!(differ(&now, &after).is_empty(), "{at}");
            continue;
        }
        assert!(out.code == 1 || out.code == 2, "{at} {:?}", out.events);
        assert!(differ(&now, &before).is_empty(), "{at} {:?} {:?}", out.events, differ(&now, &before));
        assert!(world.clean() && world.note().is_null() && world.backups().join(LAST).is_file(), "{at}");
        let undone = out.reason().ends_with("Your library is as it was before.");
        assert_eq!(world.names(TAG).len(), usize::from(undone), "{at}");
        assert!(undone || differ(&world.held(), &held).is_empty(), "{at}");
    }
}

#[test]
fn a_stop_while_an_error_is_put_right_ends_whole() {
    let (start, world, name, before, after) = ground();
    let steps = steps(&world, &name);
    let first = steps.iter().position(|step| step == "undo moved").unwrap() + 1;
    let mut seen = HashMap::new();
    for n in first + 1..first + 60 {
        world.again(&start);
        let out = world.run(json!({"do": "restore", "name": name}), &format!("error:{first},kill:{n}"));
        if out.code != -9 {
            break;
        }
        let healed = world.run(json!({"do": "undo"}), "");
        assert!(healed.is("undone") || !world.backups().join(PENDING).exists(), "{n} {:?}", healed.events);
        let now = world.files();
        let end = if differ(&now, &before).is_empty() { "as before" } else if differ(&now, &after).is_empty() { "back" } else { panic!("{n} {:?}", differ(&now, &before)) };
        assert_eq!(world.note().is_null(), end == "as before", "{n}");
        assert!(world.clean(), "{n}");
        *seen.entry(end).or_insert(0) += 1;
    }
    assert!(seen.get("as before") > Some(&10), "{seen:?}");
}

#[test]
fn a_full_disk_leaves_the_library_as_it_was() {
    let (start, world, name, before, after) = ground();
    let steps = steps(&world, &name);
    let mut full = 0;
    for n in (1..=steps.len()).filter(|n| steps[n - 1].starts_with("put") || steps[n - 1].starts_with("copy")) {
        world.again(&start);
        let held = world.held();
        let out = world.run(json!({"do": "restore", "name": name}), &format!("full:{n}"));
        let at = format!("{n} {}", steps[n - 1]);
        if out.is("back") {
            assert!(differ(&world.files(), &after).is_empty(), "{at}");
            continue;
        }
        full += 1;
        assert!(out.code == 2 && out.reason().contains("disk is full"), "{at} {:?}", out.events);
        assert!(differ(&world.files(), &before).is_empty() && differ(&world.held(), &held).is_empty() && world.clean(), "{at}");
    }
    assert!(full > 15, "{full}");
}

#[test]
fn neither_the_chosen_nor_the_fresh_backup_is_cleared_away() {
    let world = World::new();
    let one = world.publish(0, "One", Some(10));
    let chosen = copy(&world, &one, "20260301-100000", "before-old-tool");
    copy(&world, &one, "20260301-110000", "before-old-tool");
    let beside = copy(&world, &one, "20260302-100000", "before-old-tool");
    copy(&world, &one, "20260302-110000", "before-old-tool");
    let whole = |path: &Path| path.join("master.db").is_file();
    assert!(world.restore("20260301-100000-before-old-tool").is("back"));
    assert!(whole(&chosen) && !whole(&beside));

    for n in 0..7 {
        std::thread::sleep(std::time::Duration::from_millis(1100));
        world.sql(&format!("update djmdContent set Rating={n}"));
        world.turn();
        let pick = if n == 6 { world.names(TAG)[0].clone() } else { "20260301-100000-before-old-tool".into() };
        let out = world.restore(&pick);
        assert!(out.is("back"), "{n} {:?}", out.events);
        let left = world.names(TAG);
        assert!(left.iter().any(|name| name == out.last().text("kept")) && left.len() <= KEPT + usize::from(n == 6), "{n} {left:?}");
        assert!(world.backups().join(&pick).join("master.db").is_file(), "{n} {left:?}");
    }
    assert_eq!(world.names(TAG).len(), KEPT + 1);
    assert!(world.restore("20260301-110000-before-old-tool").is("back"));
    assert_eq!(world.names(TAG).len(), KEPT);
    assert!(!whole(&chosen) && world.backups().join(&one).join("master.db").is_file());
}

#[test]
fn analysis_files_that_no_backup_holds_are_counted() {
    let world = World::new();
    let one = world.publish(0, "One", None);
    let path = |song: usize, end: &str| world.lib().join(format!("share{}", place(song, end)));
    let set = |song: usize, end: &str, data: &[u8]| {
        fs::write(path(song, end), data).unwrap();
        world.sql(&format!("update contentFile set Hash='{}', Size={} where Path='{}'", hash::md5(data), data.len(), place(song, end)));
    };
    set(2, "DAT", b"analyzed again in Rekordbox");
    set(2, "EXT", b"analyzed again in Rekordbox too");
    world.sql("delete from contentFile where ContentID='1003'; delete from djmdContent where ID='1003'");
    fs::remove_file(path(3, "DAT")).unwrap();
    let held = fs::read(path(4, "DAT")).unwrap();
    world.publish(4, "Four", Some(40));
    world.turn();
    let out = world.restore(&one);
    assert!(out.is("back") && out.last()["lost"] == 2, "{:?}", out.events);
    assert_eq!(fs::read(path(4, "DAT")).unwrap(), held);
    assert_eq!(fs::read(path(2, "DAT")).unwrap(), b"analyzed again in Rekordbox");
    assert_eq!(world.note()["notes"][0]["lost"], 2);
}

#[test]
fn two_hundred_backups_are_listed_quickly() {
    let world = World::new();
    let one = world.publish(0, "One", None);
    for n in 0..199 {
        copy(&world, &one, &format!("202606{:02}-1200{:02}", 1 + n / 50, n % 50), if n % 3 == 0 { "publish" } else { "before-genre-140" });
    }
    let start = std::time::Instant::now();
    let rows = world.list();
    let spent = start.elapsed().as_secs_f64();
    println!("200 backups in {spent:.2} s");
    assert!(rows.len() == 200 && rows.iter().all(|row| row["state"] == "ready" && row["tracks"] == SONGS));
    assert!(rows.windows(2).all(|two| two[0].text("name") > two[1].text("name")));
    assert_eq!(rows[199]["reason"], "Before publishing");
    assert_eq!(rows[198]["reason"], "Before genre 140");
    assert!(spent < 5.0, "{spent}");
    let empty = World::new();
    assert!(empty.list().is_empty());
    let _ = put(&empty.backups().join("note.txt"), b"x");
    assert!(empty.list().is_empty());
}
