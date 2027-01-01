mod stick;

use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

fn run(root: &Path) -> Result<Value, String> {
    let out = Command::new(env!("CARGO_BIN_EXE_nu-studio-export")).arg("--history").arg(root).output().unwrap();
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout));
    }
    Ok(serde_json::from_slice(&out.stdout).unwrap())
}

fn songs(count: usize) -> Value {
    (0..count).map(|n| json!({"id":1000+n,"db":77,"path":format!("/Contents/A/song{n}.aiff"),"title":format!("Song {n}"),"artist":format!("Artist {}",n%7),"size":5000+n,"seconds":200+n})).collect()
}

struct Stick(tempfile::TempDir);
impl Stick {
    fn new(plan: &Value) -> Self {
        let room = tempfile::tempdir_in("target").unwrap();
        let stick = Self(room);
        stick::build(plan, &stick.root());
        stick
    }
    fn root(&self) -> PathBuf {
        self.0.path().canonicalize().unwrap()
    }
    fn catalog(&self, name: &str) -> PathBuf {
        self.root().join("PIONEER/rekordbox").join(name)
    }
}

fn plays(found: &Value, session: usize) -> Vec<String> {
    let list = found["sessions"][session]["plays"].as_array().unwrap();
    list.iter().map(|p| found["songs"][p[0].as_u64().unwrap() as usize][3].as_str().unwrap().to_owned()).collect()
}

fn prints(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let mut all = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            if entry.path().is_dir() { open.push(entry.path()) } else { all.push((entry.path(), fs::read(entry.path()).unwrap(), entry.metadata().unwrap().modified().unwrap())) }
        }
    }
    all.sort();
    all
}

#[test]
fn both_libraries_give_one_session_and_nothing_is_written() {
    let plan = json!({"songs":songs(5),"sessions":[["HISTORY 001",[0,1,2]],["HISTORY 002",[3,1,3]]]});
    let stick = Stick::new(&plan);
    let before = prints(&stick.root());
    let found = run(&stick.root()).unwrap();
    assert_eq!(prints(&stick.root()), before);
    let names: Vec<_> = found["sessions"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["HISTORY 001", "HISTORY 002"]);
    assert_eq!(plays(&found, 1), ["Song 3", "Song 1", "Song 3"]);
    assert_eq!(found["songs"][0], json!([1000, 77, "/Contents/A/song0.aiff", "Song 0", "Artist 0", 5000, 200]));
    assert_eq!((&found["counted"], &found["paired"], &found["sessions"][0]["timed"]), (&json!(false), &json!(false), &json!(false)));
}

#[test]
fn each_library_works_alone_and_the_longer_copy_wins() {
    for (one, pdb) in [(true, false), (false, true)] {
        let stick = Stick::new(&json!({"songs":songs(3),"sessions":[["HISTORY 001",[2,0]]],"one":one,"pdb":pdb,"counted":true}));
        let found = run(&stick.root()).unwrap();
        assert_eq!((plays(&found, 0), &found["counted"]), (vec!["Song 2".into(), "Song 0".into()], &json!(true)));
    }
    let long = Stick::new(&json!({"songs":songs(4),"sessions":[["HISTORY 001",[0,1,2,3]]],"one":false}));
    let short = Stick::new(&json!({"songs":songs(4),"sessions":[["HISTORY 001",[0,1]]],"pdb":false}));
    fs::copy(long.catalog("export.pdb"), short.catalog("export.pdb")).unwrap();
    let found = run(&short.root()).unwrap();
    assert_eq!((found["sessions"].as_array().unwrap().len(), plays(&found, 0).len()), (1, 4));
}

#[test]
fn a_damaged_library_leaves_the_other_one() {
    let stick = Stick::new(&json!({"songs":songs(3),"sessions":[["HISTORY 001",[0,1]]]}));
    fs::write(stick.catalog("exportLibrary.db"), vec![7; 9000]).unwrap();
    let found = run(&stick.root()).unwrap();
    assert_eq!((plays(&found, 0).len(), found["notes"].as_array().unwrap().len()), (2, 1));
    fs::write(stick.catalog("export.pdb"), b"no").unwrap();
    assert!(run(&stick.root()).is_err());
    let bare = tempfile::tempdir_in("target").unwrap();
    assert_eq!(run(&bare.path().canonicalize().unwrap()).unwrap()["sessions"], json!([]));
}

#[test]
fn a_cut_library_never_gives_a_wrong_session() {
    let stick = Stick::new(&json!({"songs":songs(60),"sessions":[["HISTORY 001",(0..60).collect::<Vec<_>>()]],"one":false}));
    let whole = fs::read(stick.catalog("export.pdb")).unwrap();
    let full: Vec<_> = (0..60).map(|n| format!("Song {n}")).collect();
    for cut in (1..whole.len()).step_by(4096 + 611) {
        fs::write(stick.catalog("export.pdb"), &whole[..cut]).unwrap();
        if let Ok(found) = run(&stick.root()) {
            for n in 0..found["sessions"].as_array().unwrap().len() {
                let got: Vec<_> = plays(&found, n).into_iter().filter(|t| !t.is_empty()).collect();
                let mut rest = full.iter();
                assert!(got.iter().all(|t| rest.any(|f| f == t)));
            }
        }
    }
}

#[test]
fn engine_times_date_a_session_and_a_guess_shows_only_a_day() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    let start = now - 40_000;
    let plan = json!({"songs":songs(6),"sessions":[["HISTORY 001",[0,1]],["HISTORY 002",[2,3,2]],["HISTORY 003",[4,5]]],
        "engine":{"starts":[start-90_000,start],"played":{"/Contents/A/song2.aiff":start+700,"/Contents/A/song3.aiff":start+300,"/Contents/A/song4.aiff":start+20_000,"/Contents/A/song5.aiff":start+20_400}}});
    let stick = Stick::new(&plan);
    for name in ["exportLibrary.db", "export.pdb"] {
        let file = fs::OpenOptions::new().write(true).open(stick.catalog(name)).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(now as u64 - 500)).unwrap();
    }
    let found = run(&stick.root()).unwrap();
    let all = found["sessions"].as_array().unwrap();
    assert_eq!((&all[0]["timed"], all[0]["at"].as_i64().unwrap() < start), (&json!(false), true));
    assert_eq!((&all[1]["timed"], &all[1]["at"]), (&json!(true), &json!(start)));
    assert_eq!(all[1]["plays"].as_array().unwrap().iter().map(|p| p[1].clone()).collect::<Vec<_>>(), [Value::Null, json!(start + 300), json!(start + 700)]);
    assert_eq!((&all[2]["timed"], &all[2]["at"], &all[2]["mark"]), (&json!(true), &json!(start + 20_000), &json!(start + 20_000)));
}

#[test]
fn forty_sessions_with_two_thousand_plays_are_quick() {
    let all: Vec<_> = (0..40).map(|s| json!([format!("HISTORY {:03}", s + 1), (0..50).map(|n| (s * 37 + n * 11) % 900).collect::<Vec<_>>()])).collect();
    let stick = Stick::new(&json!({"songs":songs(900),"sessions":all}));
    let start = std::time::Instant::now();
    let found = run(&stick.root()).unwrap();
    println!("40 sessions, 2000 plays: {:.0} ms", start.elapsed().as_secs_f64() * 1000.);
    assert_eq!(found["sessions"].as_array().unwrap().iter().map(|s| s["plays"].as_array().unwrap().len()).sum::<usize>(), 2000);
}

#[test]
fn a_fat_volume_gives_its_name_and_identity() {
    let folder = tempfile::tempdir_in("target").unwrap();
    let file = folder.path().join("d.dmg");
    let made = Command::new("/usr/bin/hdiutil").args(["create", "-quiet", "-size", "40m", "-layout", "MBRSPUD", "-fs", "MS-DOS FAT32", "-volname", "NUTEST"]).arg(&file).status().unwrap();
    assert!(made.success());
    let mounts = folder.path().canonicalize().unwrap().join("mounts");
    fs::create_dir(&mounts).unwrap();
    let out = Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-noautoopen", "-mountrandom"]).arg(&mounts).arg(&file).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    let node = text.split_whitespace().next().unwrap().to_owned();
    let mount = PathBuf::from(text.lines().rev().find_map(|l| l.find(mounts.to_str().unwrap()).map(|at| l[at..].trim())).unwrap());
    let work = std::panic::catch_unwind(|| {
        stick::build(&json!({"songs":songs(4),"sessions":[["HISTORY 001",[3,2]]]}), &mount);
        run(&mount)
    });
    let gone = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force", &node]).status().unwrap();
    assert!(gone.success());
    let found = work.unwrap().unwrap();
    assert_eq!((&found["name"], plays(&found, 0)), (&json!("NUTEST"), vec!["Song 3".into(), "Song 2".into()]));
    assert_eq!(found["volume"].as_str().unwrap().len(), 36);
}
