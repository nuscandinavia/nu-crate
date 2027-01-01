use crate::trial::{changed, newer, recue, walk, Shop, Truth};
use ::stick::model::Cue;
use serde_json::{json, Value};
use std::path::Path;

type Names = Vec<(u8, u32, String)>;

fn on(stick: &Path, title: &str) -> Names {
    let found = Truth::read(stick);
    let (id, song) = found.songs.iter().find(|(_, song)| song.title == title).unwrap();
    let mut old = song.cues.iter().map(|cue| (cue.slot() as u8, cue.at, cue.note.clone())).collect::<Vec<_>>();
    let mut new = newer(stick).prepare("SELECT kind,inUsec/1000,cueComment FROM cue WHERE content_id=?1").unwrap()
        .query_map([id], |row| Ok((row.get::<_, u8>(0)?, row.get::<_, u32>(1)?, row.get::<_, String>(2)?))).unwrap().map(Result::unwrap)
        .map(|(kind, at, name)| (if kind == 4 { 0 } else { kind - u8::from(kind > 4) }, at, name)).collect::<Vec<_>>();
    old.sort();
    new.sort();
    assert_eq!(old, new, "{title}");
    old
}

fn player(stick: &Path, title: &str, change: &dyn Fn(&mut Vec<Cue>)) {
    let (id, mut cues) = Truth::read(stick).songs.into_iter().find(|(_, song)| song.title == title).map(|(id, song)| (id, song.cues)).unwrap();
    change(&mut cues);
    let db = changed(stick);
    let anlz = db.query_row("SELECT analysisDataFilePath FROM content WHERE content_id=?1", [id], |row| row.get::<_, String>(0)).unwrap();
    db.execute("DELETE FROM cue WHERE content_id=?1", [id]).unwrap();
    let next = db.query_row("SELECT COALESCE(MAX(cue_id),0) FROM cue", [], |row| row.get::<_, i64>(0)).unwrap();
    for (i, cue) in cues.iter().enumerate() {
        db.execute("INSERT INTO cue(cue_id,content_id,kind,colorTableIndex,cueComment,isActiveLoop,beatLoopNumerator,beatLoopDenominator,inUsec,outUsec) VALUES(?1,?2,?3,?4,?5,0,0,0,?6,-1)",
            (next + 1 + i as i64, id, cue.kind, cue.code, &cue.note, i64::from(cue.at) * 1000)).unwrap();
    }
    recue(&stick.join(anlz.trim_start_matches('/')), &cues);
}

fn row(kind: u8, at: u32, note: &str) -> Cue {
    Cue { kind, at, code: if kind == 0 { 0 } else { 1 }, note: note.into(), ..Default::default() }
}

fn wanted(list: &[(u8, u32, &str)]) -> Names {
    list.iter().map(|(slot, at, name)| (*slot, *at, (*name).into())).collect()
}

fn round(mut shop: Shop) {
    let mut plain = Shop::new(3);
    plain.list("901", "One", "root", &[1, 2, 3]);
    plain.sync();
    let made = newer(&plain.stick);
    let analysis = |id: u32| {
        let place = made.query_row("SELECT analysisDataFilePath FROM content WHERE title=?1", [format!("Song {id}")], |row| row.get::<_, String>(0)).unwrap();
        plain.stick.join(place.trim_start_matches('/'))
    };
    let long = "名前 🎛 ".repeat(60);
    let named = |shop: &mut Shop, id: u32| {
        let raw = json!([row(1, 250, "Дроп"), row(3, 750, &long), row(0, 250, "in"), row(0, 500, "")]);
        shop.songs.get_mut(&id).unwrap().as_object_mut().unwrap().extend(json!({"anlz": analysis(id), "protected": true, "rawCues": raw, "pinkHot": [], "pinkMemory": []}).as_object().unwrap().clone());
    };
    for id in 1..=3 {
        named(&mut shop, id);
    }
    shop.list("901", "One", "root", &[1, 2, 3, 4]);
    shop.sync();
    let first = wanted(&[(0, 250, "in"), (0, 500, ""), (1, 250, "Дроп"), (3, 750, &long)]);
    for id in 1..=3 {
        assert_eq!(on(&shop.stick, &format!("Song {id}")), first);
    }

    let name = |kind: u8, ms: u32, name: &str| json!({"kind": kind, "ms": ms, "name": name});
    let song = shop.songs.get_mut(&1).unwrap();
    song["hot"] = json!({"A": 0.3, "E": 0.75});
    song["memory"] = json!([0.25, 0.9]);
    song["cueNames"] = json!([name(0, 250, "in"), name(0, 900, ""), name(1, 300, "Дроп"), name(6, 750, &long)]);
    shop.songs.get_mut(&3).unwrap()["genre"] = json!("Other");
    shop.more["edited"] = json!(["1"]);
    let done = shop.run(true).unwrap();
    assert_eq!((&done["done"], &done["new"], &done["changed"]), (&json!(true), &json!(0), &json!(2)), "{done}");
    assert_eq!(on(&shop.stick, "Song 1"), wanted(&[(0, 250, "in"), (0, 900, ""), (1, 300, "Дроп"), (5, 750, &long)]));
    assert_eq!((on(&shop.stick, "Song 2"), on(&shop.stick, "Song 3")), (first.clone(), first.clone()));
    shop.settled();

    let still = walk(&shop.stick);
    shop.run(true).unwrap();
    assert_eq!(walk(&shop.stick), still);

    player(&shop.stick, "Song 2", &|cues| cues.iter_mut().filter(|cue| cue.kind == 3).for_each(|cue| cue.at = 800));
    let theirs = wanted(&[(0, 250, "in"), (0, 500, ""), (1, 250, "Дроп"), (3, 800, &long)]);
    let song = shop.songs.get_mut(&2).unwrap();
    song["hot"] = json!({"A": 0.4, "C": 0.75});
    song["cueNames"] = json!([name(0, 250, "in"), name(0, 500, ""), name(1, 400, "Дроп"), name(3, 750, &long)]);
    shop.more["edited"] = json!(["1", "2"]);
    let seen = shop.run(true).unwrap();
    assert_eq!(seen["kept"].as_array().unwrap().iter().map(|kept| kept["id"].clone()).collect::<Vec<_>>(), [json!("2")]);
    assert_eq!(on(&shop.stick, "Song 2"), theirs);
    shop.more["mine"] = json!(["2"]);
    shop.run(true).unwrap();
    assert_eq!(on(&shop.stick, "Song 2"), wanted(&[(0, 250, "in"), (0, 500, ""), (1, 400, "Дроп"), (3, 750, &long)]));
    shop.more["mine"] = Value::Null;
    shop.more.as_object_mut().unwrap().remove("mine");

    let song = shop.songs.get_mut(&1).unwrap();
    song["cueNames"][2]["name"] = json!("");
    let done = shop.run(true).unwrap();
    assert_eq!(done["changed"], json!(1), "{done}");
    assert_eq!(on(&shop.stick, "Song 1"), wanted(&[(0, 250, "in"), (0, 900, ""), (1, 300, ""), (5, 750, &long)]));
    shop.settled();
}

#[test]
fn names_follow_their_cues_through_an_update() {
    crate::stick::FUSE.set(None);
    round(Shop::new(5));
}

#[test]
fn names_follow_their_cues_on_the_formats_of_real_sticks() {
    let Some(places) = std::env::var_os("NU_NAME_VOLUMES") else { return };
    for place in std::env::split_paths(&places) {
        assert!(!place.starts_with("/Volumes") && walk(&place).is_empty(), "{place:?}");
        crate::stick::FUSE.set(None);
        let mut shop = Shop::new(5);
        shop.stick = place;
        round(shop);
    }
}
