use super::*;
use ::stick::names::analysis_folder;

const HOME: &str = "Contents/Same/Same";

pub fn aiff(path: &Path, seed: u32) -> Vec<u8> {
    let source = path.with_extension("seed");
    wav(&source, seed);
    let sound = fs::read(&source).unwrap().split_off(44);
    fs::remove_file(source).unwrap();
    let mut out = b"FORM".to_vec();
    out.extend((sound.len() as u32 + 46).to_be_bytes());
    out.extend(b"AIFFCOMM\0\0\0\x12\0\x02");
    out.extend((sound.len() as u32 / 4).to_be_bytes());
    out.extend([0, 16, 0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
    out.extend(b"SSND");
    out.extend((sound.len() as u32 + 8).to_be_bytes());
    out.extend([0; 8]);
    out.extend(sound.chunks(2).flat_map(|pair| [pair[1], pair[0]]));
    out
}

pub fn blank() -> Shop {
    FUSE.set(None);
    let mut shop = Shop::new(0);
    shop.more["convert"] = json!(true);
    shop.list("901", "One", "root", &[]);
    shop
}

pub fn add(shop: &mut Shop, id: u32, name: &str) {
    shop.add(id);
    let from = shop.root.join(format!("music/{id}/Song {id}.wav"));
    let to = from.with_file_name(name);
    if name.ends_with(".aiff") {
        fs::write(&to, aiff(&to, id)).unwrap();
    } else {
        fs::rename(from, &to).unwrap();
    }
    let song = shop.songs.get_mut(&id).unwrap();
    for (key, value) in [("path", json!(to)), ("artist", json!("Same")), ("album", json!("Same"))] {
        song[key] = value;
    }
    shop.lists[0]["ids"].as_array_mut().unwrap().push(json!(id.to_string()));
}

fn odd(shop: &mut Shop, id: u32, name: &str) {
    add(shop, id, name);
    wav(&shop.root.join(format!("music/{id}/{name}")), id);
}

pub fn put(shop: &Shop) -> Value {
    let done = shop.run(true).unwrap();
    assert_eq!(done["done"], json!(true), "{done}");
    shop.settled();
    done
}

fn names(shop: &Shop) -> Vec<(u64, String)> {
    let found = Truth::read(&shop.stick);
    let mut out = found.songs.values().map(|song| (song.content, song.path.rsplit('/').next().unwrap().to_owned())).collect::<Vec<_>>();
    out.sort();
    for (id, name) in &out {
        let there = fs::read(shop.stick.join(HOME).join(name)).unwrap();
        assert!(there == aiff(&shop.root.join("own"), *id as u32), "sound of {id}");
    }
    out
}

fn wanted(names: &[(u64, &str)]) -> Vec<(u64, String)> {
    names.iter().map(|(id, name)| (*id, (*name).to_owned())).collect()
}

fn marked(shop: &Shop, owner: u64) {
    let root = &shop.stick;
    let [main, extra] = ["export.pdb", "exportExt.pdb"].map(|name| root.join("PIONEER/rekordbox").join(name));
    let day = library::about(&fs::read(&main).unwrap()).unwrap().unwrap().day;
    let mut whole = older(root);
    whole.owner = owner as u32;
    let db = changed(root);
    for song in &mut whole.songs {
        song.owner = owner;
        let was = song.clone();
        if fs::read(shop.songs[&(song.content as u32)]["path"].as_str().unwrap()).unwrap() != fs::read(root.join(was.path.trim_start_matches('/'))).unwrap() {
            song.path = was.path.replace(".aiff", &format!("-rbx-cdj-{}.aiff", song.id));
            song.analysis = format!("{}/ANLZ0000.DAT", analysis_folder(&song.path));
            let [old, new] = [&was, &*song].map(|song| [&song.path, &song.analysis].map(|path| root.join(path.trim_start_matches('/'))));
            fs::rename(&old[0], &new[0]).unwrap();
            let [dat, ext, two] = ["DAT", "EXT", "2EX"].map(|kind| fs::read(old[1].with_extension(kind)).unwrap());
            let to = anlz::turn(&Trio { dat, ext, two }, &Change { path: &song.path, converted: true, ..Change::default() }).unwrap();
            fs::remove_dir_all(old[1].parent().unwrap()).unwrap();
            fs::create_dir_all(new[1].parent().unwrap()).unwrap();
            for (kind, data) in [("DAT", to.dat), ("EXT", to.ext), ("2EX", to.two)] {
                fs::write(new[1].with_extension(kind), data).unwrap();
            }
        }
        let name = song.path.rsplit('/').next().unwrap();
        db.execute("UPDATE content SET path=?2,fileName=?3,analysisDataFilePath=?4,masterDbId=?5 WHERE content_id=?1", (song.id, &song.path, name, &song.analysis, owner as i64)).unwrap();
    }
    let books = library::write(&whole, &day).unwrap();
    fs::write(main, books.main).unwrap();
    fs::write(extra, books.tags).unwrap();
    fs::remove_file(root.join(crate::look::MANIFEST)).unwrap_or_default();
    fs::remove_dir_all(shop.record()).unwrap();
}

#[test]
fn converted_songs_get_plain_names() {
    let mut shop = blank();
    for (id, name) in [(1, "Song.WAVE"), (2, "Song.aiff"), (3, "SONG.WAVE"), (4, "Other.v1.WAVE")] {
        add(&mut shop, id, name);
    }
    odd(&mut shop, 5, "Same end.aiff");
    put(&shop);
    assert_eq!(names(&shop), wanted(&[(1, "Song.aiff"), (2, "Song-2.aiff"), (3, "SONG-3.aiff"), (4, "Other.v1.aiff"), (5, "Same end.aiff")]));
    leftovers(&shop);
}

#[test]
fn a_converted_song_and_an_original_never_meet() {
    for (first, second) in [("Song.WAVE", "song.aiff"), ("Song.aiff", "song.WAVE"), ("Song.WAVE", "SONG.WAVE")] {
        let mut shop = blank();
        add(&mut shop, 1, first);
        put(&shop);
        assert_eq!(names(&shop), wanted(&[(1, "Song.aiff")]));
        let before = walk(&shop.stick);
        add(&mut shop, 2, second);
        put(&shop);
        let name = format!("{}-2.aiff", second.split('.').next().unwrap());
        assert_eq!(names(&shop), wanted(&[(1, "Song.aiff"), (2, &name)]));
        let after = walk(&shop.stick);
        for (path, was) in before.iter().filter(|(path, _)| !database(path)) {
            assert_eq!(after.get(path), Some(was), "{path}");
        }
        leftovers(&shop);
    }
}

#[test]
fn a_file_that_is_not_ours_keeps_the_plain_name() {
    let mut shop = blank();
    let other = shop.stick.join(HOME).join("SONG.AIFF");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, b"somebody else").unwrap();
    add(&mut shop, 1, "Song.WAVE");
    put(&shop);
    assert_eq!(names(&shop), wanted(&[(1, "Song-1.aiff")]));
    assert_eq!(fs::read(other).unwrap(), b"somebody else");
}

#[test]
fn a_converted_song_is_not_written_again_without_its_record() {
    let mut shop = blank();
    add(&mut shop, 1, "Song.WAVE");
    odd(&mut shop, 2, "Other.aiff");
    put(&shop);
    let before = walk(&shop.stick);
    fs::remove_file(shop.stick.join(crate::look::MANIFEST)).unwrap_or_default();
    fs::remove_dir_all(shop.record()).unwrap();
    shop.songs.get_mut(&2).unwrap()["title"] = json!("New title");
    put(&shop);
    let after = walk(&shop.stick);
    for (path, was) in before.iter().filter(|(path, _)| path.starts_with("Contents/")) {
        assert_eq!(after.get(path), Some(was), "{path}");
    }
    leftovers(&shop);
}

#[test]
fn songs_with_the_old_name_keep_it() {
    for (owner, remembered) in [(77, true), (77, false), (0, false)] {
        let mut shop = blank();
        for (id, name) in [(1, "Song.WAVE"), (2, "Plain.aiff"), (3, "Third.WAVE")] {
            add(&mut shop, id, name);
        }
        odd(&mut shop, 4, "Fourth.aiff");
        put(&shop);
        marked(&shop, owner);
        let old = wanted(&[(1, "Song-rbx-cdj-1.aiff"), (2, "Plain.aiff"), (3, "Third-rbx-cdj-3.aiff"), (4, "Fourth-rbx-cdj-4.aiff")]);
        assert_eq!(names(&shop), old);
        let sounds = |shop: &Shop| walk(&shop.stick).into_iter().filter(|(name, _)| name.starts_with("Contents/")).collect::<Seen>();
        let before = sounds(&shop);
        if remembered {
            update::remember(serde_json::from_value(shop.order()).unwrap()).unwrap();
            shop.settled();
        }
        shop.songs.get_mut(&1).unwrap()["title"] = json!("New title");
        moved(&mut shop, 3, 0.4);
        let done = put(&shop);
        assert_eq!((&done["new"], &done["removed"]), (&json!(0), &json!(0)), "{owner} {done}");
        assert_eq!((names(&shop), sounds(&shop)), (old.clone(), before.clone()));
        add(&mut shop, 5, "song.WAVE");
        add(&mut shop, 6, "Third-rbx-cdj-3.aiff");
        shop.songs.get_mut(&1).unwrap()["title"] = json!("Another title");
        let done = put(&shop);
        assert_eq!((&done["new"], &done["removed"]), (&json!(2), &json!(0)), "{owner} {done}");
        let mut all = old;
        all.extend(wanted(&[(5, "song.aiff"), (6, "Third-rbx-cdj-3-6.aiff")]));
        assert_eq!(names(&shop), all);
        assert!(before.iter().all(|(name, was)| sounds(&shop).get(name) == Some(was)));
        leftovers(&shop);
    }
}

#[test]
fn a_converted_song_changed_at_the_source_is_converted_again() {
    for name in ["Song.WAVE", "Other.aiff"] {
        for recorded in [true, false] {
            let mut shop = blank();
            if name.ends_with("aiff") { odd(&mut shop, 1, name) } else { add(&mut shop, 1, name) }
            add(&mut shop, 2, "Second.WAVE");
            put(&shop);
            let before = walk(&shop.stick);
            if !recorded {
                fs::remove_dir_all(shop.record()).unwrap();
            }
            wav(&shop.root.join(format!("music/1/{name}")), 33);
            let done = put(&shop);
            assert_eq!(done["changed"], json!(1), "{name} {recorded} {done}");
            let found = Truth::read(&shop.stick);
            let song = |id: u64| found.songs.values().find(|song| song.content == id).unwrap().path.trim_start_matches('/').to_owned();
            assert!(fs::read(shop.stick.join(song(1))).unwrap() == aiff(&shop.root.join("own"), 33), "{name} {recorded}");
            assert_eq!(walk(&shop.stick).get(&song(2)), before.get(&song(2)));
            let stays = super::safe::stays(&done);
            assert_eq!(stays.is_empty(), recorded, "{done}");
            for spot in stays {
                assert_eq!(walk(&shop.stick).get(&spot), before.get(&spot), "{spot}");
                fs::remove_file(shop.stick.join(spot)).unwrap();
            }
            leftovers(&shop);
        }
    }
}

#[test]
fn a_converted_song_leaves_only_when_it_is_still_ours() {
    for (recorded, replaced) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut shop = blank();
        add(&mut shop, 1, "Song.WAVE");
        add(&mut shop, 2, "Second.WAVE");
        put(&shop);
        let spot = shop.stick.join(HOME).join("Song.aiff");
        if replaced {
            let mut data = aiff(&shop.root.join("own"), 44);
            data.truncate(data.len() - usize::from(!recorded) * 4);
            fs::write(&spot, data).unwrap();
        }
        if !recorded {
            fs::remove_dir_all(shop.record()).unwrap();
        }
        shop.lists[0]["ids"] = json!(["2"]);
        let done = put(&shop);
        assert_eq!(done["removed"], json!(1));
        assert_eq!(spot.exists(), replaced || !recorded, "{recorded} {replaced} {done}");
        assert_eq!(done["stays"].is_null(), !replaced && recorded, "{done}");
    }
}
