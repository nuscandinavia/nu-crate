use crate::shop::Shop;
use serde_json::{json, Value};
use stick::model::{List, Session};

const WORDS: [&str; 24] = ["Night", "night", "NIGHT", "", " ", "  Two  words ", "caf\u{e9}", "cafe\u{301}", "\u{65e5}\u{672c}", "\u{1f525} Fire", "R\u{f8}d", "a/b:c?d*", "line\nline", "tab\tend", "dots...", ".hidden", "Same", "SAME", "same ", "Various", "(Dub)", "CON", "quote \"x\"", "\u{0}zero"];
const KEYS: [&str; 7] = ["8A", "12B", "Am", "F#m", "", "Bbm", "strange"];
const MENUS: [&str; 10] = ["PLAYLIST", "BPM", "KEY", "GENRE", "ARTIST", "LABEL", "HISTORY", "MATCHING", "COLOR", "DATE ADDED"];
const SORTS: [&str; 8] = ["DEFAULT", "BPM", "KEY", "ARTIST", "GENRE", "RATING", "COMMENTS", "DATE ADDED"];

pub struct Luck(u64);

impl Luck {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % end as u64) as usize
    }

    fn one(&mut self, out_of: usize) -> bool {
        self.below(out_of) == 0
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())].clone()
    }

    fn some<T: Clone>(&mut self, from: &[T]) -> Vec<T> {
        let mut left = from.to_vec();
        let count = self.below(from.len() + 1);
        (0..count).map(|_| left.remove(self.below(left.len()))).collect()
    }

    fn time(&mut self) -> f64 {
        self.below(1190) as f64 / 1000.
    }

    fn name(&mut self) -> String {
        let word = self.word();
        if self.one(30) { word } else { format!("{}.", word.replace(char::is_control, "").chars().take(120).collect::<String>()) }
    }

    fn word(&mut self) -> String {
        match self.below(12) {
            0 => format!("{} {}", self.pick(&WORDS), self.pick(&WORDS)),
            1 => self.pick(&["x", "\u{e9}", "\u{1f525}"]).repeat(self.pick(&[60, 125, 126, 127, 128, 200, 254, 255, 256, 300])),
            _ => self.pick(&WORDS).to_owned(),
        }
    }
}

fn ids(shop: &Shop) -> Vec<u32> {
    shop.songs.keys().copied().collect()
}

fn words(shop: &mut Shop, luck: &mut Luck, id: u32) {
    let key = luck.pick(&["title", "artist", "album", "genre", "label", "comment", "albumArtist", "remixer", "originalArtist", "composer", "lyricist", "subtitle", "isrc", "released", "key", "dateAdded"]);
    let text = match key {
        "key" => luck.pick(&KEYS).to_owned(),
        "released" | "dateAdded" => luck.pick(&["2001-05-06", "1999", "", "2026-12-25", "2026-12-25 10:11:12", "words"]).to_owned(),
        "isrc" => luck.pick(&["NOX012600001", "", "x"]).to_owned(),
        _ => luck.word(),
    };
    shop.set(id, key, json!(text));
}

fn numbers(shop: &mut Shop, luck: &mut Luck, id: u32) {
    let key = luck.pick(&["rating", "color", "bpm", "first", "firstNumber", "duration", "year", "track", "disc"]);
    let value = match key {
        "rating" => json!(luck.below(6)),
        "color" => json!(luck.below(9)),
        "bpm" => json!(luck.pick(&[60.0, 87.5, 119.995, 120.0, 127.99, 128.0, 174.333, 240.0])),
        "first" => json!(luck.pick(&[0.0, 0.001, 0.02, 0.3, 0.4999])),
        "firstNumber" => json!(luck.below(4) + 1),
        "duration" => json!(luck.pick(&[1.2, 1.19, 1.7, 2.0])),
        "year" => json!(luck.pick(&[0, 1999, 2026])),
        "track" => json!(luck.pick(&[0, 1, 12, 300, 70_000])),
        _ => json!(luck.below(4)),
    };
    shop.set(id, key, value);
}

fn raw(luck: &mut Luck) -> Vec<Value> {
    let mut all = vec![];
    for kind in luck.some(&[0, 0, 0, 4, 1, 2, 3, 5, 6, 7, 8, 9]) {
        let at = luck.below(900) as u32;
        let round = luck.one(3) || kind == 4;
        let mut cue = json!({"kind": kind, "time_ms": at, "loop_time_ms": null, "color_id": 0, "color_code": 0, "comment": "", "active_loop": kind == 4 || round && luck.one(3), "loop_numerator": 0, "loop_denominator": 0});
        if round {
            cue["loop_time_ms"] = json!(at + 40 + luck.below(200) as u32);
            if luck.one(2) {
                (cue["loop_numerator"], cue["loop_denominator"]) = (json!(luck.pick(&[1, 2, 4])), json!(luck.pick(&[1, 2])));
            }
        }
        if kind == 0 || kind == 4 { cue["color_id"] = json!(luck.below(9)) } else { cue["color_code"] = json!(luck.pick(&[0, 1, 9, 18, 45, 62])) }
        if luck.one(3) {
            cue["comment"] = json!(luck.word());
        }
        all.push(cue);
    }
    all
}

fn cues(shop: &mut Shop, luck: &mut Luck, id: u32) {
    for key in ["rawCues", "cueColors", "cueLoops", "cueNames", "manualColors"] {
        shop.drop(id, key);
    }
    shop.set(id, "protected", json!(false));
    let slots = luck.some(&["A", "B", "C", "D", "E", "F", "G", "H"]);
    let mut hot: Vec<(&str, f64)> = vec![];
    slots.iter().for_each(|slot| hot.push((slot, luck.time())));
    let mut memory: Vec<f64> = vec![];
    for _ in 0..luck.below(6) {
        let at = luck.time();
        if !memory.contains(&at) {
            memory.push(at);
        }
    }
    let pink = (luck.some(&slots), luck.some(&memory));
    let table = |list: &[(&str, f64)]| Value::Object(list.iter().map(|(slot, at)| ((*slot).to_owned(), json!(at))).collect());
    match luck.below(8) {
        0 => {
            for key in ["hot", "memory", "pinkHot", "pinkMemory"] {
                shop.drop(id, key);
            }
            return;
        }
        1 | 2 => {
            let all = raw(luck);
            shop.set(id, "rawCues", json!(all));
            shop.study(id);
            shop.set(id, "protected", json!(true));
        }
        3 => shop.set(id, "cueColors", json!({"hot": slots.iter().map(|slot| ((*slot).to_owned(), json!(luck.below(63)))).collect::<serde_json::Map<_, _>>(), "memory": memory.iter().map(|at| json!({"at": at, "color": luck.below(9)})).collect::<Vec<_>>()})),
        4 => {
            let end = |at: f64, luck: &mut Luck| (at + 0.05 + luck.below(200) as f64 / 1000.).min(1.19);
            let some = luck.some(&hot);
            let spans = some.iter().map(|(slot, at)| ((*slot).to_owned(), json!({"end": end(*at, luck), "beats": luck.pick(&[0., 0.5, 1., 4., 32.])}))).collect::<serde_json::Map<_, _>>();
            let marks = luck.some(&memory).iter().map(|at| json!({"at": at, "end": end(*at, luck), "beats": luck.pick(&[0., 1., 8.])})).collect::<Vec<_>>();
            shop.set(id, "cueLoops", json!({"hot": spans, "memory": marks, "active": null}));
        }
        5 => {
            let names = hot.iter().map(|(slot, at)| (slot.as_bytes()[0] - b'@', *at)).map(|(slot, at)| (slot + u8::from(slot >= 4), at)).chain(memory.iter().map(|at| (0, *at)));
            let names = names.map(|(kind, at)| json!({"kind": kind, "ms": (at * 1000.).round() as i64, "name": luck.word()})).collect::<Vec<_>>();
            shop.set(id, "cueNames", json!(names));
        }
        6 => {
            let all = raw(luck);
            shop.set(id, "rawCues", json!(all));
        }
        _ => {}
    }
    shop.set(id, "hot", table(&hot));
    shop.set(id, "memory", json!(memory));
    shop.set(id, "pinkHot", json!(pink.0));
    shop.set(id, "pinkMemory", json!(pink.1));
}

fn lists(shop: &mut Shop, luck: &mut Luck) {
    shop.lists.clear();
    let all = ids(shop);
    let mut folders = vec!["root".to_owned()];
    let mut numbers = luck.some(&["1", "2", "5", "9", "12", "40", "4000000000", "own-list"]);
    if numbers.is_empty() {
        numbers.push("3");
    }
    for number in numbers {
        let parent = luck.pick(&folders);
        let folder = luck.one(3);
        let name = if luck.one(4) { luck.name() } else { format!("List {number}") };
        let mut songs = if folder { vec![] } else { luck.some(&all) };
        if luck.one(6) && !songs.is_empty() {
            songs.push(songs[0]);
        }
        shop.lists.push(json!({"id": number, "name": name, "parent": parent, "order": luck.below(6), "kind": u8::from(folder), "ids": songs.iter().map(u32::to_string).collect::<Vec<_>>(), "unavailable": luck.one(200)}));
        if folder {
            folders.push(number.to_owned());
        }
    }
}

fn settings(shop: &mut Shop, luck: &mut Luck) {
    match luck.below(12) {
        0 => { let menus = luck.some(&MENUS); shop.more["categories"] = json!(menus); }
        1 => { let sorts = luck.some(&SORTS); shop.more["sorts"] = json!(sorts); }
        2 => { let column = luck.pick(&SORTS); shop.more["subColumn"] = json!(column); }
        3 => shop.more["background"] = json!(luck.below(9)),
        4 => { let names = (0..8).map(|_| luck.name()).collect::<Vec<_>>(); shop.more["colorNames"] = json!(names); }
        5 => shop.more["restyle"] = json!(luck.one(2)),
        6 => shop.more["display"] = json!({"waveform": luck.pick(&["blue", "rgb", "threeBand"]), "playhead": luck.pick(&["center", "left"]), "key": luck.pick(&["classic", "alphanumeric"]), "overview": luck.pick(&["half", "full"])}),
        7 => { let name = luck.name(); shop.more["deviceName"] = json!(name); }
        8 => { let own = luck.some(&ids(shop)).iter().map(u32::to_string).collect::<Vec<_>>(); shop.more[luck.pick(&["mine", "edited"])] = json!(own); }
        9 => shop.more["drop"] = json!(luck.some(&[1, 2, 5, 9, 70, 71])),
        10 => { let other = shop.foreign(); shop.more["dropSongs"] = json!(luck.some(&other)); }
        _ => shop.more["convert"] = json!(luck.one(2)),
    }
}

fn tags(shop: &mut Shop, luck: &mut Luck) {
    let tag = |id: u64, seq: u32, name: String, attribute: u8, parent: u64| json!({"id": id, "seq": seq, "name": name, "attribute": attribute, "parent": parent});
    let mut all = vec![tag(500, 1, "Mood".into(), 1, 0), tag(600, 2, "Place".into(), 1, 0)];
    for id in luck.some(&[501_u64, 502, 503, 601, 602, 4_000_000_001]) {
        let name = if luck.one(8) { luck.word() } else { luck.pick(&WORDS).to_owned() };
        all.push(tag(id, luck.below(5) as u32, name, 0, if id < 600 { 500 } else { 600 }));
    }
    let known = all[2..].iter().map(|tag| tag["id"].as_u64().unwrap()).collect::<Vec<_>>();
    shop.more["library"] = json!({"db": luck.pick(&[77_u64, 77, 77, 0, 78, 4_000_000_000]), "tags": if luck.one(5) { Value::Null } else { json!(all) }});
    for id in ids(shop) {
        let mut own = luck.some(&known);
        if luck.one(60) {
            own.push(999);
        }
        if luck.one(4) { shop.drop(id, "myTags") } else { shop.set(id, "myTags", json!(own)) }
    }
}

fn files(shop: &mut Shop, luck: &mut Luck, id: u32) {
    match luck.below(5) {
        0 => { let next = shop.paint(200 + luck.below(5) as u8); shop.set(id, "artwork", json!(next)); }
        1 => shop.set(id, "artwork", Value::Null),
        2 => shop.hear(id, 900 + luck.below(50) as u32),
        3 => shop.shape(id, luck.pick(&[44_100, 48_000, 96_000]), luck.pick(&[16, 24])),
        _ => { let name = luck.pick(&["Song.wav", "SONG.wav", "Caf\u{e9}.wav", "a b.wav", "x.wave"]); shop.name(id, name); }
    }
}

fn damage(shop: &mut Shop, luck: &mut Luck) {
    let song = luck.pick(&ids(shop));
    match luck.below(18) {
        0 => shop.lose("record"),
        12 => shop.touch(&format!("INSERT INTO hotCueBankList(hotCueBankList_id,sequenceNo,name,attribute,hotCueBankList_id_parent) SELECT 3,1,'Bank',0,0 WHERE NOT EXISTS(SELECT 1 FROM hotCueBankList); INSERT INTO hotCueBankList_cue SELECT 3,cue_id,cue_id FROM cue WHERE content_id={song} AND cue_id NOT IN (SELECT cue_id FROM hotCueBankList_cue)")),
        13 => shop.touch(&format!("INSERT INTO myTag_content SELECT 777,content_id FROM content WHERE content_id={song}; UPDATE content SET color_id=77 WHERE content_id={song}")),
        14 => { shop.lose("out/PIONEER/rekordbox/exportLibrary.db"); shop.lose("out/PIONEER/rekordbox/exportExt.pdb"); }
        15 => { shop.lose("out/PIONEER/rekordbox/export.pdb"); shop.lose("out/PIONEER/rekordbox/exportExt.pdb"); }
        16 => shop.touch(&format!("UPDATE content SET genre_id=NULL,label_id=99,artist_id_artist=NULL,title=NULL WHERE content_id={song}")),
        17 => shop.change(|library| { library.songs.reverse(); library.look.colors[2] = "Mine".into(); }),
        1 => shop.lose("out/PIONEER/rekordbox/exportExt.pdb"),
        2 => shop.lose("out/PIONEER/rbxport/manifest.json"),
        3 => shop.touch(&format!("UPDATE content SET rating={} WHERE content_id={song}", luck.below(6))),
        4 => shop.touch(&format!("DELETE FROM cue WHERE content_id={song}")),
        5 => shop.touch("DELETE FROM history_content; DELETE FROM history; INSERT INTO history(history_id,sequenceNo,name,attribute,history_id_parent) VALUES(1,1,'HISTORY 001',0,0); INSERT INTO history_content SELECT 1,content_id,content_id FROM content"),
        6 => shop.touch(&format!("DELETE FROM playlist_content WHERE content_id={song}; DELETE FROM cue WHERE content_id={song}; DELETE FROM myTag_content WHERE content_id={song}; DELETE FROM content WHERE content_id={song}")),
        7 => shop.change(|library| library.songs.iter_mut().filter(|own| own.id == song).for_each(|own| (own.rating, own.color) = (3, 4))),
        8 => shop.change(|library| if !library.sessions.iter().any(|list| list.id == 9) { library.sessions.push(Session { id: 9, parent: 0, order: 1, name: "HISTORY 009".into(), folder: false, songs: library.songs.iter().map(|song| song.id).collect() }) }),
        9 => shop.change(|library| if !library.lists.iter().any(|list| list.id == 70) { library.lists.push(List { id: 70, parent: 0, order: 9, name: "By a player".into(), folder: false, songs: library.songs.iter().take(2).map(|song| song.id).collect() }) }),
        10 => shop.touch("UPDATE content SET djPlayCount=djPlayCount+1; INSERT INTO playlist(playlist_id,sequenceNo,name,attribute,playlist_id_parent) SELECT 71,8,'By another',0,0 WHERE NOT EXISTS(SELECT 1 FROM playlist WHERE playlist_id=71)"),
        _ => shop.mar(luck.below(1000)),
    }
}

pub fn play(shop: &mut Shop, luck: &mut Luck) {
    for id in 1..=4 + luck.below(6) as u32 {
        shop.add(id * 3);
        for _ in 0..luck.below(4) {
            words(shop, luck, id * 3);
        }
        if luck.one(2) {
            cues(shop, luck, id * 3);
        }
    }
    lists(shop, luck);
    if luck.one(2) {
        tags(shop, luck);
    }
    if luck.one(2) {
        let mut apart = Luck(luck.0);
        for id in if apart.one(3) { ids(shop) } else { vec![] } {
            shop.more["convert"] = json!(true);
            if apart.one(2) {
                shop.name(id, &format!("{}.WAVE", apart.pick(&["Song", "song", "SONG", "Other"])));
            }
        }
        if shop.more["convert"] == json!(true) && shop.more["library"]["db"] != json!(0) && apart.one(2) { shop.fresh_before() } else { shop.fresh() }
        ids(shop).into_iter().for_each(|id| if !luck.one(4) { shop.study(id) });
    }
    for step in 0..4 {
        for key in ["drop", "dropSongs"] {
            shop.more.as_object_mut().unwrap().remove(key);
        }
        for _ in 0..1 + luck.below(6) {
            let id = luck.pick(&ids(shop));
            match luck.below(13) {
                0..=2 => words(shop, luck, id),
                3 | 4 => numbers(shop, luck, id),
                5 | 6 => cues(shop, luck, id),
                12 => shop.study(id),
                7 => files(shop, luck, id),
                8 => lists(shop, luck),
                9 => settings(shop, luck),
                10 => tags(shop, luck),
                11 => { let next = 50 + luck.below(9) as u32; if !shop.songs.contains_key(&next) { shop.add(next); lists(shop, luck); } }
                _ => {}
            }
        }
        if step > 0 && luck.one(2) {
            damage(shop, luck);
        }
        shop.update();
        match luck.below(6) {
            0 => shop.visit(luck.one(2)),
            1 => shop.read("--list"),
            2 => shop.read("--history"),
            3 => shop.read("--settings"),
            _ => {}
        }
        if !shop.right() {
            return;
        }
    }
}
