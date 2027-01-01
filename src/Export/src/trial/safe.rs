use super::*;
use ::stick::names::analysis_folder;
use rustix::fs::{flock, FlockOperation};
use std::time::{Duration, Instant};

pub const STAGE: &str = ".nu-crate-update";
pub const OTHER: &[u8] = b"somebody else";

pub fn mend(shop: &Shop) -> Value {
    update::mend(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record()})).unwrap()).unwrap()
}

pub fn journal(shop: &Shop) -> Option<Value> {
    let data = fs::read(shop.stick.join(STAGE).join("journal")).ok()?;
    let start = data.iter().position(|byte| *byte == b'\n')? + 1;
    serde_json::from_slice(&data[start..]).ok()
}

pub fn texts(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(|text| text.as_str().map(str::to_owned)).collect()
}

pub fn planned(journal: &Value) -> Vec<String> {
    texts(&journal["adds"]).into_iter().filter(|path| path.starts_with("Contents/")).collect()
}

pub fn content(root: &Path) -> BTreeMap<String, String> {
    walk(root).into_iter().filter(|(name, _)| !name.contains("._")).map(|(name, was)| (name, was.0)).collect()
}

pub struct Saved {
    pub stick: PathBuf,
    pub data: PathBuf,
}

impl Saved {
    pub fn of(shop: &Shop) -> Self {
        let saved = Self { stick: shop.root.join("kept"), data: shop.root.join("kept-data") };
        copy(&shop.stick, &saved.stick);
        copy(&shop.record(), &saved.data);
        saved
    }

    pub fn put(&self, shop: &Shop) {
        copy(&self.stick, &shop.stick);
        copy(&self.data, &shop.record());
    }
}

pub fn cut(shop: &Shop, saved: &Saved, wanted: &dyn Fn(&Value) -> bool) -> Value {
    for step in 0.. {
        saved.put(shop);
        FUSE.set(Some(step));
        let done = shop.run(true);
        let cut = FUSE.get() == Some(0);
        FUSE.set(None);
        assert!(cut, "never there {done:?}");
        if let Some(found) = journal(shop).filter(|found| wanted(found)) {
            return found;
        }
    }
    unreachable!()
}

pub fn changed_shop() -> (Shop, Saved, Truth) {
    changed_on(None)
}

pub fn changed_on(place: Option<&Path>) -> (Shop, Saved, Truth) {
    let mut shop = standard(4);
    if let Some(place) = place {
        wipe(place);
        shop.stick = place.to_owned();
    }
    shop.sync();
    let old = Truth::read(&shop.stick);
    let saved = Saved::of(&shop);
    shop.add(5);
    moved(&mut shop, 2, 0.4);
    wav(&shop.root.join("music/4/Song 4.wav"), 99);
    shop.lists[1]["ids"] = json!(["2"]);
    shop.lists[2]["ids"] = json!(["4", "5"]);
    (shop, saved, old)
}

pub fn just_before_cleaning(shop: &Shop, saved: &Saved) -> Value {
    let found = cut(shop, saved, &|journal| journal["phase"] == json!("clean"));
    let gone = texts(&found["gone"]);
    assert!(gone.iter().filter(|path| path.starts_with("Contents/")).count() == 3, "{gone:?}");
    assert!(gone.iter().all(|path| shop.stick.join(path).is_file()));
    found
}

pub fn olds(shop: &Shop, saved: &Saved) {
    let now = content(&shop.stick);
    for (name, was) in content(&saved.stick).iter().filter(|(name, _)| name.starts_with("Contents/")) {
        assert_eq!(now.get(name), Some(was), "{name}");
    }
}

pub fn during(shop: &mut Shop, work: impl FnOnce(&Path, &Value) + Send) -> Result<Value> {
    shop.more["trial"] = json!({"slow": 1_000_000});
    let stick = shop.stick.clone();
    let done = std::thread::scope(|scope| {
        scope.spawn(move || {
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(10) {
                let there = Shop { _dir: None, root: PathBuf::new(), stick: stick.clone(), songs: BTreeMap::new(), lists: vec![], more: Value::Null };
                if let Some(found) = journal(&there) {
                    return work(&stick, &found);
                }
                std::thread::sleep(Duration::from_micros(200));
            }
            panic!("no journal");
        });
        shop.run(true)
    });
    shop.more["trial"] = json!({});
    done
}

pub fn stays(done: &Value) -> Vec<String> {
    texts(&done["stays"])
}

#[test]
fn a_journal_that_is_not_whole_deletes_nothing() {
    for (name, data) in [("journal", &b"torn"[..]), ("journal", b""), ("journal.next", b"torn")] {
        let shop = standard(3);
        shop.sync();
        let before = content(&shop.stick);
        let stage = shop.stick.join(STAGE);
        fs::create_dir(&stage).unwrap();
        for (name, data) in [(name, data), ("old-0", b"parked"), ("mine", OTHER)] {
            fs::write(stage.join(name), data).unwrap();
        }
        let done = mend(&shop);
        assert_eq!(done["recovered"], json!("left"), "{done}");
        assert!(!stage.exists());
        let after = content(&shop.stick);
        for (name, was) in &before {
            assert_eq!(after.get(name), Some(was), "{name}");
        }
        let place = after.keys().find_map(|name| name.strip_suffix("/mine")).expect("set aside").to_owned();
        assert!(place.starts_with("NU CRATE set aside") && !place.contains('/'), "{place}");
        assert!(done["note"].as_str().unwrap().contains(&place) && !done["note"].as_str().unwrap().contains(STAGE), "{done}");
        for (name, data) in [(name, data), ("old-0", b"parked"), ("mine", OTHER)] {
            assert_eq!(fs::read(shop.stick.join(&place).join(name)).unwrap(), data);
        }
        assert_eq!(mend(&shop)["recovered"], json!(null));
        shop.sync();
    }
}

#[test]
fn a_first_note_that_was_never_finished_leaves_nothing() {
    let shop = standard(3);
    shop.sync();
    let before = content(&shop.stick);
    fs::create_dir(shop.stick.join(STAGE)).unwrap();
    assert_eq!(mend(&shop)["recovered"], json!("undone"));
    assert_eq!(content(&shop.stick), before);
    let folder = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().path();
    let body = json!({"schema":2,"tag":"abc","update":"abcdef","adds":vec!["x"; 3000]}).to_string();
    let note = format!("{}\n{body}", blake3::hash(body.as_bytes()).to_hex()).into_bytes();
    let own = "abcdef .nu-crate-update/journal.next";
    for (data, noted, key, ours) in [
        (&note[..], true, "", true), (&note[..4096], true, own, true), (b"", true, own, true), (b"", true, "", false), (&note[..4096], true, "", false),
        (&note[..9], true, own, false), (b"0123", true, own, false), (b"", false, own, false), (&note[..4096], false, own, false),
    ] {
        fs::create_dir(shop.stick.join(STAGE)).unwrap();
        if noted {
            fs::write(folder.join("trail-note"), &note).unwrap();
        }
        let next = shop.stick.join(STAGE).join("journal.next");
        fs::write(&next, data).unwrap();
        if !key.is_empty() {
            ::stick::hand::signed(&fs::File::options().write(true).open(&next).unwrap(), key).unwrap();
        }
        let done = mend(&shop);
        assert_eq!(done["recovered"], json!(if ours { "undone" } else { "left" }), "{done}");
        let after = content(&shop.stick);
        assert!(before.iter().all(|(name, was)| after.get(name) == Some(was)));
        assert_eq!(after.len(), before.len() + usize::from(!ours), "{done}");
        for name in after.keys().filter(|name| !before.contains_key(*name)) {
            assert!(name.starts_with("NU CRATE set aside") && name.ends_with("/journal.next"), "{name}");
            fs::remove_dir_all(shop.stick.join(name).parent().unwrap()).unwrap();
        }
    }
}

#[test]
fn a_file_that_appears_at_a_planned_place_stays() {
    let mut shop = standard(3);
    shop.sync();
    let old = Truth::read(&shop.stick);
    shop.add(4);
    shop.add(5);
    shop.lists[1]["ids"] = json!(["1", "2", "3", "4", "5"]);
    let mut spot = PathBuf::new();
    let done = during(&mut shop, |stick, journal| {
        spot = stick.join(planned(journal).last().unwrap());
        fs::create_dir_all(spot.parent().unwrap()).unwrap();
        std::io::Write::write_all(&mut fs::File::create_new(&spot).unwrap(), OTHER).unwrap();
    });
    let error = done.unwrap_err().to_string();
    assert!(!error.contains("os error") && error.contains("Update again"), "{error}");
    assert_eq!(fs::read(&spot).unwrap(), OTHER);
    assert!(Truth::read(&shop.stick) == old && !shop.stick.join(STAGE).exists());
    shop.sync();
    assert_eq!(fs::read(&spot).unwrap(), OTHER);
}

#[test]
fn a_file_that_appears_before_the_repair_stays() {
    for phase in ["copy", "swap"] {
        let (shop, saved, old) = changed_shop();
        let found = cut(&shop, &saved, &|journal| {
            journal["phase"] == json!(phase) && planned(journal).iter().any(|path| !shop.stick.join(path).exists())
        });
        let spot = planned(&found).into_iter().map(|path| shop.stick.join(path)).find(|path| !path.exists()).unwrap();
        fs::create_dir_all(spot.parent().unwrap()).unwrap();
        fs::write(&spot, OTHER).unwrap();
        let done = mend(&shop);
        assert_eq!(done["recovered"], json!("undone"), "{phase} {done}");
        assert_eq!(fs::read(&spot).unwrap(), OTHER, "{phase}");
        assert!(Truth::read(&shop.stick) == old);
        olds(&shop, &saved);
        shop.sync();
        assert_eq!(fs::read(&spot).unwrap(), OTHER, "{phase}");
    }
}

#[test]
fn a_strange_file_in_the_work_folder_stays() {
    let mut shop = standard(3);
    shop.sync();
    shop.add(4);
    shop.lists[1]["ids"] = json!(["1", "2", "3", "4"]);
    let done = during(&mut shop, |stick, _| fs::write(stick.join(STAGE).join("mine"), OTHER).unwrap()).unwrap();
    assert_eq!(done["done"], json!(true), "{done}");
    let after = content(&shop.stick);
    let spot = after.keys().find(|name| name.ends_with("/mine")).expect("kept");
    assert!(!spot.contains(STAGE) && done["note"].as_str().unwrap().contains(spot.trim_end_matches("/mine")), "{done}");
    assert_eq!(after.keys().filter(|name| name.starts_with("NU CRATE set aside")).count(), 1);
    shop.check();
    shop.settled();
}

fn spoil(path: &Path) {
    let mut data = fs::read(path).unwrap();
    if path.starts_with("Contents") || path.extension().is_some_and(|ext| ext == "wav") {
        data.truncate(data.len() / 3);
    } else {
        *data.last_mut().unwrap() ^= 1;
    }
    fs::write(path, data).unwrap();
}

#[test]
fn a_damaged_new_file_brings_the_old_library_back() {
    for kind in [".wav", ".DAT", "export.pdb", "exportLibrary.db"] {
        let (shop, saved, old) = changed_shop();
        let found = just_before_cleaning(&shop, &saved);
        let moves = found["moves"].as_array().unwrap().iter().filter_map(|part| part["to"].as_str().map(str::to_owned)).collect::<Vec<_>>();
        let spot = moves.into_iter().chain(planned(&found)).find(|path| path.ends_with(kind)).unwrap_or_else(|| panic!("{kind}"));
        spoil(&shop.stick.join(&spot));
        let was = fs::read(shop.stick.join(&spot)).unwrap();
        let done = mend(&shop);
        assert_eq!(done["recovered"], json!("undone"), "{kind} {done}");
        assert!(done["note"].as_str().unwrap().contains(spot.rsplit('/').next().unwrap()), "{done}");
        assert!(Truth::read(&shop.stick) == old, "{kind}");
        olds(&shop, &saved);
        let kept = walk(&shop.stick).into_iter().any(|(_, (hash, ..))| hash == blake3::hash(&was).to_hex().as_str());
        assert!(kept, "{kind} the damaged file is gone");
        assert!(!shop.stick.join(STAGE).exists());
        shop.sync();
    }
}

#[test]
fn damage_on_both_sides_deletes_nothing_and_is_named() {
    let (shop, saved, _) = changed_shop();
    let found = just_before_cleaning(&shop, &saved);
    let new = planned(&found)[0].clone();
    spoil(&shop.stick.join(&new));
    let lost = texts(&found["gone"]).into_iter().find(|path| path.starts_with("Contents/")).unwrap();
    fs::remove_file(shop.stick.join(&lost)).unwrap();
    let before = content(&shop.stick);
    let done = mend(&shop);
    assert_eq!(done["recovered"], json!("left"), "{done}");
    let note = done["note"].as_str().unwrap();
    assert!(note.contains("damaged") && (note.contains(&new) || note.contains(&lost)), "{note}");
    let after = content(&shop.stick);
    for (name, was) in before.iter().filter(|(name, _)| name.starts_with("Contents/")) {
        assert_eq!(after.get(name), Some(was), "{name}");
    }
    assert!(!shop.stick.join(STAGE).exists());
    shop.sync();
}

#[test]
fn an_old_song_changed_during_the_break_is_not_cleaned_away() {
    let (shop, saved, _) = changed_shop();
    let found = just_before_cleaning(&shop, &saved);
    let spot = texts(&found["gone"]).into_iter().find(|path| path.starts_with("Contents/")).unwrap();
    wav(&shop.stick.join(&spot), 77);
    let was = fs::read(shop.stick.join(&spot)).unwrap();
    let done = mend(&shop);
    assert_eq!(done["recovered"], json!("finished"), "{done}");
    assert_eq!(fs::read(shop.stick.join(&spot)).unwrap(), was);
    assert_eq!(stays(&done), [spot]);
    shop.settled();
}

pub fn spot_of(shop: &Shop, title: &str) -> String {
    Truth::read(&shop.stick).songs.values().find(|song| song.title == title).unwrap().path.trim_start_matches('/').to_owned()
}

#[test]
fn a_song_replaced_from_outside_stays_when_it_leaves() {
    for recorded in [true, false] {
        let mut shop = standard(6);
        shop.sync();
        let [one, two, four] = ["Song 1", "Song 2", "Song 4"].map(|title| spot_of(&shop, title));
        wav(&shop.stick.join(&one), 70);
        fs::write(shop.stick.join(&four), OTHER).unwrap();
        let was = fs::read(shop.stick.join(&one)).unwrap();
        if !recorded {
            fs::write(shop.stick.join(&one), &was[..was.len() - 4]).unwrap();
            fs::remove_dir_all(shop.record()).unwrap();
        }
        let was = fs::read(shop.stick.join(&one)).unwrap();
        shop.lists[1]["ids"] = json!(["3"]);
        shop.lists[2]["ids"] = json!(["3", "4", "5", "6"]);
        wav(&shop.root.join("music/4/Song 4.wav"), 98);
        let done = shop.run(true).unwrap();
        assert_eq!((&done["done"], &done["removed"]), (&json!(true), &json!(2)), "{done}");
        assert_eq!(fs::read(shop.stick.join(&one)).unwrap(), was);
        assert_eq!(fs::read(shop.stick.join(&four)).unwrap(), OTHER);
        assert_eq!(shop.stick.join(&two).exists(), !recorded);
        let mut named = stays(&done);
        named.sort();
        named.retain(|name| name.starts_with("Contents/"));
        let wanted = if recorded { vec![one.clone(), four.clone()] } else { vec![one.clone(), two, four.clone()] };
        assert_eq!(named, wanted);
        assert!(done["note"].as_str().unwrap().contains(&one), "{done}");
        shop.check();
        shop.settled();
    }
}

#[test]
fn a_song_that_got_other_tags_on_the_usb_stays_when_it_leaves() {
    let mut shop = standard(4);
    shop.sync();
    let spot = shop.stick.join(spot_of(&shop, "Song 1"));
    let mut data = fs::read(&spot).unwrap();
    data.extend(b"LIST\x0c\0\0\0INFOINAMMine");
    fs::write(&spot, &data).unwrap();
    shop.lists[1]["ids"] = json!(["2"]);
    shop.lists[2]["ids"] = json!(["3", "4"]);
    let done = shop.run(true).unwrap();
    assert_eq!((&done["done"], stays(&done).len()), (&json!(true), 1), "{done}");
    assert_eq!(fs::read(&spot).unwrap(), data);
    shop.settled();
}

#[test]
fn a_song_replaced_while_the_update_prepares_stays() {
    let mut shop = standard(4);
    shop.sync();
    let one = spot_of(&shop, "Song 1");
    let spot = shop.stick.join(&one);
    let place = spot.clone();
    crate::progress::at("preparing", move || wav(&place, 70));
    shop.lists[1]["ids"] = json!(["2", "3"]);
    shop.lists[2]["ids"] = json!(["3", "4"]);
    let done = shop.run(true).unwrap();
    assert_eq!((&done["done"], &done["removed"]), (&json!(true), &json!(1)), "{done}");
    let was = shop.root.join("other.wav");
    wav(&was, 70);
    assert_eq!(fs::read(&spot).unwrap(), fs::read(&was).unwrap());
    assert_eq!(stays(&done), [one]);
    shop.check();
}

#[test]
fn a_song_replaced_while_its_new_sound_prepares_stays() {
    let shop = standard(3);
    shop.sync();
    let one = spot_of(&shop, "Song 1");
    let (spot, other) = (shop.stick.join(&one), shop.root.join("other.wav"));
    wav(&shop.root.join("music/1/Song 1.wav"), 98);
    wav(&other, 70);
    let place = spot.clone();
    crate::progress::at("preparing", move || wav(&place, 70));
    let done = shop.run(true).unwrap();
    assert_eq!((&done["done"], stays(&done)), (&json!(true), vec![one.clone()]), "{done}");
    assert_eq!(fs::read(&spot).unwrap(), fs::read(&other).unwrap());
    assert_ne!(spot_of(&shop, "Song 1"), one);
    shop.check();
}

fn heir(shop: &mut Shop) {
    shop.add(11);
    let path = shop.root.join("music/11/Song 1.wav");
    fs::rename(shop.root.join("music/11/Song 11.wav"), &path).unwrap();
    let song = shop.songs.get_mut(&11).unwrap();
    for (key, value) in [("path", json!(path)), ("artist", json!("Artist 1")), ("album", json!("Record 1"))] {
        song[key] = value;
    }
    shop.lists[1]["ids"] = json!(["11"]);
    shop.lists[2]["ids"] = json!(["2", "3"]);
}

#[test]
fn a_new_song_does_not_take_the_place_of_a_replaced_one() {
    let mut shop = standard(3);
    shop.sync();
    let spot = spot_of(&shop, "Song 1");
    wav(&shop.stick.join(&spot), 70);
    let was = fs::read(shop.stick.join(&spot)).unwrap();
    heir(&mut shop);
    let done = shop.sync();
    assert_eq!((&done["new"], &done["removed"]), (&json!(1), &json!(1)));
    assert_eq!(fs::read(shop.stick.join(&spot)).unwrap(), was);
    assert_ne!(spot_of(&shop, "Song 11"), spot);
}

#[test]
fn a_song_replaced_while_its_place_is_given_away_stops_the_update() {
    let mut shop = standard(3);
    shop.sync();
    let one = spot_of(&shop, "Song 1");
    let (spot, other) = (shop.stick.join(&one), shop.root.join("other.wav"));
    wav(&other, 70);
    heir(&mut shop);
    let place = spot.clone();
    crate::progress::at("preparing", move || wav(&place, 70));
    let error = shop.run(true).unwrap_err().to_string();
    assert!(error.contains("The USB changed during the update"), "{error}");
    assert_eq!(fs::read(&spot).unwrap(), fs::read(&other).unwrap());
    let done = shop.sync();
    assert_eq!(stays(&done), [one.clone()]);
    assert_eq!(fs::read(&spot).unwrap(), fs::read(&other).unwrap());
    assert_ne!(spot_of(&shop, "Song 11"), one);
}

pub fn sheets(path: &str, at: usize) -> [String; 3] {
    ["DAT", "EXT", "2EX"].map(|ext| format!("{}/ANLZ{at:04}.{ext}", analysis_folder(path).trim_start_matches('/')))
}

#[test]
fn an_analysis_file_of_somebody_else_stays() {
    let planner = standard(2);
    planner.sync();
    let path = format!("/{}", spot_of(&planner, "Song 2"));
    let shop = standard(2);
    for (at, ext) in [(0, 1), (1, 0), (2, 2)] {
        let spot = shop.stick.join(&sheets(&path, at)[ext]);
        fs::create_dir_all(spot.parent().unwrap()).unwrap();
        fs::write(spot, OTHER).unwrap();
    }
    shop.sync();
    for (at, ext) in [(0, 1), (1, 0), (2, 2)] {
        assert_eq!(fs::read(shop.stick.join(&sheets(&path, at)[ext])).unwrap(), OTHER);
    }
    for spot in sheets(&path, 3) {
        assert!(shop.stick.join(spot).is_file());
    }

    let shop = standard(2);
    for at in 0..=10 {
        let spot = shop.stick.join(&sheets(&path, at)[0]);
        fs::create_dir_all(spot.parent().unwrap()).unwrap();
        fs::write(spot, OTHER).unwrap();
    }
    let before = content(&shop.stick);
    let error = shop.run(true).unwrap_err().to_string();
    assert!(error.contains("Song 2") && error.contains("analysis"), "{error}");
    assert_eq!(content(&shop.stick), before);
}

#[test]
fn a_cover_of_somebody_else_stays() {
    let shop = standard(3);
    let spot = shop.stick.join("PIONEER/Artwork/00001/b1_m.jpg");
    fs::create_dir_all(spot.parent().unwrap()).unwrap();
    fs::write(&spot, OTHER).unwrap();
    shop.sync();
    assert_eq!(fs::read(&spot).unwrap(), OTHER);
}

#[test]
fn one_update_at_a_time() {
    let mut shop = standard(4);
    shop.sync();
    let saved = Saved::of(&shop);
    shop.add(5);
    shop.lists[2]["ids"] = json!(["5", "4"]);
    cut(&shop, &saved, &|journal| journal["phase"] == json!("copy"));
    let before = content(&shop.stick);
    let other = fs::File::open(&shop.stick).unwrap();
    flock(&other, FlockOperation::LockExclusive).unwrap();
    let mending = || update::mend(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record()})).unwrap());
    for done in [mending(), shop.run(true), shop.run(false), update::remember(serde_json::from_value(shop.order()).unwrap())] {
        let error = done.unwrap_err().to_string();
        assert!(error.contains("already"), "{error}");
        assert_eq!(content(&shop.stick), before);
    }
    drop(other);
    assert_eq!(mending().unwrap()["recovered"], json!("undone"));
    shop.sync();
    leftovers(&shop);
}

#[test]
fn a_stop_while_the_old_library_comes_back_is_repaired_too() {
    for kind in [".wav", "export.pdb"] {
        let (shop, saved, old) = changed_shop();
        let found = just_before_cleaning(&shop, &saved);
        let spot = planned(&found).into_iter().chain(["PIONEER/rekordbox/export.pdb".to_owned()]).find(|path| path.ends_with(kind)).unwrap();
        spoil(&shop.stick.join(&spot));
        let was = blake3::hash(&fs::read(shop.stick.join(&spot)).unwrap()).to_hex().to_string();
        let ready = Saved { stick: shop.root.join("ready"), data: shop.root.join("ready-data") };
        copy(&shop.stick, &ready.stick);
        copy(&shop.record(), &ready.data);
        let mut stops = 0;
        for step in (0..).step_by(3) {
            ready.put(&shop);
            FUSE.set(Some(step));
            let _ = update::mend(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record()})).unwrap());
            let cut = FUSE.get() == Some(0);
            FUSE.set(None);
            mend(&shop);
            assert!(Truth::read(&shop.stick) == old, "{kind} {step}");
            olds(&shop, &saved);
            assert!(walk(&shop.stick).values().any(|(hash, ..)| *hash == was), "{kind} {step}");
            assert!(!shop.stick.join(STAGE).exists());
            if !cut {
                break;
            }
            stops += 1;
        }
        println!("{kind} {stops} stops");
        assert!(stops > 5);
        shop.sync();
    }
}

pub fn aged(shop: &Shop, found: &Value, phase: &str) {
    let mut old = found.clone();
    let map = old.as_object_mut().unwrap();
    for name in ["tag", "folders", "proofs"] {
        map.remove(name);
    }
    map.insert("schema".into(), json!(1));
    map.insert("phase".into(), json!(phase));
    let adds = texts(&found["adds"]);
    let moves = found["moves"].as_array().unwrap().iter().filter(|part| !adds.contains(&part["to"].as_str().unwrap().to_owned())).cloned().collect::<Vec<_>>();
    map.insert("moves".into(), json!(moves));
    let body = serde_json::to_vec(&old).unwrap();
    let data = [blake3::hash(&body).to_hex().as_bytes(), b"\n", &body].concat();
    let stage = shop.stick.join(STAGE);
    fs::remove_dir_all(&stage).unwrap();
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("journal"), data).unwrap();
}

#[test]
fn an_update_an_older_version_left_open_deletes_nothing_unproven() {
    let (shop, saved, old) = changed_shop();
    let found = just_before_cleaning(&shop, &saved);
    aged(&shop, &found, "swap");
    let done = mend(&shop);
    assert_eq!(done["recovered"], json!("finished"), "{done}");
    olds(&shop, &saved);
    assert_eq!(stays(&done).iter().filter(|path| path.starts_with("Contents/")).count(), 3, "{done}");
    shop.sync();

    let found = just_before_cleaning(&shop, &saved);
    saved.put(&shop);
    fs::create_dir(shop.stick.join(STAGE)).unwrap();
    aged(&shop, &found, "copy");
    let spot = shop.stick.join(&planned(&found)[0]);
    fs::create_dir_all(spot.parent().unwrap()).unwrap();
    fs::write(&spot, b"half").unwrap();
    fs::write(shop.stick.join(STAGE).join("0"), b"half").unwrap();
    let done = mend(&shop);
    assert_eq!((&done["recovered"], stays(&done).len()), (&json!("undone"), 1), "{done}");
    assert_eq!(fs::read(&spot).unwrap(), b"half");
    assert!(Truth::read(&shop.stick) == old && !shop.stick.join(STAGE).exists());
    shop.sync();
}
