use super::*;
use crate::{look::Trace, returns, seen::{Marked, Row, Seen, SEEN}, stick::Mark};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Old,
    New,
    Both,
}

const PLACES: [Place; 3] = [Place::Old, Place::New, Place::Both];

impl Place {
    fn old(self) -> bool {
        self != Self::New
    }
    fn new(self) -> bool {
        self != Self::Old
    }
}

fn older_edit(root: &Path, change: &dyn Fn(&mut Library)) {
    let [main, extra] = ["export.pdb", "exportExt.pdb"].map(|name| root.join("PIONEER/rekordbox").join(name));
    let mut found = crate::look::legacy(&fs::read(&main).unwrap(), fs::read(&extra).ok().as_deref()).unwrap();
    change(&mut found);
    let books = library::write(&found, "2026-12-26").unwrap();
    fs::write(main, books.main).unwrap();
    fs::write(extra, books.tags).unwrap();
}

fn level(shop: &Shop, place: Place, title: &str, rating: Option<u8>, color: Option<u8>) {
    if place.old() {
        older_edit(&shop.stick, &|library| {
            let song = library.songs.iter_mut().find(|song| song.title == title).unwrap();
            song.rating = rating.unwrap_or(song.rating);
            song.color = color.unwrap_or(song.color);
        });
    }
    if place.new() {
        let db = changed(&shop.stick);
        for (name, value) in [("rating", rating), ("color_id", color)] {
            if let Some(value) = value {
                db.execute(&format!("UPDATE content SET {name}=?1 WHERE title=?2"), (value, title)).unwrap();
            }
        }
    }
}

fn levels(shop: &Shop, place: Place, title: &str) -> Vec<(u8, u8)> {
    let old = place.old().then(|| older(&shop.stick).songs.into_iter().find(|song| song.title == title).map(|song| (song.rating, song.color)).unwrap());
    let new = place.new().then(|| newer(&shop.stick).query_row("SELECT rating,color_id FROM content WHERE title=?1", [title], |row| Ok((row.get(0)?, row.get(1)?))).unwrap());
    old.into_iter().chain(new).collect()
}

fn hot(kind: u8, at: u32) -> Cue {
    Cue { kind, at, code: 1, ..Cue::default() }
}

fn tap(shop: &Shop, place: Place, title: &str, cues: &[Cue]) {
    let db = changed(&shop.stick);
    let (id, anlz) = db.query_row("SELECT content_id,analysisDataFilePath FROM content WHERE title=?1", [title], |row| Ok((row.get::<_, u32>(0)?, row.get::<_, String>(1)?))).unwrap();
    if place.new() {
        db.execute("DELETE FROM cue WHERE content_id=?1", [id]).unwrap();
        let next = db.query_row("SELECT COALESCE(MAX(cue_id),0) FROM cue", [], |row| row.get::<_, i64>(0)).unwrap();
        for (i, cue) in cues.iter().enumerate() {
            db.execute(
                "INSERT INTO cue(cue_id,content_id,kind,colorTableIndex,cueComment,isActiveLoop,beatLoopNumerator,beatLoopDenominator,inUsec,outUsec) VALUES(?1,?2,?3,?4,?5,0,0,0,?6,?7)",
                (next + 1 + i as i64, id, cue.kind, cue.code, &cue.note, i64::from(cue.at) * 1000, cue.end.map_or(-1, |end| i64::from(end) * 1000)),
            ).unwrap();
        }
    }
    if place.old() {
        let dat = shop.stick.join(anlz.trim_start_matches('/'));
        let later = fs::metadata(&dat).unwrap().modified().unwrap() + std::time::Duration::from_secs(4);
        recue(&dat, cues);
        for kind in ["DAT", "EXT"] {
            fs::File::options().write(true).open(dat.with_extension(kind)).unwrap().set_modified(later).unwrap();
        }
    }
}

fn scan(shop: &Shop, cues: bool) -> Result<Value> {
    returns::scan(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record(), "cues": cues})).unwrap())
}

fn back(shop: &Shop) -> Value {
    let found = scan(shop, true).unwrap();
    assert_eq!(scan(shop, true).unwrap(), found);
    found
}

fn handled(shop: &Shop, scan: &Value, fields: &[&str], songs: Option<&[&str]>) -> Value {
    returns::handled(&serde_json::from_value(json!({"record": shop.record(), "key": scan["key"], "token": scan["token"], "fields": fields, "songs": songs})).unwrap()).unwrap()
}

fn all_handled(shop: &Shop, scan: &Value) {
    handled(shop, scan, &["rating", "color", "cues"], None);
}

fn quiet(shop: &Shop) {
    let found = back(shop);
    assert_eq!(found["songs"], json!([]), "{found:#}");
}

fn row(found: &Value, id: u32) -> Value {
    found["songs"].as_array().unwrap().iter().find(|row| row["content"] == json!(id.to_string())).cloned().unwrap_or(Value::Null)
}

fn spots(cues: &Value) -> Vec<(u64, u64, Option<u64>)> {
    let mut out = cues.as_array().unwrap().iter().map(|cue| (cue["kind"].as_u64().unwrap(), cue["time_ms"].as_u64().unwrap(), cue["loop_time_ms"].as_u64())).collect::<Vec<_>>();
    out.sort_unstable();
    out
}

fn on(shop: &Shop, title: &str) -> Vec<Cue> {
    Truth::read(&shop.stick).songs.into_values().find(|song| song.title == title).unwrap().cues
}

#[test]
fn a_change_in_one_library_or_in_both_comes_home_once() {
    for place in PLACES {
        let mut shop = standard(8);
        shop.sync();
        quiet(&shop);
        let was = [on(&shop, "Song 3"), on(&shop, "Song 4")];
        let more = |cues: &[Cue], cue: Cue| cues.iter().cloned().chain([cue]).collect::<Vec<_>>();
        let end = Cue { end: Some(900), ..hot(3, 400) };
        level(&shop, place, "Song 1", Some(5), None);
        level(&shop, place, "Song 2", None, Some(7));
        tap(&shop, place, "Song 3", &more(&was[0], hot(2, 333)));
        tap(&shop, place, "Song 4", &more(&was[1], end));
        let found = back(&shop);
        assert_eq!((found["songs"].as_array().unwrap().len(), &found["seen"]), (4, &json!(8)), "{place:?} {found:#}");
        let one = row(&found, 1);
        assert_eq!((&one["rating"], &one["owner"], &one["path"]), (&json!([1, 5]), &json!(77), &shop.songs[&1]["path"]), "{place:?}");
        assert!(one.get("color").is_none() && one.get("cues").is_none(), "{one}");
        assert_eq!(row(&found, 2)["color"], json!([2, 7]));
        let three = row(&found, 3);
        assert_eq!(spots(&three["cues"]["now"]).len(), spots(&three["cues"]["was"]).len() + 1);
        assert!(spots(&three["cues"]["now"]).contains(&(2, 333, None)));
        assert!(spots(&row(&found, 4)["cues"]["now"]).contains(&(3, 400, Some(900))));
        let kept = shop.run(false).unwrap()["kept"].clone();
        assert_eq!(kept.as_array().unwrap().len(), 4, "{kept:#}");
        for song in kept.as_array().unwrap() {
            let own = row(&found, song["id"].as_str().unwrap().parse().unwrap());
            assert_eq!(song["cues"], own["cues"]["now"]);
            assert_eq!((&song["rating"], &song["color"]), (&own["rating"][1], &own["color"][1]));
        }

        all_handled(&shop, &found);
        quiet(&shop);
        level(&shop, place, "Song 1", Some(1), None);
        level(&shop, place, "Song 2", None, Some(2));
        tap(&shop, place, "Song 3", &was[0]);
        tap(&shop, place, "Song 4", &was[1]);
        let found = back(&shop);
        assert_eq!(found["songs"].as_array().unwrap().len(), 4, "{place:?} {found:#}");
        assert_eq!((&row(&found, 1)["rating"], &row(&found, 2)["color"]), (&json!([5, 1]), &json!([7, 2])));
        assert!(!spots(&row(&found, 3)["cues"]["now"]).contains(&(2, 333, None)));
        all_handled(&shop, &found);
        quiet(&shop);
        shop.songs.get_mut(&5).unwrap()["title"] = json!("Other words");
        shop.run(true).unwrap();
        quiet(&shop);
    }
}

#[test]
fn an_undo_in_the_app_is_not_brought_home_again() {
    for place in PLACES {
        let mut shop = standard(6);
        shop.sync();
        level(&shop, place, "Song 1", Some(5), Some(8));
        tap(&shop, place, "Song 2", &[hot(1, 100)]);
        let found = back(&shop);
        all_handled(&shop, &found);
        shop.run(true).unwrap();
        quiet(&shop);
        let one = shop.songs.get_mut(&1).unwrap();
        (one["rating"], one["color"]) = (json!(5), json!(8));
        shop.run(true).unwrap();
        quiet(&shop);
        let one = shop.songs.get_mut(&1).unwrap();
        (one["rating"], one["color"]) = (json!(1), json!(1));
        shop.run(true).unwrap();
        quiet(&shop);
        level(&shop, place, "Song 1", Some(5), None);
        let found = back(&shop);
        assert_eq!(row(&found, 1)["rating"], json!([1, 5]), "{place:?} {found:#}");
    }
}

#[test]
fn a_change_we_kept_during_an_update_still_comes_home() {
    for place in PLACES {
        let mut shop = standard(6);
        shop.sync();
        level(&shop, place, "Song 1", Some(5), None);
        level(&shop, place, "Song 2", Some(4), Some(6));
        tap(&shop, place, "Song 3", &[hot(1, 100), hot(2, 200)]);
        let first = back(&shop);
        shop.songs.get_mut(&4).unwrap()["title"] = json!("Other words");
        shop.more["mine"] = json!(["2"]);
        shop.run(true).unwrap();
        shop.more.as_object_mut().unwrap().remove("mine");
        let after = back(&shop);
        assert_eq!((row(&after, 1), row(&after, 2)), (row(&first, 1), Value::Null), "{place:?} {after:#}");
        assert_eq!(spots(&row(&after, 3)["cues"]["now"]), spots(&row(&first, 3)["cues"]["now"]));
        assert_eq!(spots(&row(&after, 3)["cues"]["was"]), spots(&row(&first, 3)["cues"]["was"]));
        shop.songs.get_mut(&4).unwrap()["title"] = json!("More words");
        shop.run(true).unwrap();
        assert_eq!(back(&shop)["songs"], after["songs"]);
        level(&shop, Place::Both, "Song 1", Some(3), None);
        assert_eq!(row(&back(&shop), 1)["rating"], json!([1, 3]));
        level(&shop, Place::Both, "Song 1", Some(1), None);
        assert_eq!(row(&back(&shop), 1), Value::Null);
        level(&shop, Place::Both, "Song 1", Some(5), None);
        let found = back(&shop);
        handled(&shop, &found, &["rating"], None);
        let left = back(&shop);
        assert_eq!((row(&left, 1), left["songs"].as_array().unwrap().len()), (Value::Null, 1));
        shop.songs.get_mut(&4).unwrap()["title"] = json!("Last words");
        shop.run(true).unwrap();
        let left = back(&shop);
        assert_eq!((row(&left, 1), left["songs"].as_array().unwrap().len()), (Value::Null, 1), "{left:#}");
        all_handled(&shop, &left);
        quiet(&shop);
    }
}

#[test]
fn an_edit_here_after_the_way_home_reaches_the_stick() {
    let mut shop = standard(6);
    shop.sync();
    level(&shop, Place::Old, "Song 1", Some(5), None);
    tap(&shop, Place::Old, "Song 2", &[hot(1, 100)]);
    let found = back(&shop);
    all_handled(&shop, &found);
    shop.songs.get_mut(&1).unwrap()["rating"] = json!(3);
    moved(&mut shop, 2, 0.4);
    shop.run(true).unwrap();
    let there = Truth::read(&shop.stick);
    assert_eq!(there.songs.values().find(|song| song.title == "Song 1").unwrap().rating, 3);
    assert!(cues_of(&shop, "Song 2").contains(&(1, 400)));
    shop.settled();
    quiet(&shop);
}

#[test]
fn a_rekordbox_stick_tells_what_is_on_it_and_then_only_changes() {
    for place in PLACES {
        let mut shop = standard(12);
        for id in [1, 2] {
            let song = shop.songs.get_mut(&id).unwrap();
            (song["rating"], song["color"], song["hot"], song["memory"]) = (json!(0), json!(0), json!({}), json!([]));
            (song["pinkHot"], song["pinkMemory"]) = (json!([]), json!([]));
        }
        rekordbox(&shop, 55, &[1, 2, 3, 4, 5, 6], &[(40, "Set", &[0, 1, 2, 3, 4, 5])]);
        let found = back(&shop);
        assert_eq!((found["songs"].as_array().unwrap().len(), &found["seen"]), (4, &json!(6)), "{found:#}");
        let three = row(&found, 3);
        assert_eq!((&three["owner"], &three["path"], &three["rating"], &three["color"], &three["cues"]["was"]), (&json!(55), &json!(""), &json!([null, 3]), &json!([null, 3]), &Value::Null));
        all_handled(&shop, &found);
        quiet(&shop);
        level(&shop, place, "Song 1", Some(4), None);
        level(&shop, place, "Song 3", None, Some(8));
        tap(&shop, place, "Song 4", &[hot(1, 77)]);
        let found = back(&shop);
        assert_eq!(found["songs"].as_array().unwrap().len(), 3, "{place:?} {found:#}");
        assert_eq!((&row(&found, 1)["rating"], &row(&found, 3)["color"]), (&json!([0, 4]), &json!([3, 8])));
        assert_eq!(spots(&row(&found, 4)["cues"]["now"]), [(1, 77, None)]);
        all_handled(&shop, &found);
        quiet(&shop);
        shop.lists.clear();
        shop.list("901", "One", "root", &[7, 8]);
        shop.run(true).unwrap();
        quiet(&shop);
        level(&shop, place, "Song 3", None, Some(2));
        assert_eq!(row(&back(&shop), 3)["color"], json!([8, 2]));
    }
}

#[test]
fn an_older_manifest_tells_what_was_written() {
    for place in PLACES {
        let shop = standard(8);
        exported(&shop, 55, &[1, 2, 3, 4, 5, 6], &[(40, "Set", &[0, 1, 2, 3, 4, 5])]);
        quiet(&shop);
        level(&shop, place, "Song 1", Some(4), None);
        tap(&shop, place, "Song 4", &[hot(1, 77)]);
        let found = back(&shop);
        assert_eq!(found["songs"].as_array().unwrap().len(), 2, "{place:?} {found:#}");
        let one = row(&found, 1);
        assert_eq!((&one["rating"], &one["owner"], &one["path"]), (&json!([1, 4]), &json!(55), &shop.songs[&1]["path"]));
        let four = row(&found, 4);
        assert_eq!((spots(&four["cues"]["now"]), four["cues"]["was"].as_array().unwrap().len()), (vec![(1, 77, None)], 4));
        all_handled(&shop, &found);
        quiet(&shop);
    }
}

#[test]
fn an_engine_rating_comes_home() {
    let shop = standard(6);
    exported(&shop, 55, &[1, 2, 3, 4], &[(40, "Set", &[0, 1, 2, 3])]);
    let engine = shop.stick.join("Engine Library/Database2/m.db");
    fs::remove_file(&engine).unwrap();
    let there = Truth::read(&shop.stick);
    let db = Connection::open(&engine).unwrap();
    db.execute_batch("CREATE TABLE Track(id INTEGER PRIMARY KEY,pdbImportKey INTEGER,path TEXT,rating INTEGER,isAvailable INTEGER,lastEditTime INTEGER)").unwrap();
    for (id, song) in &there.songs {
        let stars = if song.title == "Song 2" { 100 } else { i64::from(song.rating) * 20 };
        db.execute("INSERT INTO Track(pdbImportKey,path,rating,isAvailable,lastEditTime) VALUES(?1,?2,?3,1,strftime('%s','now')+5)", (id, format!("..{}", song.path), stars)).unwrap();
    }
    drop(db);
    let found = back(&shop);
    assert_eq!((&row(&found, 2)["rating"], found["songs"].as_array().unwrap().len()), (&json!([2, 5]), 1), "{found:#}");
    all_handled(&shop, &found);
    quiet(&shop);
}

#[test]
fn fields_and_songs_that_were_not_handled_stay_open() {
    let shop = standard(6);
    shop.sync();
    level(&shop, Place::Both, "Song 1", Some(5), Some(6));
    level(&shop, Place::Both, "Song 2", Some(5), None);
    tap(&shop, Place::Both, "Song 1", &[hot(1, 100)]);
    let found = scan(&shop, false).unwrap();
    assert!(row(&found, 1).get("cues").is_none());
    handled(&shop, &found, &["rating", "cues"], Some(&["1"]));
    let found = back(&shop);
    let one = row(&found, 1);
    assert_eq!((one.get("rating"), &one["color"], &row(&found, 2)["rating"]), (None, &json!([1, 6]), &json!([2, 5])));
    assert_eq!(spots(&one["cues"]["now"]), [(1, 100, None)]);
    handled(&shop, &found, &["color"], None);
    let found = back(&shop);
    assert!(row(&found, 1).get("color").is_none() && row(&found, 1).get("cues").is_some() && row(&found, 2).get("rating").is_some());
    let old = found.clone();
    all_handled(&shop, &found);
    quiet(&shop);
    let order = json!({"record": shop.record(), "key": old["key"], "token": old["token"], "fields": ["rating"], "songs": null});
    let error = returns::handled(&serde_json::from_value(order).unwrap()).unwrap_err();
    assert_eq!(update::reply(Err(error))["kind"], json!("changed"));
    quiet(&shop);
}

#[test]
fn a_change_handled_after_an_update_counts_as_handled() {
    let mut shop = standard(6);
    shop.sync();
    level(&shop, Place::Old, "Song 1", Some(5), None);
    level(&shop, Place::Old, "Song 2", Some(5), None);
    tap(&shop, Place::New, "Song 3", &[hot(1, 100)]);
    let found = back(&shop);
    shop.songs.get_mut(&4).unwrap()["title"] = json!("Other words");
    shop.more["mine"] = json!(["2"]);
    shop.run(true).unwrap();
    shop.more.as_object_mut().unwrap().remove("mine");
    all_handled(&shop, &found);
    quiet(&shop);
    level(&shop, Place::Both, "Song 2", Some(5), None);
    assert_eq!(row(&back(&shop), 2)["rating"], json!([2, 5]));
}

#[test]
fn two_sticks_with_the_same_songs_are_told_apart() {
    let mut shop = standard(6);
    shop.sync();
    let first = shop.stick.clone();
    shop.stick = shop.root.join("second");
    fs::create_dir(&shop.stick).unwrap();
    shop.sync();
    level(&shop, Place::Both, "Song 1", Some(5), None);
    let second = std::mem::replace(&mut shop.stick, first.clone());
    quiet(&shop);
    level(&shop, Place::Both, "Song 1", Some(4), None);
    let own = back(&shop);
    all_handled(&shop, &own);
    shop.stick = second;
    let other = back(&shop);
    assert_eq!((&row(&own, 1)["rating"], &row(&other, 1)["rating"]), (&json!([1, 4]), &json!([1, 5])));
    assert_ne!(own["key"], other["key"]);
    all_handled(&shop, &other);
    quiet(&shop);
    shop.stick = first;
    quiet(&shop);
}

#[test]
fn a_library_that_is_damaged_or_half_written_is_never_guessed() {
    let shop = standard(6);
    shop.sync();
    level(&shop, Place::Both, "Song 1", Some(5), None);
    let folder = shop.stick.join("PIONEER/rekordbox");
    let told = |shop: &Shop| {
        let own = scan(shop, true).unwrap_err().to_string();
        let history = crate::history::read(&shop.stick);
        (own, history.map_or_else(|error| error.to_string(), |found| found["notes"][0].as_str().unwrap_or_default().to_owned()))
    };
    for name in ["exportLibrary.db", "export.pdb"] {
        let good = fs::read(folder.join(name)).unwrap();
        for bad in [good[..good.len() / 2].to_vec(), vec![7; 5000], good[..100].to_vec()] {
            fs::write(folder.join(name), bad).unwrap();
            let (own, history) = told(&shop);
            assert_eq!(own, history);
            assert!(own.starts_with(name), "{own}");
        }
        fs::write(folder.join(name), good).unwrap();
    }
    fs::write(folder.join("exportLibrary.db-journal"), b"busy").unwrap();
    let (own, history) = told(&shop);
    assert_eq!((own.as_str(), history.as_str()), ("OneLibrary is still being written", "exportLibrary.db: OneLibrary is still being written"));
    fs::remove_file(folder.join("exportLibrary.db-journal")).unwrap();
    assert!(!shop.record().join("scan.bin").exists());
    assert_eq!(row(&back(&shop), 1)["rating"], json!([1, 5]));
    fs::create_dir(shop.stick.join(".nu-crate-update")).unwrap();
    assert_eq!(update::reply(scan(&shop, true))["kind"], json!("open"));
    fs::remove_dir(shop.stick.join(".nu-crate-update")).unwrap();
    fs::rename(&shop.stick, shop.root.join("away")).unwrap();
    assert_eq!(update::reply(scan(&shop, true))["kind"], json!("away"));
}

#[test]
fn a_damaged_older_library_is_not_an_empty_one() {
    let shop = standard(2);
    shop.sync();
    let folder = shop.stick.join("PIONEER/rekordbox");
    fs::remove_file(folder.join("exportLibrary.db")).unwrap();
    assert_eq!(scan(&shop, true).unwrap()["seen"], json!(2));
    all_handled(&shop, &back(&shop));
    let good = fs::read(folder.join("export.pdb")).unwrap();
    let (record, stick) = (walk(&shop.record()), walk(&shop.stick));
    for (at, bad) in [(8, &[0; 4][..]), (12_284, &[0; 2]), (4104, &[6]), (12_282, &[0xcc, 0x0f]), (12_282, &[0xfe, 0xff]), (28, &[6]), (8216, &[0; 3])] {
        let mut data = good.clone();
        assert_ne!(data[at..at + bad.len()], *bad);
        data[at..at + bad.len()].copy_from_slice(bad);
        fs::write(folder.join("export.pdb"), data).unwrap();
        let error = scan(&shop, true).unwrap_err().to_string();
        assert!(error.starts_with("export.pdb: "), "{at} {error}");
        for act in [false, true] {
            assert!(shop.run(act).unwrap_err().to_string().contains("cannot be read"), "{at}");
        }
        fs::write(folder.join("export.pdb"), &good).unwrap();
        untouched(&record, &walk(&shop.record()), &|name| name.ends_with("scan.bin"));
        assert!(content(&shop.stick) == content_of(&stick), "{at}");
    }
    assert_eq!(scan(&shop, true).unwrap()["seen"], json!(2));
}

fn content(root: &Path) -> BTreeMap<String, String> {
    content_of(&walk(root))
}

fn content_of(seen: &super::Seen) -> BTreeMap<String, String> {
    seen.iter().map(|(name, was)| (name.clone(), was.0.clone())).collect()
}

#[test]
fn a_look_never_writes_on_the_stick() {
    let shop = standard(6);
    shop.sync();
    level(&shop, Place::New, "Song 1", Some(5), None);
    tap(&shop, Place::Old, "Song 2", &[hot(1, 100)]);
    let before = walk(&shop.stick);
    let found = back(&shop);
    all_handled(&shop, &found);
    quiet(&shop);
    assert!(before == walk(&shop.stick));
}

#[test]
fn odd_cues_of_ours_are_not_news() {
    let mut shop = standard(6);
    let one = shop.songs.get_mut(&1).unwrap();
    one["hot"] = json!({"A": 0.0004, "B": 0.1, "C": 0.2, "D": 0.3, "E": 0.4, "F": 0.5, "G": 0.6, "H": 1.199});
    one["memory"] = json!([0.0, 0.1, 0.1012, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 1.1]);
    let two = shop.songs.get_mut(&2).unwrap();
    (two["hot"], two["memory"], two["pinkHot"], two["pinkMemory"]) = (json!({}), json!([]), json!([]), json!([]));
    let done = shop.run(true).unwrap();
    assert_eq!(done["new"], json!(6), "{done:#}");
    quiet(&shop);
    fs::remove_dir_all(shop.record()).unwrap();
    update::remember(serde_json::from_value(shop.order()).unwrap()).unwrap();
    quiet(&shop);
}

struct Luck(u64);

impl Luck {
    fn under(&mut self, count: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % count
    }
}

#[test]
fn the_last_change_on_a_player_always_comes_home() {
    let runs = std::env::var("NU_LUCK").ok().and_then(|text| text.parse().ok()).unwrap_or(4);
    for seed in 1..=runs {
        let mut luck = Luck(seed * 7919 + 12345);
        let mut shop = standard(6);
        if seed % 2 == 0 {
            rekordbox(&shop, 55, &[1, 2, 3, 4, 5, 6], &[(40, "Set", &[0, 1, 2, 3, 4, 5])]);
        } else {
            shop.sync();
        }
        let first = back(&shop);
        all_handled(&shop, &first);
        let mut now = (1..=6_u32).map(|id| (id, (id as u8 % 6, id as u8 % 9, spots(&json!(on(&shop, &format!("Song {id}"))))))).collect::<BTreeMap<_, _>>();
        let mut left = now.clone();
        for step in 0..12 {
            for _ in 0..=luck.under(3) {
                let id = 1 + luck.under(6) as u32;
                if left[&id] != now[&id] {
                    continue;
                }
                let (place, title) = (PLACES[luck.under(3) as usize], format!("Song {id}"));
                let own = now.get_mut(&id).unwrap();
                let there = levels(&shop, place, &title);
                match luck.under(3) {
                    0 => {
                        let value = luck.under(6) as u8;
                        if there.iter().any(|(rating, _)| *rating != value) {
                            own.0 = value;
                            level(&shop, place, &title, Some(value), None);
                        }
                    }
                    1 => {
                        let value = luck.under(9) as u8;
                        if there.iter().any(|(_, color)| *color != value) {
                            own.1 = value;
                            level(&shop, place, &title, None, Some(value));
                        }
                    }
                    _ => {
                        let cues = (0..=luck.under(3)).map(|n| hot(1 + n as u8, 10 + 100 * n as u32 + 3 * luck.under(30) as u32)).collect::<Vec<_>>();
                        own.2 = spots(&json!(cues));
                        tap(&shop, place, &title, &cues);
                    }
                }
            }
            if seed % 2 == 1 && luck.under(3) == 0 {
                let id = 1 + luck.under(6) as u32;
                shop.songs.get_mut(&id).unwrap()["comment"] = json!(format!("step {step}"));
                shop.run(true).unwrap();
                for (id, was) in &mut left {
                    let (here, own) = ((*id as u8 % 6, *id as u8 % 9), &now[id]);
                    was.0 = if own.0 == here.0 { own.0 } else { was.0 };
                    was.1 = if own.1 == here.1 { own.1 } else { was.1 };
                }
            }
            let found = back(&shop);
            for (id, own) in &now {
                let (was, told) = (&left[id], row(&found, *id));
                let pair = |a: u8, b: u8| if a == b { Value::Null } else { json!([a, b]) };
                assert_eq!((&told["rating"], &told["color"]), (&pair(was.0, own.0), &pair(was.1, own.1)), "seed {seed} step {step} song {id} {found:#}");
                assert_eq!(told["cues"].is_null(), was.2 == own.2, "seed {seed} step {step} song {id} {was:?} {own:?} {found:#}");
                if was.2 != own.2 {
                    assert_eq!((&spots(&told["cues"]["was"]), &spots(&told["cues"]["now"])), (&was.2, &own.2), "seed {seed} step {step} song {id}");
                }
            }
            if luck.under(4) > 0 {
                all_handled(&shop, &found);
                left.clone_from(&now);
                quiet(&shop);
            }
        }
    }
}

#[test]
fn the_record_of_what_was_seen_stays_small() {
    let shop = standard(12);
    shop.sync();
    level(&shop, Place::Old, "Song 1", Some(5), None);
    let found = back(&shop);
    all_handled(&shop, &found);
    let folder = shop.record().join(found["key"].as_str().unwrap());
    assert!(fs::metadata(folder.join(SEEN)).unwrap().len() < 150);
    let seen = Seen::read(&folder, SEEN).unwrap().unwrap();
    assert_eq!(seen.rows.len(), 1);
    fs::write(folder.join(SEEN), b"NUSEEN\x02more").unwrap();
    assert_eq!(scan(&shop, false).unwrap_err().to_string(), "This USB was read by a newer NU CRATE");
    fs::write(folder.join(SEEN), b"NUSEEN\x01broken").unwrap();
    assert_eq!(row(&back(&shop), 1)["rating"], json!([1, 5]));
    assert!(folder.join("seen.damaged-1.bin").exists());
}

#[test]
fn everything_that_was_seen_is_read_back_the_same() {
    let cues = vec![
        hot(1, 0),
        Cue { end: Some(u32::MAX), active: true, note: "Drøp 🎧".into(), shade: 200, code: 62, beats: 4, per: 1, ..hot(8, 4_000_000) },
        Cue { note: "x".repeat(300), ..Cue::default() },
    ];
    let marks = [("DAT", 5_000_000_000, -7_200), ("EXT", 0, 0), ("2EX", 77, 4_102_444_800)].map(|(kind, size, time)| (kind.to_owned(), Mark { size, time }));
    let split = Trace { old: 1, new: 5, left: 5 };
    let rows = [
        Row { content: u64::MAX, rating: Some(split), color: Some(Trace::even(8)), cues: Some(Marked { left: cues, marks: marks.into(), apart: Some((0, u32::MAX)) }) },
        Row { color: Some(split), ..Row::default() },
        Row { cues: Some(Marked::default()), ..Row::default() },
        Row { content: 300, rating: Some(Trace::even(0)), ..Row::default() },
    ];
    let seen = Seen { token: "t".into(), update: "u".into(), when: "2026-12-26".into(), rows: (0..).map(|n| u64::MAX - n * 3).zip(rows).collect() };
    let dir = tempfile::tempdir_in("target").unwrap();
    seen.store(dir.path(), SEEN).unwrap();
    assert_eq!(Seen::read(dir.path(), SEEN).unwrap(), Some(seen.clone()));
    let data = seen.write();
    for at in 0..data.len() {
        for broken in [data[..at].to_vec(), data.iter().enumerate().map(|(n, byte)| if n == at { byte ^ 1 } else { *byte }).collect()] {
            fs::write(dir.path().join(SEEN), broken).unwrap();
            assert!(!matches!(Seen::read(dir.path(), SEEN), Ok(Some(_))), "{at}");
        }
    }
}

#[test]
fn another_time_zone_makes_no_cue_new() {
    let shop = standard(8);
    shop.sync();
    let sheets = || older(&shop.stick).songs.into_iter().flat_map(|song| ["DAT", "EXT", "2EX"].map(|kind| shop.stick.join(song.analysis.trim_start_matches('/')).with_extension(kind))).filter(|path| path.exists()).collect::<Vec<_>>();
    for by in [-7200_i64, 3600, 5 * 3600 + 1800] {
        for path in sheets() {
            let time = fs::metadata(&path).unwrap().modified().unwrap();
            let time = if by < 0 { time - std::time::Duration::from_secs(by.unsigned_abs()) } else { time + std::time::Duration::from_secs(by as u64) };
            fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        }
        quiet(&shop);
    }
    tap(&shop, Place::Old, "Song 3", &[hot(2, 333)]);
    assert_eq!(back(&shop)["songs"].as_array().unwrap().len(), 1);
}

fn short(path: &Path, seed: u32) {
    let bytes = 105_840_u32;
    let mut data = b"RIFF".to_vec();
    data.extend((bytes + 36).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend([16, 0, 0, 0, 1, 0, 1, 0, 0x44, 0xac, 0, 0, 0x88, 0x58, 1, 0, 2, 0, 16, 0]);
    data.extend(b"data");
    data.extend(bytes.to_le_bytes());
    let mut state = seed.wrapping_mul(2_654_435_761).max(1);
    data.extend((0..bytes / 2).flat_map(|_| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        ((state % 8000) as i16 - 4000).to_le_bytes()
    }));
    fs::write(path, data).unwrap();
}

#[test]
fn a_large_stick_tells_every_change() {
    let set = |name: &str| std::env::var(name).ok();
    let count = set("NU_HOME_COUNT").and_then(|text| text.parse().ok()).unwrap_or(300_u32);
    FUSE.set(None);
    let mut shop = Shop::new(0);
    let room = set("NU_HOME_ROOM").map(PathBuf::from);
    if let Some(room) = &room {
        shop.root = room.clone();
        fs::create_dir_all(room.join("music")).unwrap();
    }
    for id in 1..=count {
        let folder = shop.root.join(format!("music/{id}"));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("Song {id}.wav"));
        if !path.exists() {
            short(&path, id);
            picture(&folder.join("cover.jpg"), (id % 250) as u8);
        }
        shop.add(id);
    }
    let mut shop = arranged(shop, count);
    let sticks = set("NU_HOME_VOLUMES").map_or_else(|| vec![shop.stick.clone()], |places| std::env::split_paths(&places).collect());
    for stick in sticks {
        shop.stick = stick;
        let start = std::time::Instant::now();
        let done = shop.run(true).unwrap();
        assert_eq!(done["new"], json!(count), "{}", &done.to_string()[..done.to_string().len().min(600)]);
        eprintln!("written in {:.1} s", start.elapsed().as_secs_f64());
        quiet(&shop);
        let picked = (1..=count).filter(|id| id % (count / 40) == 7).collect::<Vec<_>>();
        older_edit(&shop.stick, &|library| {
            for song in library.songs.iter_mut().filter(|song| picked.contains(&(song.content as u32)) && song.content % 2 == 0) {
                song.rating = (song.rating + 1) % 6;
            }
        });
        let db = changed(&shop.stick);
        for id in picked.iter().filter(|id| *id % 2 == 1) {
            db.execute("UPDATE content SET color_id=(color_id+1)%9 WHERE title=?1", [format!("Song {id}")]).unwrap();
        }
        drop(db);
        for id in picked.iter().step_by(5) {
            tap(&shop, Place::Both, &format!("Song {id}"), &[hot(1, 77)]);
        }
        for cues in [false, true] {
            let start = std::time::Instant::now();
            let found = scan(&shop, cues).unwrap();
            eprintln!("cues {cues}: {:.3} s", start.elapsed().as_secs_f64());
            let ids = found["songs"].as_array().unwrap().iter().map(|row| row["content"].as_str().unwrap().parse::<u32>().unwrap()).collect::<BTreeSet<_>>();
            assert_eq!(ids, picked.iter().copied().collect());
            assert_eq!(found["songs"].as_array().unwrap().iter().filter(|row| row.get("cues").is_some()).count(), if cues { picked.len().div_ceil(5) } else { 0 });
        }
        if room.is_none() {
            let found = back(&shop);
            all_handled(&shop, &found);
            quiet(&shop);
        }
    }
}
