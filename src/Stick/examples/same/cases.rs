use crate::shop::Shop;
use serde_json::json;

pub type Case = fn(&mut Shop);

pub const ALL: &[(&str, Case)] = &[("first", first), ("ids", ids), ("only-old", only_old), ("old-tags", old_tags), ("old-codes", old_codes), ("only-new", only_new), ("crossed", crossed), ("apart", apart), ("covers", covers), ("sound", sound), ("taken", taken), ("replaced", replaced), ("turned", turned), ("share", share), ("places", places), ("numbers", numbers), ("moved", moved), ("mixed", mixed), ("order", order), ("tree", tree), ("converted", converted), ("plain-names", plain_names), ("old-names", old_names), ("words", words), ("plays", plays), ("half", half), ("lone", lone), ("lone-new", lone_new), ("lone-early", lone_early), ("lone-old", lone_old), ("lone-deep", lone_deep), ("look-new", look_new), ("look-old", look_old), ("hole", hole), ("many", many), ("long", long)];
pub const BIG: [&str; 2] = ["many", "long"];

fn standard(shop: &mut Shop, count: u32) {
    (1..=count).for_each(|id| shop.add(id));
    shop.folder("8", "Sets", "root");
    shop.list("9", "Night", "8", &(1..=count).collect::<Vec<_>>());
    shop.list("10", "Day", "root", &[2, 1]);
}

fn many(shop: &mut Shop) {
    (1..=500).for_each(|id| shop.add(id));
    for list in 0..10 {
        shop.list(&(list + 1).to_string(), &format!("List {list}"), "root", &(1..=500).filter(|id| id % 10 == list).collect::<Vec<_>>());
    }
    shop.fresh();
    shop.update();
    shop.set(3, "title", json!("New title"));
    shop.update();
    shop.set(9, "rating", json!(5));
    shop.set(10, "rating", json!(4));
    shop.update();
    shop.update();
}

fn long(shop: &mut Shop) {
    (1..=100).for_each(|id| shop.long(id, 300));
    shop.list("1", "Night", "root", &(1..=100).collect::<Vec<_>>());
    shop.fresh();
}

fn first(shop: &mut Shop) {
    standard(shop, 6);
    shop.fresh();
    shop.update();
    shop.set(3, "title", json!("New title"));
    shop.update();
    shop.read("--list");
    shop.read("--history");
}

fn ids(shop: &mut Shop) {
    standard(shop, 6);
    shop.update();
    shop.lists.clear();
    shop.list("9", "Night", "root", &[1, 2, 5, 6]);
    shop.update();
    for id in [20, 21, 22] {
        shop.add(id);
    }
    shop.lists.clear();
    shop.list("9", "Night", "root", &[22, 1, 5, 6, 20, 21]);
    shop.update();
    shop.set(1, "artist", json!("Nobody"));
    shop.set(5, "genre", json!("Other"));
    shop.update();
}

fn tagged(shop: &mut Shop) {
    standard(shop, 4);
    shop.set(2, "myTags", json!([501]));
    shop.set(3, "remixer", json!("Second"));
    shop.more["library"] = json!({"db": 77, "tags": [{"id": 500, "seq": 1, "name": "Mood", "attribute": 1, "parent": 0}, {"id": 501, "seq": 1, "name": "Dark", "attribute": 0, "parent": 500}]});
    shop.update();
}

fn only_old(shop: &mut Shop) {
    standard(shop, 4);
    shop.set(3, "remixer", json!("Second"));
    shop.update();
    shop.remove("out/PIONEER/rekordbox/exportLibrary.db");
    shop.remove("record");
    shop.lists.pop();
    shop.lists.pop();
    shop.list("9", "Night", "8", &[1, 2, 3]);
    shop.set(1, "title", json!("New title"));
    shop.update();
}

fn old_tags(shop: &mut Shop) {
    tagged(shop);
    shop.remove("out/PIONEER/rekordbox/exportLibrary.db");
    shop.set(1, "title", json!("New title"));
    shop.more["library"] = json!({"db": 77, "tags": null});
    let why = "the tags of exportExt.pdb stay when exportLibrary.db is missing";
    ["answer", "exportExt.pdb", "exportLibrary.db"].iter().for_each(|place| shop.better(place, why));
    shop.update();
}

fn old_codes(shop: &mut Shop) {
    standard(shop, 4);
    for id in 1..=4 {
        shop.set(id, "isrc", json!("NOX012600001"));
    }
    shop.update();
    shop.remove("out/PIONEER/rekordbox/exportLibrary.db");
    shop.set(1, "title", json!("New title"));
    let why = "the ISRC of an unchanged song stays when exportLibrary.db is missing";
    ["export.pdb", "exportLibrary.db"].iter().for_each(|place| shop.better(place, why));
    shop.update();
}

fn only_new(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    shop.remove("out/PIONEER/rekordbox/export.pdb");
    shop.remove("out/PIONEER/rekordbox/exportExt.pdb");
    shop.remove("record");
    shop.set(1, "title", json!("New title"));
    shop.update();
}

fn crossed(shop: &mut Shop) {
    standard(shop, 6);
    shop.update();
    shop.old(|library| {
        for song in &mut library.songs {
            song.id = match song.id { 1 => 2, 2 => 1, 6 => 9, id => id };
        }
        for list in &mut library.lists {
            for id in &mut list.songs {
                *id = match *id { 1 => 2, 2 => 1, 6 => 9, id => id };
            }
        }
    });
    shop.remove("record");
    shop.update();
}

fn apart(shop: &mut Shop) {
    standard(shop, 6);
    shop.update();
    shop.old(|library| {
        library.songs[0].rating = 5;
        library.songs[1].color = 0;
        library.lists.iter_mut().find(|list| list.id == 10).unwrap().songs.push(4);
    });
    shop.sql("DELETE FROM playlist_content WHERE content_id=6; DELETE FROM cue WHERE content_id=6; DELETE FROM content WHERE content_id=6; INSERT INTO playlist(playlist_id,sequenceNo,name,attribute,playlist_id_parent) VALUES(30,7,'By the player',0,0); INSERT INTO playlist_content VALUES(30,3,1);");
    shop.lists.pop();
    shop.update();
}

fn covers(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    let next = shop.paint(200);
    shop.set(2, "artwork", json!(next));
    shop.update();
    for id in [30, 31] {
        shop.add(id);
        shop.set(id, "artwork", json!(next));
    }
    shop.lists.clear();
    shop.list("9", "Night", "root", &[31, 2, 3, 4, 30]);
    shop.update();
    shop.set(3, "artwork", json!(null));
    shop.set(4, "artwork", json!(next));
    shop.update();
}

fn sound(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    shop.hear(2, 900);
    shop.update();
    shop.hear(2, 901);
    shop.set(2, "artist", json!("Somebody else"));
    shop.hear(3, 902);
    shop.update();
}

fn taken(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    for id in [40, 41, 42] {
        shop.add(id);
        shop.name(id, "Song 3.wav");
        shop.set(id, "artist", json!("Artist 3"));
        shop.set(id, "album", json!("Record 3"));
    }
    shop.lists.clear();
    shop.list("9", "Night", "root", &[1, 2, 4, 40, 41]);
    shop.update();
    shop.each(|side| std::fs::write(side.out().join("Contents/Artist 3/Record 3/Song 3-42.wav"), "other").unwrap());
    shop.each(|side| std::fs::write(side.out().join("Contents/Artist 3/Record 3/Song 3-5.wav"), "other").unwrap());
    shop.each(|side| std::fs::write(side.out().join("Contents/Artist 3/Record 3/Song 3-7.wav"), "other").unwrap());
    shop.list("10", "Day", "root", &[42, 40]);
    shop.update();
}

fn replaced(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    shop.each(|side| std::fs::write(side.out().join("Contents/Artist 3/Record 3/Song 3.wav"), "other").unwrap());
    shop.update();
}

fn turned(shop: &mut Shop) {
    shop.more["convert"] = json!(true);
    standard(shop, 4);
    shop.shape(2, 192_000, 24);
    shop.shape(3, 48_000, 24);
    shop.shape(4, 44_100, 24);
    shop.update();
    shop.set(2, "title", json!("New title"));
    shop.cue(3, json!({}), json!([0.5]));
    shop.update();
    shop.hear(3, 700);
    shop.update();
}

fn share(shop: &mut Shop) {
    let one = shop.paint(200);
    let two = shop.paint(201);
    standard(shop, 6);
    for id in [2, 3, 4, 5] {
        shop.set(id, "artwork", json!(one));
    }
    shop.update();
    shop.set(3, "artwork", json!(two));
    shop.set(5, "artwork", json!(two));
    shop.update();
    shop.set(2, "artwork", json!(two));
    shop.set(4, "artwork", json!(two));
    shop.set(1, "artwork", json!(two));
    shop.set(6, "title", json!("New title"));
    shop.update();
    shop.set(1, "artwork", json!(one));
    shop.add(9);
    shop.set(9, "artwork", json!(one));
    shop.list("11", "More", "root", &[9]);
    shop.update();
}

fn places(shop: &mut Shop) {
    for id in 1..=8 {
        shop.add(id);
    }
    shop.list("9", "Night", "root", &[2, 5, 6]);
    shop.update();
    for id in [1, 3] {
        shop.name(id, "Song 2.wav");
        shop.set(id, "artist", json!("Artist 2"));
        shop.set(id, "album", json!("Record 2"));
    }
    shop.name(8, "Song 5.wav");
    shop.set(8, "artist", json!("ARTIST 5"));
    shop.set(8, "album", json!("Record 0"));
    shop.hear(2, 900);
    shop.hear(5, 901);
    shop.set(6, "artist", json!("Second"));
    shop.list("10", "Day", "root", &[1, 3, 8]);
    shop.update();
    shop.hear(2, 902);
    shop.hear(6, 903);
    shop.lists.pop();
    shop.list("10", "Day", "root", &[8]);
    shop.update();
}

fn numbers(shop: &mut Shop) {
    for id in [10, 11, 12, 13, 14] {
        shop.add(id);
    }
    shop.list("9", "Night", "root", &[10, 11, 12, 13, 14]);
    shop.update();
    shop.lists.clear();
    shop.list("9", "Night", "root", &[11, 12, 13, 14]);
    let next = shop.paint(200);
    shop.set(13, "artwork", json!(next));
    shop.update();
    shop.add(5);
    shop.lists.clear();
    shop.list("9", "Night", "root", &[11, 12, 13, 14, 5]);
    shop.update();
    for (id, shade) in [(5, 201), (13, 202), (12, 203), (11, 204)] {
        let next = shop.paint(shade);
        shop.set(id, "artwork", json!(next));
    }
    shop.update();
    for (id, songs) in [(20, &[11, 12, 14, 5, 20][..]), (21, &[11, 12, 14, 5]), (21, &[11, 12, 14, 5, 21])] {
        shop.add(id);
        shop.lists.clear();
        shop.list("9", "Night", "root", songs);
        shop.update();
    }
}

fn moved(shop: &mut Shop) {
    standard(shop, 6);
    shop.update();
    let places = [(2, "P00F/000005E7", "P011/00001234/ANLZ0000"), (4, "P05C/000196E8", "P012/00001235/ANLZ0000"), (1, "P00C/000255E2", "P00C/000255E2/ANLZ0001"), (3, "P001/00025509", "P001/00025509/ANLZ0002")];
    for (id, from, to) in places {
        shop.each(|side| {
            let root = side.out().join("PIONEER/USBANLZ");
            for ext in ["DAT", "EXT", "2EX"] {
                let next = root.join(format!("{to}.{ext}"));
                std::fs::create_dir_all(next.parent().unwrap()).unwrap();
                std::fs::rename(root.join(format!("{from}/ANLZ0000.{ext}")), next).unwrap();
            }
        });
        shop.sql(&format!("UPDATE content SET analysisDataFilePath='/PIONEER/USBANLZ/{to}.DAT' WHERE content_id={id}"));
        shop.old(|library| library.songs.iter_mut().filter(|song| song.id == id).for_each(|song| song.analysis = format!("/PIONEER/USBANLZ/{to}.DAT")));
    }
    shop.remove("record");
    shop.set(1, "title", json!("New title"));
    shop.set(2, "title", json!("New title"));
    shop.cue(3, json!({"B": 0.5}), json!([]));
    shop.cue(4, json!({"B": 0.5}), json!([]));
    shop.more["mine"] = json!(["3", "4"]);
    shop.update();
}

fn mixed(shop: &mut Shop) {
    standard(shop, 7);
    shop.update();
    shop.old(|library| {
        let turn = |id: u32| match id { 1 => 5, 5 => 1, 7 => 12, id => id };
        library.songs.iter_mut().for_each(|song| song.id = turn(song.id));
        library.lists.iter_mut().flat_map(|list| &mut list.songs).for_each(|id| *id = turn(*id));
        library.lists.iter_mut().for_each(|list| list.songs.retain(|id| ![1, 12].contains(id)));
        library.lists.push(stick::model::List { id: 40, parent: 0, order: 5, name: "Only old".into(), folder: false, songs: vec![1, 5, 2, 12] });
        library.sessions.push(stick::model::Session { id: 3, parent: 0, order: 3, name: "HISTORY 003".into(), folder: false, songs: vec![1, 5, 12, 1] });
    });
    shop.sql("DELETE FROM playlist_content WHERE content_id IN (5,7); DELETE FROM cue WHERE content_id IN (5,7); DELETE FROM content WHERE content_id IN (5,7); INSERT INTO history(history_id,sequenceNo,name,attribute,history_id_parent) VALUES(1,1,'HISTORY 001',0,0); INSERT INTO history_content VALUES(1,2,1),(1,1,2);");
    shop.remove("record");
    shop.lists.clear();
    shop.list("10", "Day", "root", &[2, 1]);
    let why = "a song that only export.pdb knew keeps its cover and its cue points";
    ["export.pdb", "exportLibrary.db"].iter().for_each(|place| shop.better(place, why));
    shop.update();
}

fn played(id: u32, name: &str, songs: &[u32]) -> stick::model::Session {
    stick::model::Session { id, parent: 0, order: id.into(), name: name.into(), folder: false, songs: songs.to_vec() }
}

fn converted(shop: &mut Shop) {
    standard(shop, 6);
    shop.more["convert"] = json!(true);
    shop.shape(3, 44_100, 24);
    shop.shape(4, 96_000, 24);
    for id in [2, 3, 4] {
        shop.name(id, &format!("Song {id}.WAVE"));
    }
    shop.update();
    shop.set(2, "title", json!("New title"));
    shop.update();
    shop.set(3, "rating", json!(5));
    shop.cue(4, json!({"A": 0.3}), json!([0.6]));
    shop.update();
    shop.hear(2, 900);
    shop.set(4, "first", json!(0.1));
    shop.update();
    shop.more["convert"] = json!(false);
    shop.set(2, "comment", json!("words"));
    shop.set(3, "bpm", json!(121.0));
    shop.update();
    shop.remove("record");
    shop.set(4, "comment", json!("more words"));
    shop.update();
}

fn named(shop: &mut Shop) {
    shop.more["convert"] = json!(true);
    standard(shop, 6);
    for (id, name) in [(1, "Song.WAVE"), (2, "Song.aiff"), (3, "SONG.WAVE"), (5, "Fifth.WAVE")] {
        shop.name(id, name);
    }
    for id in [1, 2, 3, 5] {
        shop.set(id, "artist", json!("Same"));
        shop.set(id, "album", json!("Same"));
    }
    shop.shape(6, 48_000, 24);
    let long = format!("{}.WAVE", "\u{f8}".repeat(70));
    shop.name(6, &long);
}

fn later(shop: &mut Shop) {
    shop.update();
    shop.set(1, "title", json!("New title"));
    shop.cue(5, json!({"A": 0.3}), json!([0.6]));
    shop.update();
    for (id, name) in [(7, "song.WAVE"), (8, "Fifth.aiff"), (9, "Sixth.WAVE")] {
        shop.add(id);
        shop.name(id, name);
        shop.set(id, "artist", json!("Same"));
        shop.set(id, "album", json!("Same"));
    }
    shop.list("11", "Late", "root", &[9, 8, 7, 1]);
    shop.update();
    shop.set(3, "rating", json!(5));
    shop.remove("record");
    shop.update();
    shop.hear(5, 900);
    shop.update();
    shop.more["convert"] = json!(false);
    shop.set(1, "comment", json!("words"));
    shop.update();
}

fn plain_names(shop: &mut Shop) {
    named(shop);
    shop.fresh();
    later(shop);
}

fn old_names(shop: &mut Shop) {
    named(shop);
    shop.fresh_before();
    later(shop);
}

fn words(shop: &mut Shop) {
    standard(shop, 7);
    shop.set(1, "title", json!("  \u{65e5}\u{672c} \u{1f525} e\u{301}  "));
    shop.set(2, "artist", json!(""));
    shop.set(3, "album", json!(""));
    shop.set(4, "genre", json!("a".repeat(130)));
    shop.set(5, "comment", json!("line one\nline two\ttab"));
    for (key, value) in [("albumArtist", json!("Various")), ("remixer", json!("Mixer")), ("originalArtist", json!("Artist 1")), ("composer", json!("Writer")), ("lyricist", json!("Poet")), ("subtitle", json!("Dub")), ("isrc", json!("NOX012600001")), ("year", json!(1999)), ("track", json!(3)), ("disc", json!(2)), ("released", json!("2001-05-06"))] {
        shop.set(6, key, value);
    }
    shop.fresh();
    shop.set(6, "remixer", json!(null));
    shop.set(6, "year", json!(null));
    shop.set(2, "artist", json!("Artist 1"));
    shop.set(7, "key", json!("12B"));
    shop.set(1, "label", json!(""));
    shop.set(5, "comment", json!("caf\u{e9}"));
    shop.update();
    shop.set(1, "title", json!("ALL"));
    shop.set(3, "title", json!("all"));
    shop.set(4, "genre", json!("test"));
    shop.update();
    for id in 1..=7 {
        shop.set(id, "color", json!(8 - id));
        shop.set(id, "rating", json!(0));
        shop.set(id, "duration", json!(1.7));
        shop.set(id, "bpm", json!(119.995));
    }
    shop.update();
}

fn tree(shop: &mut Shop) {
    (1..=9).for_each(|id| shop.add(id));
    let list = |id: &str, name: &str, order: u32, parent: &str, songs: &[u32]| json!({"id": id, "name": name, "order": order, "parent": parent, "kind": 0, "ids": songs.iter().map(u32::to_string).collect::<Vec<_>>()});
    let folder = |id: &str, name: &str, order: u32, parent: &str| json!({"id": id, "name": name, "order": order, "parent": parent, "kind": 1, "ids": []});
    shop.lists = vec![
        folder("4000000000", "Folder B", 7, "root"),
        list("12", "In B", 2, "4000000000", &[3, 1, 2]),
        list("13", "Also in B", 1, "4000000000", &[9, 8]),
        folder("14", "Deep", 3, "4000000000"),
        list("15", "Same name", 1, "14", &[1]),
        list("16", "Same name", 1, "14", &[2]),
        list("6f1c9f0e-aaaa-bbbb-cccc-000000000001", "Own list", 1, "root", &[4, 5, 6, 7]),
        list("17", "  ", 3, "root", &[4]),
        list("18", "Empty list", 2, "root", &[]),
        folder("19", "Empty folder", 9, "root"),
        list("20", "\u{65e5}\u{672c} \u{1f525}", 8, "root", &[9, 1, 9]),
    ];
    shop.fresh();
    shop.set(9, "title", json!("New title"));
    shop.update();
    shop.lists.remove(4);
    shop.lists.push(list("21", "Late", 4, "14", &[5, 1]));
    shop.lists[1]["order"] = json!(8);
    shop.lists[6]["name"] = json!("Another name");
    shop.update();
    shop.lists.retain(|list| list["id"] != "4000000000");
    shop.update();
}

fn order(shop: &mut Shop) {
    standard(shop, 7);
    shop.update();
    shop.old(|library| library.songs.reverse());
    shop.sql("DELETE FROM playlist_content WHERE content_id IN (5,6,7); DELETE FROM cue WHERE content_id IN (5,6,7); DELETE FROM content WHERE content_id IN (5,6,7);");
    shop.remove("record");
    shop.lists.clear();
    shop.list("10", "Day", "root", &[2, 1]);
    shop.update();
}

fn plays(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    shop.old(|library| {
        library.sessions.push(played(1, "HISTORY 001", &[2, 1]));
        library.sessions.push(played(2, "HISTORY 002", &[3]));
        library.sessions.push(played(3, "HISTORY 003", &[4, 4]));
        library.sessions.push(played(7, "HISTORY 004", &[4]));
        library.sessions.push(played(8, "HISTORY 009", &[1, 2]));
    });
    shop.sql("INSERT INTO history(history_id,sequenceNo,name,attribute,history_id_parent) VALUES(1,1,'HISTORY 001',0,0),(2,2,'HISTORY 002',0,0),(3,3,'HISTORY 004',0,0),(5,4,'HISTORY 005',0,0),(9,7,'HISTORY 009',0,0); INSERT INTO history_content VALUES(1,2,1),(1,1,2),(2,1,1),(3,4,1),(5,2,1),(5,3,2),(9,1,1),(9,2,2);");
    shop.set(1, "title", json!("New title"));
    shop.update();
    shop.set(1, "title", json!("Again"));
    shop.lists.clear();
    shop.list("10", "Day", "root", &[2, 1]);
    shop.update();
}

fn half(shop: &mut Shop) {
    standard(shop, 6);
    shop.update();
    shop.sql("DELETE FROM playlist_content WHERE content_id>4; DELETE FROM cue WHERE content_id>4; DELETE FROM content WHERE content_id>4;");
    shop.remove("record");
    shop.lists.clear();
    shop.list("10", "Day", "root", &[2, 1, 5]);
    shop.set(1, "title", json!("New title"));
    shop.update();
}

fn alone(shop: &Shop) {
    shop.old(|library| {
        for (id, order) in [(75, 3), (60, 4), (64, 9)] {
            library.lists.push(stick::model::List { id, parent: 0, order, name: format!("Old {id}"), folder: false, songs: vec![1] });
        }
    });
    shop.sql("INSERT INTO playlist(playlist_id,sequenceNo,name,attribute,playlist_id_parent) VALUES(71,8,'New 71',0,0),(65,9,'New 65',0,0),(62,2,'New 62',0,0);");
}

fn early(shop: &Shop, old: &[(u32, u32)], new: &[(u32, u32)]) {
    shop.old(|library| {
        for (id, order) in old {
            library.lists.push(stick::model::List { id: *id, parent: 0, order: *order, name: format!("Old {id}"), folder: false, songs: vec![1] });
        }
    });
    for (id, order) in new {
        shop.sql(&format!("INSERT INTO playlist(playlist_id,sequenceNo,name,attribute,playlist_id_parent) VALUES({id},{order},'New {id}',0,0);"));
    }
}

fn lone_early(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    early(shop, &[(5, 0), (3, 1), (77, 1)], &[(4, 0), (90, 1)]);
    shop.read("--list");
    shop.set(1, "title", json!("New title"));
    shop.update();
}

fn lone_deep(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    early(shop, &[], &[(100, 5), (101, 6), (102, 7), (40, 1), (41, 2)]);
    shop.sql("UPDATE playlist SET playlist_id_parent=8 WHERE playlist_id IN (40,41);");
    shop.old(|library| {
        for (id, order) in [(50, 1), (51, 2), (30, 3)] {
            library.lists.push(stick::model::List { id, parent: 8, order, name: format!("Old {id}"), folder: false, songs: vec![1] });
        }
    });
    shop.set(1, "title", json!("New title"));
    shop.update();
}

fn look_new(shop: &mut Shop) {
    standard(shop, 4);
    shop.more["background"] = json!(3);
    shop.update();
    shop.remove("out/PIONEER/rekordbox/export.pdb");
    shop.remove("out/PIONEER/rekordbox/exportExt.pdb");
    shop.better("export.pdb", "a library built again from exportLibrary.db keeps the background color");
    for title in ["Two", "Three", "Four"] {
        shop.set(1, "title", json!(title));
        shop.update();
    }
}

fn look_old(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    shop.remove("out/PIONEER/rekordbox/exportLibrary.db");
    shop.more["background"] = json!(3);
    shop.more["categories"] = json!(["ARTIST", "KEY"]);
    shop.more["colorNames"] = json!(["One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight"]);
    let why = "colors and menus asked for while exportLibrary.db is missing are written, not only noted as done";
    ["export.pdb", "exportLibrary.db", "look.json"].iter().for_each(|place| shop.better(place, why));
    for title in ["Two", "Three", "Four"] {
        shop.set(1, "title", json!(title));
        shop.update();
    }
}

fn hole(shop: &mut Shop) {
    shop.long(1, 19);
    shop.long(2, 19);
    shop.list("9", "Night", "root", &[1, 2]);
    shop.update();
    shop.each(|side| {
        let mut open = vec![side.out().join("Contents")];
        while let Some(at) = open.pop() {
            for entry in std::fs::read_dir(at).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    open.push(path);
                } else if entry.file_name().to_string_lossy().starts_with("Song 1") {
                    let mut data = std::fs::read(&path).unwrap();
                    let spot = data.len() / 16;
                    data[spot..spot + 8192].fill(0);
                    std::fs::write(path, data).unwrap();
                }
            }
        }
    });
    shop.remove("record");
    shop.update();
}

fn lone_old(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    early(shop, &[(5, 0), (30, 2), (31, 2), (32, 3)], &[]);
    shop.read("--list");
    shop.set(1, "title", json!("New title"));
    shop.update();
}

fn lone(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    alone(shop);
    shop.read("--list");
    shop.set(1, "title", json!("New title"));
    shop.update();
    shop.read("--list");
}

fn lone_new(shop: &mut Shop) {
    standard(shop, 4);
    shop.update();
    alone(shop);
    shop.lists.pop();
    shop.lists.pop();
    shop.list("11", "Other", "root", &[1, 2, 3, 4]);
    shop.update();
    shop.read("--list");
}
