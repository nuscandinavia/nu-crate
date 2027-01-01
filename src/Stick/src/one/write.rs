use super::{
    key::{fresh, open, Mode},
    people::Named,
    read::{Rest, PLAIN},
    schema::{self, list},
};
use crate::{
    hand::{create, Room},
    look::ITEMS,
    model::{Cue, Library, Look, Result, Song},
};
use rusqlite::{
    params_from_iter,
    types::{ToSql, ToSqlOutput, Value},
    Connection, Statement,
};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::Path,
};

struct Rows<'a> {
    insert: Statement<'a>,
}

impl<'a> Rows<'a> {
    fn new(db: &'a Connection, table: &str, columns: &str) -> Result<Self> {
        let marks = vec!["?"; columns.split(',').count()].join(",");
        Ok(Self { insert: db.prepare(&format!("INSERT INTO {table}({columns}) VALUES({marks})"))? })
    }

    fn put(&mut self, values: &[&dyn ToSql]) -> Result<()> {
        self.insert.execute(values)?;
        Ok(())
    }

    fn copy(&mut self, values: &[Value]) -> Result<()> {
        self.insert.execute(params_from_iter(values))?;
        Ok(())
    }
}

struct Maybe<T>(T);

impl<T: ToSql + PartialEq + Default> ToSql for Maybe<T> {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        if self.0 == T::default() { Ok(ToSqlOutput::from(rusqlite::types::Null)) } else { self.0.to_sql() }
    }
}

pub fn write(library: &Library, rest: Option<&Rest>, day: &str, salt: Option<[u8; 16]>) -> Result<Vec<u8>> {
    let room = Room::new(&std::env::temp_dir(), "nu-stick-")?;
    let path = room.path().join("exportLibrary.db");
    save(&path, library, rest, day, salt)?;
    Ok(fs::read(&path)?)
}

pub fn save(path: &Path, library: &Library, rest: Option<&Rest>, day: &str, salt: Option<[u8; 16]>) -> Result<()> {
    let salt = match salt {
        Some(salt) => salt,
        None => fresh()?,
    };
    drop(create(path)?);
    let db = open(path, Mode::New(salt))?;
    db.execute_batch("PRAGMA locking_mode=EXCLUSIVE; PRAGMA journal_mode=MEMORY; PRAGMA synchronous=OFF; PRAGMA temp_store=MEMORY; BEGIN IMMEDIATE")?;
    schema::create(&db, rest.is_some_and(|rest| rest.seven.is_some()))?;
    fill(&db, library, rest, day)?;
    db.execute_batch("COMMIT")?;
    db.close().map_err(|(_, error)| error)?;
    Ok(())
}

fn fill(db: &Connection, library: &Library, rest: Option<&Rest>, day: &str) -> Result<()> {
    look(db, &library.look)?;
    let mut covers = Rows::new(db, "image", "image_id,path")?;
    for (id, path) in &library.covers {
        covers.put(&[id, path])?;
    }
    tags(db, library)?;
    let named = Named::new(library, rest);
    names(db, &named)?;
    songs(db, library, &named, rest)?;
    lists(db, library)?;
    cues(db, library, rest)?;
    if let Some(rest) = rest {
        others(db, library, rest)?;
    }
    property(db, library, rest, day)
}

fn look(db: &Connection, look: &Look) -> Result<()> {
    let mut items = Rows::new(db, "menuItem", "menuItem_id,kind,name")?;
    for item in &ITEMS {
        items.put(&[&item.id, &item.kind, &format!("\u{fffa}{}\u{fffb}", item.name)])?;
    }
    let known = |item: u16| crate::look::name(item).is_some();
    let mut menus = Rows::new(db, "category", "category_id,menuItem_id,sequenceNo,isVisible")?;
    for slot in look.menus.iter().filter(|slot| known(slot.item)) {
        menus.put(&[&slot.id, &slot.item, &slot.order, &slot.shown])?;
    }
    let mut sorts = Rows::new(db, "sort", "sort_id,menuItem_id,sequenceNo,isVisible,isSelectedAsSubColumn")?;
    for slot in look.sorts.iter().filter(|slot| known(slot.item)) {
        sorts.put(&[&slot.id, &slot.item, &slot.order, &slot.shown, &(look.column == Some(slot.item))])?;
    }
    let mut colors = Rows::new(db, "color", "color_id,name")?;
    for (id, name) in (1..).zip(&look.colors) {
        colors.put(&[&id, name])?;
    }
    Ok(())
}

fn tags(db: &Connection, library: &Library) -> Result<()> {
    let mut rows = Rows::new(db, "myTag", "myTag_id,sequenceNo,name,attribute,myTag_id_parent")?;
    let mut sorted: Vec<_> = library.tags.iter().collect();
    sorted.sort_by_key(|tag| (tag.order, tag.id));
    let mut next: HashMap<(bool, u32), u32> = HashMap::new();
    for tag in sorted {
        let order = next.entry((tag.group, tag.parent)).or_default();
        rows.put(&[&tag.id, order, &tag.name, &tag.group, &tag.parent])?;
        *order += 1;
    }
    Ok(())
}

fn names(db: &Connection, named: &Named) -> Result<()> {
    let mut artists = Rows::new(db, "artist", "artist_id,name,nameForSearch")?;
    for (id, (name, searched)) in (1_u32..).zip(&named.artists.rows) {
        artists.put(&[&id, name, &searched.then_some(name)])?;
    }
    let mut albums = Rows::new(db, "album", "album_id,name,artist_id")?;
    for (id, album) in (1_u32..).zip(&named.albums) {
        albums.put(&[&id, &album.name, &album.artist])?;
    }
    for (table, names) in [("genre", &named.genres), ("label", &named.labels), ("key", &named.keys)] {
        let mut rows = Rows::new(db, table, &format!("{table}_id,name"))?;
        for (id, (name, _)) in (1_u32..).zip(&names.rows) {
            rows.put(&[&id, name])?;
        }
    }
    Ok(())
}

fn songs(db: &Connection, library: &Library, named: &Named, rest: Option<&Rest>) -> Result<()> {
    let columns = list("content").join(",");
    let mut rows = Rows::new(db, "content", &columns)?;
    let mut marks = Rows::new(db, "myTag_content", "myTag_id,content_id")?;
    let known: HashSet<u32> = library.tags.iter().map(|tag| tag.id).collect();
    let none = Value::Null;
    for (song, refs) in library.songs.iter().zip(&named.songs) {
        let extra = rest.and_then(|rest| rest.extras.get(&song.id));
        let file = song.path.rsplit('/').next().unwrap_or_default();
        let held = extra.map(|extra| &extra.subtitle);
        let subtitle = subtitle(song, held);
        let plain = |at: usize| extra.map_or(&none, |extra| &extra.plain[at]);
        let zero = Value::Integer(0);
        let changed = if *plain(2) == Value::Null { &zero } else { plain(2) };
        rows.put(&[
            &song.id, &song.title, &song.title, &subtitle, &song.tempo, &song.seconds, &song.track, &song.disc, &refs.artist, &refs.roles[0], &refs.roles[1],
            &refs.roles[2], &refs.roles[3], &refs.album, &refs.genre, &refs.label, &refs.key, &song.color, &Maybe(song.cover), &song.comment, &song.rating,
            &song.year, &song.released, &song.created, &song.added, &song.path, &file, &song.size, &song.kind,
            &(if song.converted { 0 } else { song.bitrate }), &song.bits, &song.rate, &song.isrc, &song.plays, &song.loads, plain(0), plain(1), &(song.owner as i64),
            &(song.content as i64), &song.analysis, &0, &Maybe(song.link), changed, plain(3), plain(4), plain(5),
        ])?;
        for tag in song.tags.iter().filter(|tag| known.contains(tag)) {
            marks.put(&[tag, &song.id])?;
        }
    }
    debug_assert_eq!(PLAIN.len(), 6);
    Ok(())
}

fn subtitle(song: &Song, held: Option<&Value>) -> Value {
    let have = match held {
        Some(Value::Text(text)) => text.trim(),
        _ => "",
    };
    if have == song.subtitle.trim() { held.cloned().unwrap_or(Value::Null) } else { Value::Text(song.subtitle.trim().to_owned()) }
}

fn lists(db: &Connection, library: &Library) -> Result<()> {
    let mut rows = Rows::new(db, "playlist", "playlist_id,sequenceNo,name,attribute,playlist_id_parent")?;
    let mut inside = Rows::new(db, "playlist_content", "playlist_id,content_id,sequenceNo")?;
    for list in &library.lists {
        rows.put(&[&list.id, &list.order, &list.name, &list.folder, &list.parent])?;
        for (at, song) in (1..).zip(&list.songs) {
            inside.put(&[&list.id, song, &at])?;
        }
    }
    let mut rows = Rows::new(db, "history", "history_id,sequenceNo,name,attribute,history_id_parent")?;
    let mut inside = Rows::new(db, "history_content", "history_id,content_id,sequenceNo")?;
    for session in &library.sessions {
        rows.put(&[&session.id, &session.order, &session.name, &session.folder, &session.parent])?;
        for (at, song) in (1..).zip(&session.songs) {
            inside.put(&[&session.id, song, &at])?;
        }
    }
    Ok(())
}

fn cues(db: &Connection, library: &Library, rest: Option<&Rest>) -> Result<()> {
    let kept: HashMap<u32, bool> = library.songs.iter().map(|song| (song.id, song.cues.is_none())).collect();
    let (mut taken, mut owned) = (BTreeSet::new(), HashMap::<u32, Vec<i64>>::new());
    if let Some(rest) = rest {
        let mut rows = Rows::new(db, "cue", &list("cue").join(","))?;
        for (song, values) in &rest.cues {
            let (Some(kept), Some(Value::Integer(id))) = (kept.get(song), values.first()) else { continue };
            taken.insert(*id);
            if *kept { rows.copy(values)? } else { owned.entry(*song).or_default().push(*id) }
        }
    }
    let mut rows = Rows::new(db, "cue", "cue_id,content_id,kind,colorTableIndex,cueComment,isActiveLoop,beatLoopNumerator,beatLoopDenominator,inUsec,outUsec,in150FramePerSec,out150FramePerSec")?;
    let (late, first) = library.songs.iter().partition::<Vec<_>, _>(|song| library.late.contains(&song.id));
    for song in first.into_iter().chain(late) {
        for id in owned.remove(&song.id).unwrap_or_default() {
            taken.remove(&id);
        }
        let mut last = taken.last().copied().unwrap_or(0);
        for cue in song.cues.iter().flatten() {
            last += 1;
            taken.insert(last);
            let Cue { kind, at, end, code, note, active, beats, per, .. } = cue;
            let (at, end) = (i64::from(*at), end.map(i64::from));
            let out = end.map_or(-1, |end| end * 1000);
            rows.put(&[&last, &song.id, kind, code, note, active, beats, per, &(at * 1000), &out, &(at * 150 / 1000), &end.map_or(-1, |end| end * 150 / 1000)])?;
        }
    }
    Ok(())
}

fn others(db: &Connection, library: &Library, rest: &Rest) -> Result<()> {
    let mut banks = Rows::new(db, "hotCueBankList", &list("hotCueBankList").join(","))?;
    for bank in &rest.banks {
        banks.copy(bank)?;
    }
    if !rest.spots.is_empty() {
        let mut query = db.prepare("SELECT cue_id FROM cue")?;
        let there = query.query_map([], |row| row.get::<_, i64>(0))?.collect::<rusqlite::Result<BTreeSet<_>>>()?;
        let mut spots = Rows::new(db, "hotCueBankList_cue", &list("hotCueBankList_cue").join(","))?;
        for spot in rest.spots.iter().filter(|spot| matches!(spot[1], Value::Integer(cue) if there.contains(&cue))) {
            spots.copy(spot)?;
        }
    }
    let songs: HashSet<i64> = library.songs.iter().map(|song| song.id.into()).collect();
    let there = |value: &Value| matches!(value, Value::Integer(song) if songs.contains(song));
    let mut likes = Rows::new(db, "recommendedLike", &list("recommendedLike").join(","))?;
    for like in rest.likes.iter().filter(|like| there(&like[0]) && there(&like[1])) {
        likes.copy(like)?;
    }
    Ok(())
}

fn property(db: &Connection, library: &Library, rest: Option<&Rest>, day: &str) -> Result<()> {
    let columns = "deviceName,dbVersion,numberOfContents,createdDate,backGroundColorType,myTagMasterDBID";
    let (look, songs) = (&library.look, library.songs.len() as i64);
    match rest.and_then(|rest| rest.seven.as_ref()) {
        Some([name, version]) => {
            Rows::new(db, "property", &format!("{columns},appName,appVersion"))?.put(&[&look.name, &"1000", &songs, &day, &look.background, &library.owner, name, version])
        }
        None => Rows::new(db, "property", columns)?.put(&[&look.name, &"10000", &songs, &day, &look.background, &library.owner]),
    }
}
