use super::*;

pub struct Room(pub PathBuf);

impl Room {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("nu-turns-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn ask(folder: &Path, ask: Value) -> Value {
    answer(folder, serde_json::from_value(ask).unwrap()).unwrap()
}

pub fn begin(folder: &Path, now: i64) -> String {
    ask(folder, json!({"do": "begin", "backup": format!("b{now}"), "now": now}))["turn"].as_str().unwrap().to_owned()
}

pub fn back(folder: &Path, since: i64, at: i64) -> Value {
    let mut ways = ask(folder, json!({"do": "plan", "since": since, "at": at}));
    ask(folder, json!({"do": "done", "since": since, "at": at}));
    ways["do"] = json!("rewind");
    ways["at"] = json!(at);
    ways
}

fn moves(folder: &Path, since: i64, at: i64) -> (Vec<u64>, Vec<u64>) {
    let ways = back(folder, since, at);
    let list = |key: &str| ways[key].as_array().unwrap().iter().map(|turn| turn.as_str().unwrap().parse::<u64>().unwrap() / 1000).collect();
    (list("out"), list("again"))
}

#[test]
fn every_restore_knows_what_leaves_and_what_returns() {
    let room = Room::new("ways");
    for now in [10, 20, 30] {
        begin(&room.0, now);
    }
    assert_eq!(moves(&room.0, 15, 40), (vec![30, 20], vec![]));
    assert_eq!(moves(&room.0, 15, 40), (vec![30, 20], vec![]));
    assert_eq!(moves(&room.0, 5, 50), (vec![10], vec![]));
    begin(&room.0, 60);
    assert_eq!(moves(&room.0, 39, 70), (vec![60], vec![10, 20, 30]));
    assert_eq!(moves(&room.0, 65, 80), (vec![30, 20, 10], vec![60]));
    assert_eq!(moves(&room.0, 45, 90), (vec![60], vec![10]));
    assert_eq!(moves(&room.0, 45, 100), (vec![], vec![]));
}

#[test]
fn undoing_the_last_publish_counts_as_a_move() {
    let room = Room::new("undone");
    begin(&room.0, 10);
    begin(&room.0, 20);
    ask(&room.0, json!({"do": "undone", "backup": "b20", "at": 30}));
    assert_eq!(moves(&room.0, 5, 40), (vec![10], vec![]));
    assert_eq!(moves(&room.0, 29, 50), (vec![], vec![10, 20]));
}

#[test]
fn what_was_published_before_the_record_is_named() {
    let room = Room::new("from");
    let look = |last: &str, now: i64| ask(&room.0, json!({"do": "look", "last": last, "now": now}))["from"].as_f64().unwrap();
    assert_eq!(look("old", 100), 100.0);
    assert_eq!(look("old", 200), 100.0);
    assert_eq!(ask(&room.0, json!({"do": "plan", "since": 90, "at": 210, "last": "old"}))["old"], true);
    begin(&room.0, 210);
    assert_eq!(look("b210", 220), 100.0);
    assert_eq!(ask(&room.0, json!({"do": "plan", "since": 90, "at": 230, "last": "b210"}))["old"], false);
    assert_eq!(look("by another version", 300), 300.0);
    assert_eq!(look("", 400), 300.0);
}

#[test]
fn old_records_are_cleared_away() {
    let room = Room::new("trim");
    ask(&room.0, json!({"do": "look", "now": 1}));
    let count = || std::fs::read_dir(room.0.join(ROOM)).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().ends_with("-part.json")).count();
    for now in 10..10 + KEPT as i64 + 5 {
        let turn = begin(&room.0, now);
        keep(Some(&room.0), Some(&turn), "part", &[1, 2, 3]);
    }
    begin(&room.0, 100);
    assert_eq!(count(), KEPT - 1);
    assert_eq!(ask(&room.0, json!({"do": "look", "now": 200}))["from"], 15.0);
    let turn = begin(&room.0, 300);
    keep(Some(&room.0), Some(&turn), "part", &"x".repeat(MOST as usize));
    begin(&room.0, 301);
    begin(&room.0, 302);
    assert_eq!((count(), ask(&room.0, json!({"do": "look", "now": 400}))["from"].clone()), (0, json!(300.0)));
}

#[test]
fn a_part_goes_only_where_it_belongs() {
    let room = Room::new("place");
    keep(Some(&room.0), Some("../5"), "part", &1);
    keep(Some(&room.0), None, "part", &1);
    keep(None, Some("5"), "part", &1);
    assert_eq!(std::fs::read_dir(&room.0).unwrap().count(), 0);
}
