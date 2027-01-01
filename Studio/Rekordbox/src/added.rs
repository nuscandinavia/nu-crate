use crate::anlz::last;
use crate::book::{Book, AGAIN};
use crate::covers::{self, pictures};
use crate::db::{self, Val};
use crate::hash;
use crate::py::{self, nfc, round_even, Ask};
use crate::removals::{even, known, seen, words};
use crate::trouble::{failed, need, refused, Res};
use crate::xml::millis;
use rusqlite::Connection;
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub const PARTS: [&str; 3] = [".DAT", ".EXT", ".2EX"];

pub fn kind(path: &str) -> Option<i64> {
    Some(match path.rsplit_once('.')?.1.to_lowercase().as_str() {
        "mp3" => 1,
        "m4a" | "mp4" | "aac" | "alac" => 4,
        "flac" => 5,
        "wav" | "wave" => 11,
        "aif" | "aiff" | "aifc" => 12,
        _ => return None,
    })
}

fn key(path: &str) -> String {
    nfc(path).to_lowercase()
}

pub fn moved(plan: &Value, con: &Connection) -> Res<(Value, Map<String, Value>)> {
    let mut taken: HashMap<String, (String, bool)> = HashMap::new();
    for row in db::rows(con, "select ID, UUID, rb_local_deleted from djmdContent", &[])? {
        taken.insert(row.vals[0].text(), (row.vals[1].text(), row.vals[2].truthy()));
    }
    let songs: Vec<&Value> = plan.get("added").map(|a| a.list("songs")).unwrap_or(&[]).iter().filter_map(|r| r.get("song")).collect();
    let mut used: HashSet<String> = taken.keys().cloned().chain(songs.iter().map(|s| s.text("id").to_string())).collect();
    let mut new = Map::new();
    for song in songs {
        if taken.get(song.text("id")).is_some_and(|(own, gone)| own != song.text("uuid") || *gone) {
            loop {
                let mut raw = [0; 4];
                hash::chance(&mut raw);
                let id = (u32::from_le_bytes(raw) >> 4).to_string();
                if id.len() > 2 && used.insert(id.clone()) {
                    new.insert(song.text("id").into(), id.into());
                    break;
                }
            }
        }
    }
    let mut plan = plan.clone();
    if new.is_empty() {
        return Ok((plan, new));
    }
    let swap = |id: &mut Value| {
        if let Some(next) = id.as_str().and_then(|s| new.get(s)) {
            *id = next.clone();
        }
    };
    for path in ["/added/songs", "/tracks", "/covers/songs", "/removed/songs"] {
        for row in plan.pointer_mut(path).and_then(Value::as_array_mut).into_iter().flatten() {
            swap(if path == "/added/songs" { &mut row["song"]["id"] } else { &mut row["id"] });
        }
    }
    for (path, fields) in [("/lists", &["ids"][..]), ("/added/lists", &["now"]), ("/removed/lists", &["was"]), ("/order/lists", &["was", "now"])] {
        for row in plan.pointer_mut(path).and_then(Value::as_array_mut).into_iter().flatten() {
            for key in fields {
                for id in row.get_mut(*key).and_then(Value::as_array_mut).into_iter().flatten() {
                    swap(id);
                }
            }
        }
    }
    for key in ["/tags/on", "/tags/off"] {
        for pair in plan.pointer_mut(key).and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(id) = pair.get_mut(1) {
                swap(id);
            }
        }
    }
    if let Some(songs) = plan.pointer_mut("/tags/songs").and_then(Value::as_object_mut) {
        for (old, id) in &new {
            if let Some(uuid) = songs.remove(old) {
                songs.insert(py::shown(id), uuid);
            }
        }
    }
    for set in plan.get_mut("sets").and_then(Value::as_array_mut).into_iter().flatten() {
        for play in set.pointer_mut("/set/plays").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(id) = play.get_mut(0) {
                swap(id);
            }
        }
    }
    Ok((plan, new))
}

fn named(book: &mut Book, table: &str, name: Option<&Value>, stamp: &str) -> Res<Val> {
    let name = name.and_then(Value::as_str).unwrap_or("");
    if name.is_empty() {
        return Ok(Val::Null);
    }
    let label = if table == "djmdKey" { "ScaleName" } else { "Name" };
    if let Some(row) = book.row(&format!("select ID from {table} where {label}=? and not rb_local_deleted order by rowid limit 1"), &[&name])? {
        return Ok(row.vals[0].clone());
    }
    let id = book.unused(table, true)?;
    let uuid = book.dice.uuid();
    book.add(table, vec![("ID", id.as_str().into()), ("UUID", uuid.into()), (label, name.into()), ("created_at", stamp.into())])?;
    Ok(id.into())
}

fn album(book: &mut Book, name: &str, artist: Val, stamp: &str) -> Res<Val> {
    if name.is_empty() {
        return Ok(Val::Null);
    }
    let mut found: Vec<(String, Val)> = vec![];
    for row in book.rows("select ID, AlbumArtistID from djmdAlbum where Name=? and not rb_local_deleted order by rowid", &[&name])? {
        if !found.iter().any(|(by, _)| *by == row.vals[1].text()) {
            found.push((row.vals[1].text(), row.vals[0].clone()));
        }
    }
    if let Some((_, id)) = found.iter().find(|(by, _)| *by == artist.text()) {
        return Ok(id.clone());
    }
    if artist.null() && found.len() == 1 {
        return Ok(found[0].1.clone());
    }
    let id = book.unused("djmdAlbum", true)?;
    let uuid = book.dice.uuid();
    book.add("djmdAlbum", vec![("ID", id.as_str().into()), ("UUID", uuid.into()), ("created_at", stamp.into()), ("Name", name.into()), ("AlbumArtistID", artist)])?;
    Ok(id.into())
}

pub fn folder(kind: &str, own: &str) -> String {
    let cut = own.char_indices().nth(3).map(|c| c.0).unwrap_or(own.len());
    format!("/PIONEER/{kind}/{}/{}", &own[..cut], &own[cut..])
}

fn analysis(song: &Value) -> Res<Vec<(String, Vec<u8>)>> {
    let from = Path::new(song.text("anlz")).parent().unwrap_or(Path::new("/"));
    let read = |part: &&str| std::fs::read(from.join(format!("ANLZ0000{part}"))).ok().map(|data| (format!("{}/ANLZ0000{part}", folder("USBANLZ", song.text("uuid"))), data));
    match PARTS.iter().map(read).collect() {
        Some(all) => Ok(all),
        None => refused(format!("The analysis of “{}” is gone. Analyze it again.", song.text("title"))),
    }
}

pub struct New {
    pub songs: Vec<String>,
    pub lists: Vec<String>,
    pub files: i64,
}

fn enter(book: &mut Book, row: &Value, front: &str, device: &(Val, Val), size: (i64, u64), stamp: &str) -> Res<()> {
    let (none, song) = (Value::Null, &row["song"]);
    let (facts, extra) = (row.get("facts").unwrap_or(&none), row.get("extra").unwrap_or(&none));
    let fact = |key: &str, other: Val| facts.get(key).map(Val::of).unwrap_or(other);
    let (id, own, path) = (song.text("id"), song.text("uuid"), song.text("path"));
    let Some(kind) = kind(path) else { return refused(format!("“{}” is a kind of file that Rekordbox cannot play. Leave it out.", last(path))) };
    let artist = named(book, "djmdArtist", song.get("artist"), stamp)?;
    let by = named(book, "djmdArtist", extra.get("albumArtist"), stamp)?;
    let album = album(book, song.text("album"), by, stamp)?;
    let genre = named(book, "djmdGenre", song.get("genre"), stamp)?;
    let label = named(book, "djmdLabel", song.get("label"), stamp)?;
    let key = named(book, "djmdKey", song.get("key"), stamp)?;
    let remixer = named(book, "djmdArtist", facts.get("x"), stamp)?;
    let original = named(book, "djmdArtist", facts.get("o"), stamp)?;
    let composer = named(book, "djmdArtist", facts.get("w"), stamp)?;
    let analyzed = !song.text("anlz").is_empty();
    let Some(added) = facts.get("a").map(Val::of) else { return failed("The plan has a new track without a date.") };
    let whole = |key: &str| Val::Int(song.get(key).and_then(py::number).unwrap_or(0.0) as i64);
    let zero = || Val::Int(0);
    let text = |key: &str| Val::of(song.get(key).unwrap_or(&Value::Null));
    let cols: Vec<(&str, Val)> = vec![
        ("ID", id.into()), ("UUID", own.into()), ("FolderPath", path.into()), ("FileNameL", last(path).into()), ("FileNameS", "".into()), ("Title", text("title")), ("ArtistID", artist), ("AlbumID", album),
        ("GenreID", genre), ("LabelID", label), ("KeyID", key), ("RemixerID", remixer), ("OrgArtistID", original), ("ComposerID", composer),
        ("BPM", Val::Int(round_even(song.get("bpm").and_then(py::number).unwrap_or(0.0) * 100.0))), ("Length", whole("duration")), ("TrackNo", fact("n", zero())), ("DiscNo", fact("d", zero())),
        ("BitRate", fact("b", zero())), ("BitDepth", fact("t", Val::Int(16))), ("SampleRate", fact("r", zero())), ("FileType", kind.into()), ("FileSize", size.0.into()), ("Rating", text("rating")),
        ("ReleaseYear", fact("e", zero())), ("ReleaseDate", text("released")), ("Commnt", text("comment")), ("Subtitle", fact("u", "".into())), ("Lyricist", fact("y", "".into())), ("ISRC", fact("i", "".into())),
        ("StockDate", added.clone()), ("DateCreated", fact("c", added)), ("ColorID", song.get("color").map(py::shown).unwrap_or("0".into()).into()), ("DJPlayCount", zero()), ("ImagePath", front.into()),
        ("AnalysisDataPath", if analyzed { format!("{}/ANLZ0000.DAT", folder("USBANLZ", own)) } else { String::new() }.into()), ("Analysed", Val::Int(if analyzed { 105 } else { 0 })),
        ("ContentLink", Val::Int(if analyzed { 787982 } else { 787968 })), ("MasterDBID", device.1.clone()), ("MasterSongID", id.into()), ("DeviceID", device.0.clone()), ("rb_file_id", size.1.to_string().into()),
        ("ModifiedByRBM", "".into()), ("HotCueAutoLoad", "on".into()), ("DeliveryControl", "on".into()), ("DeliveryComment", "".into()), ("CueUpdated", "1".into()), ("AnalysisUpdated", "1".into()),
        ("TrackInfoUpdated", "0".into()), ("SamplerTrackInfo", zero()), ("SamplerPlayOffset", zero()), ("SamplerGain", Val::Real(0.0)), ("VideoAssociate", "0".into()), ("LyricStatus", zero()), ("ServiceID", zero()),
        ("OrgFolderPath", "".into()), ("Reserved1", "".into()), ("ExtInfo", "null".into()), ("created_at", stamp.into()),
    ];
    book.add("djmdContent", cols)?;
    Ok(())
}

pub fn change(book: &mut Book, plan: &Value) -> Res<New> {
    known(plan)?;
    let folder_ = Path::new(plan.some("folder").and_then(Value::as_str).unwrap_or("/"));
    let device = match book.row("select ID, MasterDBID from djmdDevice limit 1", &[])? {
        Some(row) => (row.vals[0].clone(), row.vals[1].clone()),
        None => return refused("Rekordbox has not set up this library yet. Open Rekordbox once, quit it and try again."),
    };
    let mut here = HashSet::new();
    let mut uuids = HashSet::new();
    for row in book.rows("select FolderPath, UUID, rb_local_deleted from djmdContent", &[])? {
        if !row.vals[2].truthy() {
            here.insert(key(&row.vals[0].text()));
        }
        uuids.insert(row.vals[1].text().to_lowercase());
    }
    let (root, mut songs, mut files, mut lists) = (covers::base(book)?, vec![], HashSet::new(), vec![]);
    for (n, row) in plan.list("songs").iter().enumerate() {
        let Some(song) = row.get("song") else { return failed("The plan has a new track that cannot be read.") };
        let (id, own, path) = (song.text("id"), song.text("uuid"), song.text("path"));
        if own.is_empty() || own.contains('/') || !uuids.insert(own.to_lowercase()) || book.row("select 1 from djmdContent where ID=?", &[&id])?.is_some() || !here.insert(key(path)) {
            return refused(AGAIN);
        }
        let Ok(info) = std::fs::metadata(path) else {
            return refused(format!("The file of “{}” is missing. Leave the added tracks out or find it.", song.text("title")));
        };
        let stamp = book.now.less(n as i64).stored();
        let parts = if song.text("anlz").is_empty() { vec![] } else { analysis(song)? };
        let image = match row.some("cover").and_then(Value::as_str) {
            Some(cover) => pictures(folder_, cover)?,
            None => vec![],
        };
        let front = if image.is_empty() { String::new() } else { format!("{}/artwork.jpg", folder("Artwork", own)) };
        enter(book, row, &front, &device, (info.len() as i64, info.ino()), &stamp)?;
        for (path, data) in &parts {
            let uuid = book.dice.uuid();
            covers::file(book, &root, id, own, path, data, uuid, Some(&stamp))?;
        }
        if let Some((_, data)) = image.first() {
            let uuid = book.dice.uuid();
            covers::file(book, &root, id, own, &front, data, uuid, Some(&stamp))?;
        }
        for (path, data) in parts.into_iter().chain(image.into_iter().map(|(name, data)| (covers::beside(&front, name), data))) {
            book.area.lay(&format!("share{path}"), data)?;
            files.insert(path);
        }
        songs.push(id.to_string());
    }
    for item in plan.list("lists") {
        let id = item.text("id");
        let home = book.get("djmdPlaylist", id)?;
        let live = home.as_ref().is_some_and(|h| !h.on("rb_local_deleted"));
        let rows = seen(book, id)?;
        let have: Vec<String> = rows.iter().filter(|r| r.shown).map(|r| r.song.clone()).collect();
        let now = words(item, "now");
        if live && have == now {
            continue;
        }
        if !live || home.and_then(|h| h.at("Attribute").whole()) != Some(0) || have != words(item, "was") {
            return refused(AGAIN);
        }
        let count = rows.len();
        let (mut left, mut order) = (rows.into_iter().peekable(), vec![]);
        for track in &now {
            while let Some(row) = left.next_if(|r| !r.shown) {
                order.push((Some(row.id), row.song, row.place));
            }
            match left.next_if(|r| r.song == *track) {
                Some(row) => order.push((Some(row.id), row.song, row.place)),
                None => order.push((None, track.clone(), Some(0))),
            }
        }
        for row in left {
            if row.shown {
                return refused(AGAIN);
            }
            order.push((Some(row.id), row.song, row.place));
        }
        let fresh = order.iter().filter(|o| o.0.is_none()).count();
        for (n, (at, track, place)) in order.into_iter().enumerate() {
            let n = n as i64 + 1;
            match at {
                None => {
                    if book.row("select 1 from djmdContent where ID=? and not rb_local_deleted", &[&track])?.is_none() {
                        return refused(AGAIN);
                    }
                    let (own, uuid) = (book.dice.uuid(), book.dice.uuid());
                    book.add("djmdSongPlaylist", vec![("ID", own.into()), ("PlaylistID", id.into()), ("ContentID", track.into()), ("TrackNo", n.into()), ("UUID", uuid.into())])?;
                }
                Some(at) if place != Some(n) => {
                    book.step("djmdSongPlaylist", &at, vec![("TrackNo", n.into())])?;
                }
                _ => {}
            }
        }
        book.step("djmdPlaylist", id, vec![])?;
        let after = seen(book, id)?;
        need(even(&after) && after.len() == count + fresh && after.iter().filter(|r| r.shown).map(|r| &r.song).eq(&now), "A playlist was not written as planned.")?;
        lists.push(id.to_string());
    }
    if !lists.is_empty() && book.area.has_tree()? {
        let at = millis(book.now);
        for id in &lists {
            book.area.lists()?.stamp(id, at)?;
        }
        book.area.save_lists()?;
    }
    Ok(New { songs, lists, files: files.len() as i64 })
}
