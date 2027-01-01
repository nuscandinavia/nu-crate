use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

const DANCE: Id = 4_000_000_001;

struct Room(PathBuf);

impl Room {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let room = std::env::temp_dir().join(format!("nu-mytags-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&room).unwrap();
        let room = Self(room);
        room.library(&[(10, 3, "VOX"), (11, 3, "RAP"), (12, 3, "BASS"), (DANCE, 6, "DANCE"), (20, 6, "FOOT")], &[("a", &[10, 11]), ("b", &[11]), ("c", &[]), ("d", &[DANCE, 10])], &[99]);
        room
    }
    fn library(&self, tags: &[(Id, Id, &str)], tracks: &[(&str, &[Id])], dead: &[Id]) {
        let taken: Vec<Id> = tags.iter().map(|t| t.0).chain(dead.iter().copied()).collect();
        let file = json!({"version": 1, "groups": [[3, "MOOD"], [6, "USE"]], "tags": tags, "tracks": tracks, "taken": taken});
        std::fs::write(self.0.join(BASE), file.to_string()).unwrap();
    }
    fn open(&self) -> MyTags {
        MyTags::open(Some(self.0.clone()), true)
    }
    fn renewed(&self, old: &mut MyTags) -> MyTags {
        let mut next = self.open();
        next.take(old);
        next
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn call(all: &mut MyTags, ask: Value) -> Result<Value, String> {
    let mut reply: Value = serde_json::from_slice(all.ask(ask.to_string().as_bytes())).unwrap();
    match reply["error"].as_str() {
        Some(why) => Err(why.to_owned()),
        None => Ok(reply["ok"].take()),
    }
}
fn ok(all: &mut MyTags, ask: Value) -> Value {
    call(all, ask).unwrap()
}
fn tree(all: &mut MyTags) -> String {
    let state = ok(all, json!({"do": "state"}));
    let row = |g: &Value| {
        let tags: Vec<String> = g["tags"].as_array().unwrap().iter().map(|t| format!("{} {}", t["name"].as_str().unwrap(), t["count"])).collect();
        format!("{}: {}", g["name"].as_str().unwrap(), tags.join(", "))
    };
    state["groups"].as_array().unwrap().iter().map(row).collect::<Vec<_>>().join(" | ")
}
fn words(all: &mut MyTags, track: &str) -> Value {
    ok(all, json!({"do": "state"}))["texts"][track].clone()
}
fn plan(all: &mut MyTags) -> Value {
    ok(all, json!({"do": "plan"}))
}
fn idle(all: &mut MyTags) -> bool {
    let plan = plan(all);
    ["create", "rename", "move", "delete", "orders", "on", "off"].iter().all(|part| plan[part].as_array().unwrap().is_empty())
}
fn undo(all: &mut MyTags) -> Value {
    ok(all, json!({"do": "undo"}))
}

const START: &str = "MOOD: VOX 2, RAP 2, BASS 0 | USE: DANCE 1, FOOT 0";

#[test]
fn a_tick_touches_only_songs_that_differ_and_comes_back() {
    let room = Room::new();
    let mut all = room.open();
    assert_eq!(tree(&mut all), START);
    let done = ok(&mut all, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["a", "b", "c", "b", "gone"]}));
    assert_eq!(done["tracks"], json!(["b", "c"]));
    assert_eq!(tree(&mut all), "MOOD: VOX 4, RAP 2, BASS 0 | USE: DANCE 1, FOOT 0");
    assert_eq!(words(&mut all, "b"), json!("VOX, RAP"));
    assert_eq!(plan(&mut all)["on"], json!([["10", "b"], ["10", "c"]]));
    assert_eq!(ok(&mut all, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["a"]}))["step"], Value::Null);
    let mut again = room.open();
    assert_eq!(undo(&mut again)["tracks"], json!(["b", "c"]));
    assert_eq!(tree(&mut again), START);
    assert!(idle(&mut again));
    assert_eq!(undo(&mut again)["done"], json!(false));
    assert_eq!(tree(&mut all), START);
}

#[test]
fn a_new_tag_has_its_lasting_number_and_name_at_once() {
    let room = Room::new();
    let mut all = room.open();
    let first = ok(&mut all, json!({"do": "create", "group": 3}))["id"].as_u64().unwrap();
    let second = ok(&mut all, json!({"do": "create", "group": 3}))["id"].as_u64().unwrap();
    assert_eq!(tree(&mut all), "MOOD: VOX 2, RAP 2, BASS 0, My Comment 0, My Comment (1) 0 | USE: DANCE 1, FOOT 0");
    assert_eq!(call(&mut all, json!({"do": "create", "group": 3, "name": " VOX "})), Err(TAKEN.into()));
    assert!(call(&mut all, json!({"do": "create", "group": 3, "name": "  "})).is_err());
    ok(&mut all, json!({"do": "create", "group": 6, "name": "VOX"}));
    ok(&mut all, json!({"do": "rename", "id": first, "name": "DARK"}));
    ok(&mut all, json!({"do": "tick", "tag": first, "on": true, "tracks": ["c"]}));
    let found = plan(&mut all);
    assert_eq!(found["create"][0]["id"], json!(first.to_string()));
    assert_eq!(found["create"][0]["name"], json!("DARK"));
    let uuid = found["create"][0]["uuid"].as_str().unwrap().to_owned();
    assert_eq!((uuid.len(), &uuid[14..15]), (36, "4"));
    assert!("89ab".contains(&uuid[19..20]));
    assert_eq!(found["rename"], json!([]));
    let mut again = room.open();
    assert_eq!(plan(&mut again), found);
    assert_ne!(first, second);
    for _ in 0..5 {
        assert_eq!(undo(&mut again)["done"], json!(true));
    }
    assert_eq!(tree(&mut again), START);
    assert!(idle(&mut again));
}

#[test]
fn fifty_tags_fill_a_category() {
    let room = Room::new();
    let mut all = room.open();
    for _ in 0..47 {
        ok(&mut all, json!({"do": "create", "group": 3}));
    }
    assert!(call(&mut all, json!({"do": "create", "group": 3})).unwrap_err().contains("50"));
    assert!(call(&mut all, json!({"do": "move", "id": 20, "group": 3, "at": 0})).unwrap_err().contains("50"));
}

#[test]
fn names_follow_the_rules_of_rekordbox() {
    let room = Room::new();
    let mut all = room.open();
    assert_eq!(call(&mut all, json!({"do": "rename", "id": 10, "name": "RAP"})), Err(TAKEN.into()));
    assert_eq!(ok(&mut all, json!({"do": "rename", "id": 10, "name": ""}))["step"], Value::Null);
    ok(&mut all, json!({"do": "rename", "id": 10, "name": "rap"}));
    assert_eq!(words(&mut all, "a"), json!("rap, RAP"));
    ok(&mut all, json!({"do": "rename", "id": 3, "name": "FEEL"}));
    assert!(tree(&mut all).starts_with("FEEL: rap 2"));
    assert_eq!(call(&mut all, json!({"do": "rename", "id": 6, "name": "FEEL"})), Err(TAKEN.into()));
    assert_eq!(plan(&mut all)["rename"], json!([{"id": "10", "was": "VOX", "name": "rap"}, {"id": "3", "was": "MOOD", "name": "FEEL"}]));
    ok(&mut all, json!({"do": "rename", "id": 10, "name": "VOX"}));
    assert_eq!(plan(&mut all)["rename"].as_array().unwrap().len(), 1);
    undo(&mut all);
    undo(&mut all);
    undo(&mut all);
    assert_eq!(tree(&mut all), START);
}

#[test]
fn a_deleted_tag_leaves_its_songs_and_comes_back_with_them() {
    let room = Room::new();
    let mut all = room.open();
    ok(&mut all, json!({"do": "tick", "tag": 11, "on": true, "tracks": ["c"]}));
    ok(&mut all, json!({"do": "tick", "tag": 11, "on": false, "tracks": ["a"]}));
    let gone = ok(&mut all, json!({"do": "delete", "id": 11}));
    assert_eq!(gone["tracks"], json!(["b", "c"]));
    assert_eq!(tree(&mut all), "MOOD: VOX 2, BASS 0 | USE: DANCE 1, FOOT 0");
    let found = plan(&mut all);
    assert_eq!((&found["delete"], &found["on"], &found["off"]), (&json!([{"id": "11", "name": "RAP", "group": "3"}]), &json!([]), &json!([])));
    assert_eq!(ok(&mut all, json!({"do": "state"}))["links"], json!([["a", [], [11]], ["b", [], [11]]]));
    let mut again = room.open();
    undo(&mut again);
    assert_eq!(tree(&mut again), "MOOD: VOX 2, RAP 2, BASS 0 | USE: DANCE 1, FOOT 0");
    assert_eq!(plan(&mut again)["on"], json!([["11", "c"]]));
    undo(&mut again);
    undo(&mut again);
    assert_eq!(tree(&mut again), START);
    let made = ok(&mut again, json!({"do": "create", "group": 3, "name": "NEW"}))["id"].clone();
    ok(&mut again, json!({"do": "tick", "tag": made, "on": true, "tracks": ["a"]}));
    ok(&mut again, json!({"do": "delete", "id": made}));
    assert!(idle(&mut again));
    undo(&mut again);
    assert_eq!(words(&mut again, "a"), json!("VOX, RAP, NEW"));
}

#[test]
fn order_and_category_are_changed_and_taken_back() {
    let room = Room::new();
    let mut all = room.open();
    ok(&mut all, json!({"do": "move", "id": 12, "group": 3, "at": 0}));
    assert_eq!(plan(&mut all)["orders"], json!([{"group": "3", "ids": ["12", "10", "11"]}]));
    assert_eq!(ok(&mut all, json!({"do": "move", "id": 12, "group": 3, "at": 0}))["step"], Value::Null);
    ok(&mut all, json!({"do": "move", "id": 10, "group": 6, "at": 1}));
    assert_eq!(tree(&mut all), "MOOD: BASS 0, RAP 2 | USE: DANCE 1, VOX 2, FOOT 0");
    let found = plan(&mut all);
    assert_eq!(found["move"], json!([{"id": "10", "was": "3", "group": "6"}]));
    assert_eq!(found["orders"], json!([{"group": "3", "ids": ["12", "11"]}, {"group": "6", "ids": [DANCE.to_string(), "10", "20"]}]));
    let mut again = room.open();
    assert_eq!(plan(&mut again), found);
    undo(&mut again);
    assert_eq!(tree(&mut again), "MOOD: BASS 0, VOX 2, RAP 2 | USE: DANCE 1, FOOT 0");
    undo(&mut again);
    assert_eq!(tree(&mut again), START);
    assert!(idle(&mut again));
}

#[test]
fn marks_and_filters_count_the_shown_tags() {
    let room = Room::new();
    let mut all = room.open();
    ok(&mut all, json!({"do": "tick", "tag": 20, "on": true, "tracks": ["c", "a"]}));
    assert_eq!(ok(&mut all, json!({"do": "marks", "tracks": ["a", "c"]})), json!({"10": 1, "11": 1, "20": 2}));
    assert_eq!(ok(&mut all, json!({"do": "fits", "tags": [10, 20], "all": false})), json!(["a", "c", "d"]));
    assert_eq!(ok(&mut all, json!({"do": "fits", "tags": [10, 20], "all": true})), json!(["a"]));
    assert_eq!(ok(&mut all, json!({"do": "fits", "tags": [77], "all": true})), json!([]));
    assert_eq!(ok(&mut all, json!({"do": "tagged"})), json!(["a", "b", "c", "d"]));
    assert_eq!(ok(&mut all, json!({"do": "without", "ids": ["a"]})), json!(true));
    assert_eq!(tree(&mut all), "MOOD: VOX 1, RAP 1, BASS 0 | USE: DANCE 1, FOOT 1");
    assert_eq!(plan(&mut all)["on"], json!([["20", "c"]]));
}

#[test]
fn publish_settles_and_restore_brings_the_changes_back() {
    let room = Room::new();
    let mut all = room.open();
    let made = ok(&mut all, json!({"do": "create", "group": 6, "name": "NEW"}))["id"].as_u64().unwrap() as Id;
    ok(&mut all, json!({"do": "tick", "tag": made, "on": true, "tracks": ["a"]}));
    ok(&mut all, json!({"do": "rename", "id": 10, "name": "VOICE"}));
    ok(&mut all, json!({"do": "delete", "id": 11}));
    ok(&mut all, json!({"do": "move", "id": 20, "group": 6, "at": 0}));
    let (found, shown) = (plan(&mut all), tree(&mut all));
    ok(&mut all, json!({"do": "sent"}));
    assert!(idle(&mut all));
    assert_eq!(tree(&mut all), shown);
    let mut copy = room.open();
    ok(&mut copy, json!({"do": "restored"}));
    assert_eq!(plan(&mut copy), found);
    ok(&mut copy, json!({"do": "sent"}));
    room.library(&[(10, 3, "VOICE"), (12, 3, "BASS"), (20, 6, "FOOT"), (DANCE, 6, "DANCE"), (made, 6, "NEW")], &[("a", &[10, made]), ("b", &[]), ("c", &[]), ("d", &[DANCE, 10])], &[99, 11]);
    let mut next = room.renewed(&mut copy);
    assert!(idle(&mut next));
    assert_eq!(tree(&mut next), shown);
    assert_eq!(next.now.now, Layer::default());
    undo(&mut next);
    assert_eq!(plan(&mut next)["orders"], json!([{"group": "6", "ids": [DANCE.to_string(), "20", made.to_string()]}]));
    let deleted = next.now.steps.last().unwrap().id;
    assert_eq!(call(&mut next, json!({"do": "undo", "step": deleted})), Err(SENT.into()));
    assert_eq!(undo(&mut next)["done"], json!(true));
    assert_eq!(plan(&mut next)["rename"], json!([{"id": "10", "was": "VOICE", "name": "VOX"}]));
}

#[test]
fn changes_from_both_sides_survive() {
    let room = Room::new();
    let mut all = room.open();
    ok(&mut all, json!({"do": "rename", "id": 10, "name": "VOICE"}));
    ok(&mut all, json!({"do": "rename", "id": 12, "name": "LOW"}));
    ok(&mut all, json!({"do": "delete", "id": 20}));
    ok(&mut all, json!({"do": "create", "group": 3, "name": "SAME"}));
    ok(&mut all, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["b"]}));
    ok(&mut all, json!({"do": "tick", "tag": 11, "on": true, "tracks": ["c"]}));
    room.library(&[(12, 6, "BASS"), (10, 3, "SING"), (55, 3, "SAME"), (20, 6, "STEP"), (DANCE, 6, "DANCE")], &[("a", &[10]), ("b", &[]), ("c", &[12]), ("d", &[DANCE, 10])], &[99, 11]);
    let mut next = room.renewed(&mut all);
    let note = next.note.clone().unwrap();
    assert_eq!(tree(&mut next), "MOOD: SING 3, SAME 0, SAME (1) 0 | USE: LOW 1, STEP 0, DANCE 1");
    assert!(note.contains("SING") && note.contains("STEP") && note.contains("SAME (1)"), "{note}");
    let found = plan(&mut next);
    assert_eq!(found["rename"], json!([{"id": "12", "was": "BASS", "name": "LOW"}]));
    assert_eq!(found["on"], json!([["10", "b"]]));
    assert_eq!((found["delete"].as_array().unwrap().len(), found["create"].as_array().unwrap().len()), (0, 1));
}

#[test]
fn an_old_snapshot_after_publish_keeps_the_new_state() {
    let room = Room::new();
    let mut all = room.open();
    ok(&mut all, json!({"do": "rename", "id": 10, "name": "VOICE"}));
    ok(&mut all, json!({"do": "create", "group": 3, "name": "NEW"}));
    let shown = tree(&mut all);
    ok(&mut all, json!({"do": "sent"}));
    let mut again = room.open();
    assert_eq!(tree(&mut again), shown);
}

#[test]
fn the_comment_block_is_the_one_rekordbox_writes() {
    let both = |text: &str, tags: &[&str], panel: bool| block::write(text, &block::read(text, &|_| false), &[], tags, panel);
    assert_eq!(both("", &["IDM", "Breaks"], false), " /* IDM / Breaks */");
    assert_eq!(both("6A - 174", &["IDM"], false), "6A - 174 /* IDM */");
    assert_eq!(both("6A /* OLD */", &["A", "", "B"], false), "6A /* A / B */");
    assert_eq!(both("6A /* OLD */", &[], false), "6A");
    assert_eq!(both("/* no space", &["A"], false), "/* no space /* A */");
    let long = "x".repeat(245);
    assert_eq!(both(&long, &["ABCDEF", "ABCDE", "Z"], false), format!("{long} /* Z */"));
    assert_eq!(both(&"å".repeat(249), &["A"], true), "å".repeat(249));
    assert_eq!(both(&"å".repeat(249), &["A"], false), "å".repeat(249));
    assert_eq!(both(&"å".repeat(248), &["A"], true), format!("{} /* A */", "å".repeat(248)));
}

#[test]
fn comments_follow_the_tags_of_a_song() {
    let room = Room::new();
    let mut all = room.open();
    ok(&mut all, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["b"]}));
    let ask = |panel: bool, on: bool| json!({"do": "comments", "tracks": [["b", "x"], ["c", "y"], ["a", "z /* VOX / RAP */"]], "on": on, "panel": panel});
    assert_eq!(ok(&mut all, ask(false, true)), json!([["b", "x /* RAP / VOX */"]]));
    assert_eq!(ok(&mut all, ask(true, true)), json!([["b", "x /* VOX / RAP */"]]));
    assert_eq!(ok(&mut all, ask(true, false)), json!([["a", "z"]]));
    let step = ok(&mut all, json!({"do": "noted", "notes": [{"track": "b", "field": "comment", "was": "x", "now": "y"}], "written": true}));
    assert_eq!(ok(&mut all, json!({"do": "last"})), step);
    let back = undo(&mut all);
    assert_eq!((&back["notes"][0]["was"], &back["written"]), (&json!("x"), &json!(true)));
}

#[test]
fn old_new_and_damaged_files() {
    let room = Room::new();
    let path = room.0.join(FILE);
    std::fs::write(&path, r#"{"version":1,"tags":[],"ticks":[[10,"c",true,null]],"orders":[],"steps":[]}"#).unwrap();
    assert_eq!(plan(&mut room.open())["on"], json!([["10", "c"]]));
    std::fs::write(&path, r#"{"version":2,"more":1}"#).unwrap();
    let mut newer = room.open();
    assert_eq!(ok(&mut newer, json!({"do": "state"}))["note"], json!(NEWER));
    assert!(call(&mut newer, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["c"]})).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), r#"{"version":2,"more":1}"#);
    std::fs::write(&path, "{\"version\":1,").unwrap();
    let mut damaged = room.open();
    assert!(ok(&mut damaged, json!({"do": "state"}))["note"].as_str().unwrap().contains("damaged"));
    ok(&mut damaged, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["c"]}));
    assert!(std::fs::read_dir(&room.0).unwrap().any(|f| f.unwrap().file_name().to_string_lossy().contains("my-tags.damaged-")));
}

#[test]
fn nothing_happens_without_a_snapshot() {
    let room = Room::new();
    std::fs::remove_file(room.0.join(BASE)).unwrap();
    std::fs::write(room.0.join(FILE), r#"{"version":1,"tags":[],"ticks":[[10,"c",true,null]],"orders":[],"steps":[]}"#).unwrap();
    let mut all = room.open();
    assert_eq!(ok(&mut all, json!({"do": "state"}))["ready"], json!(false));
    room.library(&[(10, 3, "VOX")], &[("c", &[])], &[]);
    assert_eq!(tree(&mut room.renewed(&mut all)), "MOOD: VOX 1 | USE: ");
}

#[test]
fn songs_that_rekordbox_does_not_have_yet_keep_their_tags() {
    let room = Room::new();
    let added = |ids: &[&str]| {
        let songs: Vec<Value> = ids.iter().map(|id| json!({"song": {"id": id, "uuid": format!("u{id}"), "path": format!("/{id}.aiff")}})).collect();
        std::fs::write(room.0.join("added.json"), json!({"version": 1, "songs": songs}).to_string()).unwrap();
    };
    let mut all = room.open();
    assert_eq!(ok(&mut all, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["new", "c"]}))["tracks"], json!(["c"]));
    added(&["new", "a"]);
    assert_eq!(ok(&mut all, json!({"do": "host", "ids": ["new", "a"]})), json!(true));
    assert_eq!(ok(&mut all, json!({"do": "host", "ids": ["new", "a"]})), json!(false));
    ok(&mut all, json!({"do": "tick", "tag": 10, "on": true, "tracks": ["new", "c"]}));
    ok(&mut all, json!({"do": "tick", "tag": 12, "on": true, "tracks": ["new"]}));
    assert_eq!(words(&mut all, "new"), words(&mut room.open(), "new"));
    assert_eq!(ok(&mut all, json!({"do": "fits", "tags": [12], "all": false})), json!(["new"]));
    let mut all = room.renewed(&mut all);
    let ticks = |all: &mut MyTags, ask: Value| ok(all, ask)["on"].as_array().unwrap().iter().map(|t| t[1].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    assert_eq!(ticks(&mut all, json!({"do": "plan"})), ["c", "new", "new"]);
    assert_eq!(ticks(&mut all, json!({"do": "plan", "without": ["new"]})), ["c"]);
    ok(&mut all, json!({"do": "sent"}));
    assert_eq!(ticks(&mut all, json!({"do": "plan"})), ["new", "new"]);
    ok(&mut all, json!({"do": "sent", "without": ["new"]}));
    assert_eq!(ticks(&mut all, json!({"do": "plan"})), ["new", "new"]);
    ok(&mut all, json!({"do": "host", "ids": []}));
    assert!(idle(&mut all));
    ok(&mut all, json!({"do": "host", "ids": ["new"]}));
    assert_eq!(ticks(&mut all, json!({"do": "plan"})), ["new", "new"]);
    room.library(&[(10, 3, "VOX"), (11, 3, "RAP"), (12, 3, "BASS"), (DANCE, 6, "DANCE"), (20, 6, "FOOT")], &[("a", &[10, 11]), ("b", &[11]), ("c", &[10]), ("d", &[DANCE, 10]), ("new", &[10, 12])], &[99]);
    added(&[]);
    let mut all = room.renewed(&mut all);
    assert!(idle(&mut all));
    assert_eq!(ok(&mut all, json!({"do": "fits", "tags": [12], "all": false})), json!(["new"]));
}

struct Shelf {
    all: MyTags,
    texts: BTreeMap<String, String>,
    on: bool,
}

impl Shelf {
    fn new(room: &Room, texts: &[(&str, &str)]) -> Self {
        let mut shelf = Self { all: room.open(), texts: texts.iter().map(|(track, text)| ((*track).into(), (*text).into())).collect(), on: false };
        shelf.all_heard();
        shelf
    }
    fn all_heard(&mut self) {
        let rows: Vec<(String, String)> = self.texts.clone().into_iter().collect();
        ok(&mut self.all, json!({"do": "hear", "tracks": rows, "whole": true}));
    }
    fn put(&mut self, rows: &[(String, String)], edited: bool) {
        self.texts.extend(rows.iter().cloned());
        ok(&mut self.all, json!({"do": "hear", "tracks": rows, "edited": edited}));
    }
    fn finish(&mut self, done: &Value) {
        let rows: Vec<(String, String)> = done["tracks"].as_array().unwrap().iter().map(|track| track.as_str().unwrap().to_owned()).map(|track| (track.clone(), self.texts.get(&track).cloned().unwrap_or_default())).collect();
        let next: Vec<(String, String)> = serde_json::from_value(ok(&mut self.all, json!({"do": "comments", "tracks": rows, "on": self.on}))).unwrap();
        let notes: Vec<Value> = next.iter().map(|(track, text)| json!({"track": track, "field": "comment", "was": self.texts.get(track).cloned().unwrap_or_default(), "now": text})).collect();
        self.put(&next, false);
        if !notes.is_empty() {
            ok(&mut self.all, json!({"do": "noted", "step": done["step"], "notes": notes}));
        }
        ok(&mut self.all, json!({"do": "hear", "tracks": []}));
    }
    fn act(&mut self, ask: Value) -> Value {
        let done = ok(&mut self.all, ask);
        self.finish(&done);
        done
    }
    fn tick(&mut self, tag: impl Into<Value>, on: bool, tracks: &[&str]) {
        self.act(json!({"do": "tick", "tag": tag.into(), "on": on, "tracks": tracks}));
    }
    fn undo(&mut self) {
        let back = undo(&mut self.all);
        assert_eq!(back["done"], json!(true));
        let rows: Vec<(String, String)> = back["notes"].as_array().unwrap().iter()
            .filter(|note| self.texts.get(note["track"].as_str().unwrap()).map_or("", String::as_str) == note["now"].as_str().unwrap())
            .map(|note| (note["track"].as_str().unwrap().into(), note["was"].as_str().unwrap().into())).collect();
        self.put(&rows, false);
        let left: Vec<&Value> = back["tracks"].as_array().unwrap().iter().filter(|track| rows.iter().all(|row| json!(row.0) != **track)).collect();
        self.finish(&json!({"tracks": left, "step": null}));
    }
    fn text(&self, track: &str) -> &str {
        &self.texts[track]
    }
    fn both(&mut self, track: &str) -> String {
        let tags = self.tags(track);
        format!("{} = {tags}", self.text(track))
    }
    fn tags(&mut self, track: &str) -> String {
        words(&mut self.all, track).as_str().unwrap_or("-").to_owned()
    }
    fn heard(&mut self) -> Value {
        ok(&mut self.all, json!({"do": "state"}))["heard"].clone()
    }
    fn stray(&mut self, name: &str) -> u64 {
        let state = ok(&mut self.all, json!({"do": "state"}));
        let group = state["groups"].as_array().unwrap().iter().find(|group| group["said"] == json!(true)).unwrap().clone();
        assert_eq!(group["name"], json!(HEARD));
        group["tags"].as_array().unwrap().iter().find(|tag| tag["name"] == json!(name)).unwrap()["id"].as_u64().unwrap()
    }
}

#[test]
fn tags_in_a_comment_are_selected_and_leave_it_again() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("c", "/* VOX / RAP */"), ("b", "8A /* RAP */ late")]);
    assert_eq!((shelf.tags("c"), shelf.tags("b")), ("VOX, RAP".into(), "-".into()));
    assert_eq!(tree(&mut shelf.all), "MOOD: VOX 3, RAP 3, BASS 0 | USE: DANCE 1, FOOT 0");
    assert_eq!(shelf.heard(), json!({"tags": 2, "songs": 1}));
    assert!(idle(&mut shelf.all));
    shelf.tick(10, false, &["c"]);
    assert_eq!(shelf.both("c"), " /* RAP */ = RAP");
    assert_eq!(plan(&mut shelf.all)["on"], json!([["11", "c"]]));
    shelf.undo();
    assert_eq!(shelf.both("c"), "/* VOX / RAP */ = VOX, RAP");
    assert!(idle(&mut shelf.all));
    shelf.tick(11, false, &["c"]);
    assert_eq!(shelf.both("c"), " /* VOX */ = VOX");
    shelf.tick(10, false, &["c"]);
    assert_eq!(shelf.both("c"), " = -");
    assert!(idle(&mut shelf.all));
    shelf.undo();
    shelf.undo();
    assert_eq!(shelf.both("c"), "/* VOX / RAP */ = VOX, RAP");
    assert!(idle(&mut shelf.all));
    shelf.tick(11, false, &["b"]);
    assert_eq!((plan(&mut shelf.all)["off"].clone(), shelf.text("b")), (json!([["11", "b"]]), "8A late"));
    shelf.undo();
    assert_eq!(shelf.text("b"), "8A /* RAP */ late");
    assert!(idle(&mut shelf.all));
}

#[test]
fn a_new_tag_joins_the_block_that_is_there() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("c", "8A /* roll / VOX */ late"), ("b", "x")]);
    shelf.tick(12, true, &["b", "c"]);
    assert_eq!((shelf.text("c"), shelf.text("b")), ("8A /* roll / VOX / BASS */ late", "x"));
    assert_eq!(plan(&mut shelf.all)["on"], json!([["12", "b"], ["12", "c"], ["10", "c"]]));
    shelf.undo();
    assert_eq!(shelf.text("c"), "8A /* roll / VOX */ late");
    assert!(idle(&mut shelf.all));
    shelf.on = true;
    shelf.tick(12, true, &["b", "c"]);
    assert_eq!(shelf.text("b"), "x /* RAP / BASS */");
    shelf.undo();
    assert_eq!(shelf.text("b"), "x");
}

#[test]
fn unknown_words_are_shown_and_can_become_tags() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("c", "/* 9A / VOX */"), ("b", " /* 9a */"), ("a", "z")]);
    assert_eq!((shelf.tags("c"), shelf.tags("b")), ("VOX, 9a".into(), "RAP, 9a".into()));
    let state = ok(&mut shelf.all, json!({"do": "state"}));
    assert_eq!(state["groups"].as_array().unwrap().len(), 3);
    assert_eq!(state["links"], json!([["c", [10], []]]));
    let id = shelf.stray("9a");
    assert_eq!(state["groups"][2]["tags"][0]["count"], json!(2));
    assert_eq!(ok(&mut shelf.all, json!({"do": "marks", "tracks": ["a", "b", "c"]}))[id.to_string()], json!(2));
    assert_eq!(ok(&mut shelf.all, json!({"do": "fits", "tags": [id], "all": true})), json!(["b", "c"]));
    shelf.tick(id, true, &["a", "b"]);
    assert_eq!((shelf.text("a"), shelf.text("b")), ("z /* VOX / RAP / 9a */", " /* 9a */"));
    shelf.undo();
    assert_eq!(shelf.text("a"), "z");
    shelf.tick(id, false, &["b"]);
    assert_eq!(shelf.both("b"), " /* RAP */ = -");
    shelf.undo();
    let own = shelf.act(json!({"do": "create", "group": 3, "name": "9A"}))["id"].as_u64().unwrap();
    assert_eq!(ok(&mut shelf.all, json!({"do": "state"}))["groups"].as_array().unwrap().len(), 2);
    assert_eq!((shelf.tags("c"), shelf.tags("b")), ("VOX, 9A".into(), "RAP, 9A".into()));
    let own = own.to_string();
    assert_eq!(ok(&mut shelf.all, json!({"do": "plan", "said": true}))["on"], json!([["10", "c"], [own, "b"], [own, "c"]]));
    assert_eq!(ok(&mut shelf.all, json!({"do": "plan", "said": true, "only": true}))["on"], json!([["10", "c"]]));
    shelf.undo();
    assert_eq!(ok(&mut shelf.all, json!({"do": "state"}))["groups"].as_array().unwrap().len(), 3);
    assert_eq!((shelf.text("c"), shelf.text("b")), ("/* 9A / VOX */", " /* 9a */"));
}

#[test]
fn a_new_name_and_a_deleted_tag_reach_every_comment() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX / RAP */"), ("c", "/* VOX / HARD */"), ("d", "no block")]);
    shelf.act(json!({"do": "rename", "id": 10, "name": "VOCAL"}));
    assert_eq!((shelf.text("a"), shelf.text("c"), shelf.text("d")), (" /* VOCAL / RAP */", " /* VOCAL / HARD */", "no block"));
    assert_eq!(shelf.tags("c"), "VOCAL, HARD");
    shelf.act(json!({"do": "delete", "id": 10}));
    assert_eq!((shelf.text("a"), shelf.text("c")), (" /* RAP */", " /* HARD */"));
    shelf.undo();
    assert_eq!(shelf.both("c"), " /* VOCAL / HARD */ = VOCAL, HARD");
    shelf.undo();
    assert_eq!((shelf.both("c"), shelf.text("a")), ("/* VOX / HARD */ = VOX, HARD".into(), "/* VOX / RAP */"));
    assert!(idle(&mut shelf.all));
}

#[test]
fn a_comment_edited_by_hand_selects_its_tags() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX / RAP */"), ("c", "8A")]);
    let row = |track: &str, text: &str| [(track.to_owned(), text.to_owned())];
    shelf.put(&row("c", "8A /* VOX */"), true);
    shelf.put(&row("a", "/* RAP / BASS */"), true);
    assert_eq!((shelf.tags("c"), shelf.tags("a")), ("VOX".into(), "RAP, BASS".into()));
    let wait = plan(&mut shelf.all);
    assert_eq!((&wait["on"], &wait["off"]), (&json!([["10", "c"], ["12", "a"]]), &json!([["10", "a"]])));
    shelf.put(&row("c", "8A"), true);
    shelf.put(&row("a", "/* VOX / RAP */"), true);
    assert!(idle(&mut shelf.all));
    let kept = ok(&mut shelf.all, json!({"do": "keep", "tracks": [["a", "8A /* VOX / 9A */", "new"], ["b", "x", "new"], ["c", "/* RAP */", "/* VOX */"], ["d", " /* RAP */", ""]]}));
    assert_eq!(kept, json!([["a", "new /* VOX / 9A */"], ["b", "new"], ["c", "/* VOX */"], ["d", " /* RAP */"]]));
}

#[test]
fn tags_leave_the_comments_without_being_lost() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX / RAP */"), ("c", "8A /* BASS / 9A */"), ("d", "x")]);
    let texts = |shelf: &mut Shelf, on: bool| -> Vec<(String, String)> {
        let tagged = ok(&mut shelf.all, json!({"do": "tagged"}));
        let rows: Vec<Value> = tagged.as_array().unwrap().iter().map(|track| json!([track, shelf.texts.get(track.as_str().unwrap()).cloned().unwrap_or_default()])).collect();
        serde_json::from_value(ok(&mut shelf.all, json!({"do": "comments", "tracks": rows, "on": on, "panel": true}))).unwrap()
    };
    assert_eq!(texts(&mut shelf, true), [("b".into(), " /* RAP */".into()), ("d".into(), "x /* VOX / DANCE */".into())]);
    let off = texts(&mut shelf, false);
    assert_eq!(off, [("a".into(), "".into()), ("c".into(), "8A /* 9A */".into())]);
    let step = ok(&mut shelf.all, json!({"do": "adopt", "tracks": ["a", "c"]}));
    assert!(step.is_u64());
    shelf.put(&off, false);
    assert_eq!((shelf.tags("a"), shelf.tags("c")), ("-".into(), "BASS, 9A".into()));
    assert_eq!(plan(&mut shelf.all)["on"], json!([["12", "c"]]));
    assert_eq!(ok(&mut shelf.all, json!({"do": "adopt", "tracks": ["a", "c"]})), Value::Null);
}

#[test]
fn a_song_that_is_not_in_rekordbox_brings_the_tags_of_its_comment() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("new", "/* VOX / 9A */"), ("c", "/* RAP */")]);
    assert!(idle(&mut shelf.all));
    ok(&mut shelf.all, json!({"do": "host", "ids": ["new"]}));
    assert_eq!(shelf.tags("new"), "VOX, 9A");
    assert_eq!(shelf.heard(), json!({"tags": 1, "songs": 1}));
    assert_eq!(plan(&mut shelf.all)["on"], json!([["10", "new"]]));
    assert_eq!(ok(&mut shelf.all, json!({"do": "plan", "without": ["new"]}))["on"], json!([]));
    ok(&mut shelf.all, json!({"do": "plan", "said": true}));
    ok(&mut shelf.all, json!({"do": "sent"}));
    room.library(&[(10, 3, "VOX"), (11, 3, "RAP"), (12, 3, "BASS"), (DANCE, 6, "DANCE"), (20, 6, "FOOT")], &[("a", &[10, 11]), ("b", &[11]), ("c", &[11]), ("d", &[DANCE, 10]), ("new", &[10])], &[]);
    shelf.all = room.renewed(&mut shelf.all);
    shelf.all_heard();
    assert!(idle(&mut shelf.all));
    assert_eq!(shelf.heard(), json!({"tags": 0, "songs": 0}));
}

#[test]
fn tags_with_one_name_in_two_categories_stay_apart() {
    let room = Room::new();
    room.library(&[(10, 3, "VOX"), (30, 6, "VOX"), (11, 3, "RAP")], &[("a", &[30]), ("b", &[]), ("c", &[10, 30])], &[]);
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX */"), ("b", "/* VOX */"), ("c", "/* VOX */")]);
    assert_eq!(tree(&mut shelf.all), "MOOD: VOX 2, RAP 0 | USE: VOX 2");
    shelf.tick(11, true, &["a", "b", "c"]);
    assert!(["a", "b", "c"].iter().all(|track| shelf.text(track) == " /* VOX / RAP */"));
    shelf.tick(10, false, &["b", "c"]);
    assert_eq!((shelf.text("b"), shelf.text("c")), (" /* RAP */", " /* VOX / RAP */"));
}

#[test]
fn a_tag_in_a_comment_and_a_tag_of_the_song_are_one() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX / RAP */"), ("b", "8A"), ("c", "8A /* vox / 9A */"), ("d", "/* VOX / DANCE */"), ("new", "/* BASS */")]);
    ok(&mut shelf.all, json!({"do": "host", "ids": ["new"]}));
    let step = ok(&mut shelf.all, json!({"do": "last"}));
    assert_eq!(ok(&mut shelf.all, json!({"do": "match"})), json!(["b"]));
    assert_eq!(plan(&mut shelf.all)["on"], json!([["10", "c"], ["12", "new"]]));
    assert_eq!((shelf.heard(), ok(&mut shelf.all, json!({"do": "last"}))), (json!({"tags": 0, "songs": 0}), step));
    let before = std::fs::read(room.0.join(FILE)).unwrap();
    assert_eq!(ok(&mut shelf.all, json!({"do": "match"})), json!(["b"]));
    assert_eq!(std::fs::read(room.0.join(FILE)).unwrap(), before);
    shelf.put(&[("b".into(), "8A /* RAP */".into())], false);
    assert_eq!(ok(&mut shelf.all, json!({"do": "match"})), json!([]));
    shelf.on = true;
    shelf.tick(10, false, &["c"]);
    assert_eq!(shelf.both("c"), "8A /* 9A */ = 9A");
    shelf.texts.insert("c".into(), "8A /* vox / 9A */".into());
    shelf.all_heard();
    ok(&mut shelf.all, json!({"do": "match"}));
    assert_eq!((shelf.tags("c"), plan(&mut shelf.all)["on"].clone()), ("VOX, 9A".into(), json!([["12", "new"], ["10", "c"]])));
    ok(&mut shelf.all, json!({"do": "without", "ids": ["d", "new"]}));
    shelf.put(&[("d".into(), "/* RAP */".into())], false);
    assert_eq!(ok(&mut shelf.all, json!({"do": "match"})), json!([]));
    assert_eq!(plan(&mut shelf.all)["on"], json!([["10", "c"]]));
}

#[test]
fn a_word_nobody_made_a_tag_of_can_be_deleted_everywhere() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX / RAP / 9A */"), ("b", "x /* 9a */ late"), ("c", "/* HARD */"), ("d", "z")]);
    let id = shelf.stray("9A");
    shelf.act(json!({"do": "delete", "id": id}));
    assert_eq!((shelf.text("a"), shelf.text("b"), shelf.text("c"), shelf.text("d")), (" /* VOX / RAP */", "x /* RAP */ late", "/* HARD */", "z"));
    assert_eq!((shelf.tags("a"), shelf.tags("b")), ("-".into(), "-".into()));
    assert!(idle(&mut shelf.all));
    shelf.undo();
    assert_eq!((shelf.text("a"), shelf.text("b")), ("/* VOX / RAP / 9A */", "x /* 9a */ late"));
    assert_eq!(shelf.stray("9A"), id);
    assert!(room.open().answer(serde_json::from_value(json!({"do": "delete", "id": id})).unwrap()).is_err());
}

#[test]
fn a_deleted_tag_also_leaves_a_comment_it_was_switched_off_for() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX / RAP */"), ("c", "/* VOX */")]);
    shelf.tick(10, false, &["c"]);
    shelf.texts.insert("c".into(), "/* VOX */".into());
    shelf.all_heard();
    shelf.act(json!({"do": "delete", "id": 10}));
    assert_eq!((shelf.text("a"), shelf.text("c")), (" /* RAP */", ""));
    assert_eq!(tree(&mut shelf.all), "MOOD: RAP 2, BASS 0 | USE: DANCE 1, FOOT 0");
    ok(&mut shelf.all, json!({"do": "match"}));
    assert_eq!(shelf.tags("c"), "-");
}

#[test]
fn what_a_new_tag_or_name_picks_up_goes_with_it() {
    let room = Room::new();
    let mut shelf = Shelf::new(&room, &[("a", "/* VOX / RAP */"), ("b", "/* RAP */"), ("c", "/* HARD */"), ("d", "/* VOX / DANCE */")]);
    let done = shelf.act(json!({"do": "create", "group": 3, "name": "HARD"}));
    ok(&mut shelf.all, json!({"do": "match", "step": done["step"]}));
    assert_eq!(plan(&mut shelf.all)["on"], json!([[done["id"].to_string(), "c"]]));
    shelf.undo();
    assert!(idle(&mut shelf.all));
    let done = shelf.act(json!({"do": "rename", "id": 12, "name": "HARD"}));
    ok(&mut shelf.all, json!({"do": "match", "step": done["step"]}));
    assert_eq!((plan(&mut shelf.all)["on"].clone(), shelf.tags("c")), (json!([["12", "c"]]), "HARD".into()));
    shelf.undo();
    assert!(idle(&mut shelf.all));
    assert_eq!(shelf.both("c"), "/* HARD */ = HARD");
}

#[test]
fn tags_of_several_publishes_wait_again() {
    let room = Room::new();
    let mut all = room.open();
    let sent = |all: &mut MyTags, now: i64| {
        plan(all);
        ok(all, json!({"do": "sent", "turn": crate::turns::tests::begin(&room.0, now)}));
    };
    let id = ok(&mut all, json!({"do": "create", "group": 3, "name": "NEW"}))["id"].as_u64().unwrap() as Id;
    ok(&mut all, json!({"do": "tick", "tag": id, "on": true, "tracks": ["a", "b"]}));
    ok(&mut all, json!({"do": "rename", "id": 10, "name": "VOICE"}));
    sent(&mut all, 10);
    let tags = |named: &'static str| [(10, 3, "VOICE"), (11, 3, "RAP"), (12, 3, "BASS"), (DANCE, 6, "DANCE"), (20, 6, "FOOT"), (id, 3, named)];
    room.library(&tags("NEW"), &[("a", &[10, 11, id]), ("b", &[11, id]), ("c", &[]), ("d", &[DANCE, 10])], &[99]);
    let mut all = room.renewed(&mut all);
    assert!(idle(&mut all));
    ok(&mut all, json!({"do": "rename", "id": id, "name": "NEWER"}));
    ok(&mut all, json!({"do": "tick", "tag": id, "on": false, "tracks": ["b"]}));
    ok(&mut all, json!({"do": "tick", "tag": 12, "on": true, "tracks": ["c"]}));
    sent(&mut all, 20);
    room.library(&tags("NEWER"), &[("a", &[10, 11, id]), ("b", &[11]), ("c", &[12]), ("d", &[DANCE, 10])], &[99]);
    let mut all = room.renewed(&mut all);
    assert!(idle(&mut all));
    ok(&mut all, crate::turns::tests::back(&room.0, 5, 30));
    room.library(&[(10, 3, "VOX"), (11, 3, "RAP"), (12, 3, "BASS"), (DANCE, 6, "DANCE"), (20, 6, "FOOT")], &[("a", &[10, 11]), ("b", &[11]), ("c", &[]), ("d", &[DANCE, 10])], &[99]);
    let mut all = room.renewed(&mut all);
    let found = plan(&mut all);
    assert_eq!((found["create"][0]["name"].clone(), found["create"].as_array().unwrap().len(), found["rename"].clone()), (json!("NEWER"), 1, json!([{"id": "10", "was": "VOX", "name": "VOICE"}])));
    let mut on: Vec<String> = found["on"].as_array().unwrap().iter().map(|t| t[1].as_str().unwrap().into()).collect();
    on.sort();
    assert_eq!((on, found["off"].clone()), (vec!["a".to_owned(), "c".to_owned()], json!([])));
    ok(&mut all, crate::turns::tests::back(&room.0, 29, 40));
    room.library(&tags("NEWER"), &[("a", &[10, 11, id]), ("b", &[11]), ("c", &[12]), ("d", &[DANCE, 10])], &[99]);
    let mut all = room.renewed(&mut all);
    assert!(idle(&mut all) && all.now.now.tags.is_empty() && all.now.now.ticks.is_empty());
}
