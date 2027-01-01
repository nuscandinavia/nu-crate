use crate::smart::tests::{file, track};

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str, lists: Value) -> Self {
        let folder = std::env::temp_dir().join(format!("nu-smart-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let it = Self(folder);
        it.library(lists);
        it
    }
    fn library(&self, lists: Value) {
        let tracks = vec![track("1", &[(GENRE, "DNB")], &[(RATING, 5)], &[(RELEASED, "2026-12-20")], &[]), track("2", &[(GENRE, "UKG")], &[], &[], &[]), track("3", &[(GENRE, "DNB")], &[], &[], &[12])];
        std::fs::write(self.0.join("smart.json"), file(tracks, lists)).unwrap();
    }
    fn open(&self) -> Smart {
        Smart::open(Some(self.0.clone()), true, days("2026-12-24").unwrap())
    }
    fn renewed(&self, old: &mut Smart) -> Smart {
        let mut next = self.open();
        next.take(old);
        next
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn rule(id: &str, genre: &str) -> String {
    format!("<NODE Id=\"{}\" LogicalOperator=\"1\" AutomaticUpdate=\"0\"><CONDITION PropertyName=\"genre\" Operator=\"1\" ValueUnit=\"\" ValueLeft=\"{genre}\" ValueRight=\"\"/></NODE>", signed(id))
}
fn shelves() -> Value {
    json!([["10", "Folder", "root", 1, 1, ""], ["11", "Plain", "root", 2, 0, ""], ["12", "Rolling", "root", 3, 4, rule("12", "DNB")], ["13", "Inside", "10", 1, 4, rule("13", "UKG")]])
}
fn call(smart: &mut Smart, ask: Value) -> Result<Value, String> {
    smart.ask(ask.to_string().as_bytes());
    let mut reply: Value = serde_json::from_slice(&smart.reply).unwrap();
    match reply["error"].as_str() {
        Some(why) => Err(why.to_owned()),
        None => Ok(reply["ok"].take()),
    }
}
fn ok(smart: &mut Smart, ask: Value) -> Value {
    call(smart, ask).unwrap()
}
fn tree(smart: &mut Smart) -> String {
    let state = ok(smart, json!({"do": "state"}));
    let mut rows: Vec<String> = state["lists"].as_array().unwrap().iter().map(|l| {
        let id = l["id"].as_str().unwrap();
        assert_eq!(l["name"], json!(smart.current(id).map(|face| face.name)));
        assert_eq!(l["parent"], smart.parent(id));
        let name = l["name"].as_str().map_or_else(|| l["id"].as_str().unwrap().to_owned(), str::to_owned);
        format!("{}/{}{}{}", l["parent"].as_str().unwrap(), l["order"], name, l["state"].as_str().map(|s| format!("!{s}")).unwrap_or_default())
    }).collect();
    rows.sort();
    rows.join(" ")
}
fn ids(smart: &Smart, id: &str) -> Vec<String> {
    smart.held[id].members.iter().map(|&at| smart.library.ids[at as usize].clone()).collect()
}
fn draft(name: &str, genre: &str) -> Value {
    json!({"name": name, "all": true, "rows": [{"property": "genre", "operator": 1, "left": genre}]})
}

#[test]
fn an_edit_moves_a_track_in_and_out() {
    let folder = Folder::new("live", shelves());
    let mut smart = folder.open();
    assert_eq!((ids(&smart, "12"), ids(&smart, "13")), (vec!["1".into(), "3".into()], vec!["2".to_owned()]));
    ok(&mut smart, json!({"do": "edits", "tracks": [{"id": "2", "genre": "dnb", "rating": 4}, {"id": "gone", "genre": "x"}]}));
    assert_eq!((ids(&smart, "12").len(), ids(&smart, "13").len()), (3, 0));
    ok(&mut smart, json!({"do": "edits", "tracks": [{"id": "2"}]}));
    assert_eq!((ids(&smart, "12").len(), ids(&smart, "13").len(), smart.library.base.len()), (2, 1, 0));
}

#[test]
fn lists_are_made_changed_moved_and_undone() {
    let folder = Folder::new("edit", shelves());
    let mut smart = folder.open();
    let start = tree(&mut smart);
    assert_eq!(start, "10/0Inside root/010 root/111 root/2Rolling");
    let new = ok(&mut smart, json!({"do": "save", "draft": draft("New", "UKG"), "parent": "10"}));
    let new = new.as_str().unwrap().to_owned();
    assert_eq!((tree(&mut smart), ids(&smart, &new)), ("10/0Inside 10/1New!new root/010 root/111 root/2Rolling".into(), vec!["2".to_owned()]));
    ok(&mut smart, json!({"do": "shift", "id": new, "by": -1}));
    ok(&mut smart, json!({"do": "copy", "id": "12"}));
    ok(&mut smart, json!({"do": "rename", "id": "12", "name": "Rolls"}));
    assert_eq!(tree(&mut smart), "10/0New!new 10/1Inside root/010 root/111 root/2Rolls!changed root/3Rolling copy!new");
    ok(&mut smart, json!({"do": "move", "id": "12", "parent": "10"}));
    assert_eq!(tree(&mut smart), "10/0New!new 10/1Inside 10/2Rolls!changed root/010 root/111 root/2Rolling copy!new");
    ok(&mut smart, json!({"do": "delete", "id": "13"}));
    assert_eq!(tree(&mut smart), "10/0New!new 10/1Rolls!changed root/010 root/111 root/2Rolling copy!new");
    let again = tree(&mut folder.open());
    assert_eq!(again, tree(&mut smart));
    let plan = ok(&mut smart, json!({"do": "plan"}));
    assert_eq!(plan["lists"].as_array().unwrap().len(), 4);
    for _ in 0..6 {
        assert_eq!(ok(&mut smart, json!({"do": "undo"})), json!(true));
    }
    assert_eq!((ok(&mut smart, json!({"do": "undo"})), tree(&mut smart), smart.locals.len()), (json!(false), start.clone(), 0));
    for _ in 0..6 {
        assert_eq!(ok(&mut smart, json!({"do": "redo"})), json!(true));
    }
    assert_eq!(tree(&mut smart), again);
    for _ in 0..6 {
        assert_eq!(ok(&mut smart, json!({"do": "undo"})), json!(true));
    }
    ok(&mut smart, json!({"do": "shift", "id": "12", "by": -1}));
    assert_eq!(ok(&mut smart, json!({"do": "redo"})), json!(false));
    assert_eq!(tree(&mut smart), "10/0Inside root/010 root/1Rolling!changed root/211");
    ok(&mut smart, json!({"do": "shift", "id": "12", "by": 1}));
    assert_eq!((tree(&mut smart), smart.locals.len()), (start, 0));
}

#[test]
fn an_edit_that_changes_nothing_leaves_no_trace() {
    let folder = Folder::new("same", shelves());
    let mut smart = folder.open();
    let open = ok(&mut smart, json!({"do": "open", "id": "12"}));
    ok(&mut smart, json!({"do": "save", "id": "12", "draft": open}));
    ok(&mut smart, json!({"do": "rename", "id": "12", "name": "Rolling"}));
    assert!(smart.locals.is_empty() && smart.past.is_empty());
    ok(&mut smart, json!({"do": "save", "id": "12", "draft": draft("Rolling", "UKG")}));
    assert_eq!(smart.locals.len(), 1);
    ok(&mut smart, json!({"do": "save", "id": "12", "draft": draft("Rolling", "DNB")}));
    assert!(smart.locals.is_empty());
    assert!(call(&mut smart, json!({"do": "save", "draft": draft(" ", "a")})).is_err());
    assert!(call(&mut smart, json!({"do": "save", "draft": {"name": "x", "all": true, "rows": []}})).is_err());
    assert_eq!(ok(&mut smart, json!({"do": "count", "draft": draft("", "UKG")}))["tracks"], 1);
    assert_eq!(call(&mut smart, json!({"do": "plan"})), Err("Rekordbox already has every intelligent playlist.".into()));
}

#[test]
fn a_written_list_settles_when_the_library_has_it() {
    let folder = Folder::new("written", shelves());
    let mut smart = folder.open();
    let new = ok(&mut smart, json!({"do": "save", "draft": draft("New", "UKG")})).as_str().unwrap().to_owned();
    ok(&mut smart, json!({"do": "delete", "id": "13"}));
    ok(&mut smart, json!({"do": "sent", "ids": [new, "13"]}));
    assert_eq!(tree(&mut smart), "root/010 root/111 root/2Rolling root/3New!written");
    assert!(call(&mut smart, json!({"do": "plan"})).is_err());
    assert_eq!(folder.open().locals.len(), 2);
    let text = smart.local(&new).unwrap().face.rule.clone();
    folder.library(json!([["10", "Folder", "root", 1, 1, ""], ["11", "Plain", "root", 2, 0, ""], ["12", "Rolling", "root", 3, 4, rule("12", "DNB")], [new, "New", "root", 4, 4, text]]));
    let mut next = folder.renewed(&mut smart);
    assert_eq!((tree(&mut next), next.locals.len()), ("root/010 root/111 root/2Rolling root/3New".into(), 0));
}

#[test]
fn a_restored_backup_brings_the_changes_back() {
    let folder = Folder::new("restored", shelves());
    let mut smart = folder.open();
    let new = ok(&mut smart, json!({"do": "save", "draft": draft("New", "UKG")})).as_str().unwrap().to_owned();
    ok(&mut smart, json!({"do": "rename", "id": "12", "name": "Rolls"}));
    ok(&mut smart, json!({"do": "delete", "id": "13"}));
    let one = ok(&mut smart, json!({"do": "plan", "ids": ["12"]}));
    assert_eq!((one["lists"].as_array().unwrap().len(), &one["lists"][0]["name"]), (1, &json!("Rolls")));
    let asked = ok(&mut smart, json!({"do": "changes"}));
    ok(&mut smart, json!({"do": "sent", "ids": [new, "12", "13"]}));
    let text = smart.local(&new).unwrap().face.rule.clone();
    folder.library(json!([["10", "Folder", "root", 1, 1, ""], ["11", "Plain", "root", 2, 0, ""], ["12", "Rolls", "root", 3, 4, rule("12", "DNB")], [new, "New", "root", 4, 4, text]]));
    let mut next = folder.renewed(&mut smart);
    assert!(next.locals.is_empty());
    let mut next = folder.renewed(&mut next);
    ok(&mut next, json!({"do": "rename", "id": new, "name": "Newer"}));
    ok(&mut next, json!({"do": "restored"}));
    folder.library(shelves());
    let mut last = folder.renewed(&mut next);
    let back = ok(&mut last, json!({"do": "changes"}));
    let words = |v: &Value| v["changes"].as_array().unwrap().iter().map(|c| format!("{} {}", c["id"], c["state"])).collect::<BTreeSet<_>>();
    assert_eq!(words(&back), words(&asked));
    assert_eq!((last.local(&new).unwrap().face.name.as_str(), last.last.len()), ("Newer", 0));
    assert_eq!(ok(&mut last, json!({"do": "plan"}))["lists"].as_array().unwrap().len(), 3);
}

#[test]
fn a_write_that_did_not_arrive_is_offered_again() {
    let folder = Folder::new("lost", shelves());
    let mut smart = folder.open();
    ok(&mut smart, json!({"do": "rename", "id": "12", "name": "Rolls"}));
    ok(&mut smart, json!({"do": "sent", "ids": ["12"]}));
    ok(&mut smart, json!({"do": "rename", "id": "12", "name": "Rolls 2"}));
    let plan = ok(&mut smart, json!({"do": "plan"}));
    assert_eq!(plan["lists"][0]["base"]["name"], "Rolls");
    ok(&mut smart, json!({"do": "undo"}));
    assert_eq!(tree(&mut smart), "10/0Inside root/010 root/111 root/2Rolls!written");
    let mut next = folder.renewed(&mut smart);
    assert_eq!(tree(&mut next), "10/0Inside root/010 root/111 root/2Rolls!changed");
}

#[test]
fn a_list_changed_in_both_places_waits_for_a_choice() {
    for mine in [true, false] {
        let folder = Folder::new(&format!("both-{mine}"), shelves());
        let mut smart = folder.open();
        ok(&mut smart, json!({"do": "rename", "id": "12", "name": "Mine"}));
        ok(&mut smart, json!({"do": "rename", "id": "13", "name": "Kept"}));
        folder.library(json!([["10", "Folder", "root", 1, 1, ""], ["12", "Theirs", "root", 3, 4, rule("12", "UKG")]]));
        let mut next = folder.renewed(&mut smart);
        let changes = ok(&mut next, json!({"do": "changes"}));
        assert_eq!((&changes["changes"][0]["state"], &changes["changes"][1]["state"]), (&json!("both"), &json!("both")));
        assert!(call(&mut next, json!({"do": "plan"})).unwrap_err().starts_with("Choose which version"));
        for id in ["12", "13"] {
            ok(&mut next, json!({"do": "keep", "id": id, "mine": mine}));
        }
        if mine {
            let plan = ok(&mut next, json!({"do": "plan"}));
            let acts: Vec<_> = plan["lists"].as_array().unwrap().iter().map(|l| (l["act"].as_str().unwrap(), l["name"].as_str().unwrap(), l["id"] == "13")).collect();
            assert_eq!(acts, [("change", "Mine", false), ("add", "Kept", false)]);
            assert_eq!(plan["lists"][0]["base"]["name"], "Theirs");
        } else {
            assert_eq!((tree(&mut next), next.locals.len()), ("root/010 root/1Theirs".into(), 0));
        }
    }
}

#[test]
fn damaged_and_newer_files_are_kept() {
    let folder = Folder::new("damaged", shelves());
    let path = folder.0.join(FILE);
    std::fs::write(&path, b"{\"version\":1,\"lists\":[").unwrap();
    let mut smart = folder.open();
    assert!(smart.note.as_deref().unwrap().contains("damaged"));
    ok(&mut smart, json!({"do": "rename", "id": "12", "name": "a"}));
    assert_eq!(std::fs::read_dir(&folder.0).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("smart-lists.damaged-")).count(), 1);
    std::fs::write(&path, b"{\"version\":2,\"lists\":[],\"more\":1}").unwrap();
    let mut smart = folder.open();
    assert!(call(&mut smart, json!({"do": "rename", "id": "12", "name": "b"})).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"{\"version\":2,\"lists\":[],\"more\":1}");
    assert_eq!(tree(&mut smart), "10/0Inside root/010 root/111 root/2Rolling");
}

#[test]
fn a_new_day_moves_the_window() {
    let text = "<NODE Id=\"12\" LogicalOperator=\"1\" AutomaticUpdate=\"0\"><CONDITION PropertyName=\"dateReleased\" Operator=\"6\" ValueUnit=\"day\" ValueLeft=\"5\" ValueRight=\"\"/></NODE>";
    let folder = Folder::new("day", json!([["12", "Fresh", "root", 1, 4, text]]));
    let mut smart = folder.open();
    assert_eq!(ids(&smart, "12"), ["1"]);
    ok(&mut smart, json!({"do": "day", "today": "2026-12-25"}));
    assert!(ids(&smart, "12").is_empty() && !smart.held["12"].drawn);
}

#[test]
fn rekordbox_allows_a_fixed_number() {
    let lists: Vec<Value> = (0..LIMIT).map(|n| json!([format!("{}", 1000 + n), "x", "root", n + 1, 4, rule("1", "a")])).collect();
    let folder = Folder::new("limit", json!(lists));
    let mut smart = folder.open();
    assert!(call(&mut smart, json!({"do": "copy", "id": "1000"})).unwrap_err().contains("128"));
    ok(&mut smart, json!({"do": "delete", "id": "1001"}));
    ok(&mut smart, json!({"do": "copy", "id": "1000"}));
}

#[test]
fn the_bridge_reads_and_edits() {
    let folder = Folder::new("bridge", shelves());
    let path = folder.0.as_os_str().as_bytes();
    unsafe {
        let smart = nu_studio_smart_open(path.as_ptr(), path.len(), true, b"2026-12-24".as_ptr(), 10);
        let mut size = 0;
        let ask = br#"{"do":"words"}"#;
        let reply = nu_studio_smart_ask(smart, ask.as_ptr(), ask.len(), &mut size);
        let words: Value = serde_json::from_slice(std::slice::from_raw_parts(reply, size)).unwrap();
        assert_eq!((words["ok"]["properties"].as_array().unwrap().len(), &words["ok"]["genres"]), (23, &json!(["DNB", "UKG"])));
        let members = nu_studio_smart_members(smart, b"12".as_ptr(), 2, &mut size);
        assert_eq!(std::slice::from_raw_parts(members, size), [0, 2]);
        assert!(nu_studio_smart_members(smart, b"99".as_ptr(), 2, &mut size).is_null() && size == 0);
        assert!(!nu_studio_smart_ask(smart, b"nonsense".as_ptr(), 8, &mut size).is_null());
        let next = nu_studio_smart_open(path.as_ptr(), path.len(), true, b"2026-12-24".as_ptr(), 10);
        nu_studio_smart_take(next, smart);
        nu_studio_smart_close(smart);
        nu_studio_smart_close(next);
        nu_studio_smart_close(std::ptr::null_mut());
        assert!(nu_studio_smart_ask(std::ptr::null_mut(), std::ptr::null(), 0, &mut size).is_null());
    }
}

#[test]
fn removed_tracks_leave_every_list_and_come_back() {
    let folder = Folder::new("without", shelves());
    let mut smart = folder.open();
    assert_eq!(ids(&smart, "12"), ["1", "3"]);
    assert_eq!(ok(&mut smart, json!({"do": "without", "ids": ["1", "unknown"]})), json!(1));
    assert_eq!((ids(&smart, "12"), ids(&smart, "13")), (vec!["3".to_owned()], vec!["2".to_owned()]));
    assert_eq!(ok(&mut smart, json!({"do": "count", "draft": draft("x", "DNB")}))["tracks"], json!(1));
    ok(&mut smart, json!({"do": "edits", "tracks": [{"id": "1", "genre": "UKG"}]}));
    assert_eq!(ids(&smart, "13"), ["2"]);
    assert_eq!(ok(&mut smart, json!({"do": "without", "ids": ["1", "unknown"]})), json!(0));
    assert_eq!(ok(&mut smart, json!({"do": "without", "ids": []})), json!(1));
    assert_eq!((ids(&smart, "12"), ids(&smart, "13")), (vec!["3".to_owned()], vec!["1".to_owned(), "2".to_owned()]));
}

#[test]
fn tags_set_in_the_app_count_in_rules_at_once() {
    let rule = |id: &str, op: u8| format!("<NODE Id=\"{}\" LogicalOperator=\"1\" AutomaticUpdate=\"0\"><CONDITION PropertyName=\"myTag\" Operator=\"{op}\" ValueUnit=\"\" ValueLeft=\"{}\" ValueRight=\"\"/></NODE>", signed(id), signed("4000000012"));
    let folder = Folder::new("tags", json!([["12", "With", "root", 1, 4, rule("12", 8)], ["13", "Without", "root", 2, 4, rule("13", 9)]]));
    let mut smart = folder.open();
    let members = |smart: &Smart| (smart.held["12"].members.clone(), smart.held["13"].members.clone());
    assert_eq!(members(&smart), (vec![], vec![0, 1, 2]));
    let on = json!({"do": "tags", "groups": [["MOOD", [[4000000012u32, "VOX"]]]], "links": [["1", [4000000012u32], []], ["3", [4000000012u32], [12]]]});
    assert_eq!(ok(&mut smart, on.clone()), json!(2));
    assert_eq!(members(&smart), (vec![0, 2], vec![1]));
    assert_eq!(ok(&mut smart, on), json!(0));
    assert_eq!(ok(&mut smart, json!({"do": "words"}))["tags"][0], json!({"id": "4000000012", "name": "VOX", "group": "MOOD", "gone": false}));
    assert_eq!(ok(&mut smart, json!({"do": "tags", "groups": [], "links": []})), json!(2));
    assert_eq!(members(&smart), (vec![], vec![0, 1, 2]));
}

#[test]
fn plays_from_a_stick_count_and_leave_again() {
    let list = format!("<NODE Id=\"{}\" LogicalOperator=\"1\" AutomaticUpdate=\"0\"><CONDITION PropertyName=\"counter\" Operator=\"3\" ValueUnit=\"\" ValueLeft=\"1\" ValueRight=\"\"/></NODE>", signed("12"));
    let folder = Folder::new("heard", json!([["12", "Played", "root", 1, 4, list]]));
    let mut smart = folder.open();
    assert!(ids(&smart, "12").is_empty());
    assert_eq!(ok(&mut smart, json!({"do": "heard", "plays": {"1": 2, "3": 1, "gone": 4}})), 1);
    assert_eq!(ids(&smart, "12"), ["1"]);
    ok(&mut smart, json!({"do": "edits", "tracks": [{"id": "1", "rating": 1}]}));
    ok(&mut smart, json!({"do": "heard", "plays": {"3": 2}}));
    assert_eq!(ids(&smart, "12"), ["3"]);
    let mut smart = folder.renewed(&mut smart);
    assert_eq!(ids(&smart, "12"), ["3"]);
    ok(&mut smart, json!({"do": "heard", "plays": {}}));
    assert!(ids(&smart, "12").is_empty());
}

#[test]
fn tracks_that_rekordbox_does_not_have_yet_follow_the_rules_too() {
    let folder = Folder::new("host", shelves());
    let mut smart = folder.open();
    let row = |id: &str, genre: &str| {
        let mut texts = [""; TEXTS];
        texts[GENRE] = genre;
        json!([id, texts, [17400, 200, 0, 0, 0, 2026], ["2026-12-24", "2026-12-24", ""], []])
    };
    let (before, other) = (ids(&smart, "12"), ids(&smart, "13"));
    assert_eq!(ok(&mut smart, json!({"do": "host", "rows": [row("90", "DNB"), row("1", "UKG"), row("91", "UKG")]})), json!(2));
    let with = |old: &[String], id: &str| old.iter().cloned().chain([id.to_owned()]).collect::<Vec<_>>();
    assert_eq!((ids(&smart, "12"), ids(&smart, "13")), (with(&before, "90"), with(&other, "91")));
    assert!(ok(&mut smart, json!({"do": "tracks"})).as_array().unwrap().contains(&json!("91")));
    ok(&mut smart, json!({"do": "edits", "tracks": [{"id": "91", "genre": "DNB"}]}));
    assert_eq!(ids(&smart, "13"), other);
    ok(&mut smart, json!({"do": "host", "rows": [row("91", "UKG")]}));
    assert_eq!((ids(&smart, "12"), ids(&smart, "13")), (before.clone(), with(&other, "91")));
    ok(&mut smart, json!({"do": "without", "ids": ["91"]}));
    assert_eq!(ids(&smart, "13"), other);
    ok(&mut smart, json!({"do": "without", "ids": []}));
    ok(&mut smart, json!({"do": "host", "rows": []}));
    assert_eq!((ids(&smart, "12"), ids(&smart, "13")), (before, other));
}

#[test]
fn lists_of_several_publishes_wait_again() {
    let folder = Folder::new("turns", shelves());
    let mut smart = folder.open();
    let base = |rolling: &str, more: Value| {
        let mut rows = json!([["10", "Folder", "root", 1, 1, ""], ["11", "Plain", "root", 2, 0, ""], ["12", rolling, "root", 3, 4, rule("12", "DNB")]]);
        rows.as_array_mut().unwrap().extend(more.as_array().unwrap().clone());
        rows
    };
    let new = ok(&mut smart, json!({"do": "save", "draft": draft("New", "UKG")})).as_str().unwrap().to_owned();
    let brief = ok(&mut smart, json!({"do": "save", "draft": draft("Brief", "UKG")})).as_str().unwrap().to_owned();
    ok(&mut smart, json!({"do": "sent", "ids": [new, brief], "turn": crate::turns::tests::begin(&folder.0, 10)}));
    let (one, two) = (smart.local(&new).unwrap().face.rule.clone(), smart.local(&brief).unwrap().face.rule.clone());
    folder.library(base("Rolling", json!([[new, "New", "root", 4, 4, one], [brief, "Brief", "root", 5, 4, two]])));
    let mut smart = folder.renewed(&mut smart);
    assert!(smart.locals.is_empty());
    ok(&mut smart, json!({"do": "rename", "id": new, "name": "Newer"}));
    ok(&mut smart, json!({"do": "delete", "id": brief}));
    ok(&mut smart, json!({"do": "rename", "id": "12", "name": "Rolls"}));
    ok(&mut smart, json!({"do": "sent", "ids": [new, brief, "12"], "turn": crate::turns::tests::begin(&folder.0, 20)}));
    let later = base("Rolls", json!([[new, "Newer", "root", 4, 4, one]]));
    folder.library(later.clone());
    let mut smart = folder.renewed(&mut smart);
    assert!(smart.locals.is_empty());
    ok(&mut smart, crate::turns::tests::back(&folder.0, 5, 30));
    folder.library(base("Rolling", json!([])));
    let mut smart = folder.renewed(&mut smart);
    let mut waits: Vec<(String, &str)> = smart.locals.iter().map(|l| (l.face.name.clone(), smart.state(l).word())).collect();
    waits.sort();
    assert_eq!(waits, [("Newer".to_owned(), "new"), ("Rolls".to_owned(), "changed")]);
    ok(&mut smart, crate::turns::tests::back(&folder.0, 29, 40));
    folder.library(later);
    let smart = folder.renewed(&mut smart);
    assert!(smart.locals.is_empty(), "{:?}", smart.locals);
}

#[test]
fn siblings_match_parent_scan() {
    fn check(smart: &mut Smart) {
        let rows = smart.tree();
        for parent in [ROOT, "10", "11", "14", "15", "missing", ""] {
            let want: Vec<_> = rows.iter().filter(|(id, _)| smart.parent(id) == parent).map(|(id, _)| id.clone()).collect();
            assert_eq!(smart.siblings(parent), want, "parent {parent:?}");
        }
        let state = ok(smart, json!({"do":"state"}));
        let lists = state["lists"].as_array().unwrap();
        assert_eq!(lists.len(), rows.len());
        for ((id, at), row) in rows.iter().zip(lists) {
            assert_eq!(row["id"], *id);
            assert_eq!(row["order"], *at);
            assert_eq!(row["name"], json!(smart.current(id).map(|f| f.name)));
            assert_eq!(row["parent"], smart.parent(id));
        }
    }
    let mut smart = Smart::default();
    check(&mut smart);
    let mut lists = shelves();
    lists.as_array_mut().unwrap().extend([
        json!(["14","Nested","10",4,1,""]),
        json!(["15","Orphan","missing",5,0,""]),
        json!(["16","Bad parent","11",6,4,rule("16","A")]),
        json!(["17","Lost folder","missing",7,4,rule("17","B")]),
        json!(["18","Nested list","14",8,4,rule("18","C")]),
        json!(["11","Duplicate folder","14",9,1,""]),
        json!(["12","Duplicate list","14",10,4,rule("12","D")]),
    ]);
    smart.library = Library::read(&file(vec![], lists)).unwrap();
    check(&mut smart);
    let local = |id: &str, parent: &str, place, gone| Local {
        id: id.into(), face: Face { name: format!("{id}-{parent}"), parent: parent.into(), rule: rule(id, "X") },
        place, gone, base: None, sent: None,
    };
    smart.locals = vec![
        local("12","14",Some(0),false), local("12","10",Some(1),false),
        local("13","14",None,true), local("13",ROOT,None,false),
        local("17","missing",Some(0),false), local("18","10",None,true),
        local("19","11",Some(usize::MAX),false), local("20","10",Some(0),false),
    ];
    check(&mut smart);
    smart.locals.reverse();
    check(&mut smart);
}

