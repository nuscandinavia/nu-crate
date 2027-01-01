use super::{safe::{aged, changed_shop, content, cut, just_before_cleaning, mend, olds, planned, sheets, spot_of, stays, texts, Saved, STAGE}, *};
use std::time::{Duration, SystemTime};

const LETTER: &[u8] = b"a letter of 22 letters";
const LONG: u32 = 441_000;

fn long(shop: &mut Shop, id: u32) {
    tone(&shop.root.join(format!("music/{id}/Song {id}.wav")), id, LONG);
    shop.songs.get_mut(&id).unwrap()["duration"] = json!(10.0);
}

fn forget(shop: &Shop) {
    fs::remove_dir_all(shop.record()).unwrap();
}

fn state(shop: &Shop) -> PathBuf {
    fs::read_dir(shop.record()).unwrap().map(|entry| entry.unwrap().path().join("state.json")).find(|path| path.is_file()).unwrap()
}

fn older(shop: &Shop) {
    let path = state(shop);
    let mut record = serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();
    record.as_object_mut().unwrap().remove("files");
    fs::write(path, record.to_string()).unwrap();
}

fn dated(path: &Path, seconds: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
}

fn between(path: &Path) {
    let mut data = fs::read(path).unwrap();
    assert!(data.len() > 1_000_000);
    data[75_000..135_000].iter_mut().for_each(|byte| *byte ^= 85);
    fs::write(path, data).unwrap();
}

fn keep(shop: &mut Shop, songs: &[u32]) {
    let ids = songs.iter().map(u32::to_string).collect::<Vec<_>>();
    shop.lists[1]["ids"] = json!(ids);
    shop.lists[2]["ids"] = json!(ids);
}

fn done(shop: &Shop) -> Value {
    let done = shop.run(true).unwrap();
    assert_eq!(done["done"], json!(true), "{done}");
    done
}

fn found(shop: &Shop, data: &[u8]) -> Vec<String> {
    let hash = blake3::hash(data).to_hex().to_string();
    walk(&shop.stick).into_iter().filter(|(_, was)| was.0 == hash).map(|(name, _)| name).collect()
}

#[test]
fn a_size_alone_proves_nothing() {
    let mut shop = standard(4);
    shop.sync();
    let [one, two] = ["Song 1", "Song 2"].map(|title| spot_of(&shop, title));
    forget(&shop);
    let size = fs::metadata(shop.stick.join(&one)).unwrap().len();
    wav(&shop.stick.join(&one), 70);
    assert_eq!(fs::metadata(shop.stick.join(&one)).unwrap().len(), size);
    let before = content(&shop.stick);
    keep(&mut shop, &[3, 4]);
    let done = done(&shop);
    let after = content(&shop.stick);
    for (name, was) in before.iter().filter(|(name, _)| !database(name)) {
        assert_eq!(after.get(name), Some(was), "{name}");
    }
    let named = stays(&done);
    assert!(named.contains(&one) && named.contains(&two), "{done}");
    shop.check();
    shop.settled();
}

#[test]
fn a_change_between_the_samples_is_found_through_its_time() {
    let mut shop = standard(4);
    long(&mut shop, 1);
    long(&mut shop, 2);
    shop.sync();
    let [one, two] = ["Song 1", "Song 2"].map(|title| spot_of(&shop, title));
    between(&shop.stick.join(&one));
    let was = fs::read(shop.stick.join(&one)).unwrap();
    let saved = Saved::of(&shop);
    keep(&mut shop, &[3, 4]);
    let gone = done(&shop);
    assert_eq!(fs::read(shop.stick.join(&one)).unwrap(), was);
    assert_eq!(stays(&gone), [one.clone()]);
    assert!(!shop.stick.join(&two).exists());
    shop.settled();

    saved.put(&shop);
    keep(&mut shop, &[1, 2, 3, 4]);
    let again = done(&shop);
    assert_eq!((&again["changed"], stays(&again)), (&json!(1), vec![one.clone()]), "{again}");
    assert_eq!(fs::read(shop.stick.join(&one)).unwrap(), was);
    assert_ne!(spot_of(&shop, "Song 1"), one);
    shop.check();
    shop.settled();
}

#[test]
fn a_file_with_another_date_is_proven_by_its_content() {
    for old in [false, true] {
        let mut shop = standard(4);
        long(&mut shop, 1);
        shop.sync();
        let [one, two] = ["Song 1", "Song 2"].map(|title| spot_of(&shop, title));
        if old {
            older(&shop);
        }
        dated(&shop.stick.join(&one), 1_600_000_000);
        shop.settled();
        keep(&mut shop, &[3, 4]);
        let done = done(&shop);
        assert_eq!(shop.stick.join(&one).exists(), old, "{done}");
        assert_eq!(stays(&done).contains(&one), old, "{done}");
        assert!(!shop.stick.join(&two).exists());
        shop.check();
        shop.settled();
    }
}

#[test]
fn an_analysis_file_and_a_cover_need_their_own_proof() {
    let mut shop = standard(6);
    shop.sync();
    let path = format!("/{}", spot_of(&shop, "Song 1"));
    let [_, ext, two] = sheets(&path, 0);
    let cover = Truth::read(&shop.stick).songs.values().find(|song| song.title == "Song 1").unwrap().cover.clone();
    let cover = crate::mirror::pictures(&cover)[1].clone();
    let spots = [ext, two, cover];
    for spot in &spots {
        assert!(shop.stick.join(spot).is_file(), "{spot}");
        fs::write(shop.stick.join(spot), LETTER).unwrap();
    }
    shop.add(8);
    keep(&mut shop, &[2, 3, 4, 5, 6, 8]);
    let done = done(&shop);
    for spot in &spots {
        assert_eq!(fs::read(shop.stick.join(spot)).unwrap(), LETTER, "{spot}");
    }
    let mut named = stays(&done);
    named.sort();
    let mut wanted = spots.to_vec();
    wanted.sort();
    assert_eq!(named, wanted);
    assert!(!shop.stick.join(&path[1..]).exists() && !shop.stick.join(&sheets(&path, 0)[0]).exists());
    shop.check();
    shop.settled();
}

#[test]
fn a_strange_analysis_file_is_not_written_over() {
    let mut shop = standard(3);
    shop.sync();
    let path = format!("/{}", spot_of(&shop, "Song 2"));
    let two = sheets(&path, 0)[2].clone();
    fs::write(shop.stick.join(&two), LETTER).unwrap();
    moved(&mut shop, 2, 0.4);
    let done = done(&shop);
    assert_eq!(fs::read(shop.stick.join(&two)).unwrap(), LETTER);
    assert_eq!(stays(&done), [two]);
    assert!(sheets(&path, 1).iter().all(|spot| shop.stick.join(spot).is_file()));
    shop.check();
    shop.settled();
}

#[test]
fn a_finished_move_is_not_repeated_from_a_damaged_copy() {
    for kind in ["export.pdb", "exportLibrary.db", ".DAT", ".wav"] {
        let (shop, saved, _) = changed_shop();
        let found = just_before_cleaning(&shop, &saved);
        let part = found["moves"].as_array().unwrap().iter().find(|part| part["to"].as_str().unwrap().ends_with(kind)).unwrap();
        let [from, to] = ["from", "to"].map(|name| shop.stick.join(part[name].as_str().unwrap()));
        let good = fs::read(&to).unwrap();
        let mut bad = good.clone();
        bad[4095.min(good.len() - 1)] ^= 1;
        fs::create_dir_all(from.parent().unwrap()).unwrap();
        fs::write(&from, &bad).unwrap();
        let done = mend(&shop);
        assert_eq!(fs::read(&to).unwrap(), good, "{kind} {done}");
        assert_eq!(done["recovered"], json!("finished"), "{kind} {done}");
        let kept = super::proof::found(&shop, &bad);
        assert!(kept.len() == 1 && kept[0].starts_with("NU CRATE set aside"), "{kind} {kept:?} {done}");
        shop.check();
        shop.settled();
    }
}

#[test]
fn an_empty_file_of_somebody_else_does_not_become_a_song() {
    for plain in [false, true] {
        let (mut shop, saved, old) = changed_shop();
        shop.more["trial"] = json!({"plain": plain});
        let planned = |journal: &Value| planned(journal).into_iter().map(|path| shop.stick.join(path)).find(|path| !path.exists());
        let found = cut(&shop, &saved, &|journal| journal["phase"] == json!("swap") && planned(journal).is_some());
        let spot = planned(&found).unwrap();
        fs::create_dir_all(spot.parent().unwrap()).unwrap();
        fs::write(&spot, b"").unwrap();
        let done = mend(&shop);
        assert_eq!(fs::read(&spot).unwrap(), b"", "{done}");
        let name = spot.strip_prefix(&shop.stick).unwrap().to_string_lossy().into_owned();
        assert_eq!((&done["recovered"], stays(&done)), (&json!("undone"), vec![name]), "{done}");
        assert!(Truth::read(&shop.stick) == old);
        olds(&shop, &saved);
        shop.sync();
        assert_eq!(fs::read(&spot).unwrap(), b"");
    }
}

pub fn blank(path: &Path, key: &str) {
    ::stick::hand::signed(&fs::File::create(path).unwrap(), key).unwrap();
}

#[test]
fn an_empty_file_we_placed_goes_again() {
    let (mut shop, saved, old) = changed_shop();
    shop.more["trial"] = json!({"plain": true});
    let there = |shop: &Shop, journal: &Value| {
        let to = journal["moves"].as_array().unwrap().iter().map(|part| part["to"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        to.into_iter().find(|path| fs::read(shop.stick.join(path)).is_ok_and(|data| data.starts_with(b"NU CRATE")))
    };
    for ours in [true, false] {
        let found = cut(&shop, &saved, &|journal| journal["phase"] == json!("swap") && there(&shop, journal).is_some());
        let spot = there(&shop, &found).unwrap();
        if ours {
            blank(&shop.stick.join(&spot), &format!("{} {spot}", found["update"].as_str().unwrap()));
        } else {
            fs::write(shop.stick.join(&spot), b"").unwrap();
        }
        let done = mend(&shop);
        if ours {
            assert_eq!((&done["recovered"], &done["stays"], &done["note"]), (&json!("finished"), &Value::Null, &Value::Null), "{done}");
            assert!(Truth::read(&shop.stick) != old && !shop.stick.join(STAGE).exists());
            assert!(fs::metadata(shop.stick.join(&spot)).unwrap().len() > 0);
            shop.check();
            shop.settled();
        } else {
            assert_eq!((&done["recovered"], stays(&done)), (&json!("undone"), vec![spot.clone()]), "{done}");
            assert_eq!(fs::metadata(shop.stick.join(&spot)).unwrap().len(), 0);
            assert!(Truth::read(&shop.stick) == old && !shop.stick.join(STAGE).exists());
        }
    }
}

#[test]
fn a_stop_on_a_drive_without_safe_renames_is_repaired_too() {
    let mut shop = standard(6);
    shop.more["trial"] = json!({"plain": true});
    stops(shop, if std::env::var_os("NU_LONG").is_some() { 1 } else { 5 });
}

#[test]
fn leftovers_of_somebody_else_go_aside_in_a_repair() {
    let (shop, saved, _) = changed_shop();
    for (name, more) in [("journal.next", Some("._letter")), ("journal.next", None)] {
        saved.put(&shop);
        let stage = shop.stick.join(STAGE);
        fs::create_dir(&stage).unwrap();
        fs::write(stage.join(name), b"note").unwrap();
        if let Some(more) = more {
            fs::write(stage.join(more), LETTER).unwrap();
        }
        let done = mend(&shop);
        assert!(!stage.exists());
        assert_eq!(super::proof::found(&shop, b"note").len(), 1, "{more:?} {done}");
        assert_eq!(super::proof::found(&shop, LETTER).len(), usize::from(more.is_some()), "{done}");
        assert!(done["note"].as_str().is_some_and(|note| note.contains("NU CRATE set aside")), "{done}");
    }
    for phase in ["copy", "swap"] {
        let slot = || walk(&shop.stick).into_keys().find(|name| name.starts_with(STAGE) && name.ends_with(|end: char| end.is_ascii_digit()));
        cut(&shop, &saved, &|journal| journal["phase"] == json!(phase) && slot().is_some());
        let slot = slot().unwrap();
        fs::write(shop.stick.join(&slot), b"mine").unwrap();
        let shadow = slot.replace("-0/", "-0/._x");
        fs::write(shop.stick.join(shadow), LETTER).unwrap();
        let done = mend(&shop);
        assert!(!shop.stick.join(STAGE).exists());
        assert_eq!(super::proof::found(&shop, b"mine").len(), 1, "{phase} {done}");
        assert_eq!(super::proof::found(&shop, LETTER).len(), 1, "{phase} {done}");
        olds(&shop, &saved);
        shop.sync();
    }
}

#[test]
fn a_shadow_file_of_somebody_else_stays_in_its_folder() {
    let mut shop = standard(3);
    shop.sync();
    let one = shop.stick.join(spot_of(&shop, "Song 1"));
    let spot = one.with_file_name("._letter");
    fs::write(&spot, LETTER).unwrap();
    keep(&mut shop, &[2, 3]);
    done(&shop);
    assert!(!one.exists());
    assert_eq!(fs::read(&spot).unwrap(), LETTER);
}

#[test]
fn an_older_open_update_names_what_it_cannot_prove() {
    let (shop, saved, _) = changed_shop();
    let found = just_before_cleaning(&shop, &saved);
    aged(&shop, &found, "swap");
    let spot = planned(&found)[0].clone();
    let data = fs::read(shop.stick.join(&spot)).unwrap();
    fs::write(shop.stick.join(&spot), &data[..5]).unwrap();
    let done = mend(&shop);
    assert_eq!(done["recovered"], json!("left"), "{done}");
    assert!(stays(&done).contains(&spot), "{done}");
    assert!(done["note"].as_str().is_some_and(|note| note.contains(&spot)), "{done}");
    olds(&shop, &saved);
    shop.sync();
}

#[test]
fn a_hole_in_converted_sound_is_heard_without_a_record() {
    let mut shop = plain::blank();
    plain::add(&mut shop, 1, "Song.WAVE");
    let source = shop.root.join("music/1/Song.WAVE");
    tone(&source, 1, LONG);
    shop.songs.get_mut(&1).unwrap()["duration"] = json!(10.0);
    plain::put(&shop);
    let spot = shop.stick.join(spot_of(&shop, "Song 1"));
    let good = fs::read(&spot).unwrap();
    forget(&shop);
    assert_eq!(shop.run(false).unwrap()["changed"], json!(0));
    let mut data = good.clone();
    let hole = data.len() / 16;
    data[hole..hole + 8192].fill(0);
    fs::write(&spot, &data).unwrap();
    let done = plain::put(&shop);
    assert_eq!(done["changed"], json!(1), "{done}");
    assert_eq!(fs::read(&spot).unwrap(), data);
    assert_eq!(fs::read(shop.stick.join(spot_of(&shop, "Song 1"))).unwrap(), good);
}

#[test]
fn what_a_stop_leaves_is_known_through_the_trail() {
    let (shop, saved, old) = changed_shop();
    let before = content(&saved.stick);
    let slots = |shop: &Shop| walk(&shop.stick).into_keys().filter(|name| name.starts_with(STAGE) && name.ends_with(|end: char| end.is_ascii_digit())).collect::<Vec<_>>();
    for lost in 0..3 {
        let found = cut(&shop, &saved, &|journal| journal["phase"] == json!("copy") && slots(&shop).len() > 6);
        let some = slots(&shop).into_iter().last().unwrap();
        match lost {
            1 => blank(&shop.stick.join(&some), &format!("{} {some}", found["update"].as_str().unwrap())),
            2 => fs::write(shop.stick.join(&some), b"").unwrap(),
            _ => {}
        }
        let done = mend(&shop);
        assert_eq!(done["recovered"], json!("undone"));
        assert!(texts(&done["stays"]).is_empty());
        assert!(Truth::read(&shop.stick) == old);
        let after = content(&shop.stick).into_iter().filter(|(name, _)| !before.contains_key(name)).map(|(name, _)| name).collect::<Vec<_>>();
        if lost == 2 {
            assert!(after.len() == 1 && after[0].starts_with("NU CRATE set aside") && done["note"].is_string(), "{after:?} {done}");
        } else {
            assert!(after.is_empty() && done["note"].is_null(), "{lost} {after:?} {done}");
        }
    }
}

#[test]
fn a_song_taken_over_does_not_become_ours_through_the_receipt() {
    let mut shop = standard(4);
    exported(&shop, 55, &[1, 2, 3, 4], &[(901, "One", &[0, 1, 2, 3])]);
    let [one, two] = ["Song 3", "Song 4"].map(|title| spot_of(&shop, title));
    let path = shop.stick.join(crate::look::MANIFEST);
    let mut receipt = ::stick::receipt::read(&fs::read(&path).unwrap()).unwrap();
    assert!(receipt.songs.iter().all(|song| song.sum != 0));
    receipt.songs.retain(|song| song.path.trim_start_matches('/') != one);
    fs::write(&path, receipt.write().unwrap()).unwrap();
    shop.more["library"] = json!({"db": 55});
    shop.lists.clear();
    shop.list("901", "One", "root", &[1, 2, 3, 4]);
    for id in [3, 4] {
        shop.songs.get_mut(&id).unwrap()["title"] = json!(format!("New {id}"));
    }
    done(&shop);
    assert_eq!([spot_of(&shop, "New 3"), spot_of(&shop, "New 4")], [one.clone(), two.clone()]);
    forget(&shop);
    shop.lists[0]["ids"] = json!(["1", "2"]);
    let ids = Truth::read(&shop.stick).songs.into_iter().filter(|(_, song)| song.title.starts_with("New")).map(|(id, _)| id).collect::<Vec<_>>();
    shop.more["dropSongs"] = json!(ids);
    let done = done(&shop);
    assert!(shop.stick.join(&one).exists() && !shop.stick.join(&two).exists(), "{done}");
    assert!(stays(&done).contains(&one) && !stays(&done).contains(&two), "{done}");
}

#[test]
fn a_fresh_export_leaves_its_proof_for_the_record() {
    for (told, record) in [(false, true), (true, true), (true, false)] {
        let mut shop = standard(4);
        shop.sync();
        let folder = state(&shop).parent().unwrap().to_owned();
        let stage = shop.root.join("stage");
        fs::create_dir(&stage).unwrap();
        for name in ["Contents", "PIONEER"] {
            fs::rename(shop.stick.join(name), stage.join(name)).unwrap();
        }
        walk(&shop.stick).into_iter().for_each(|(name, _)| fs::remove_file(shop.stick.join(name)).unwrap());
        fs::read_dir(&shop.stick).unwrap().for_each(|entry| fs::remove_dir_all(entry.unwrap().path()).unwrap());
        forget(&shop);
        let wrote = crate::device::publish_tree(&fs::File::open(&shop.stick).unwrap(), &stage, || Ok(()), &mut |_| Ok(())).unwrap();
        let key = folder.file_name().unwrap().to_str().unwrap();
        if told {
            crate::trail::leave(key, &wrote).unwrap();
        }
        if record {
            update::remember(serde_json::from_value(shop.order()).unwrap()).unwrap();
        } else {
            assert!(shop.run(false).unwrap()["error"].is_null());
        }
        fs::remove_file(shop.stick.join(crate::look::MANIFEST)).unwrap_or_default();
        let one = spot_of(&shop, "Song 1");
        let cover = Truth::read(&shop.stick).songs.values().find(|song| song.title == "Song 1").unwrap().cover.clone();
        let spots = sheets(&format!("/{one}"), 0).into_iter().chain(crate::mirror::pictures(&cover)).chain([one]).collect::<Vec<_>>();
        assert!(spots.len() == 8 && spots.iter().all(|spot| shop.stick.join(spot).is_file()));
        keep(&mut shop, &[2, 3, 4]);
        let done = done(&shop);
        assert_eq!(spots.iter().filter(|spot| shop.stick.join(spot).exists()).count(), if told { 0 } else { 8 }, "{done}");
        assert_eq!(stays(&done).len(), if told { 0 } else { 8 }, "{done}");
        assert!(crate::trail::taken(key).unwrap() == Default::default());
        shop.check();
        shop.settled();
    }
}

#[test]
fn songs_of_a_fresh_folder_can_go_later() {
    let mut shop = standard(4);
    let mut order = shop.order();
    order.as_object_mut().unwrap().remove("record");
    assert_eq!(crate::export(serde_json::from_value(order).unwrap(), false).unwrap()["verified"], json!(true));
    let one = Truth::read(&shop.stick).songs.values().find(|song| song.title == "Song 1").unwrap().clone();
    let spots = crate::mirror::pictures(&one.cover);
    assert!(spots.len() == 4 && spots.iter().all(|spot| shop.stick.join(spot).is_file()));
    fs::write(shop.stick.join(&spots[3]), LETTER).unwrap();
    keep(&mut shop, &[2, 3, 4]);
    let done = done(&shop);
    let there = spots.iter().map(|spot| shop.stick.join(spot).exists()).collect::<Vec<_>>();
    assert_eq!((there, stays(&done)), (vec![false, false, false, true], vec![spots[3].clone()]), "{done}");
    assert!(!shop.stick.join(one.path.trim_start_matches('/')).exists());
    shop.settled();
}

#[test]
fn an_older_record_learns_the_small_covers() {
    for learned in [false, true] {
        let mut shop = standard(4);
        shop.sync();
        older(&shop);
        if learned {
            assert_eq!(shop.run(true).unwrap()["empty"], json!(true));
        }
        let cover = Truth::read(&shop.stick).songs.values().find(|song| song.title == "Song 1").unwrap().cover.clone();
        let spots = crate::mirror::pictures(&cover);
        assert!(spots.len() == 4 && spots.iter().all(|spot| shop.stick.join(spot).is_file()));
        keep(&mut shop, &[2, 3, 4]);
        let done = done(&shop);
        let named = stays(&done);
        for spot in &spots {
            let small = !spot.ends_with("_m.jpg");
            assert_eq!(shop.stick.join(spot).exists(), small && !learned, "{learned} {spot} {done}");
            assert_eq!(named.contains(spot), small && !learned, "{learned} {spot} {done}");
        }
        assert_eq!(named.is_empty(), learned, "{done}");
        shop.check();
        shop.settled();
    }
}

#[test]
fn a_receipt_decides_when_the_record_knows_no_sum() {
    for (receipt, changed) in [(true, true), (true, false), (false, false)] {
        let mut shop = standard(4);
        long(&mut shop, 3);
        exported(&shop, 55, &[1, 2, 3, 4], &[(901, "One", &[0, 1, 2, 3])]);
        shop.more["library"] = json!({"db": 55});
        shop.lists.clear();
        shop.list("901", "One", "root", &[1, 2, 3, 4]);
        shop.songs.get_mut(&1).unwrap()["title"] = json!("New 1");
        done(&shop);
        let three = spot_of(&shop, "Song 3");
        older(&shop);
        assert!(shop.stick.join(crate::look::MANIFEST).is_file());
        if !receipt {
            fs::remove_file(shop.stick.join(crate::look::MANIFEST)).unwrap();
        }
        let path = shop.stick.join(&three);
        let date = fs::metadata(&path).unwrap().modified().unwrap();
        if changed {
            between(&path);
            fs::File::options().write(true).open(&path).unwrap().set_modified(date).unwrap();
        }
        shop.lists[0]["ids"] = json!(["1", "2", "4"]);
        let gone = Truth::read(&shop.stick).songs.into_iter().filter(|(_, song)| song.title == "Song 3").map(|(id, _)| id).collect::<Vec<_>>();
        shop.more["dropSongs"] = json!(gone);
        let answer = done(&shop);
        assert_eq!((path.is_file(), stays(&answer).contains(&three)), (changed, changed), "{answer}");
    }
}
