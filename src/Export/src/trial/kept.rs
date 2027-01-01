use super::*;

const DATABASES: [&str; 3] = ["export.pdb", "exportExt.pdb", "exportLibrary.db"];

fn lose(shop: &Shop, names: &[&str]) {
    names.iter().for_each(|name| fs::remove_file(shop.stick.join("PIONEER/rekordbox").join(name)).unwrap());
}

fn forget(shop: &Shop) {
    fs::remove_dir_all(shop.record()).unwrap();
}

fn tree(shop: &Shop) -> Vec<(u32, u32, String)> {
    let mut out = older(&shop.stick).lists.into_iter().map(|list| (list.id, list.parent, list.name)).collect::<Vec<_>>();
    out.sort();
    out
}

fn columns(shop: &Shop) -> [Option<&'static str>; 2] {
    let (new, old) = looks(&shop.stick);
    [new, old].map(|look| look.column.and_then(::stick::look::name))
}

#[test]
fn a_folder_renamed_and_moved_stays_the_same_folder_without_our_record() {
    let mut shop = Shop::new(2);
    shop.folder("9", "A", "root");
    shop.folder("5", "Inner", "9");
    shop.list("1", "Child", "5", &[1, 2]);
    shop.sync();
    assert_eq!(tree(&shop), [(1, 5, "Child".into()), (5, 9, "Inner".into()), (9, 0, "A".into())]);
    forget(&shop);
    shop.lists.clear();
    shop.folder("12", "Parent", "root");
    shop.folder("9", "B", "12");
    shop.folder("5", "Other", "root");
    shop.list("2", "New", "root", &[1]);
    let done = shop.sync();
    assert_eq!((&done["listsNew"], &done["listsChanged"], &done["listsRemoved"]), (&json!(2), &json!(2), &json!(0)), "{done}");
    assert_eq!(tree(&shop), [(1, 5, "Child".into()), (2, 0, "New".into()), (5, 0, "Other".into()), (9, 12, "B".into()), (12, 0, "Parent".into())]);
}

#[test]
fn a_wished_column_counts_when_only_the_old_library_is_left() {
    for restyle in [false, true] {
        let mut shop = standard(2);
        shop.sync();
        assert_eq!(columns(&shop), [Some("KEY"); 2]);
        lose(&shop, &["exportLibrary.db", "exportExt.pdb"]);
        shop.more = json!({"subColumn": "DEFAULT", "restyle": restyle});
        assert_eq!(shop.run(true).unwrap()["done"], json!(true));
        assert_eq!(columns(&shop), [Some("DEFAULT"); 2], "{restyle}");
    }
}

#[test]
fn a_device_name_that_is_not_written_is_not_judged() {
    let long = "X".repeat(129);
    let names = |shop: &Shop| {
        let (new, old) = looks(&shop.stick);
        [new.name, old.name]
    };
    let mut shop = standard(2);
    shop.sync();
    shop.more = json!({"restyle": true, "background": 6, "categories": ["ARTIST", "KEY"], "deviceName": long});
    let done = shop.run(true).unwrap();
    assert_eq!(done["done"], json!(true), "{done}");
    assert_eq!(names(&shop), ["Test stick"; 2].map(str::to_owned));
    assert_eq!(looks(&shop.stick).0.background, 6);
    edit(&shop.stick, &format!("UPDATE property SET deviceName='{long}'"));
    shop.more = json!({"restyle": true, "background": 4});
    assert_eq!(shop.run(true).unwrap()["done"], json!(true));
    assert_eq!((names(&shop), looks(&shop.stick).0.background), ([long.clone(), long.clone()], 4));
    shop.more = json!({"deviceName": long});
    for left in [&DATABASES[2..], &DATABASES[..2]] {
        lose(&shop, left);
        let before = walk(&shop.stick);
        let error = shop.run(true).unwrap_err().to_string();
        assert!(error.contains("1–128 characters"), "{error}");
        untouched(&before, &walk(&shop.stick), &|_| false);
    }
}

#[test]
fn a_song_that_only_the_old_library_knows_keeps_its_album_artist() {
    for (recorded, rows) in [(true, 2), (false, 3)] {
        for beside in [None, Some("Various"), Some("Others")] {
            let mut shop = Shop::new(2);
            shop.list("1", "One", "root", &[1, 2]);
            for id in [1, 2] {
                tagged(&mut shop, id, json!({"album": "One", "albumArtist": "Various"}));
                ["hot", "memory", "pinkHot", "pinkMemory"].iter().for_each(|name| { shop.songs.get_mut(&id).unwrap().as_object_mut().unwrap().remove(*name); });
            }
            tagged(&mut shop, 2, json!({"album": if beside.is_some() { "One" } else { "Two" }, "albumArtist": beside}));
            let first = shop.run(true).unwrap();
            assert_eq!((&first["done"], &first["songs"]), (&json!(true), &json!(2)), "{first}");
            edit(&shop.stick, "DELETE FROM playlist_content WHERE content_id=1; DELETE FROM cue WHERE content_id=1; DELETE FROM myTag_content WHERE content_id=1; DELETE FROM content WHERE content_id=1");
            if !recorded {
                forget(&shop);
            }
            tagged(&mut shop, 2, json!({"comment": "x"}));
            let done = shop.run(true).unwrap();
            assert_eq!(done["done"], json!(true), "{done}");
            let found = one::read(&shop.stick.join("PIONEER/rekordbox/exportLibrary.db")).unwrap();
            let artists = found.library.songs.iter().map(|song| (song.id, song.people.album.as_str())).collect::<Vec<_>>();
            assert_eq!(artists.len(), rows, "{artists:?}");
            assert_eq!(artists[0], (1, "Various"), "{recorded} {beside:?} {artists:?}");
            assert_eq!(artists[1], (2, beside.unwrap_or_default()));
            assert_eq!(found.rest.albums.len(), if beside == Some("Others") { 2 } else { 1 }, "{:?}", found.rest.albums);
        }
    }
}
