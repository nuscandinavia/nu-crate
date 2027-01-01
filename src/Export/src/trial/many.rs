use super::*;
use ::stick::{look::name, model::Slot};
use crate::together;
use std::{sync::Mutex, time::{Duration, Instant}};

type Plain = BTreeMap<String, String>;

fn plain(root: &Path) -> Plain {
    walk(root).into_iter().filter(|(name, _)| !name.contains("._")).map(|(name, was)| (name, was.0)).collect()
}

fn order_for(shop: &Shop, stick: &Path, more: &Value) -> Value {
    let mut order = shop.order();
    let ids = order["tracks"].as_array().unwrap().iter().map(|song| song["id"].clone()).collect::<Vec<_>>();
    let map = order.as_object_mut().unwrap();
    map.remove("tracks");
    map.remove("library");
    map.insert("destination".into(), json!(stick));
    map.insert("songs".into(), json!(ids));
    map.extend(more.as_object().cloned().unwrap_or_default());
    order
}

fn together_with(shop: &Shop, drives: &[(&Path, Value)], say: &(dyn Fn(usize, &Value) + Sync)) -> Vec<Value> {
    let order = shop.order();
    let drives = drives.iter().map(|(stick, more)| order_for(shop, stick, more)).collect::<Vec<_>>();
    let group = json!({"library": order["library"], "tracks": shop.songs.values().collect::<Vec<_>>(), "drives": drives});
    together::run(serde_json::from_value(group).unwrap(), false, say).unwrap()
}

fn all(shop: &Shop, drives: &[(&Path, Value)]) -> Vec<Value> {
    together_with(shop, drives, &|_, _| {})
}

fn sticks(shop: &Shop, count: usize) -> Vec<PathBuf> {
    (0..count).map(|n| {
        let stick = shop.root.join(format!("USB {n}"));
        fs::create_dir(&stick).unwrap();
        stick
    }).collect()
}

fn at<T>(shop: &mut Shop, stick: &Path, work: impl FnOnce(&Shop) -> T) -> T {
    let was = std::mem::replace(&mut shop.stick, stick.to_owned());
    let done = work(shop);
    shop.stick = was;
    done
}

fn record(shop: &Shop, stick: &Path) -> PathBuf {
    shop.record().join(crate::stick::Stick::open(stick, None, true).unwrap().key)
}

fn later(shop: &mut Shop) {
    shop.add(13);
    moved(shop, 2, 0.4);
    picture(&shop.root.join("music/3/cover.jpg"), 252);
    wav(&shop.root.join("music/4/Song 4.wav"), 99);
    shop.lists[1]["ids"] = json!(["2", "3", "4", "13"]);
    shop.lists[2]["name"] = json!("Three");
}

fn data(name: &str) -> bool {
    name.starts_with("PIONEER/rekordbox/exportLibrary") || name.ends_with(".sync")
}

#[test]
fn two_and_four_drives_get_what_one_gets() {
    for count in [2, 4] {
        let mut shop = standard(12);
        let drives = sticks(&shop, count);
        shop.sync();
        let wish = drives.iter().map(|stick| (stick.as_path(), json!({}))).collect::<Vec<_>>();
        for round in 0..2 {
            let done = all(&shop, &wish);
            let single = plain(&shop.stick);
            for (stick, done) in drives.iter().zip(&done) {
                assert_eq!(done["done"], json!(true), "{done}");
                let mine = plain(stick);
                assert!(mine.keys().eq(single.keys()), "round {round}");
                for (name, hash) in single.iter().filter(|(name, _)| !data(name)) {
                    assert_eq!(mine.get(name), Some(hash), "round {round} {name}");
                }
                at(&mut shop, stick, |shop| {
                    shop.check();
                    shop.settled();
                    leftovers(shop);
                });
                assert!(Truth::read(stick) == Truth::read(&shop.stick));
            }
            later(&mut shop);
            shop.sync();
        }
    }
}

#[test]
fn a_blank_drive_and_one_behind_go_in_the_same_turn() {
    let mut shop = standard(12);
    let drives = sticks(&shop, 3);
    all(&shop, &[(&drives[0], json!({}))]);
    let before = plain(&drives[0]);
    later(&mut shop);
    let own = json!({"lists": [shop.lists[0], shop.lists[1]], "songs": ["2", "3", "4", "13"]});
    let done = all(&shop, &[(&drives[0], json!({})), (&drives[1], json!({})), (&drives[2], own)]);
    let counts = done.iter().map(|done| (done["new"].as_u64().unwrap(), done["changed"].as_u64().unwrap(), done["removed"].as_u64().unwrap())).collect::<Vec<_>>();
    assert_eq!(counts, [(1, 3, 1), (12, 0, 0), (4, 0, 0)], "{done:?}");
    let after = plain(&drives[0]);
    assert_eq!(before.iter().filter(|(name, hash)| name.starts_with("Contents/") && after.get(*name) == Some(hash)).count(), 10);
    for stick in &drives[..2] {
        at(&mut shop, stick, |shop| { shop.check(); shop.settled(); leftovers(shop); });
    }
    assert_eq!(Truth::read(&drives[2]).songs.len(), 4);
    assert_eq!(Truth::read(&drives[2]).lists.len(), 2);
}

#[test]
fn one_bad_drive_stops_alone() {
    let kinds = [
        (json!({"fuse": 0}), "away"),
        (json!({"fuse": 0, "error": 28}), "full"),
        (json!({"fuse": 0, "error": 5}), "broken"),
        (json!({"fuse": 0, "error": -1}), "open"),
    ];
    for (step, fuse) in [0, 7, 19, 33, 52, 61, 66].into_iter().enumerate() {
        let mut shop = standard(12);
        let drives = sticks(&shop, 6);
        let wish = drives.iter().map(|stick| (stick.as_path(), json!({}))).collect::<Vec<_>>();
        if step % 2 == 0 {
            all(&shop, &wish);
            later(&mut shop);
        }
        let old = drives.iter().map(|stick| (step % 2 == 0).then(|| Truth::read(stick))).collect::<Vec<_>>();
        let wish = drives.iter().enumerate().map(|(n, stick)| {
            let trial = kinds.get(n.wrapping_sub(1)).map_or(Value::Null, |(trial, _)| {
                let mut trial = trial.clone();
                trial["fuse"] = json!(fuse);
                trial
            });
            (stick.as_path(), json!({"trial": trial}))
        }).collect::<Vec<_>>();
        let done = all(&shop, &wish);
        for (n, answer) in done.iter().enumerate() {
            if n == 0 || n == 5 {
                assert_eq!(answer["done"], json!(true), "{fuse} {n} {answer}");
                continue;
            }
            if answer["done"] != json!(true) {
                let kind = answer["kind"].as_str();
                assert!(answer["error"].as_str().is_some_and(|line| line.len() < 190 && !line.contains("os error")) && answer["canceled"] == json!(false), "{fuse} {n} {answer}");
                assert!(kind.is_none() && n == 1 || kind == Some("open") || kind == Some(kinds[n - 1].1), "{fuse} {n} {answer}");
            }
        }
        println!("{fuse} {:?}", done.iter().map(|done| (done["done"].clone(), done["kind"].clone())).collect::<Vec<_>>());
        FUSE.set(None);
        let good = Truth::read(&drives[0]);
        for (stick, was) in drives.iter().zip(&old) {
            let mend = json!({"destination": stick, "record": shop.record()});
            update::mend(&serde_json::from_value(mend).unwrap()).unwrap();
            match was {
                Some(was) => { let now = Truth::read(stick); assert!(now == *was || now == good, "{fuse}"); }
                None => assert!(!stick.join("PIONEER/rekordbox/export.pdb").exists() || Truth::read(stick) == good, "{fuse}"),
            }
        }
        let wish = drives.iter().map(|stick| (stick.as_path(), json!({}))).collect::<Vec<_>>();
        for (stick, done) in drives.iter().zip(all(&shop, &wish)) {
            assert_eq!(done["done"], json!(true), "{done}");
            assert!(Truth::read(stick) == good);
            at(&mut shop, stick, |shop| { shop.check(); shop.settled(); leftovers(shop); });
        }
    }
}

#[test]
fn a_drive_that_is_gone_or_twice_there_gets_its_own_line() {
    let shop = standard(6);
    let drives = sticks(&shop, 2);
    let lost = shop.root.join("USB lost");
    let done = all(&shop, &[(&drives[0], json!({})), (&lost, json!({})), (&drives[0], json!({})), (&drives[1], json!({}))]);
    assert_eq!((&done[0]["done"], &done[3]["done"]), (&json!(true), &json!(true)));
    assert_eq!((&done[1]["kind"], &done[2]["kind"]), (&json!("away"), &json!("copy")), "{done:?}");
    assert!(Truth::read(&drives[0]) == Truth::read(&drives[1]));
}

#[test]
fn a_slow_drive_does_not_hold_the_fast_one() {
    let shop = standard(12);
    let drives = sticks(&shop, 2);
    let start = Instant::now();
    let ends = Mutex::new(vec![]);
    let slow = json!({"trial": {"slow": 900_000}});
    together_with(&shop, &[(&drives[0], slow), (&drives[1], json!({}))], &|drive, _| ends.lock().unwrap().push((drive, start.elapsed())));
    let ends = ends.into_inner().unwrap();
    println!("{ends:?}");
    assert_eq!((ends[0].0, ends[1].0), (1, 0));
    assert!(ends[1].1 > ends[0].1 + Duration::from_secs(1));
    assert!(Truth::read(&drives[0]) == Truth::read(&drives[1]));
}

#[test]
fn at_once_is_never_slower_than_in_turn() {
    let shop = standard(12);
    for (name, hub, most) in [("own ports", 0, 0.55), ("a hub with room for two", 200_000, 0.75), ("a hub with room for one", 400_000, 1.15)] {
        let mut turns = [Duration::ZERO; 2];
        for (turn, time) in turns.iter_mut().enumerate() {
            let drives = (0..3).map(|n| {
                let stick = shop.root.join(format!("{name} {turn} {n}"));
                fs::create_dir(&stick).unwrap();
                (stick, json!({"trial": {"slow": 400_000, "hub": hub}}))
            }).collect::<Vec<_>>();
            let wish = drives.iter().map(|(stick, trial)| (stick.as_path(), trial.clone())).collect::<Vec<_>>();
            let start = Instant::now();
            if turn == 0 { wish.chunks(1).for_each(|one| { all(&shop, one); }) } else { all(&shop, &wish); }
            *time = start.elapsed();
        }
        println!("{name}: in turn {:.2?}, at once {:.2?}", turns[0], turns[1]);
        assert!(turns[1].as_secs_f64() < turns[0].as_secs_f64() * most, "{name} {turns:?}");
    }
}

#[test]
fn each_drive_keeps_what_its_own_player_changed() {
    let mut shop = standard(8);
    let drives = sticks(&shop, 2);
    let wish = [(drives[0].as_path(), json!({})), (drives[1].as_path(), json!({}))];
    all(&shop, &wish);
    let tap = |time: u32| move |cues: &mut Vec<Cue>| cues.push(Cue { kind: 2, at: time, code: 1, ..Default::default() });
    at(&mut shop, &drives[0], |shop| play_with(shop, "Song 1", &tap(333)));
    at(&mut shop, &drives[1], |shop| play_with(shop, "Song 1", &tap(444)));
    edit(&drives[1], "UPDATE content SET rating=5 WHERE title='Song 2'; INSERT INTO history VALUES(7,1,'HISTORY 001',0,0); INSERT INTO history_content VALUES(7,1,1),(7,2,2);");
    shop.songs.get_mut(&3).unwrap()["comment"] = json!("both");
    let done = all(&shop, &wish);
    let kept = done.iter().map(|done| done["kept"].as_array().unwrap().iter().map(|kept| kept["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>()).collect::<Vec<_>>();
    assert_eq!(kept, [vec!["1".to_owned()], vec!["1".into(), "2".into()]]);
    let cues = |shop: &mut Shop, n: usize| at(shop, &drives[n], |shop| cues_of(shop, "Song 1"));
    assert!(cues(&mut shop, 0).contains(&(2, 333)) && !cues(&mut shop, 0).contains(&(2, 444)));
    assert!(cues(&mut shop, 1).contains(&(2, 444)) && !cues(&mut shop, 1).contains(&(2, 333)));
    assert_eq!((Truth::read(&drives[0]).plays.len(), Truth::read(&drives[1]).plays["HISTORY 001"].len()), (0, 2));

    let done = all(&shop, &[(&drives[0], json!({})), (&drives[1], json!({"mine": ["1"]}))]);
    assert_eq!((done[0]["kept"].as_array().unwrap().len(), done[1]["kept"].as_array().unwrap().len()), (1, 1));
    assert!(cues(&mut shop, 0).contains(&(2, 333)) && !cues(&mut shop, 1).contains(&(2, 444)));
    let done = all(&shop, &[(&drives[0], json!({"mine": ["1"]})), (&drives[1], json!({"mine": ["2"]}))]);
    assert_eq!((done[0]["kept"].as_array().unwrap().len(), done[1]["kept"].as_array().unwrap().len()), (0, 0));
    for stick in &drives {
        at(&mut shop, stick, |shop| { shop.check(); shop.settled(); });
    }
}

type Seen = (Vec<String>, Vec<String>, Option<u16>, u8, u8, String, Option<Vec<u8>>);

fn look(stick: &Path) -> Seen {
    let (new, old) = looks(stick);
    let names = |slots: &[Slot]| {
        let mut shown = slots.iter().filter(|slot| slot.shown).collect::<Vec<_>>();
        shown.sort_by_key(|slot| slot.order);
        shown.iter().map(|slot| name(slot.item).unwrap().to_owned()).collect::<Vec<_>>()
    };
    (names(&new.menus), names(&new.sorts), new.column, new.background, old.background, new.colors[0].clone(), fs::read(stick.join("PIONEER/DEVSETTING.DAT")).ok())
}

#[test]
fn menus_changed_here_reach_a_drive_that_has_a_library() {
    let mut shop = standard(3);
    shop.sync();
    shop.more["categories"] = json!(["KEY", "SEARCH", "PLAYLIST"]);
    shop.more["sorts"] = json!(["KEY", "BPM", "ARTIST"]);
    shop.more["subColumn"] = json!("BPM");
    shop.sync();
    let now = look(&shop.stick);
    assert_eq!((now.0, now.1), (vec!["KEY".to_owned(), "SEARCH".into(), "PLAYLIST".into()], vec!["KEY".to_owned(), "BPM".into(), "ARTIST".into()]));
    let shown = looks(&shop.stick).1.menus.iter().filter(|slot| slot.shown).map(|slot| (slot.order, name(slot.item).unwrap())).collect::<BTreeMap<_, _>>();
    assert_eq!(shown.into_values().collect::<Vec<_>>(), ["KEY", "SEARCH", "PLAYLIST"]);
}

#[test]
fn a_spare_takes_the_look_of_its_partner() {
    let mut shop = standard(6);
    let drives = sticks(&shop, 2);
    shop.more["background"] = json!(6);
    shop.more["categories"] = json!(["KEY", "PLAYLIST"]);
    at(&mut shop, &drives[0], |shop| shop.sync());
    fs::remove_dir_all(shop.record()).unwrap();
    let own = look(&drives[0]);
    shop.more["background"] = json!(2);
    shop.more["categories"] = json!(["PLAYLIST", "BPM", "KEY"]);
    let visit = |stick: &Path| {
        let visit = json!({"destination": stick, "record": shop.record(), "db": 77, "empty": true});
        crate::choice::visit(serde_json::from_value(visit).unwrap()).unwrap()
    };
    let key = visit(&drives[0])["key"].as_str().unwrap().to_owned();
    assert_eq!(visit(&drives[1])["empty"], json!(true));
    let spare = json!({"like": key});
    let wish = [(drives[0].as_path(), json!({})), (drives[1].as_path(), spare.clone())];
    for done in all(&shop, &wish) {
        assert_eq!(done["done"], json!(true), "{done}");
    }
    assert_eq!((look(&drives[0]), look(&drives[1])), (own.clone(), own));
    for done in all(&shop, &wish) {
        assert_eq!(done["empty"], json!(true), "{done}");
    }

    shop.more["background"] = json!(4);
    shop.more["categories"] = json!(["GENRE", "PLAYLIST"]);
    shop.more["colorNames"] = json!(["Warm", "B", "C", "D", "E", "F", "G", "H"]);
    let done = all(&shop, &[(&drives[1], spare.clone())]);
    assert_eq!((&done[0]["done"], &done[0]["settings"]), (&json!(true), &json!(true)));
    let next = look(&drives[1]);
    assert_eq!((next.0.clone(), next.3, next.4, next.5.as_str()), (vec!["GENRE".to_owned(), "PLAYLIST".into()], 4, 4, "Warm"));
    all(&shop, &wish);
    assert_eq!((look(&drives[0]), look(&drives[1])), (next.clone(), next));
    for done in all(&shop, &wish) {
        assert_eq!(done["empty"], json!(true), "{done}");
    }
    let done = all(&shop, &[(&drives[1], json!({}))]);
    assert_eq!(done[0]["empty"], json!(true), "the end of the pair changes nothing by itself");
}

#[test]
fn a_spare_that_had_its_own_look_changes_once() {
    let mut shop = standard(4);
    let drives = sticks(&shop, 2);
    shop.more["background"] = json!(3);
    at(&mut shop, &drives[0], |shop| shop.sync());
    shop.more["background"] = json!(5);
    at(&mut shop, &drives[1], |shop| shop.sync());
    fs::remove_dir_all(shop.record()).unwrap();
    for stick in &drives {
        let visit = json!({"destination": stick, "record": shop.record(), "db": 77});
        crate::choice::visit(serde_json::from_value(visit).unwrap()).unwrap();
    }
    let key = record(&shop, &drives[0]).file_name().unwrap().to_string_lossy().into_owned();
    let spare = [(drives[1].as_path(), json!({"like": key}))];
    let done = all(&shop, &spare);
    assert_eq!((&done[0]["settings"], look(&drives[1]).3), (&json!(true), 3));
    assert_eq!(all(&shop, &spare)[0]["empty"], json!(true));
}

#[test]
fn a_pair_is_remembered_and_old_records_still_read() {
    let shop = standard(2);
    let record = shop.record();
    fs::create_dir_all(record.join("OLD")).unwrap();
    fs::write(record.join("OLD/choice.json"), br#"{"schema":1,"name":"A","lists":["901"],"songs":[],"without":[],"permit":true}"#).unwrap();
    let old = crate::choice::read(&record.join("OLD")).unwrap().unwrap();
    assert_eq!((old.like.clone(), old.permit), (None, true));
    let save = |key: &str, like: Value| crate::choice::save(serde_json::from_value(json!({"record": record, "key": key, "choice": {"name": "B", "lists": ["901"], "permit": true, "like": like}})).unwrap());
    save("NEW-1", json!("OLD")).unwrap();
    assert_eq!(crate::choice::read(&record.join("NEW-1")).unwrap().unwrap().like.as_deref(), Some("OLD"));
    save("NEW-1", Value::Null).unwrap();
    assert!(!fs::read_to_string(record.join("NEW-1/choice.json")).unwrap().contains("like"));
    assert!(save("NEW-1", json!("NEW-1")).is_err() && save("NEW-1", json!("../OLD")).is_err());
}

#[test]
fn a_spare_reads_and_writes_the_playlists_of_its_partner() {
    let shop = standard(2);
    let record = shop.record();
    let save = |key: &str, lists: Value, like: Value| {
        crate::choice::save(serde_json::from_value(json!({"record": record, "key": key, "choice": {"name": key, "lists": lists, "permit": key != "C", "like": like}})).unwrap()).unwrap();
    };
    let lists = |key: &str| crate::choice::read(&record.join(key)).unwrap().unwrap().lists.into_iter().collect::<Vec<_>>();
    let led = |key: &str| {
        let own = crate::choice::read(&record.join(key)).unwrap().unwrap();
        crate::choice::leader(&record, key, own.like.as_deref()).map(|(root, lead, name)| (root, lead.lists.into_iter().collect::<Vec<_>>(), name))
    };
    save("A", json!(["901"]), Value::Null);
    save("B", json!(["901"]), json!("A"));
    save("C", json!(["901"]), json!("B"));
    assert_eq!((led("A"), led("B")), (None, Some(("A".into(), vec!["901".into()], "A".into()))));
    assert_eq!(led("C"), Some(("A".into(), vec!["901".into()], "B".into())));
    save("C", json!(["902"]), json!("B"));
    assert_eq!((lists("A"), lists("C")), (vec!["902".to_owned()], vec!["902".to_owned()]));
    assert!(crate::choice::read(&record.join("A")).unwrap().unwrap().permit);
    assert_eq!(led("B").unwrap().1, vec!["902".to_owned()]);
    save("B", json!(["903"]), Value::Null);
    assert_eq!((lists("A"), lists("B")), (vec!["902".to_owned()], vec!["903".to_owned()]));
    assert_eq!(led("C").unwrap().0, "B");
    save("A", json!(["901"]), json!("C"));
    save("B", json!(["901"]), json!("A"));
    assert!(led("A").is_some() && led("B").is_some() && led("C").is_some());
    fs::remove_dir_all(record.join("A")).unwrap();
    assert_eq!(led("B"), None);
}

#[test]
fn what_is_the_same_for_all_is_made_once() {
    let mut shop = standard(6);
    for id in 1..=6 {
        shop.songs.get_mut(&id).unwrap()["first"] = json!(0.01);
    }
    let drives = sticks(&shop, 3);
    let values = shop.songs.values().cloned().collect::<Vec<_>>();
    let pool = crate::pool::Pool::new(values, BTreeSet::new()).unwrap();
    let ids = (1..=6).collect::<Vec<u64>>();
    let ledger = crate::ledger::Ledger::default();
    let songs = std::thread::scope(|scope| {
        let jobs = (0..3).map(|_| scope.spawn(|| pool.songs(&ids, &ledger, &BTreeSet::new()).unwrap())).collect::<Vec<_>>();
        jobs.into_iter().map(|job| job.join().unwrap()).collect::<Vec<_>>()
    });
    for (a, b) in songs[0].iter().zip(&songs[1]).chain(songs[1].iter().zip(&songs[2])) {
        assert!(std::ptr::eq(&**a, &**b) && std::ptr::eq(a.checked().unwrap(), b.checked().unwrap()));
        assert_eq!(a.ready(true).unwrap().trio().unwrap(), b.ready(true).unwrap().trio().unwrap());
    }
    assert_eq!(fs::read_dir(pool.folder()).unwrap().count(), 0);
    let wish = drives.iter().map(|stick| (stick.as_path(), json!({}))).collect::<Vec<_>>();
    all(&shop, &wish);
}

#[test]
fn the_importer_waits_for_all_of_ours() {
    let dir = tempfile::tempdir_in("target").unwrap();
    let path = dir.path().canonicalize().unwrap().join("agent.lock");
    let free = || {
        let file = fs::File::options().append(true).create(true).open(&path).unwrap();
        rustix::fs::flock(&file, rustix::fs::FlockOperation::NonBlockingLockExclusive).is_ok()
    };
    let first = crate::bond::lock(&path, &mut || Ok(())).unwrap();
    let second = std::thread::scope(|scope| scope.spawn(|| crate::bond::lock(&path, &mut || Ok(())).unwrap()).join().unwrap());
    drop(first);
    assert!(!free());
    drop(second);
    assert!(free());
    assert!(crate::bond::lock(&path, &mut || Ok(())).is_ok());
}

#[test]
fn many_on_the_formats_of_real_sticks() {
    let Some(places) = std::env::var_os("NU_MANY_VOLUMES") else { return };
    let places = std::env::split_paths(&places).collect::<Vec<_>>();
    let mut shop = standard(18);
    places.iter().for_each(|place| wipe(place));
    let wish = places.iter().map(|place| (place.as_path(), json!({}))).collect::<Vec<_>>();
    shop.sync();
    for round in 0..2 {
        let done = all(&shop, &wish);
        let single = plain(&shop.stick);
        for (place, done) in places.iter().zip(&done) {
            assert_eq!(done["done"], json!(true), "{} {done}", place.display());
            let mine = plain(place);
            for (name, hash) in single.iter().filter(|(name, _)| !data(name)) {
                assert_eq!(mine.get(name), Some(hash), "round {round} {} {name}", place.display());
            }
            at(&mut shop, place, |shop| { shop.check(); shop.settled(); leftovers(shop); });
        }
        later(&mut shop);
        shop.sync();
    }
    places.iter().for_each(|place| wipe(place));
}

#[test]
fn odd_images_get_a_line_and_the_good_one_goes_on() {
    let Some(places) = std::env::var_os("NU_MANY_ODD") else { return };
    let places = std::env::split_paths(&places).collect::<Vec<_>>();
    let shop = standard(18);
    let wish = places.iter().map(|place| (place.as_path(), json!({}))).collect::<Vec<_>>();
    let done = all(&shop, &wish);
    println!("{done:#?}");
    assert_eq!(done[0]["done"], json!(true));
    let kinds = done[1..].iter().map(|done| done["kind"].as_str().unwrap_or(done["error"].as_str().unwrap_or("none"))).collect::<Vec<_>>();
    assert_eq!(kinds, ["This USB is read only", "room", "copy"]);
    assert_eq!(all(&shop, &wish[..1])[0]["empty"], json!(true));
}
