use super::*;
use serde_json::{json, Value};

const TAKEN: &str = "HISTORY 001 (2) (USB e7f8a9)";

struct Room(PathBuf);
impl Room {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("nu-stick-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        let room = Self(path);
        let tracks: Vec<_> = (0..40).map(|n| json!({"id":(100+n).to_string(),"title":format!("Song {n}"),"artist":format!("Artist {n}"),"path":format!("/Music/song{n}.aiff"),"duration":200+n})).collect();
        room.put("catalog.json", &json!({"tracks":tracks}));
        room
    }
    fn put(&self, name: &str, value: &Value) {
        std::fs::write(self.0.join(name), value.to_string()).unwrap();
    }
    fn request(&self, scans: &[Value], less: &[&str]) -> Request {
        let lengths: HashMap<String, f64> = (0..40).map(|n| ((100 + n).to_string(), 200. + n as f64)).filter(|p| !less.contains(&p.0.as_str())).collect();
        let at = |name: &str| self.0.join(name).to_str().unwrap().to_owned();
        serde_json::from_value(json!({"history":at("history.json"),"plays":at("plays.log"),"names":at("names.json"),"book":at("book.json"),
            "lengths":lengths,"sent":at("sent.json"),"recordings":at("recordings.json"),"catalog":at("catalog.json"),"sticks":at("sticks.json"),"scans":scans})).unwrap()
    }
    fn ask(&self, scans: &[Value]) -> Answer {
        answer(&self.request(scans, &[]))
    }
    fn bring(&self, scans: &[Value], sets: &[&str], auto: bool) -> Brought {
        sticks(Sticks { read: Some(self.request(scans, &[])), sets: sets.iter().map(|s| s.to_string()).collect(), auto, now: 5, file: PathBuf::new(), back: vec![] }).unwrap()
    }
    fn back(&self, token: stick::Token) -> stick::Token {
        sticks(Sticks { read: None, sets: vec![], auto: false, now: 5, file: self.0.join("sticks.json"), back: token }).unwrap().back
    }
    fn rekordbox(&self, read: i64, sets: &[Value]) {
        self.put("history.json", &json!({"version":1,"read":read,"sets":sets}));
    }
    fn sent(&self, id: &str, value: Value) {
        let ask = json!({"file":self.0.join("sent.json"),"set":id,"sent":value});
        assert_eq!(change(serde_json::from_value(ask).unwrap()), "done");
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn song(n: u64) -> Value {
    json!([100 + n, 9, format!("/Contents/song{n}.aiff"), format!("Song {n}"), format!("Artist {n}"), 1, 200 + n])
}

fn scan(volume: &str, sessions: &[(&str, i64, bool, &[u64])]) -> Value {
    let all: Vec<_> = sessions.iter().enumerate().map(|(n, s)| json!({"number":n+1,"name":s.0,"at":s.1,"timed":s.2,"mark":if s.2 { json!(s.1) } else { Value::Null },"plays":s.3.iter().map(|p| json!([p,null])).collect::<Vec<_>>()})).collect();
    json!({"root":"/Volumes/X","name":"BLACK","volume":volume,"paired":false,"counted":false,"songs":(0..45).map(song).collect::<Vec<_>>(),"sessions":all})
}

fn list(id: &str, name: &str, at: i64, songs: &[u64]) -> Value {
    json!({"id":id,"name":name,"at":at,"timed":false,"plays":songs.iter().map(|n| json!([(100+n).to_string(),null])).collect::<Vec<_>>()})
}

fn brief(answer: &Answer) -> Vec<(String, bool, usize, usize, u8, usize)> {
    let line = |s: &Set| s.stick.as_ref().map(|k| (s.name.clone(), k.fresh, k.grows, k.have, s.sent, s.tracks.len()));
    answer.sets.iter().map(|s| line(s).unwrap_or((s.name.clone(), false, 0, 0, 9, s.tracks.len()))).collect()
}

const DAY: i64 = 86_400;

#[test]
fn a_new_session_waits_and_counts_only_when_it_is_brought_in() {
    let room = Room::new("bring");
    let stick = [scan("V", &[("HISTORY 001", DAY, false, &[1, 2, 41, 1]), ("HISTORY 002", 2 * DAY, true, &[3, 4])])];
    let found = room.ask(&stick);
    assert_eq!(brief(&found), [("HISTORY 002".into(), true, 0, 0, 0, 2), ("HISTORY 001".into(), true, 0, 0, 0, 4)]);
    assert!(found.tracks.is_empty() && found.extra.is_empty());
    let set = &found.sets[1];
    assert_eq!(set.tracks[..2], ["101", "102"]);
    assert_eq!(set.stick.as_ref().unwrap().lines, [(2, "Song 41".into(), "Artist 41".into())]);
    assert_eq!((set.seconds, set.stick.as_ref().unwrap().label.len()), (201. + 202. + 241. + 201., "HISTORY 001 (USB 123456)".len()));
    let done = room.bring(&stick, &[&set.id], false);
    assert_eq!(done.names, [(set.id.clone(), set.id.clone())]);
    let found = room.ask(&stick);
    assert_eq!(brief(&found).iter().map(|s| s.1).collect::<Vec<_>>(), [true, false]);
    assert_eq!((found.tracks["101"], found.extra["101"], found.tracks.len()), ((DAY, 2), 2, 2));
    room.bring(&stick, &[], false);
    assert!(room.ask(&stick).sets.iter().all(|s| !s.stick.as_ref().unwrap().fresh));
    assert!(room.bring(&stick, &[], false).back.is_empty());
    assert_eq!(room.ask(&[]).sets.len(), 2);
    assert!(rename(&room.0.join("names.json"), &set.id, "Friday"));
    assert_eq!(room.ask(&[]).sets[1].name, "Friday");
}

#[test]
fn a_longer_session_grows_in_place() {
    let room = Room::new("grow");
    let short = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3])])];
    let long = [scan("V", &[("HISTORY 001", 2 * DAY, false, &[1, 2, 3, 4, 5])])];
    let first = room.bring(&short, &[], false).names[0].1.clone();
    let found = room.ask(&long);
    assert_eq!(brief(&found), [("HISTORY 001".into(), true, 3, 0, 0, 5), ("HISTORY 001".into(), false, 0, 0, 0, 3)]);
    assert_eq!(found.extra.values().sum::<u32>(), 3);
    let done = room.bring(&long, &[], false);
    assert_eq!(done.names, [(format!("{first}+"), first.clone())]);
    let found = room.ask(&long);
    assert_eq!((brief(&found), found.sets[0].at, found.sets[0].timed), (vec![("HISTORY 001".into(), false, 0, 0, 0, 5)], DAY, true));
    assert_eq!(room.ask(&short).sets.len(), 1);
    room.back(done.back);
    assert_eq!(room.ask(&[]).sets[0].tracks.len(), 3);
}

#[test]
fn what_rekordbox_has_is_not_offered_again() {
    for (name, at) in [("HISTORY 001 (USB a1b2c3)", 90 * DAY), ("HISTORY 001 (1) (USB d4e5f6)", 90 * DAY), ("HISTORY 001", 3 * DAY), (TAKEN, DAY), ("Other name", 5 * DAY)] {
        let room = Room::new("there");
        room.rekordbox(1, &[list("7", name, at, &[1, 2, 3])]);
        let same = room.ask(&[scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3])])]);
        assert_eq!(brief(&same), [(name.into(), false, 0, 0, 9, 3)], "{name}");
        let more = room.ask(&[scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3, 4])])]);
        assert_eq!(brief(&more).into_iter().find(|s| s.1), Some(("HISTORY 001".into(), true, 0, 3, 0, 4)), "{name}");
        let other = room.ask(&[scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 5])])]);
        assert_eq!(other.sets.len(), 2, "{name}");
        let gone = room.ask(&[scan("V", &[("HISTORY 001", DAY, true, &[1, 43, 2, 3, 44])])]);
        assert_eq!(gone.sets.len(), 1, "{name}");
    }
}

#[test]
fn a_set_that_was_played_here_is_another_one() {
    let room = Room::new("played");
    room.rekordbox(1, &[json!({"id":"7","name":"HISTORY 2026-01-02","at":50*DAY,"timed":true,"plays":[["101",50*DAY],["102",50*DAY+300],["103",50*DAY+600]]})]);
    assert_eq!(room.ask(&[scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3])])]).sets.len(), 2);
    assert_eq!(room.ask(&[scan("V", &[("HISTORY 001", 60 * DAY, false, &[1, 2, 3])])]).sets.len(), 2);
    let room = Room::new("short");
    room.rekordbox(1, &[list("7", "A list", 50 * DAY, &[1, 2])]);
    assert_eq!(room.ask(&[scan("V", &[("HISTORY 001", DAY, false, &[1, 2])])]).sets.len(), 2);
}

#[test]
fn a_copy_that_comes_later_joins_the_set() {
    let room = Room::new("later");
    let stick = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3])])];
    room.bring(&stick, &[], false);
    assert_eq!(room.ask(&[]).extra.len(), 3);
    room.rekordbox(9, &[list("7", "HISTORY 001 (USB a1b2c3)", 4 * DAY, &[1, 2, 3]), list("8", TAKEN, DAY, &[1, 2, 3])]);
    let found = room.ask(&stick);
    assert_eq!(brief(&found), [("HISTORY 001".into(), false, 0, 3, 1, 3)]);
    assert!(found.extra.is_empty() && found.tracks["101"].1 == 1);
    let long = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3, 4])])];
    room.rekordbox(9, &[list("7", "HISTORY 001 (USB a1b2c3)", 4 * DAY, &[1, 2, 3]), list("8", TAKEN, DAY, &[1, 2, 3, 4])]);
    let found = room.ask(&long);
    assert_eq!(brief(&found), [("HISTORY 001".into(), true, 3, 4, 1, 4), ("HISTORY 001".into(), false, 0, 3, 1, 3)]);
    room.bring(&long, &[], false);
    assert_eq!(brief(&room.ask(&long)), [("HISTORY 001".into(), false, 0, 4, 1, 4)]);
}

#[test]
fn a_reserved_history_and_another_with_the_same_opener_stay_distinct() {
    let room = Room::new("shared-opener");
    let first = scan("V", &[("HISTORY 001", DAY, true, &[1, 1, 2])]);
    let id = room.bring(&[first], &[], false).names[0].1.clone();
    room.sent(&id, json!({"history":"70","when":200,"plays":3}));
    room.rekordbox(300, &[list("70", "Friday", DAY, &[1, 1, 2]), list("71", "Saturday", 2 * DAY, &[1, 1, 3])]);
    let other = scan("V", &[("HISTORY 002", 2 * DAY, true, &[1, 1, 3])]);
    let result = room.ask(&[other]);
    assert_eq!(result.sets.len(), 2);
    assert_eq!(result.sets.iter().filter(|s| s.stick.is_some()).count(), 1);
    assert!(result.sets.iter().any(|s| s.name == "Saturday" && s.stick.is_none()));
}

#[test]
fn a_published_set_follows_rekordbox() {
    let room = Room::new("publish");
    let stick = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3])])];
    let id = room.bring(&stick, &[], false).names[0].1.clone();
    room.rekordbox(100, &[]);
    room.sent(&id, json!({"history":"70","when":200,"plays":3}));
    assert_eq!(brief(&room.ask(&stick)), [("HISTORY 001".into(), false, 0, 3, 1, 3)]);
    assert!(room.ask(&stick).extra.is_empty());
    room.rekordbox(300, &[list("70", "Friday", DAY, &[1, 2, 3])]);
    assert_eq!(room.ask(&stick).sets.len(), 1);
    let long = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3, 4, 5])])];
    room.bring(&long, &[], false);
    let found = room.ask(&long);
    let set = found.sets[0].stick.as_ref().unwrap();
    assert_eq!((brief(&found), set.history.as_str(), &found.extra), (vec![("HISTORY 001".into(), false, 0, 3, 0, 5)], "70", &[("104".into(), 1), ("105".into(), 1)].into()));
    room.sent(&id, json!({"history":"70","when":400,"plays":5}));
    assert_eq!(brief(&room.ask(&long))[0], ("HISTORY 001".into(), false, 0, 5, 1, 5));
    room.sent(&id, json!({"history":"70","when":500,"plays":3}));
    assert_eq!(brief(&room.ask(&long))[0], ("HISTORY 001".into(), false, 0, 3, 0, 5));
    room.sent(&id, json!({"history":"70","when":600,"undone":true}));
    assert_eq!(brief(&room.ask(&long)), [("HISTORY 001".into(), false, 0, 0, 0, 5)]);
    room.rekordbox(700, &[]);
    assert_eq!(brief(&room.ask(&long)), [("HISTORY 001".into(), false, 0, 0, 0, 5)]);
    room.sent(&id, json!({"history":"70","when":650,"plays":5}));
    assert_eq!(room.ask(&long).sets[0].sent, 2);
}

#[test]
fn taking_a_set_out_keeps_it_out_of_the_automatic_way() {
    let room = Room::new("out");
    let stick = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3])])];
    let done = room.bring(&stick, &[], true);
    let id = done.names[0].1.clone();
    let again = room.back(done.back);
    assert!(room.ask(&[]).sets.is_empty() && room.ask(&stick).sets.len() == 1);
    assert!(room.bring(&stick, &[], true).names.is_empty());
    room.back(again);
    assert_eq!(room.ask(&[]).sets[0].id, id);
    room.back(vec![(id, None)]);
    assert_eq!(room.bring(&stick, &[], false).names.len(), 1);
}

#[test]
fn songs_are_found_by_number_file_and_words() {
    let room = Room::new("songs");
    let one = |song: Value| {
        let stick = json!({"root":"/Volumes/X","name":"A","songs":[song],"sessions":[{"number":1,"name":"HISTORY 001","at":DAY,"timed":false,"plays":[[0,null]]}]});
        room.ask(&[stick]).sets[0].tracks[0].clone()
    };
    assert_eq!(one(json!([105, 9, "/Contents/song5.aiff", "New name", "", 1, 1])), "105");
    assert_eq!(one(json!([105, 9, "/x/song7.aiff", "Song 7", "Artist 7", 1, 207])), "107");
    assert_eq!(one(json!([0, 0, "/x/Other.mp3", "SONG 7", "artist 7", 1, 208])), "107");
    assert!(one(json!([0, 0, "/x/Other.mp3", "Song 7", "Artist 7", 1, 300])).starts_with("line:"));
    assert!(one(json!([105, 9, "/x/strange.mp3", "Strange", "Nobody", 1, 205])).starts_with("line:"));
    let own = room.0.join("copy.aiff");
    std::fs::write(&own, [0; 77]).unwrap();
    room.put("catalog.json", &json!({"tracks":[{"id":"101","title":"T","artist":"","path":own,"duration":0},{"id":"102","title":"T","artist":"","path":"/y/copy.aiff","duration":0},{"id":"103","title":"U","path":"/Volumes/X/Contents/on.aiff"}]}));
    assert_eq!(one(json!([0, 0, "/x/copy.aiff", "", "", 77, 0])), "101");
    assert_eq!(one(json!([0, 0, "/Contents/ON.aiff", "", "", 5, 0])), "103");
}

#[test]
fn a_song_that_comes_or_goes_or_merges_keeps_the_set_right() {
    let room = Room::new("come");
    let stick = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 41])])];
    room.bring(&stick, &[], false);
    let less = answer(&room.request(&[], &["102"]));
    assert_eq!(less.sets[0].stick.as_ref().unwrap().lines, [(1, "Song 2".into(), "Artist 2".into()), (2, "Song 41".into(), "Artist 41".into())]);
    room.put("book.json", &json!({"version":1,"merged":[["102","110"]]}));
    assert_eq!(room.ask(&[]).sets[0].tracks[1], "110");
    room.put("catalog.json", &json!({"tracks":[{"id":"139","title":"Song 41","artist":"Artist 41","path":"/n/song41.aiff","duration":241}]}));
    assert_eq!(room.ask(&[]).sets[0].tracks[2], "139");
}

#[test]
fn two_sticks_and_equal_names_do_not_mix() {
    let room = Room::new("two");
    let mut other = scan("W", &[("HISTORY 001", DAY, false, &[1, 2, 3]), ("HISTORY 002", DAY, false, &[1])]);
    other["name"] = json!("WHITE");
    let both = [scan("V", &[("HISTORY 001", DAY, false, &[1, 2, 3]), ("HISTORY 002", DAY, false, &[1]), ("HISTORY 001", 2 * DAY, false, &[7, 8, 9])]), other];
    assert_eq!(room.ask(&both).sets.len(), 4);
    room.bring(&both, &[], false);
    let found = room.ask(&both);
    assert_eq!((found.sets.len(), found.sets.iter().filter(|s| s.stick.as_ref().unwrap().fresh).count()), (4, 0));
    let again = [scan("V", &[("HISTORY 001", 30 * DAY, true, &[1, 2, 3])])];
    room.bring(&[scan("V", &[("HISTORY 001", 20 * DAY, true, &[4, 5, 6])])], &[], false);
    assert_eq!(room.ask(&again).sets.iter().filter(|s| s.stick.as_ref().unwrap().fresh).count(), 0);
}

#[test]
fn sessions_rekordbox_counted_do_not_count_twice() {
    let room = Room::new("counted");
    let mut stick = scan("V", &[("HISTORY 001", DAY, false, &[1, 2, 3])]);
    stick["counted"] = json!(true);
    room.bring(&[stick], &[], false);
    let mut request = room.request(&[], &[]);
    request.counts = [("101".to_owned(), 4)].into();
    let found = answer(&request);
    assert_eq!((found.tracks["101"].1, found.extra.len()), (4, 0));
}

#[test]
fn a_damaged_shelf_stays_beside_the_new_one() {
    let room = Room::new("damaged");
    std::fs::write(room.0.join("sticks.json"), "{\"version\":1,\"sets\":[{").unwrap();
    let stick = [scan("V", &[("HISTORY 001", DAY, false, &[1, 2, 3])])];
    assert_eq!(room.ask(&stick).sets.len(), 1);
    room.bring(&stick, &[], false);
    assert_eq!(room.ask(&[]).sets.len(), 1);
    assert_eq!(std::fs::read_dir(&room.0).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains("damaged")).count(), 1);
}

#[test]
fn forty_sessions_in_a_large_collection_are_quick() {
    let room = Room::new("large");
    let tracks: Vec<_> = (0..12_000).map(|n| json!({"id":(1000+n).to_string(),"title":format!("Song {n}"),"artist":format!("Artist {}",n%500),"path":format!("/Music/song{n}.aiff"),"duration":200})).collect();
    room.put("catalog.json", &json!({"tracks":tracks}));
    let songs: Vec<_> = (0..900).map(|n| json!([1000 + n, 9, format!("/Contents/song{n}.aiff"), format!("Song {n}"), format!("Artist {}", n % 500), 1, 200])).collect();
    let plays = |s: usize| (0..50).map(|n| (s * 37 + n * 11) % 900).collect::<Vec<_>>();
    let sessions: Vec<_> = (0..40).map(|s| json!({"number":s+1,"name":format!("HISTORY {:03}",s+1),"at":DAY*s as i64+1,"timed":false,"plays":plays(s).iter().map(|p| json!([p,null])).collect::<Vec<_>>()})).collect();
    let stick = [json!({"name":"BIG","volume":"V","songs":songs,"sessions":sessions})];
    let lists: Vec<_> = (0..345).map(|s| json!({"id":s.to_string(),"name":format!("HISTORY 2026-01-{s}"),"at":DAY*s,"timed":true,"plays":(0..60).map(|n| json!([(1000 + (s * 7 + n * 13) % 9000).to_string(), DAY * s + n * 200])).collect::<Vec<_>>()})).collect();
    room.rekordbox(1, &lists);
    let mut request = room.request(&stick, &[]);
    request.lengths = (0..12_000).map(|n| ((1000 + n).to_string(), 200.)).collect();
    let start = std::time::Instant::now();
    assert_eq!(answer(&request).sets.iter().filter(|s| s.stick.is_some()).count(), 40);
    let first = start.elapsed();
    let start = std::time::Instant::now();
    answer(&request);
    println!("40 sessions, 2000 plays, 12000 songs: {:.0} ms, again {:.0} ms", first.as_secs_f64() * 1000., start.elapsed().as_secs_f64() * 1000.);
}

#[test]
fn a_restored_backup_takes_the_last_publish_back() {
    let room = Room::new("restore");
    let stick = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3]), ("HISTORY 002", 2 * DAY, true, &[4, 5])])];
    let names = room.bring(&stick, &[], false).names;
    let (one, two) = (names[0].1.clone(), names[1].1.clone());
    let edit = |value: Value| {
        let mut value = value;
        value["file"] = json!(room.0.join("sent.json"));
        change(serde_json::from_value(value).unwrap())
    };
    room.rekordbox(5, &[]);
    assert_eq!(edit(json!({"made":[[one,{"history":"70","when":10,"plays":3}]]})), "done");
    assert_eq!(edit(json!({"made":[[one,{"history":"70","when":20,"plays":3}],[two,{"history":"71","when":20,"plays":2}]]})), "done");
    assert_eq!(room.ask(&[]).sets.iter().map(|s| s.sent).collect::<Vec<_>>(), [1, 1]);
    assert_eq!(edit(json!({"restored":30})), "done");
    assert_eq!(room.ask(&[]).sets.iter().map(|s| s.sent).collect::<Vec<_>>(), [0, 1]);
    assert_eq!(edit(json!({"restored":40})), "done");
    assert_eq!(room.ask(&[]).sets.iter().map(|s| s.sent).collect::<Vec<_>>(), [0, 1]);
}

#[test]
fn a_name_of_your_own_goes_to_rekordbox() {
    let room = Room::new("label");
    let mut stick = scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3])]);
    let id = room.bring(&[stick.clone()], &[], false).names[0].1.clone();
    rename(&room.0.join("names.json"), &id, "Friday");
    assert_eq!(room.ask(&[]).sets[0].stick.as_ref().unwrap().label, "Friday");
    stick["paired"] = json!(true);
    stick["volume"] = json!("P");
    stick["sessions"][0]["name"] = json!("HISTORY 009");
    let id = room.bring(&[stick], &[], false).names[0].1.clone();
    rename(&room.0.join("names.json"), &id, "Saturday");
    let label = room.ask(&[]).sets.iter().find(|s| s.id == id).unwrap().stick.as_ref().unwrap().label.clone();
    assert!(label.starts_with("HISTORY 009 (USB "), "{label}");
}

#[test]
fn sets_of_several_publishes_wait_again() {
    let room = Room::new("turns");
    let stick = [scan("V", &[("HISTORY 001", DAY, true, &[1, 2, 3]), ("HISTORY 002", 2 * DAY, true, &[4, 5]), ("HISTORY 003", 3 * DAY, true, &[6, 7])])];
    let names = room.bring(&stick, &[], false).names;
    let (one, two, three) = (names[0].1.clone(), names[1].1.clone(), names[2].1.clone());
    let edit = |value: Value| {
        let mut value = value;
        value["file"] = json!(room.0.join("sent.json"));
        assert_eq!(change(serde_json::from_value(value).unwrap()), "done");
    };
    let states = || room.ask(&stick).sets.iter().map(|s| s.sent).collect::<Vec<_>>();
    room.rekordbox(5, &[]);
    edit(json!({"made": [[one, {"history": "70", "when": 10, "plays": 3}]], "turn": crate::turns::tests::begin(&room.0, 10)}));
    edit(json!({"made": [[two, {"history": "71", "when": 20, "plays": 2}]], "turn": crate::turns::tests::begin(&room.0, 20)}));
    room.sent(&three, json!({"history": "72", "when": 25, "plays": 2}));
    let every = states();
    let back = |since: i64, at: i64| {
        let mut ways = crate::turns::tests::back(&room.0, since, at);
        (ways["since"], ways["at"]) = (json!(since), json!(at));
        edit(json!({"back": ways}));
    };
    back(15, 30);
    assert_eq!((every, states()), (vec![1, 1, 1], vec![0, 0, 1]));
    back(5, 40);
    assert_eq!(states(), [0, 0, 0]);
    room.rekordbox(60, &[list("70", "Friday", DAY, &[1, 2, 3]), list("71", "Saturday", 2 * DAY, &[4, 5]), list("72", "Sunday", 3 * DAY, &[6, 7])]);
    back(29, 50);
    assert_eq!(states(), [1, 1, 1]);
}
