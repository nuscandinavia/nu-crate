use crate::added::folder;
use crate::anlz;
use crate::area::Area;
use crate::book::{Book, AGAIN};
use crate::covers;
use crate::cues;
use crate::db::{Row, Val};
use crate::hash;
use crate::py::{self, Ask};
use crate::removals::{even, seen, Seen};
use crate::say::say;
use crate::trouble::{failed, need, refused, Res, Trouble};
use crate::xml::{self, naive_millis};
use serde_json::{Map, Value};

const TAGS: [&str; 18] = [
    "title", "artist", "genre", "key", "released", "comment", "label", "remixer", "originalArtist", "composer", "lyricist", "subtitle", "isrc", "year", "track", "disc", "album", "albumArtist",
];
const FURTHER: [(&str, &str, Option<&str>); 10] = [
    ("label", "LabelID", Some("djmdLabel")), ("remixer", "RemixerID", Some("djmdArtist")), ("originalArtist", "OrgArtistID", Some("djmdArtist")), ("composer", "ComposerID", Some("djmdArtist")),
    ("lyricist", "Lyricist", None), ("subtitle", "Subtitle", None), ("isrc", "ISRC", None), ("year", "ReleaseYear", None), ("track", "TrackNo", None), ("disc", "DiscNo", None),
];

const LOCKED: &str = "The beatgrid is locked in Rekordbox.";
const NEWER: &str = "Rekordbox has newer values for this track.";
pub const GONE: &str = "Rekordbox no longer has this track.";
pub const TWICE: &str = "Another track uses the same analysis files.";
const UNREAD: &str = "The audio file cannot be read.";
const GRID: [&str; 3] = ["beats", "bpm", "cues"];
const PARTS: [&str; 3] = ["DAT", "EXT", "2EX"];
const ANALYZED: i64 = 105;
const LINKED: i64 = 787_982;

pub struct Cut {
    pub at: usize,
    pub rest: Option<Value>,
    pub groups: Value,
    pub reason: String,
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Totals {
    pub tracks: i64,
    pub lists: i64,
    pub files: i64,
    pub steps: i64,
}

pub fn size(path: &str, old: &Val) -> Val {
    std::fs::metadata(path).map(|m| Val::Int(m.len() as i64)).unwrap_or_else(|_| old.clone())
}

fn alike(a: &Value, b: &Value) -> bool {
    match (py::number(a), py::number(b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

fn due(now: &Value, pair: &Value) -> Res<bool> {
    let (Some(old), Some(new)) = (pair.get(0), pair.get(1)) else { return failed("The plan has a value that cannot be read.") };
    if alike(now, new) {
        return Ok(false);
    }
    if !alike(now, old) {
        return refused(AGAIN);
    }
    Ok(true)
}

fn or_empty(v: &Val, want: &Value) -> Value {
    if v.truthy() {
        v.json()
    } else if want.is_string() {
        "".into()
    } else if want.is_number() {
        0.into()
    } else {
        Value::Null
    }
}

pub struct Fresh {
    pub rel: String,
    pub data: Vec<u8>,
}

pub fn extended(rel: &str) -> String {
    match (rel.rfind('.'), rel.rfind('/')) {
        (Some(dot), slash) if slash.is_none_or(|s| dot > s + 1) => format!("{}.EXT", &rel[..dot]),
        _ => format!("{rel}.EXT"),
    }
}

fn grid(write: &Value) -> Res<Option<Vec<(u16, u16, u32)>>> {
    let Some(beats) = write.get("beats") else { return Ok(None) };
    let odd = || Trouble::Failed("The plan has a beat grid that cannot be read.".into());
    let bpm = write.get("bpm").and_then(|b| b.get(1)).and_then(py::int).and_then(|b| u16::try_from(b).ok()).ok_or_else(odd)?;
    let beat = |b: &Value| match b.as_array()?.as_slice() {
        [n, ms] => Some((u16::try_from(py::int(n)?).ok()?, bpm, u32::try_from(py::int(ms)?).ok()?)),
        _ => None,
    };
    if beats.as_array().is_none_or(Vec::is_empty) {
        return Err(odd());
    }
    beats.as_array().into_iter().flatten().map(|b| beat(b).ok_or_else(odd)).collect::<Res<Vec<_>>>().map(Some)
}

fn renewed(book: &mut Book, place: &str, write: &Value) -> Res<Vec<Fresh>> {
    let (beats, mut out) = (grid(write)?, vec![]);
    let dat = place.trim_start_matches('/');
    if dat.is_empty() && beats.is_some() {
        return refused(UNREAD);
    }
    if dat.is_empty() || beats.is_none() && write.get("cues").is_none() {
        return Ok(out);
    }
    for (first, rel) in [(true, format!("share/{dat}")), (false, format!("share/{}", extended(dat)))] {
        let Some(old) = opened(book, &rel)? else {
            if first && beats.is_some() {
                return failed("The beat grid file is missing.");
            }
            continue;
        };
        let mut new = old.clone();
        if let Some(beats) = &beats {
            if first {
                new = anlz::with_grid(&new, beats)?;
            } else if anlz::has(&new, b"PQT2")? {
                new = anlz::without(&new, b"PQT2")?;
            }
        }
        if write.get("cues").is_some() {
            new = anlz::emptied(&new)?;
        }
        if new == old {
            continue;
        }
        need(anlz::others(&new, beats.is_some())? == anlz::others(&old, beats.is_some())?, "Another part of an analysis file changed.")?;
        need(write.get("cues").is_none() || anlz::bare(&new)?, "Old cues were left behind.")?;
        need(beats.is_none() || !anlz::has(&new, b"PQT2")?, "An old grid was left behind.")?;
        need(!first || beats.as_ref().is_none_or(|b| anlz::beats(&new).is_ok_and(|n| n == *b)), "The beat grid was not written.")?;
        out.push(Fresh { rel, data: new });
    }
    Ok(out)
}

fn stem(path: &str) -> String {
    let path = py::nfc(path.trim_start_matches('/')).to_lowercase();
    match path.rsplit_once('.') {
        Some((stem, end)) if !end.contains('/') => stem.into(),
        _ => path,
    }
}

fn opened(book: &mut Book, rel: &str) -> Res<Option<Vec<u8>>> {
    book.area.read(rel).map_err(|why| if book.area.base().is_dir() { Trouble::Failed(why.why()) } else { why })
}

fn learned(book: &mut Book) -> Res<()> {
    if book.shared.is_none() {
        let paths = book.rows("select AnalysisDataPath from djmdContent where not rb_local_deleted and AnalysisDataPath<>''", &[])?;
        let mut seen = std::collections::HashSet::new();
        book.shared = Some(paths.into_iter().map(|r| stem(&r.vals[0].text())).filter(|p| !seen.insert(p.clone())).collect());
    }
    Ok(())
}

fn twice(book: &mut Book, rel: &str) -> Res<bool> {
    learned(book)?;
    Ok(book.shared.as_ref().is_some_and(|paths| paths.contains(&stem(rel.strip_prefix("share/").unwrap_or(rel)))))
}

fn founded(book: &mut Book, c: &Row, made: &str) -> Res<Vec<String>> {
    let (id, own, planned) = (c.id(), c.text("UUID"), c.text("AnalysisDataPath"));
    let rel = |path: &str| format!("share/{}", path.trim_start_matches('/'));
    if own.is_empty() {
        return refused(cues::NAMELESS);
    }
    let inside = Area::place(&book.area.root, book.area.base(), &rel(&planned)).is_some_and(|path| crate::place::real(&path).starts_with(crate::place::real(book.area.base())));
    let stays = planned.to_uppercase().ends_with(".DAT") && inside && !twice(book, &planned)?;
    if !stays && (own.len() < 4 || !own.is_ascii() || own.contains(['/', '.'])) {
        return refused(cues::NAMELESS);
    }
    let dat = if stays { planned } else { format!("{}/ANLZ0000.DAT", folder("USBANLZ", &own)) };
    if !stays && book.row("select 1 from djmdContent where AnalysisDataPath=? and ID<>? and not rb_local_deleted", &[&dat, &id])?.is_some() {
        return refused(TWICE);
    }
    let from = std::path::Path::new(made);
    let (root, mut files) = (covers::base(book)?, vec![]);
    for part in PARTS {
        let first = part == PARTS[0];
        let path = if first { dat.clone() } else { format!("{}{part}", &dat[..dat.len() - 3]) };
        let sound = |data: &Vec<u8>| if first { anlz::gridded(data) } else { anlz::parts(data).is_ok() };
        if stays && opened(book, &rel(&path)).is_ok_and(|old| old.is_some_and(|old| sound(&old))) {
            continue;
        }
        let Some(data) = std::fs::read(from.with_extension(part)).ok().filter(sound) else { return refused(UNREAD) };
        match book.row("select ID from contentFile where ContentID=? and Path=? limit 1", &[&id, &path])? {
            Some(row) => {
                book.step("contentFile", &row.vals[0].text(), vec![("Hash", hash::md5(&data).into()), ("Size", Val::Int(data.len() as i64)), ("rb_local_deleted", Val::Int(0))])?;
            }
            None => {
                let uuid = book.dice.uuid();
                covers::file(book, &root, &id, &own, &path, &data, uuid, None)?;
            }
        }
        book.area.lay(&rel(&path), data)?;
        files.push(rel(&path));
    }
    let link = c.int("ContentLink");
    let link = if link == 0 { LINKED } else { link | LINKED & 0xff };
    book.set("djmdContent", &id, vec![("AnalysisDataPath", dat.as_str().into()), ("Analysed", Val::Int(c.int("Analysed") | ANALYZED)), ("ContentLink", Val::Int(link))])?;
    Ok(files)
}

pub fn filed(book: &mut Book, content: &str, written: Vec<Fresh>) -> Res<()> {
    for file in &written {
        if twice(book, &file.rel)? {
            return refused(TWICE);
        }
    }
    for Fresh { rel, data } in written {
        let own = rel.strip_prefix("share").unwrap_or(&rel).to_string();
        let row = book.row("select * from contentFile where ContentID=? and Path=? limit 1", &[&content, &own])?;
        if let Some(row) = row {
            book.step("contentFile", &row.id(), vec![("Hash", hash::md5(&data).into()), ("Size", Val::Int(data.len() as i64))])?;
        }
        book.area.stage(&rel, data)?;
    }
    let turns = book.get("djmdContent", content)?.map(|c| c.at("AnalysisUpdated").whole().unwrap_or(0)).unwrap_or(0) + 1;
    book.set("djmdContent", content, vec![("AnalysisUpdated", turns.to_string().into())])?;
    Ok(())
}

pub fn named(book: &mut Book, table: &str, name: &str) -> Res<Val> {
    if name.is_empty() {
        return Ok(Val::Null);
    }
    let label = if table == "djmdKey" { "ScaleName" } else { "Name" };
    if let Some(row) = book.row(&format!("select ID from {table} where {label}=? and rb_local_deleted=0 order by ID limit 1"), &[&name])? {
        return Ok(row.vals[0].clone());
    }
    let id = book.unused(table, true)?;
    let uuid = book.dice.uuid();
    book.add(table, vec![("ID", id.as_str().into()), (label, name.into()), ("UUID", uuid.into())])?;
    Ok(id.into())
}

fn name(book: &Book, table: &str, id: &Val) -> Res<String> {
    if !id.truthy() {
        return Ok(String::new());
    }
    let label = if table == "djmdKey" { "ScaleName" } else { "Name" };
    Ok(book.row(&format!("select {label} from {table} where ID=?"), &[&id.text()])?.map(|r| r.vals[0].text()).unwrap_or_default())
}

fn wanted(pair: &Value) -> &str {
    pair.get(1).and_then(Value::as_str).unwrap_or("")
}

pub struct Writer<'p> {
    pub plan: &'p Value,
}

fn rest(track: &Value) -> Option<Value> {
    let write = track["write"].as_object()?;
    let left: Map<String, Value> = write.iter().filter(|(key, _)| !GRID.contains(&key.as_str())).map(|(key, pair)| (key.clone(), pair.clone())).collect();
    (left.len() < write.len() && !left.is_empty()).then(|| {
        let mut track = track.clone();
        track["write"] = left.into();
        track["groups"] = track.list("groups").iter().filter(|group| *group != "cues").cloned().collect::<Vec<_>>().into();
        track["made"] = Value::Null;
        track
    })
}

pub fn told(why: Trouble) -> String {
    match why.why() {
        why if why == AGAIN => NEWER.into(),
        why => why,
    }
}

impl Writer<'_> {
    fn album(&self, book: &mut Book, c: &Row, write: &Value) -> Res<Option<Val>> {
        let row = if c.on("AlbumID") { book.get("djmdAlbum", &c.text("AlbumID"))? } else { None };
        let own = row.as_ref().map(|r| r.text("Name")).unwrap_or_default();
        let by = match &row {
            Some(r) => name(book, "djmdArtist", r.at("AlbumArtistID"))?,
            None => String::new(),
        };
        let choose = |key: &str, now: &String| -> Res<String> {
            match write.get(key) {
                Some(pair) if due(&now.as_str().into(), pair)? => Ok(wanted(pair).to_string()),
                _ => Ok(now.clone()),
            }
        };
        let (album, artist) = (choose("album", &own)?, choose("albumArtist", &by)?);
        if (&album, &artist) == (&own, &by) {
            return Ok(None);
        }
        if album.is_empty() {
            return if artist.is_empty() { Ok(Some("".into())) } else { refused(AGAIN) };
        }
        let by = named(book, "djmdArtist", &artist)?;
        for known in book.rows("select * from djmdAlbum where Name=? and rb_local_deleted=0 order by ID", &[&album])? {
            if known.text("AlbumArtistID") == by.text() {
                return Ok(Some(known.at("ID").clone()));
            }
        }
        let id = book.unused("djmdAlbum", true)?;
        let uuid = book.dice.uuid();
        book.add("djmdAlbum", vec![("ID", id.as_str().into()), ("Name", album.into()), ("AlbumArtistID", by), ("UUID", uuid.into())])?;
        Ok(Some(id.into()))
    }

    fn fields(&self, book: &mut Book, c: &Row, write: &Value) -> Res<bool> {
        let id = c.id();
        let mut put: Vec<(&'static str, Val)> = vec![];
        let color = c.at("ColorID").whole().unwrap_or(0);
        let now = |key: &str| -> Res<Value> {
            Ok(match key {
                "title" => c.text("Title").into(),
                "artist" => name(book, "djmdArtist", c.at("ArtistID"))?.into(),
                "genre" => name(book, "djmdGenre", c.at("GenreID"))?.into(),
                "key" => name(book, "djmdKey", c.at("KeyID"))?.into(),
                "released" => c.text("ReleaseDate").into(),
                "rating" => c.int("Rating").into(),
                "color" => color.into(),
                "comment" => c.text("Commnt").into(),
                _ => c.int("BPM").into(),
            })
        };
        let mut planned = vec![];
        for key in ["title", "artist", "genre", "key", "released", "rating", "color", "comment", "bpm"] {
            planned.push((key, if write.get(key).is_some() { Some(now(key)?) } else { None }));
        }
        for (key, now) in planned {
            let (Some(now), Some(pair)) = (now, write.get(key)) else { continue };
            if !due(&now, pair)? {
                continue;
            }
            let v = &pair[1];
            put.push(match key {
                "title" => ("Title", Val::of(v)),
                "artist" => ("ArtistID", named(book, "djmdArtist", wanted(pair))?),
                "genre" => ("GenreID", named(book, "djmdGenre", wanted(pair))?),
                "key" => ("KeyID", named(book, "djmdKey", wanted(pair))?),
                "released" => ("ReleaseDate", Val::of(v)),
                "rating" => ("Rating", Val::of(v)),
                "color" => ("ColorID", py::shown(v).into()),
                "comment" => ("Commnt", Val::of(v)),
                _ => ("BPM", Val::of(v)),
            });
        }
        if write.get("album").is_some() || write.get("albumArtist").is_some() {
            if let Some(album) = self.album(book, c, write)? {
                put.push(("AlbumID", album));
            }
        }
        for (key, column, table) in FURTHER {
            let Some(pair) = write.get(key) else { continue };
            let want = pair.get(1).unwrap_or(&Value::Null);
            let now = match table {
                Some(table) => or_empty(&name(book, table, c.at(column))?.into(), want),
                None => or_empty(c.at(column), want),
            };
            if due(&now, pair)? {
                put.push((column, match table {
                    None => Val::of(want),
                    Some(table) => match named(book, table, wanted(pair))? {
                        Val::Null => "".into(),
                        id => id,
                    },
                }));
            }
        }
        let done = !put.is_empty();
        if done {
            book.set("djmdContent", &id, put)?;
        }
        Ok(done)
    }

    fn shelf(&self, book: &mut Book, shelf: &Value) -> Res<bool> {
        let id = shelf.text("list").to_string();
        let row = book.get("djmdPlaylist", &id)?;
        let ids = |v: &Value| -> Vec<String> { v.list("ids").iter().map(py::shown).collect() };
        let (wanted, name) = (ids(shelf), shelf.text("name"));
        let was = shelf.get("was").filter(|w| !w.is_null());
        let before = was.map(ids).unwrap_or_default();
        let (songs, kept): (Vec<Seen>, Vec<Seen>) = seen(book, &id)?.into_iter().partition(|r| r.shown || wanted.contains(&r.song) || before.contains(&r.song));
        let have: Vec<String> = songs.iter().map(|s| s.song.clone()).collect();
        if let Some(row) = row.as_ref().filter(|r| !r.on("rb_local_deleted")) {
            if row.text("Name") == name && have == wanted {
                return Ok(false);
            }
        }
        let own = shelf.text("id").to_lowercase();
        let changed = match (&row, was) {
            (None, None) => false,
            (Some(row), Some(was)) => row.on("rb_local_deleted") || row.text("UUID") != own || row.text("Name") != was.text("name") || have != before,
            _ => true,
        };
        if changed {
            return refused(AGAIN);
        }
        let (parent, kind, millis) = (shelf.text("parent"), shelf.number("kind").unwrap_or(0), naive_millis(book.now));
        match row {
            None => {
                let seq = book.row("select max(coalesce(Seq,0)) from djmdPlaylist where ParentID=? and rb_local_deleted=0", &[&parent])?.map(|r| r.vals[0].int()).unwrap_or(0) + 1;
                book.area.lists()?.add(&id, parent, kind, millis)?;
                book.add("djmdPlaylist", vec![("ID", id.as_str().into()), ("Seq", seq.into()), ("Name", name.into()), ("Attribute", kind.into()), ("ParentID", parent.into()), ("UUID", own.into())])?;
            }
            Some(row) => {
                if !book.area.lists()?.stamp(&id, millis)? {
                    book.area.lists()?.add(&id, &row.text("ParentID"), row.int("Attribute"), millis)?;
                }
                book.step("djmdPlaylist", &id, vec![("Name", name.into())])?;
            }
        }
        if have != wanted {
            for song in &songs {
                book.delete("djmdSongPlaylist", &song.id)?;
            }
            for (n, song) in wanted.iter().enumerate() {
                if book.row("select 1 from djmdContent where ID=? and rb_local_deleted=0", &[song])?.is_none() {
                    return refused(AGAIN);
                }
                let (own, uuid) = (book.dice.uuid(), book.dice.uuid());
                book.add("djmdSongPlaylist", vec![("ID", own.into()), ("UUID", uuid.into()), ("PlaylistID", id.as_str().into()), ("ContentID", song.into()), ("TrackNo", Val::Int(n as i64 + 1))])?;
            }
            for (n, row) in kept.iter().enumerate() {
                book.step("djmdSongPlaylist", &row.id, vec![("TrackNo", Val::Int((wanted.len() + n) as i64 + 1))])?;
            }
        }
        Ok(true)
    }

    fn known(&self, book: &mut Book, track: &Value) -> Res<String> {
        let Some(c) = book.get("djmdContent", track.text("id"))?.filter(|c| !c.on("rb_local_deleted")) else { return refused(GONE) };
        if c.text("UUID") != track.text("uuid") || c.text("FolderPath") != track.text("path") {
            return refused(AGAIN);
        }
        let write = &track["write"];
        let (planned, actual) = (track.text("anlz"), c.text("AnalysisDataPath"));
        if track.some("made").is_some() {
            need(planned.is_empty() == actual.is_empty(), AGAIN)?;
        } else if write.get("cues").is_some() || write.get("beats").is_some() {
            book.area.check_analysis(planned, &actual)?;
        }
        if write.get("beats").is_some() && c.int("Analysed") & crate::snapshot::LOCKED != 0 {
            return refused(LOCKED);
        }
        Ok(c.id())
    }

    fn song(&self, book: &mut Book, track: &Value) -> Res<(bool, i64)> {
        let (id, write) = (track.text("id"), &track["write"]);
        let Some(c) = book.get("djmdContent", id)? else { return refused(AGAIN) };
        let mut touched = self.fields(book, &c, write)?;
        if touched && TAGS.iter().any(|t| write.get(t).is_some()) {
            let length = size(&c.text("FolderPath"), c.at("FileSize"));
            if !length.same(c.at("FileSize")) {
                book.set("djmdContent", id, vec![("FileSize", length)])?;
            }
        }
        let laid = match track.some("made").and_then(Value::as_str).filter(|_| write.get("beats").is_some()) {
            Some(made) => founded(book, &c, made)?,
            None => vec![],
        };
        if let Some(plan) = write.get("cues") {
            let Some(c) = book.get("djmdContent", id)? else { return refused(AGAIN) };
            touched |= cues::write(book, &c, plan)?;
        }
        let place = book.get("djmdContent", id)?.map(|c| c.text("AnalysisDataPath")).unwrap_or_default();
        let fresh = renewed(book, &place, write).map_err(|why| match why {
            Trouble::Failed(why) => Trouble::Refused(format!("The analysis files cannot be used. {why}")),
            why => why,
        })?;
        let count = laid.len() + fresh.iter().filter(|file| !laid.contains(&file.rel)).count();
        if count > 0 {
            filed(book, id, fresh)?;
        }
        if touched || count > 0 {
            book.step("djmdContent", id, vec![])?;
        }
        Ok((touched || count > 0, count as i64))
    }

    pub fn change(&self, book: &mut Book) -> Res<(Totals, Vec<Cut>)> {
        let (start, sift) = (book.usn, !book.area.live);
        let (mut cuts, mut ready): (Vec<Cut>, Vec<(usize, Value)>) = (vec![], vec![]);
        let groups = |track: &Value| track.get("groups").cloned().unwrap_or_else(|| Value::Array(vec![]));
        let drop = |at: usize, track: &Value, why: Trouble| match rest(track) {
            Some(rest) => Cut { at, rest: Some(rest), groups: Value::from(vec!["cues"]), reason: told(why) },
            None => Cut { at, rest: None, groups: groups(track), reason: told(why) },
        };
        let named = |track: &Value, why: Trouble| if why.everywhere() { why } else { Trouble::Refused(format!("“{}”: {}", cues::stem(track.text("path")), told(why))) };
        for (at, track) in self.plan.list("tracks").iter().enumerate() {
            match self.known(book, track) {
                Ok(_) => ready.push((at, track.clone())),
                Err(why) if !sift || why.everywhere() => return Err(named(track, why)),
                Err(why) => {
                    let mut cut = drop(at, track, why);
                    if cut.rest.as_ref().is_some_and(|rest| self.known(book, rest).is_err()) {
                        (cut.rest, cut.groups) = (None, groups(track));
                    }
                    ready.extend(cut.rest.clone().map(|rest| (at, rest)));
                    cuts.push(cut);
                }
            }
        }
        if ready.iter().any(|(_, track)| track["write"].get("beats").is_some() || track["write"].get("cues").is_some()) {
            learned(book)?;
        }
        let (mut done, mut dry) = (Totals::default(), true);
        for shelf in self.plan.list("lists") {
            if self.shelf(book, shelf)? {
                done.lists += 1;
                dry = false;
            }
        }
        let count = ready.len();
        let mut kept = vec![];
        for (n, (at, track)) in ready.into_iter().enumerate() {
            if n % 10 == 0 {
                say("part", vec![("part", py::round3((n + 1) as f64 / (count + 1) as f64).into())]);
            }
            let one = |book: &mut Book, track: &Value| {
                let (touched, files) = self.song(book, track)?;
                if sift {
                    self.held(book, track)?;
                }
                Ok((touched, files))
            };
            let (track, (touched, files)) = if !sift {
                let done = one(book, &track).map_err(|why| named(&track, why))?;
                (track, done)
            } else {
                match book.attempt(|book| one(book, &track)) {
                    Ok(done) => (track, done),
                    Err(why) if why.everywhere() => return Err(why),
                    Err(why) => {
                        let mut cut = drop(at, &track, why);
                        let again = cut.rest.as_ref().and_then(|rest| book.attempt(|book| one(book, rest)).ok());
                        if again.is_none() {
                            (cut.rest, cut.groups) = (None, groups(&track));
                        }
                        let rest = cut.rest.clone();
                        cuts.push(cut);
                        match rest.zip(again) {
                            Some(both) => both,
                            None => continue,
                        }
                    }
                }
            };
            if touched {
                done.files += files;
                done.tracks += 1;
                dry = false;
            }
            kept.push(track);
        }
        if dry {
            return Ok((Totals::default(), cuts));
        }
        book.area.save_lists()?;
        done.steps = book.usn - start;
        self.proven(book, &kept)?;
        Ok((done, cuts))
    }

    fn proven(&self, book: &mut Book, tracks: &[Value]) -> Res<()> {
        for track in tracks {
            self.held(book, track)?;
        }
        self.shelved(book)
    }

    fn held(&self, book: &mut Book, track: &Value) -> Res<()> {
        let Some(c) = book.get("djmdContent", track.text("id"))? else { return failed("A track was replaced.") };
        let empty = Map::new();
        for (key, pair) in track["write"].as_object().unwrap_or(&empty) {
            let album = || -> Res<Option<Row>> { book.get("djmdAlbum", &c.text("AlbumID")) };
            let want = pair.get(1).unwrap_or(&Value::Null);
            let have = match key.as_str() {
                "cues" | "beats" => continue,
                "title" => c.text("Title").into(),
                "artist" => name(book, "djmdArtist", c.at("ArtistID"))?.into(),
                "genre" => name(book, "djmdGenre", c.at("GenreID"))?.into(),
                "key" => name(book, "djmdKey", c.at("KeyID"))?.into(),
                "released" => c.text("ReleaseDate").into(),
                "rating" => c.int("Rating").into(),
                "color" => c.int("ColorID").into(),
                "comment" => c.text("Commnt").into(),
                "bpm" => c.int("BPM").into(),
                "album" => album()?.map(|a| a.text("Name")).unwrap_or_default().into(),
                "albumArtist" => match album()? {
                    Some(a) => name(book, "djmdArtist", a.at("AlbumArtistID"))?.into(),
                    None => "".into(),
                },
                other => match FURTHER.iter().find(|f| f.0 == other) {
                    Some((_, column, Some(table))) => or_empty(&name(book, table, c.at(column))?.into(), want),
                    Some((_, column, None)) => or_empty(c.at(column), want),
                    None => return refused(crate::book::VERSION),
                },
            };
            need(alike(&have, want), &format!("The {key} was not written."))?;
        }
        Ok(())
    }

    fn shelved(&self, book: &mut Book) -> Res<()> {
        for shelf in self.plan.list("lists") {
            let (id, parent) = (shelf.text("list"), shelf.text("parent"));
            let Some(row) = book.get("djmdPlaylist", id)?.filter(|r| !r.on("rb_local_deleted")) else { return failed("A playlist is wrong.") };
            need(row.text("Name") == shelf.text("name") && row.text("ParentID") == parent && Some(row.int("Attribute")) == shelf.number("kind"), "A playlist is wrong.")?;
            let songs = seen(book, id)?;
            let want: Vec<String> = shelf.list("ids").iter().map(py::shown).collect();
            need(even(&songs) && songs.iter().filter(|s| s.shown || want.contains(&s.song)).map(|s| &s.song).eq(&want), "A playlist has other tracks.")?;
            let (tree, mut nodes) = (xml::read(&book.area.tree()?)?, vec![]);
            tree.all("NODE", &mut nodes);
            let (own, home) = (xml::hex(id)?, xml::home(parent)?);
            let found: Vec<_> = nodes.into_iter().filter(|n| n.get("Id") == Some(&own)).collect();
            need(found.len() == 1 && found[0].get("ParentId") == Some(&home) && found[0].get("Attribute") == Some(&row.text("Attribute")), "A playlist is missing in masterPlaylists6.xml.")?;
        }
        Ok(())
    }
}
