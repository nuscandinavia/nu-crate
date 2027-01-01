use ::stick::{
    library,
    model::{Library, List, Session, Song},
    one,
};
use rusqlite::Connection;
use serde_json::Value;
use std::{fs, path::Path};

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn number(value: &Value, key: &str) -> i64 {
    value[key].as_i64().unwrap_or(0)
}

fn library(plan: &Value, year: bool) -> Library {
    let songs = plan["songs"].as_array().unwrap().iter().zip(1..).map(|(song, id)| Song {
        id,
        owner: number(song, "db") as u64,
        content: number(song, "id") as u64,
        title: text(song, "title").into(),
        artist: text(song, "artist").into(),
        path: text(song, "path").into(),
        size: number(song, "size") as u32,
        seconds: number(song, "seconds") as u16,
        rating: number(song, "rating") as u8,
        color: number(song, "color") as u8,
        ..Song::default()
    });
    let mut sessions = vec![];
    if year {
        sessions.push(Session { id: 900, name: "2026".into(), folder: true, ..Session::default() });
    }
    for (session, id) in plan["sessions"].as_array().unwrap().iter().zip(1..) {
        let songs = session[1].as_array().unwrap().iter().map(|at| at.as_u64().unwrap() as u32 + 1).collect();
        sessions.push(Session { id, parent: if year { 900 } else { 0 }, order: id.into(), name: session[0].as_str().unwrap().into(), folder: false, songs });
    }
    Library { songs: songs.collect(), sessions, lists: Vec::<List>::new(), ..Library::default() }
}

fn one(plan: &Value, path: &Path) {
    fs::write(path, one::write(&library(plan, true), None, "2026-01-01", None).unwrap()).unwrap();
}

fn legacy(plan: &Value, path: &Path) {
    fs::write(path, library::write(&library(plan, false), "2026-01-01").unwrap().main).unwrap();
}

fn engine(plan: &Value, folder: &Path) {
    fs::create_dir_all(folder).unwrap();
    let db = Connection::open(folder.join("hm.db")).unwrap();
    db.execute_batch("CREATE TABLE Historylist(id INTEGER PRIMARY KEY, startTime INTEGER, isDeleted BOOLEAN)").unwrap();
    for start in plan["engine"]["starts"].as_array().unwrap() {
        db.execute("INSERT INTO Historylist(startTime,isDeleted) VALUES(?1,0)", [start.as_i64()]).unwrap();
    }
    let db = Connection::open(folder.join("m.db")).unwrap();
    db.execute_batch("CREATE TABLE Track(id INTEGER PRIMARY KEY, path TEXT, timeLastPlayed INTEGER)").unwrap();
    for (path, time) in plan["engine"]["played"].as_object().unwrap() {
        db.execute("INSERT INTO Track(path,timeLastPlayed) VALUES(?1,?2)", (format!("..{path}"), time.as_i64())).unwrap();
    }
}

pub fn build(plan: &Value, root: &Path) {
    let folder = root.join(plan["folder"].as_str().unwrap_or("PIONEER")).join("rekordbox");
    let _ = fs::remove_dir_all(folder.parent().unwrap());
    let _ = fs::remove_dir_all(root.join("Engine Library"));
    fs::create_dir_all(&folder).unwrap();
    if plan["one"] != false {
        one(plan, &folder.join("exportLibrary.db"));
    }
    if plan["pdb"] != false {
        legacy(plan, &folder.join("export.pdb"));
    }
    if plan["counted"] == true {
        fs::write(folder.join("ImportedHistory.xml"), "<x/>").unwrap();
    }
    if plan["engine"].is_object() {
        engine(plan, &root.join("Engine Library/Database2"));
    }
}
