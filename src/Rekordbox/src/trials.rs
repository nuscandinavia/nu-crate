use crate::anlz;
use crate::cues::NAMELESS;
use crate::db::Val;
use crate::hash;
use crate::py::Ask;
use crate::rig::{beats, ext, dat, grid, rel, uuid, why, Rig};
use crate::trouble::Trouble;
use serde_json::{json, Value};
use std::fs;

fn titled(id: &str, name: &str) -> Value {
    json!({"title": [format!("Song {id}"), name]})
}

fn gridded(more: Value) -> Value {
    let mut write = json!({"beats": beats(140, 380), "bpm": [12800, 12800]});
    more.as_object().into_iter().flatten().for_each(|(key, v)| write[key] = v.clone());
    write
}

fn fresh(all: &[(&str, i64, i64)]) -> Value {
    json!({"from": vec![Value::Null; all.len()], "now": all.iter().map(|(slot, ms, code)| json!([slot, ms, code])).collect::<Vec<_>>(), "was": []})
}

fn lock(path: &std::path::Path, on: bool) {
    let text = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::chflags(text.as_ptr(), if on { libc::UF_IMMUTABLE } else { 0 }) }, 0);
}

#[test]
fn one_plan_goes_through_and_comes_back() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    rig.song("102", "aiff");
    let was = rig.state();
    let done = rig.sent(json!({"tracks": [rig.track("101", gridded(json!({"cues": fresh(&[("A", 140, 1), ("M", 140, 0)]), "title": ["Song 101", "New"]}))), rig.track("102", titled("102", "Other"))]}));
    assert_eq!((done.number("tracks"), done.number("files"), done.list("skipped").len()), (Some(2), Some(2), 0));
    assert_eq!(rig.one("select Title from djmdContent where ID='101'"), "New");
    assert_eq!(rig.one("select count(*) from djmdCue where ContentID='101'"), "2");
    assert_eq!(anlz::beats(&fs::read(rig.share(&rel("101"))).unwrap()).unwrap(), grid(140, 380));
    assert!(rig.state() != was);
    rig.back();
    assert_eq!(rig.state(), was);
}

#[test]
fn refused_songs_are_skipped_and_the_rest_is_written() {
    let rig = Rig::new();
    for id in ["101", "102", "104", "105", "106", "107", "108", "109", "110", "111", "112"] {
        rig.song(id, "aiff");
    }
    rig.song("103", "flac");
    rig.run("update djmdContent set Analysed=Analysed|128 where ID='102'");
    rig.run(&format!("update djmdContent set AnalysisDataPath='{}' where ID='105'", rel("104")));
    rig.cue("106", "900", 1, 500, &[]);
    rig.run("update contentCue set rb_cue_count=5 where ContentID='106'");
    let away = rig.root.join("elsewhere/ANLZ0000.DAT");
    fs::create_dir_all(away.parent().unwrap()).unwrap();
    fs::write(&away, dat("?/a", &grid(100, 400), &[])).unwrap();
    fs::remove_dir_all(rig.share(&rel("107")).parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(away.parent().unwrap(), rig.share(&rel("107")).parent().unwrap()).unwrap();
    rig.run("update djmdContent set UUID='' where ID='111'");
    let grids = gridded(json!({"cues": fresh(&[("A", 140, 1)])}));
    let mut plan: Vec<Value> = ["101", "102", "103", "104", "105", "107", "108", "109", "110", "111"].iter().map(|id| rig.track(id, grids.clone())).collect();
    plan[1]["write"]["title"] = json!(["Song 102", "Still named"]);
    plan[1]["groups"] = json!(["cues", "title"]);
    plan.push(rig.track("106", json!({"cues": {"from": [0, null], "now": [["A", 500, 0], ["B", 900, 1]], "was": [["A", 500]]}})));
    plan.push(rig.track("112", json!({"title": ["Something else", "New"]})));
    rig.run("update djmdContent set rb_local_deleted=1 where ID='108'");
    rig.run("update djmdContent set FolderPath='/Volumes/None/x.aiff' where ID='109'");
    lock(&rig.share(&rel("110")), true);
    let (was, before) = (rig.files(), rig.rows("select * from djmdContent where ID not in ('101','102') order by ID"));
    let done = rig.sent(json!({"tracks": plan}));
    lock(&rig.share(&rel("110")), false);
    assert_eq!(done.number("tracks"), Some(2), "{done}");
    let only = |id: &str| why(&done, id);
    assert_eq!(only("101"), vec![]);
    assert_eq!(only("102"), vec![("The beatgrid is locked in Rekordbox.", "[\"cues\"]".into())]);
    assert_eq!(only("103"), vec![("The FLAC file cannot be read.", "[\"cues\"]".into())]);
    for id in ["104", "105"] {
        assert_eq!(only(id), vec![("Another track uses the same analysis files.", "[\"cues\"]".into())]);
    }
    assert_eq!(only("106")[0].0, "Rekordbox has two different cue lists for this track.");
    assert_eq!(only("107")[0].0, "The analysis files are outside of the Rekordbox folder.");
    assert_eq!(only("108")[0].0, "Rekordbox no longer has this track.");
    assert_eq!(only("109")[0].0, "Rekordbox has newer values for this track.");
    assert_eq!(only("110")[0].0, "The analysis files are write-protected.");
    assert_eq!(only("111")[0].0, NAMELESS);
    assert_eq!(only("112")[0].0, "Rekordbox has newer values for this track.");
    assert_eq!(rig.one("select Title from djmdContent where ID='102'"), "Still named");
    assert_eq!(rig.one("select group_concat(ContentID) from djmdCue where rb_local_deleted=0 order by ContentID"), "106,101");
    let now = rig.rows("select * from djmdContent where ID not in ('101','102') order by ID");
    assert!(before.iter().zip(&now).all(|(a, b)| a.vals.iter().zip(&b.vals).all(|(a, b)| a.same(b))));
    let own = rel("101").trim_end_matches("DAT").to_string();
    for (old, new) in was.iter().zip(&rig.files()) {
        assert_eq!(old != new, old.0.contains(&own), "{}", old.0);
    }
}

#[test]
fn nothing_is_written_when_every_song_is_refused() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    rig.run("update djmdContent set Analysed=233 where ID='101'");
    let was = rig.state();
    let done = rig.sent(json!({"tracks": [rig.track("101", gridded(json!({})))]}));
    assert_eq!((done.number("tracks"), done.number("lists"), why(&done, "101").len()), (Some(0), Some(0), 1));
    assert_eq!(rig.state(), was);
    assert_eq!(rig.saved(), 0);
}

#[test]
fn a_trouble_of_the_whole_library_still_stops_everything() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    rig.run("insert into djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, rb_local_deleted) values ('500', 1, 'Renamed in Rekordbox', 0, 'root', 'list-uuid', 0)");
    let was = rig.state();
    let list = json!({"id": "LIST-UUID", "list": "500", "name": "New", "parent": "root", "kind": 0, "ids": ["101"], "was": {"name": "Old", "ids": []}});
    let (done, _) = rig.send(json!({"tracks": [rig.track("101", titled("101", "New"))], "lists": [list]}));
    assert_eq!(done, Err(Trouble::Refused(crate::book::AGAIN.into())));
    assert_eq!((rig.state(), rig.saved()), (was, 0));
}

#[test]
fn playlists_leave_out_songs_that_are_gone() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    rig.song("102", "aiff");
    rig.run("update djmdContent set rb_local_deleted=1 where ID='102'");
    let list = json!({"id": uuid("500"), "list": "500", "name": "New", "parent": "root", "kind": 0, "ids": ["101", "102"], "was": null});
    let done = rig.sent(json!({"lists": [list]}));
    assert_eq!((done.number("lists"), why(&done, "102")), (Some(1), vec![("Rekordbox no longer has this track.", "[\"lists\"]".into())]));
    assert_eq!(rig.one("select group_concat(ContentID) from djmdSongPlaylist where PlaylistID='500'"), "101");
}

#[test]
fn a_song_without_analysis_gets_everything_rekordbox_needs() {
    let rig = Rig::new();
    rig.bare("101", "mp3");
    rig.bare("102", "mp3");
    rig.bare("103", "mp3");
    let was = rig.state();
    let write = gridded(json!({"cues": fresh(&[("A", 140, 1), ("M", 140, 0)]), "key": ["", "Am"]}));
    let (mut one, mut two, mut three) = (rig.track("101", write.clone()), rig.track("102", write.clone()), rig.track("103", write));
    one["made"] = rig.made("101", 900).into();
    two["made"] = "".into();
    three["made"] = rig.root.join("made/none/ANLZ0000.DAT").to_string_lossy().into_owned().into();
    let done = rig.sent(json!({"tracks": [one, two, three]}));
    assert_eq!((done.number("tracks"), done.number("files")), (Some(3), Some(3)), "{done}");
    for id in ["102", "103"] {
        assert_eq!(why(&done, id), vec![("The audio file cannot be read.", "[\"cues\"]".into())]);
        assert_eq!(rig.one(&format!("select count(*) from djmdCue where ContentID='{id}'")), "0");
        assert_eq!(rig.one(&format!("select AnalysisDataPath from djmdContent where ID='{id}'")), "");
    }
    let row = rig.rows("select AnalysisDataPath, Analysed, ContentLink, AnalysisUpdated, CueUpdated, BPM, KeyID from djmdContent where ID='101'").remove(0);
    assert_eq!(row.vals.iter().map(Val::text).collect::<Vec<_>>(), [rel("101"), "105".into(), "787982".into(), "1".into(), "1".into(), "12800".into(), "7".into()]);
    let files = rig.rows("select Path, Hash, Size, rb_local_path, ID from contentFile where ContentID='101' order by Path");
    assert_eq!(files.len(), 3);
    for file in files {
        let data = fs::read(rig.share(&file.vals[0].text())).unwrap();
        assert_eq!((file.vals[1].text(), file.vals[2].int()), (hash::md5(&data), data.len() as i64));
        assert!(file.vals[3].text().ends_with(&file.vals[0].text()));
        assert_eq!(anlz::named(&data, "/x/a").unwrap().old.unwrap(), "?/a");
    }
    assert_eq!(anlz::beats(&fs::read(rig.share(&rel("101"))).unwrap()).unwrap(), grid(140, 380));
    assert!(!anlz::has(&fs::read(rig.share(&rel("101").replace("DAT", "EXT"))).unwrap(), b"PQT2").unwrap());
    let song = rig.read("data")["tracks"].as_array().unwrap().iter().find(|t| t["id"] == "101").unwrap().clone();
    assert_eq!((song["first"].as_f64(), song["protected"].as_bool(), song.get("gridless")), (Some(0.14), Some(false), None));
    let names = rig.files();
    rig.back();
    assert_eq!(rig.state().0, was.0);
    assert!(names.len() > was.1.len());
}

#[test]
fn missing_and_damaged_analysis_files_are_made_again() {
    let rig = Rig::new();
    for id in ["101", "102", "103"] {
        rig.song(id, "aiff");
    }
    let kept = fs::read(rig.share(&rel("101").replace("DAT", "EXT"))).unwrap();
    fs::remove_file(rig.share(&rel("101"))).unwrap();
    fs::write(rig.share(&rel("102")), b"damaged").unwrap();
    rig.run("update djmdContent set AnalysisDataPath='/../../outside/ANLZ0000.DAT' where ID='103'");
    let mut plan: Vec<Value> = ["101", "102", "103"].iter().map(|id| rig.track(id, gridded(json!({})))).collect();
    for (track, id) in plan.iter_mut().zip(["101", "102", "103"]) {
        track["made"] = rig.made(id, 900).into();
    }
    let done = rig.sent(json!({"tracks": plan}));
    assert_eq!((done.number("tracks"), done.list("skipped").len()), (Some(3), 0), "{done}");
    for id in ["101", "102", "103"] {
        assert_eq!(rig.one(&format!("select AnalysisDataPath from djmdContent where ID='{id}'")), rel(id));
        assert_eq!(anlz::beats(&fs::read(rig.share(&rel(id))).unwrap()).unwrap(), grid(140, 380));
        assert_eq!(rig.one(&format!("select count(*) from contentFile where ContentID='{id}'")), "3");
    }
    let now = fs::read(rig.share(&rel("101").replace("DAT", "EXT"))).unwrap();
    assert_eq!(anlz::others(&now, true).unwrap(), anlz::others(&kept, true).unwrap());
    assert!(!rig.root.join("outside").exists());
}

#[test]
fn hot_cues_after_h_stay_in_every_place() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    let path = rel("101");
    fs::write(rig.share(&path), dat("?/a", &grid(100, 400), &[1, 9, 0, 12])).unwrap();
    fs::write(rig.share(&path.replace("DAT", "EXT")), ext("?/a", &[2, 10])).unwrap();
    rig.cue("101", "901", 1, 500, &[("Comment", "Old name".into())]);
    rig.cue("101", "902", 10, 700, &[("Comment", "Hot cue I".into()), ("ColorTableIndex", 22.into())]);
    rig.cue("101", "903", 17, 800, &[("OutMsec", 1600.into()), ("ActiveLoop", 1.into())]);
    let later = |rig: &Rig| rig.rows("select * from djmdCue where Kind>9 order by ID").iter().map(|r| r.vals.iter().map(Val::text).collect::<Vec<_>>()).collect::<Vec<_>>();
    let was = later(&rig);
    let song = rig.read("data")["tracks"][0].clone();
    assert_eq!((song["protected"].clone(), song.list("rawCues").iter().map(|cue| cue["kind"].as_i64().unwrap()).collect::<Vec<_>>()), (json!(true), vec![1, 10, 17]));
    let plan = json!({"cues": {"from": [null, null], "now": [["B", 140, 1], ["M", 140, 0]], "was": [["A", 500]], "names": ["", ""]}});
    let done = rig.sent(json!({"tracks": [rig.track("101", plan)]}));
    assert_eq!((done.number("tracks"), done.list("skipped").len()), (Some(1), 0), "{done}");
    assert_eq!(later(&rig), was);
    assert_eq!(rig.one("select group_concat(Kind) from (select Kind from djmdCue order by InMsec, Kind)"), "0,2,10,17");
    let copy: Value = serde_json::from_str(&rig.one("select Cues from contentCue where ContentID='101'")).unwrap();
    assert_eq!(copy.as_array().unwrap().iter().map(|cue| cue["Kind"].as_i64().unwrap()).collect::<Vec<_>>(), [2, 0, 10, 17]);
    assert_eq!(copy[2]["Comment"], "Hot cue I");
    let count = |path: &str, tag: &[u8]| fs::read(rig.share(path)).unwrap().windows(4).filter(|part| *part == tag).count();
    assert_eq!((count(&path, b"PCPT"), count(&path.replace("DAT", "EXT"), b"PCP2")), (2, 1));
}

#[test]
fn covers_tags_and_sets_leave_out_what_no_longer_fits() {
    let rig = Rig::new();
    for id in ["101", "102", "103"] {
        rig.song(id, "aiff");
    }
    rig.run("insert into djmdMyTag (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values ('1', 1, 'Genre', 1, 'root', 0), ('20', 1, 'Late', 0, '1', 0)");
    let covers = rig.root.join("covers");
    fs::create_dir_all(&covers).unwrap();
    for name in ["new.jpg", "new_m.jpg", "new_s.jpg"] {
        fs::write(covers.join(name), b"\xff\xd8\xff picture").unwrap();
    }
    let cover = |id: &str, own: String, name: &str| json!({"id": id, "uuid": own, "cover": name, "image": ""});
    let done = rig.sent(json!({
        "covers": {"version": 1, "folder": covers.to_string_lossy(), "songs": [cover("101", uuid("101"), "new.jpg"), cover("102", uuid("999"), "new.jpg"), cover("103", uuid("103"), "gone.jpg")]},
        "tags": {"version": 1, "create": [], "rename": [], "move": [], "delete": [], "orders": [], "on": [["20", "101"], ["20", "102"]], "off": [], "songs": {"101": uuid("101"), "102": uuid("999")}},
    }));
    assert_eq!(why(&done, "101"), vec![]);
    assert_eq!(why(&done, "102"), vec![("Rekordbox no longer has this track.", "[\"cover\"]".into()), ("Rekordbox no longer has this track.", "[\"tags\"]".into())]);
    assert_eq!(why(&done, "103"), vec![("The cover file is missing. Choose the cover again.", "[\"cover\"]".into())]);
    assert_eq!(rig.one("select group_concat(ContentID) from djmdSongMyTag"), "101");
    assert_eq!(rig.rows("select ID from djmdContent where ImagePath<>''").len(), 1);
}

#[test]
fn new_songs_that_cannot_be_added_are_left_out_everywhere() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    rig.run("insert into djmdPlaylist (ID, Seq, Name, Attribute, ParentID, UUID, rb_local_deleted) values ('500', 1, 'List', 0, 'root', 'list-uuid', 0)");
    let song = |id: &str, path: &str, anlz: String| json!({"song": {"id": id, "uuid": uuid(id), "path": path, "title": format!("Song {id}"), "artist": "", "album": "", "genre": "", "label": "", "key": "", "released": "", "comment": "", "anlz": anlz, "bpm": 128.0, "duration": 200.0, "rating": 0, "color": 0}, "facts": {"a": "2026-05-04"}, "extra": null, "cover": null});
    let file = |name: &str| {
        let path = rig.root.join("music").join(name);
        fs::write(&path, name).unwrap();
        path.to_string_lossy().into_owned()
    };
    let songs = [
        song("201", &file("good.mp3"), rig.made("201", 100)), song("202", "/nowhere/gone.mp3", String::new()), song("203", &file("words.txt"), String::new()),
        song("204", &file("bare.mp3"), "/nowhere/ANLZ0000.DAT".into()), song("205", &rig.music("101", "aiff"), String::new()),
    ];
    let ids = ["201", "202", "203", "204", "205"];
    let done = rig.sent(json!({
        "added": {"version": 1, "songs": songs, "lists": [{"id": "500", "was": [], "now": ids}]},
        "sets": [{"count": false, "set": {"at": 1777900000, "name": "One", "mark": "a", "plays": [["201", 1777900000], ["101", 1777900300]]}}, {"count": false, "set": {"at": 1777990000, "name": "Two", "mark": "b", "plays": [["202", 1777990000]]}}],
    }));
    assert_eq!((done.number("tracks"), done.number("lists"), done.number("sets")), (Some(1), Some(1), Some(1)), "{done}");
    let own = done["ids"]["201"].as_str().unwrap_or("201").to_string();
    assert_eq!(rig.one("select group_concat(ContentID) from djmdSongPlaylist where PlaylistID='500'"), own);
    let reasons: Vec<&str> = done.list("skipped").iter().map(|row| row.text("reason")).collect();
    assert_eq!(reasons, ["The audio file is missing.", "Rekordbox cannot play this kind of file.", "The analysis is gone. Analyze the track again.", "Rekordbox already has this track.", "One of its tracks could not be added."]);
    assert_eq!(done["made"][0]["mark"], "a");
}

#[test]
fn a_strange_row_never_keeps_the_library_from_opening() {
    let rig = Rig::new();
    for id in ["101", "102", "103", "104", "105"] {
        rig.song(id, "aiff");
    }
    rig.run("update djmdContent set Title=null, UUID=null, Length=null, BPM=null, Rating=null, created_at=null, updated_at=null where ID='101'");
    rig.run("update djmdContent set Title=cast(x'ff41' as text), Length='long', BPM='fast', Rating='many', ColorID='blue', TrackNo='1/12', DiscNo=x'00', ReleaseYear='?', FileSize=1.5, Commnt=5, ReleaseDate=x'ff' where ID='102'");
    rig.run("update djmdContent set Length=9e999, BPM=9e999, ColorID=99999999999, TrackNo=-9e999, Title=7, StockDate=12 where ID='103'");
    rig.run("insert into djmdContent (ID, FolderPath, Title, rb_local_deleted) values (null, '/x/none.aiff', 'No ID', 0), ('106', null, 'No file', 0)");
    rig.cue("104", "900", 1, 500, &[("Kind", Val::Null)]);
    rig.cue("104", "901", 0, 600, &[("InMsec", Val::Null), ("Color", "x".into())]);
    rig.cue("104", "902", 0, 700, &[("InMsec", "soon".into()), ("Comment", Val::Blob(vec![255, 0]))]);
    rig.cue("105", "903", 10, 700, &[]);
    rig.run("insert into djmdPlaylist (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values ('500', null, null, null, null, 0), ('501', 'x', x'ff', 'y', 'gone', 0), (null, 1, 'No ID', 0, 'root', 0)");
    rig.run("insert into djmdSongPlaylist (ID, PlaylistID, ContentID, TrackNo, rb_local_deleted) values ('1', '500', '101', null, 0), ('2', '500', null, 2, 0), ('3', null, '101', 3, 0)");
    rig.run("insert into djmdMyTag (ID, Seq, Name, Attribute, ParentID, rb_local_deleted) values ('-5', null, null, 1, 'root', 0), ('x', 1, 'Odd', 1, 'root', 0), ('99999999999999', 1, 'Big', 0, 'x', 0), ('30', null, null, null, '-5', 0)");
    rig.run("insert into djmdSongMyTag (ID, MyTagID, ContentID, rb_local_deleted) values ('1', 'x', '101', 0), ('2', '-5', '101', 0), ('3', null, '101', 0), ('4', '30', null, 0)");
    rig.run("insert into djmdColor (ID, Commnt) values ('x', null), ('-1', 'Odd')");
    rig.run("insert into djmdHistory (ID, Name, DateCreated, rb_local_deleted) values ('700', null, null, 0); insert into djmdSongHistory (ID, HistoryID, ContentID, TrackNo, rb_local_deleted) values ('1', '700', '101', null, 0), ('2', '700', null, 1, 0)");
    let was = rig.state();
    let all = rig.read("data");
    let tracks = all.list("tracks");
    assert_eq!(tracks.len(), 5);
    for song in tracks {
        for key in ["id", "uuid", "title", "artist", "album", "genre", "key", "path", "anlz", "released", "comment", "label", "stamp"] {
            assert!(song[key].is_string(), "{key} {song}");
        }
        for key in ["duration", "bpm", "first"] {
            assert!(song[key].as_f64().is_some_and(f64::is_finite), "{key} {song}");
        }
        assert!(song["rating"].is_i64() && song["color"].is_i64() && song["protected"].is_boolean());
    }
    let song = |id: &str| tracks.iter().find(|song| song["id"] == id).unwrap();
    assert_eq!((song("101")["title"].as_str(), song("101")["uuid"].as_str(), song("101")["untitled"].as_bool()), (Some("song 101"), Some(""), Some(true)));
    assert_eq!((song("102")["title"].as_str(), song("102")["comment"].as_str(), song("103")["title"].as_str()), (Some("\u{fffd}A"), Some("5"), Some("7")));
    assert_eq!(song("104").list("rawCues").iter().map(|cue| cue["kind"].as_i64().unwrap()).collect::<Vec<_>>(), [-1, -1, -1]);
    assert_eq!(song("105").list("rawCues")[0]["kind"], 10);
    for facts in all["facts"].as_object().unwrap().values() {
        assert!("pndbrtsev".chars().all(|key| facts.get(key.to_string()).is_none_or(Value::is_i64)), "{facts}");
    }
    assert!(all.list("lists").iter().all(|list| list["name"].is_string() && list["order"].is_i64() && list["kind"].is_i64()));
    for name in ["sets.json", "smart.json", "history.json", "tags.json", "device.json"] {
        assert!(serde_json::from_slice::<Value>(&fs::read(rig.root.join("data").join(name)).unwrap()).is_ok(), "{name}");
    }
    let tags: Value = serde_json::from_slice(&fs::read(rig.root.join("data/tags.json")).unwrap()).unwrap();
    assert!(tags.list("groups").iter().chain(tags.list("tags")).all(|tag| tag[0].as_u64().is_some_and(|id| id <= u64::from(u32::MAX))), "{tags}");
    assert_eq!(rig.state(), was);
}

#[test]
fn strange_cue_rows_stay_as_they_are() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    rig.cue("101", "900", 1, 500, &[]);
    rig.cue("101", "901", 1, 600, &[("Kind", Val::Null)]);
    rig.cue("101", "902", 0, 700, &[("InMsec", Val::Null)]);
    let odd = |rig: &Rig| rig.rows("select * from djmdCue where Kind is null or InMsec is null order by ID").iter().map(|r| r.vals.iter().map(Val::text).collect::<Vec<_>>()).collect::<Vec<_>>();
    let was = odd(&rig);
    let done = rig.sent(json!({"tracks": [rig.track("101", json!({"cues": {"from": [null], "now": [["B", 900, 1]], "was": [["A", 500]]}}))]}));
    assert_eq!((done.number("tracks"), done.list("skipped").len()), (Some(1), 0), "{done}");
    assert_eq!(odd(&rig), was);
    assert_eq!(rig.one("select rb_cue_count from contentCue where ContentID='101'"), "3");
}

#[test]
fn a_locked_grid_and_a_missing_grid_are_known_beforehand() {
    let rig = Rig::new();
    rig.song("101", "aiff");
    rig.bare("102", "aiff");
    rig.song("103", "aiff");
    rig.run("update djmdContent set Analysed=233 where ID='101'");
    rig.cue("102", "900", 1, 500, &[]);
    let all = rig.read("data");
    let song = |id: &str| all.list("tracks").iter().find(|song| song["id"] == id).unwrap().clone();
    assert_eq!((song("101").get("gridLocked"), song("101").get("gridless")), (Some(&json!(true)), None));
    assert_eq!((song("102").get("gridLocked"), song("102").get("gridless"), song("102").list("rawCues").len()), (None, Some(&json!(true)), 1));
    assert_eq!((song("103").get("gridLocked"), song("103").get("gridless")), (None, None));
}

fn outputs(rig: &Rig, folder: &str) -> Vec<(String, String)> {
    ["catalog.json", "sets.json", "smart.json", "tags.json", "device.json"].iter().map(|name| (name.to_string(), hash::sha256_file(&rig.root.join(folder).join(name)).unwrap())).collect()
}

#[test]
fn kept_grids_give_the_same_library_as_a_full_read() {
    let rig = Rig::new();
    let ids: Vec<String> = (0..150).map(|n| (100 + n).to_string()).collect();
    for id in &ids {
        rig.song(id, "aiff");
    }
    let old = |path: &std::path::Path| fs::File::options().write(true).open(path).unwrap().set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000)).unwrap();
    let check = |round: usize| {
        rig.read("kept");
        rig.read(&format!("full{round}"));
        assert_eq!(outputs(&rig, "kept"), outputs(&rig, &format!("full{round}")), "round {round}");
    };
    check(0);
    std::thread::sleep(std::time::Duration::from_millis(3500));
    check(1);
    let kept = rig.root.join("kept/.grids");
    let size = |path: &std::path::Path| fs::metadata(path).unwrap().len();
    assert_eq!(size(&kept), 8 + 16 + 150 * 49);
    let path = rig.share(&rel(&ids[3]));
    let was = fs::metadata(&path).unwrap().modified().unwrap();
    let data = dat("?/a", &grid(333, 400), &[]);
    assert_eq!(data.len() as u64, size(&path));
    fs::write(&path, data).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(was).unwrap();
    fs::remove_file(rig.share(&rel(&ids[4]))).unwrap();
    fs::write(rig.share(&rel(&ids[5])), b"PMAI damaged").unwrap();
    old(&rig.share(&rel(&ids[5])));
    rig.song("900", "aiff");
    check(2);
    let song = serde_json::from_slice::<Value>(&fs::read(rig.root.join("kept/catalog.json")).unwrap()).unwrap().list("tracks").iter().find(|song| song["id"] == ids[3].as_str()).unwrap().clone();
    assert_eq!(song["first"], 0.333);
    let mut data = fs::read(&kept).unwrap();
    data[60] ^= 1;
    fs::write(&kept, data).unwrap();
    check(3);
    fs::write(&kept, b"NUGRID1\n").unwrap();
    check(4);
    fs::remove_file(&kept).unwrap();
    check(5);
}

#[test]
#[ignore]
fn leaves_a_library_for_the_app() {
    let Some(room) = std::env::var_os("NU_ROOM") else { return };
    let rig = Rig::at(crate::place::real(std::path::Path::new(&room)));
    for id in ["101", "102", "103", "106", "107", "108"] {
        rig.song(id, "wav");
        rig.cue(id, &format!("{id}1"), 1, 975, &[]);
        rig.cue(id, &format!("{id}2"), 0, 975, &[]);
    }
    for id in ["104", "105", "109"] {
        rig.bare(id, "wav");
        rig.run(&format!("update djmdContent set BPM=0 where ID='{id}'"));
    }
    fs::remove_file(rig.music("105", "wav")).unwrap();
    rig.run("update djmdContent set KeyID='7' where ID in ('101','102','103','106')");
    rig.run("update djmdContent set Analysed=Analysed|128 where ID='102'");
    rig.run(&format!("update djmdContent set AnalysisDataPath='{}' where ID='107'", rel("106")));
    rig.run("update djmdContent set Title=null, Length=null, Rating='odd', ReleaseDate='soon', Commnt=x'ff' where ID='109'");
    rig.run("update djmdCue set Comment='Drop' where ID='1031'");
    rig.cue("103", "1033", 2, 7975, &[("OutMsec", 11725.into()), ("BeatLoopSize", 524289.into())]);
    rig.cue("103", "1034", 10, 15975, &[("Comment", "Late".into()), ("ColorTableIndex", 22.into())]);
    std::mem::forget(rig);
}
