use super::commands::{all, find};
use super::keys::{refused, Layout, Stroke, COMMAND, OPTION, SHIFT};
use super::store::{mappings, Outcome, Plan, Shelf, Template};
use serde_json::{json, Value as V};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Room(PathBuf);

impl Room {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let folder = std::env::temp_dir().join(format!("nu-keys-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
    fn file(&self) -> PathBuf {
        self.0.join("keyboard.json")
    }
    fn saved(&self) -> V {
        serde_json::from_slice(&std::fs::read(self.file()).unwrap()).unwrap()
    }
    fn shelf(&self) -> Shelf {
        let mut shelf = Shelf::default();
        shelf.open(&layout(), &home("Profiles/Keyboard/rekordbox.json"), Some(self.file()));
        shelf
    }
    fn kept(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.to_string_lossy().contains(".damaged-")).collect()
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn home(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join(path)
}

fn layout() -> PathBuf {
    home("Profiles/Keyboard/ZK_Split_Qwerty.mappings")
}

fn key(text: &str) -> Stroke {
    Stroke::read(text, &HashMap::new()).unwrap_or_else(|| panic!("{text}"))
}

fn id(name: &str) -> usize {
    find(name).unwrap_or_else(|| panic!("{name}"))
}

fn keys(plan: &Plan, name: &str) -> Vec<String> {
    plan.0[id(name)].iter().map(Stroke::write).collect()
}

fn owner(plan: &Plan, stroke: &str) -> Option<&'static str> {
    plan.owner(&key(stroke), false).map(|command| all()[command].name.as_str())
}

fn above(plan: &Plan, stroke: &str) -> Option<&'static str> {
    plan.owner(&key(stroke), true).map(|command| all()[command].name.as_str())
}

fn live(plan: &Plan, name: &str, four: bool) -> Vec<String> {
    plan.live(four)[id(name)].iter().flatten().map(Stroke::write).collect()
}

fn once(plan: &Plan) {
    let mut seen = HashSet::new();
    for (command, keys) in all().iter().zip(&plan.0) {
        for key in keys {
            assert!(seen.insert((command.upper(), key.clone())), "{} twice", key.write());
            assert!(command.fixed || refused(key, !command.apart).is_none(), "{} on {}", key.write(), command.name);
        }
    }
}

fn set(shelf: &mut Shelf, name: &str, old: Option<&str>, new: &str, how: &str) -> Outcome {
    shelf.set(id(name), old.map(key).as_ref(), key(new), how).unwrap()
}

#[test]
fn every_command_is_named_once_and_says_what_it_does() {
    let (mut names, mut ids) = (HashSet::new(), HashSet::new());
    for command in all() {
        assert!(names.insert(&command.name), "{}", command.name);
        assert!(ids.insert(&command.id), "{}", command.id);
        assert!((!command.short.is_empty() || command.badge.is_some() || command.act.starts_with("jump.")) && !command.long.is_empty() && !command.label.is_empty(), "{}", command.name);
        assert_eq!(command.name, if command.act != command.name { format!("{}.{}", command.act, command.deck) } else { command.act.clone() });
    }
    for button in crate::midi::buttons() {
        let (name, label, deck) = (button.name.as_str(), &button.label, button.deck);
        if name != "jog.touch" {
            assert!(find(name).is_some() || deck && find(&format!("{name}.1")).zip(find(&format!("{name}.2"))).is_some(), "{name} {label}");
        }
    }
    for (name, group) in [("play.1", "deck"), ("memory.show.2", "hotcue"), ("loop.new.1", "loop"), ("search", "browser"), ("rows.larger", "view"), ("load.1", "deck"), ("zoom.reset", "view")] {
        assert_eq!(all()[id(name)].group, group, "{name}");
    }
    assert_eq!(all()[id("play.1")].label, "Play / pause");
    assert_eq!(all()[id("play.2")].id, "3106");
    assert_eq!((all()[id("play.4")].id.as_str(), all()[id("load.4")].act.as_str(), all()[id("load.4")].deck), ("3306", "load", 4));
    assert_eq!(all()[id("load.2")].act, "load");
}

#[test]
fn strokes_read_and_write_the_same_way() {
    for (text, mods, name) in [
        ("shift + command + u", SHIFT | COMMAND, "u"), ("command + +", COMMAND, "="), ("shift + -", SHIFT, "-"), ("shift + :", SHIFT, ";"),
        ("Shift+Alt+F10", SHIFT | OPTION, "F10"), ("spacebar", 0, "spacebar"), ("+", 0, "="), ("numpad +", 0, "numpad +"), ("command + numpad +", COMMAND, "numpad +"),
        ("cursor left", 0, "cursor left"), ("`", 0, "`"),
    ] {
        let stroke = key(text);
        assert_eq!((stroke.mods, stroke.key.as_str()), (mods, name), "{text}");
        assert_eq!(key(&stroke.write()), stroke, "{text}");
    }
    assert_eq!(key("shift+command+u").write(), "shift + command + u");
    assert_eq!(key("command + =").write(), "command + +");
    assert!(["", "shift + ", "shift", "ø", "two keys", "command + shift"].iter().all(|text| Stroke::read(text, &HashMap::new()).is_none()));
}

#[test]
fn zk_keeps_every_key_it_had() {
    let room = Room::new();
    let shelf = room.shelf();
    let plan = shelf.plan();
    assert_eq!((shelf.chosen, shelf.note.as_str()), (Template::Zk, ""));
    once(&plan);
    let file = mappings(&std::fs::read(layout()).unwrap()).unwrap();
    let mut kept = 0;
    for (code, words, text) in &file.rows {
        if code.starts_with('f') || matches!(code.as_str(), "30a7" | "31a7") {
            continue;
        }
        let at = plan.owner(&key(text), false);
        if matches!(code.as_str(), "3024" | "3124") {
            assert_eq!(at, None, "{words}");
            continue;
        }
        if matches!(code.as_str(), "303b" | "313b" | "303f" | "313f" | "b129" | "b12a") {
            assert_ne!(at.map(|at| all()[at].id.as_str()), Some(code.as_str()), "{words} {text}");
            continue;
        }
        assert_eq!(at.map(|at| all()[at].id.as_str()), Some(code.as_str()), "{words} {text}");
        kept += 1;
    }
    assert_eq!(kept, 89);
    for (stroke, name) in [("y", "loop.2"), ("5", "hotcue.e.1"), ("0", "hotcue.e.2"), ("command + t", "tag"), ("shift + command + e", "filter"), ("q", "effect.toggle.1"), ("p", "effect.toggle.2"),
        ("`", "headphone.toggle.1"), ("/", "headphone.toggle.2"), ("v", "play.1"), ("option + cursor left", "load.1"), ("option + cursor right", "load.2"), ("z", "memory.show.1"), (".", "memory.show.2"), ("x", "hotcue.panel.c.1"), (",", "hotcue.panel.c.2"),
        ("ctrl + shift + d", "memory.clear.1"), ("ctrl + shift + k", "memory.clear.2"), ("backspace", "remove"), ("command + backspace", "remove.all"), ("command + z", "undo"), ("shift + command + z", "redo"), ("command + ,", "settings"),
        ("return", "browse.open"), ("command + a", "select.all"), ("command + =", "rows.larger")] {
        assert_eq!(owner(&plan, stroke), Some(name), "{stroke}");
    }
    for stroke in ["c", "b", "m", "d", "k"] {
        assert_eq!(owner(&plan, stroke), None, "{stroke}");
    }
    assert!(!room.file().exists());
}

#[test]
fn shift_is_decks_3_and_4_with_any_number_of_decks() {
    let room = Room::new();
    let mut shelf = room.shelf();
    let plan = shelf.plan();
    let rows = [
        ("play", "shift + spacebar", "shift + n"), ("cue", "shift + a", "shift + ;"), ("load", "shift + cursor left", "shift + cursor right"),
        ("hotcue.a", "shift + 1", "shift + 6"), ("hotcue.b", "shift + 2", "shift + 7"), ("hotcue.c", "shift + 3", "shift + 8"), ("hotcue.d", "shift + 4", "shift + 9"), ("hotcue.e", "shift + 5", "shift + 0"),
        ("load.next", "shift + g", "shift + h"), ("jump.back", "shift + s", "shift + j"), ("jump.forward", "shift + f", "shift + l"), ("memory.previous", "shift + w", "shift + u"), ("memory.next", "shift + r", "shift + o"),
        ("effect.toggle", "shift + q", "shift + p"), ("grid.set", "shift + e", "shift + i"), ("loop", "shift + t", "shift + y"),
        ("headphone.toggle", "shift + `", "shift + /"), ("memory.show", "shift + z", "shift + ."), ("hotcue.panel.c", "shift + x", "shift + ,"),
    ];
    let mut count = 0;
    for (act, left, right) in rows {
        for (deck, stroke) in [(3, left), (4, right)] {
            let name = format!("{act}.{deck}");
            let own: Vec<_> = [Some(stroke), (name == "play.3").then_some("shift + v")].into_iter().flatten().map(String::from).collect();
            assert_eq!((keys(&plan, &name), live(&plan, &name, true)), (own.clone(), own.clone()), "{name}");
            assert_eq!(above(&plan, stroke), Some(name.as_str()));
            assert!(live(&plan, &name, false).is_empty(), "{name}");
            let base: Vec<_> = own.iter().map(|key| if act == "load" { key.replace("shift", "option") } else { key.replace("shift + ", "") }).collect();
            assert_eq!(keys(&plan, &format!("{act}.{}", deck - 2)), base, "{name}");
            count += own.len();
        }
    }
    assert_eq!(all().iter().zip(&plan.0).filter(|(command, _)| command.upper()).map(|(_, keys)| keys.len()).sum::<usize>(), count);
    let plain = |stroke: &Stroke| stroke.mods == SHIFT;
    for (command, keys) in all().iter().zip(plan.live(true)) {
        assert!(!matches!(command.deck, 1 | 2) || !keys.iter().flatten().any(plain), "{}", command.name);
    }
    for count in [2, 4] {
        shelf.four = count > 2;
        assert!(shelf.wide());
    }
    shelf.four = false;
    shelf.choose(Template::Rekordbox).unwrap();
    assert!(!shelf.wide());
    shelf.choose(Template::Zk).unwrap();
    for (name, two, four) in [
        ("start.1", "shift + a", "ctrl + shift + a"), ("jump.small.back.1", "shift + s", "ctrl + shift + s"), ("jump.small.forward.2", "shift + l", "ctrl + shift + l"), ("tempo.down.1", "shift + w", "ctrl + shift + w"),
        ("master.2", "shift + o", "ctrl + shift + o"), ("loop.new.2", "shift + u", "ctrl + shift + u"), ("keylock.1", "shift + 5", "ctrl + shift + 5"), ("headphone.toggle.1", "`", "`"), ("headphone.toggle.2", "/", "/"), ("loop.half.2", "shift + n", "ctrl + shift + n"),
        ("loop.half.1", "shift + g", "ctrl + shift + g"), ("start.2", "shift + h", "ctrl + shift + h"), ("load.next.1", "g", "g"), ("load.next.2", "h", "h"),
        ("master.1", "shift + q", "ctrl + shift + q"), ("tempo.down.2", "shift + i", "ctrl + shift + i"), ("loop.new.1", "shift + e", "ctrl + shift + e"), ("loop.double.1", "shift + t", "ctrl + shift + t"), ("pads", "shift + z", "ctrl + shift + z"), ("load.1", "option + cursor left", "option + cursor left"), ("play.2", "n", "n"), ("hotcue.a.2", "6", "6"), ("double.1", "shift + command + cursor left", "shift + command + cursor left"),
    ] {
        assert_eq!((live(&plan, name, false), live(&plan, name, true)), (vec![two.to_string()], vec![four.to_string()]), "{name}");
    }
    for four in [false, true] {
        let shown: Vec<_> = plan.live(four).into_iter().flatten().flatten().collect();
        assert_eq!(shown.iter().collect::<HashSet<_>>().len(), shown.len());
        let lower: usize = all().iter().zip(&plan.0).filter(|(command, _)| !command.upper()).map(|(_, keys)| keys.len()).sum();
        assert_eq!(shown.len(), lower + if four { count } else { 0 }, "every function still has its key");
    }
    shelf.start(Template::Zk).unwrap();
    assert!(shelf.wide());
    assert!(matches!(set(&mut shelf, "play.3", Some("shift + spacebar"), "spacebar", "ask"), Outcome::Done));
    assert!(matches!(set(&mut shelf, "cue.3", None, "spacebar", "ask"), Outcome::Taken(owner) if all()[owner].name == "play.3"));
    set(&mut shelf, "sync.2", None, "ctrl + spacebar", "ask");
    let plan = shelf.plan();
    assert_eq!((live(&plan, "play.1", false), live(&plan, "play.1", true)), (vec!["spacebar".to_string(), "v".into()], vec!["v".to_string()]));
    assert_eq!(live(&plan, "headphone.toggle.1", true), ["`"]);
    assert_eq!(room.shelf().plan(), plan);
    shelf.reset(id("play.3")).unwrap();
    assert_eq!(keys(&shelf.plan(), "play.3"), ["shift + spacebar", "shift + v"]);
    assert!(matches!(set(&mut shelf, "loop.1", Some("t"), "shift + n", "ask"), Outcome::Taken(owner) if all()[owner].name == "play.4"));
    set(&mut shelf, "loop.1", Some("t"), "shift + n", "swap");
    assert_eq!((keys(&shelf.plan(), "loop.1"), keys(&shelf.plan(), "play.4")), (vec!["shift + n".to_string()], vec!["t".to_string()]));
    assert_eq!(live(&shelf.plan(), "loop.half.2", true), ["ctrl + shift + n"]);
    once(&shelf.plan());
    let theirs = room.0.join("four.mappings");
    std::fs::write(&theirs, "<PROPERTIES><KEYMAPPINGS><MAPPING commandId=\"3206\" description=\"Play/Pause\" key=\"V\"/><MAPPING commandId=\"321f\" description=\"Set Hot Cue B\" key=\"shift + @\"/><MAPPING commandId=\"327f\" description=\"Set Hot Cue E\" key=\"shift + 5\"/><MAPPING commandId=\"3406\" description=\"Play/Pause\" key=\"M\"/><MAPPING commandId=\"34a4\" description=\"Backward 8 bars\" key=\"shift + J\"/></KEYMAPPINGS></PROPERTIES>").unwrap();
    assert_eq!(shelf.import(&theirs).unwrap(), "5 shortcuts imported.");
    let plan = shelf.plan();
    for (name, stroke) in [("play.3", "v"), ("hotcue.b.3", "shift + 2"), ("hotcue.e.3", "shift + 5"), ("play.4", "m"), ("jump.back.4", "shift + j")] {
        assert_eq!(keys(&plan, name), [stroke], "{name}");
    }
}

#[test]
fn rekordbox_has_its_own_defaults() {
    let room = Room::new();
    let mut shelf = room.shelf();
    shelf.choose(Template::Rekordbox).unwrap();
    let plan = shelf.plan();
    once(&plan);
    let table: V = serde_json::from_slice(&std::fs::read(home("Profiles/Keyboard/rekordbox.json")).unwrap()).unwrap();
    for (name, wanted) in table["keys"].as_object().unwrap() {
        let wanted: Vec<_> = wanted.as_array().unwrap().iter().map(|text| key(text.as_str().unwrap())).collect();
        assert_eq!(plan.0[id(name)], wanted, "{name}");
    }
    for (stroke, name) in [("z", "play.1"), ("n", "play.2"), ("a", "cue.1"), ("h", "cue.2"), ("q", "sync.1"), ("spacebar", "decks"), ("shift + e", "tempo.up.1"), ("option + ;", "grid.show.2"), ("command + 0", "loop.beats.8.2"), ("command + z", "undo")] {
        assert_eq!(owner(&plan, stroke), Some(name), "{stroke}");
    }
    assert!(plan.0[id("tag")].is_empty() && plan.0[id("effect.toggle.1")].is_empty());
    shelf.choose(Template::User).unwrap();
    assert_eq!(shelf.plan(), plan);
    assert!(shelf.moved().is_empty() && !shelf.undoable());
    assert_eq!(room.saved(), json!({"schema": 1, "template": "user"}));
}

#[test]
fn clashes_are_said_and_solved() {
    let room = Room::new();
    let mut shelf = room.shelf();
    shelf.choose(Template::User).unwrap();
    assert!(matches!(set(&mut shelf, "play.1", Some("z"), "g", "ask"), Outcome::Taken(owner) if all()[owner].name == "loop.1"));
    assert!(!shelf.undoable());
    set(&mut shelf, "play.1", Some("z"), "g", "swap");
    let plan = shelf.plan();
    assert_eq!((keys(&plan, "play.1"), keys(&plan, "loop.1")), (vec!["g".into()], vec!["z".into()]));
    let mut moved: Vec<_> = shelf.moved().into_iter().map(|at| all()[at].name.as_str()).collect();
    moved.sort();
    assert_eq!(moved, ["loop.1", "play.1"]);
    set(&mut shelf, "cue.1", None, "z", "replace");
    let plan = shelf.plan();
    assert_eq!((keys(&plan, "cue.1"), keys(&plan, "loop.1")), (vec!["a".to_string(), "z".into()], vec![]));
    once(&plan);
    assert!(matches!(set(&mut shelf, "cue.1", Some("a"), "z", "ask"), Outcome::Done));
    assert_eq!(keys(&shelf.plan(), "cue.1"), ["z"]);
    assert!(matches!(set(&mut shelf, "cue.1", None, "z", "ask"), Outcome::Done));
    assert_eq!(keys(&shelf.plan(), "cue.1"), ["z"]);
    shelf.reset(id("play.1")).unwrap();
    assert_eq!(keys(&shelf.plan(), "play.1"), Vec::<String>::new());
    shelf.reset(id("cue.1")).unwrap();
    shelf.reset(id("play.1")).unwrap();
    shelf.reset(id("loop.1")).unwrap();
    assert!(shelf.moved().is_empty());
    shelf.choose(Template::Rekordbox).unwrap();
    let factory = shelf.plan();
    shelf.choose(Template::User).unwrap();
    assert_eq!(shelf.plan(), factory);
}

const PAGES: [&str; 1] = ["command + r"];

#[test]
fn fixed_keys_are_refused_with_a_reason() {
    let room = Room::new();
    let mut shelf = room.shelf();
    for text in ["escape", "shift + escape", "tab", "command + q", "command + w", "command + h", "command + m", "command + ,", "command + z"] {
        for name in ["play.1", "find"] {
            assert!(matches!(set(&mut shelf, name, None, text, "replace"), Outcome::Refused(why) if why.ends_with('.')), "{text}");
        }
    }
    for text in PAGES {
        assert!(matches!(set(&mut shelf, "find", None, text, "replace"), Outcome::Refused(why) if why.ends_with('.')), "{text}");
        assert_eq!(refused(&key(text), true).is_none(), !text.starts_with("shift"), "{text}");
    }
    assert!(matches!(set(&mut shelf, "undo", Some("command + z"), "x", "ask"), Outcome::Refused(_)));
    shelf.clear(id("undo"), None).unwrap();
    assert!(!shelf.undoable() && !room.file().exists());
    assert_eq!(shelf.chosen, Template::Zk);
}

#[test]
fn changes_survive_a_restart_and_undo_one_by_one() {
    let room = Room::new();
    let mut shelf = room.shelf();
    shelf.start(Template::Zk).unwrap();
    set(&mut shelf, "play.1", None, "F5", "ask");
    shelf.clear(id("cue.1"), None).unwrap();
    set(&mut shelf, "sync.1", None, "a", "ask");
    let again = room.shelf();
    assert_eq!(again.chosen, Template::User);
    assert_eq!(again.plan(), shelf.plan());
    assert_eq!(keys(&again.plan(), "play.1"), ["spacebar", "v", "F5"]);
    assert_eq!(owner(&again.plan(), "a"), Some("sync.1"));
    assert_eq!(again.moved(), [id("play.1"), id("sync.1")]);
    shelf.choose(Template::Rekordbox).unwrap();
    assert!(shelf.undo().unwrap());
    assert_eq!(shelf.chosen, Template::Rekordbox);
    shelf.choose(Template::User).unwrap();
    assert!(keys(&shelf.plan(), "sync.1").is_empty());
    assert!(shelf.undo().unwrap() && shelf.undo().unwrap());
    assert_eq!(keys(&shelf.plan(), "cue.1"), ["a"]);
    assert_eq!(keys(&shelf.plan(), "play.1"), ["spacebar", "v"]);
    assert!(shelf.undo().unwrap());
    assert_eq!(shelf.chosen, Template::Zk);
    assert!(!shelf.undo().unwrap());
    assert_eq!(room.shelf().chosen, Template::Zk);
    shelf.start(Template::Rekordbox).unwrap();
    assert!(!shelf.undoable());
    assert_eq!(room.saved(), json!({"schema": 1, "template": "user"}));
}

#[test]
fn a_damaged_file_is_kept_and_a_newer_one_left_alone() {
    let room = Room::new();
    for bytes in [&b"{\"schema\":1,\"user\":{\"ke"[..], b"[]", b"", b"\xff\xfe\x00", b"{\"template\":\"user\"}"] {
        std::fs::write(room.file(), bytes).unwrap();
        let shelf = room.shelf();
        assert_eq!(shelf.chosen, Template::Zk);
        assert!(shelf.note.contains("kept"), "{}", shelf.note);
        assert!(!room.file().exists());
        let kept = room.kept();
        assert_eq!((kept.len(), std::fs::read(&kept[0]).unwrap()), (1, bytes.to_vec()));
        std::fs::remove_file(&kept[0]).unwrap();
    }
    let newer = json!({"schema": 2, "template": "user", "user": {"moods": []}}).to_string();
    std::fs::write(room.file(), &newer).unwrap();
    let mut shelf = room.shelf();
    assert!(shelf.note.contains("newer"));
    set(&mut shelf, "play.1", None, "F5", "ask");
    assert_eq!(shelf.chosen, Template::User);
    assert_eq!(std::fs::read_to_string(room.file()).unwrap(), newer);
}

#[test]
fn an_older_file_gets_the_commands_it_never_heard_of() {
    let room = Room::new();
    let saved = json!({"schema": 1, "template": "user", "user": {"base": "rekordbox", "keys": {
        "play.1": ["x", "command + q", "nonsense", 7], "cue.1": ["q"], "slip.toggle.1": ["s"], "undo": ["F1"], "loop.1": []
    }}});
    std::fs::write(room.file(), saved.to_string()).unwrap();
    let mut shelf = room.shelf();
    let plan = shelf.plan();
    once(&plan);
    assert_eq!(keys(&plan, "play.1"), ["x"]);
    assert_eq!(keys(&plan, "sync.1"), Vec::<String>::new());
    assert_eq!(keys(&plan, "play.2"), ["n"]);
    assert_eq!(keys(&plan, "undo"), ["command + z"]);
    assert_eq!(keys(&plan, "loop.1"), Vec::<String>::new());
    set(&mut shelf, "find", None, "F6", "ask");
    let saved = room.saved();
    assert_eq!(saved["user"]["keys"]["slip.toggle.1"], json!(["s"]));
    assert_eq!(saved["user"]["keys"]["loop.1"], json!([]));
    assert!(saved["user"]["keys"].get("undo").is_none());
}

#[test]
fn files_come_and_go() {
    let room = Room::new();
    let mut shelf = room.shelf();
    let said = shelf.import(&layout()).unwrap();
    assert_eq!(said, "96 shortcuts imported. 16 functions are not in NU CRATE.");
    let plan = shelf.plan();
    once(&plan);
    assert_eq!(owner(&plan, "spacebar"), Some("play.1"));
    assert_eq!(owner(&plan, "d"), Some("memory.set.1"));
    assert_eq!(owner(&plan, "backspace"), Some("remove"));
    assert_eq!(owner(&plan, "command + z"), Some("undo"));
    let out = room.0.join("mine.json");
    shelf.export(&out).unwrap();
    shelf.start(Template::Rekordbox).unwrap();
    assert_ne!(shelf.plan(), plan);
    shelf.import(&out).unwrap();
    assert_eq!(shelf.plan(), plan);
    for bytes in [&b"hello"[..], b"{\"schema\":1}", b"<PROPERTIES></PROPERTIES>", b"{\"schema\":1,\"keys\":{}}"] {
        std::fs::write(&out, bytes).unwrap();
        assert!(shelf.import(&out).is_err());
        assert_eq!(shelf.plan(), plan);
    }
    let odd = "<PROPERTIES><VALUE name=\"keyMappingName\" val=\"A &amp; B\"/><VALUE name=\"x\"><KEYMAPPINGS><MAPPING commandId=\"3006\" description=\"a > b\" key=\"shift + &quot;\"/><MAPPING key='command + q' commandId='3007'/></KEYMAPPINGS></VALUE></PROPERTIES>";
    let found = mappings(odd.as_bytes()).unwrap();
    assert_eq!(found.name, "A & B");
    std::fs::write(&out, odd).unwrap();
    assert_eq!(shelf.import(&out).unwrap(), "1 shortcut imported. 1 function is not in NU CRATE.");
    assert_eq!(owner(&shelf.plan(), "shift + '"), Some("play.1"));
}

#[test]
fn a_failed_save_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let room = Room::new();
    let mut shelf = room.shelf();
    let before = shelf.plan();
    let lock = |mode| std::fs::set_permissions(&room.0, std::fs::Permissions::from_mode(mode)).unwrap();
    lock(0o500);
    assert!(shelf.choose(Template::Rekordbox).is_err());
    assert!(shelf.set(id("play.1"), None, key("F5"), "ask").is_err());
    assert_eq!((shelf.chosen, shelf.undoable()), (Template::Zk, false));
    assert_eq!(shelf.plan(), before);
    lock(0o700);
    std::fs::create_dir(room.file()).unwrap();
    lock(0o500);
    let mut shelf = room.shelf();
    assert!(shelf.note.contains("not saved"), "{}", shelf.note);
    shelf.choose(Template::Rekordbox).unwrap();
    assert_eq!(shelf.chosen, Template::Rekordbox);
    lock(0o700);
}

fn typed(changes: &[(u16, char)]) -> HashMap<u16, char> {
    let plain = [(0, 'a'), (1, 's'), (2, 'd'), (3, 'f'), (4, 'h'), (5, 'g'), (6, 'z'), (7, 'x'), (8, 'c'), (9, 'v'), (10, '§'), (11, 'b'), (12, 'q'), (13, 'w'), (14, 'e'), (15, 'r'),
        (16, 'y'), (17, 't'), (18, '1'), (19, '2'), (20, '3'), (21, '4'), (22, '6'), (23, '5'), (24, '='), (25, '9'), (26, '7'), (27, '-'), (28, '8'), (29, '0'), (30, ']'), (31, 'o'), (32, 'u'),
        (33, '['), (34, 'i'), (35, 'p'), (37, 'l'), (38, 'j'), (39, '\''), (40, 'k'), (41, ';'), (42, '\\'), (43, ','), (44, '/'), (45, 'n'), (46, 'm'), (47, '.'), (50, '`')];
    let mut types: HashMap<_, _> = plain.into_iter().collect();
    types.extend(changes.iter().copied());
    types
}

#[test]
fn keys_land_on_sensible_places_on_other_keyboards() {
    let us = Layout::new(&typed(&[]));
    for (code, name) in [(0, "a"), (41, ";"), (24, "="), (27, "-"), (50, "`"), (18, "1"), (49, "spacebar"), (123, "cursor left"), (109, "F10")] {
        assert_eq!(us.names[&code], name);
    }
    assert_eq!(us.caps["a"], "A");
    let norwegian = Layout::new(&typed(&[(10, '\''), (24, '´'), (27, '+'), (30, '¨'), (33, 'å'), (39, 'æ'), (41, 'ø'), (42, '@'), (44, '-'), (50, '<')]));
    for (code, name) in [(41, ";"), (39, "'"), (33, "["), (27, "="), (44, "-"), (50, "`"), (6, "z"), (29, "0")] {
        assert_eq!(norwegian.names[&code], name, "{code}");
    }
    for (name, cap) in [(";", "Ø"), ("'", "Æ"), ("[", "Å"), ("=", "+"), ("-", "-"), ("`", "<")] {
        assert_eq!(norwegian.caps[name], cap, "{name}");
    }
    assert_eq!(Stroke::read("shift + Ø", &norwegian.typed), Some(key("shift + ;")));
    let german = Layout::new(&typed(&[(6, 'y'), (16, 'z'), (41, 'ö'), (39, 'ä'), (33, 'ü'), (27, 'ß'), (24, '´'), (30, '+'), (44, '-'), (42, '#'), (10, '^'), (50, '<')]));
    assert_eq!((german.names[&6].as_str(), german.names[&16].as_str(), german.names[&30].as_str(), german.names[&44].as_str()), ("y", "z", "=", "-"));
    let french = Layout::new(&typed(&[(0, 'q'), (12, 'a'), (6, 'w'), (13, 'z'), (41, 'm'), (46, ','), (18, '&'), (19, 'é'), (43, ';'), (47, ':'), (44, '=')]));
    assert_eq!((french.names[&12].as_str(), french.names[&0].as_str(), french.names[&41].as_str(), french.names[&18].as_str()), ("a", "q", "m", "1"));
    for layout in [us, norwegian, german, french] {
        let names: HashSet<_> = layout.names.values().collect();
        assert_eq!(names.len(), layout.names.len());
    }
}

#[test]
fn slip_and_hiding_the_decks_have_no_key_in_zk_split() {
    let plan = Room::new().shelf().plan();
    for name in ["slip.1", "slip.2", "slip.3", "slip.4", "decks"] {
        assert!(find(name).is_some() && keys(&plan, name).is_empty(), "{name}");
    }
}

#[test]
fn some_commands_wait_for_their_button() {
    let plan = Room::new().shelf().plan();
    for (name, key) in [("key.sync", "shift + 4"), ("stem.vocals", "option + 2"), ("stem.reset", "shift + option + 1")] {
        let known = find(&format!("{name}.1")).is_some();
        assert_eq!(known, crate::midi::buttons().any(|button| button.name == name), "{name}");
        if known {
            assert_eq!(keys(&plan, &format!("{name}.1")), [key]);
        }
    }
}
