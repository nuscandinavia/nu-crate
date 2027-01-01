use super::{
    key::{open, Mode},
    schema::{columns, list},
};
use crate::model::{refuse, Cue, Library, List, Look, Names, People, Result, Session, Slot, Song, Tag};
use rusqlite::{
    types::{FromSql, Value},
    Connection, Row,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub subtitle: Value,
    pub plain: [Value; 6],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rest {
    pub extras: BTreeMap<u32, Extra>,
    pub people: [Vec<(u32, String)>; 4],
    pub albums: Vec<(String, String)>,
    pub cues: Vec<(u32, Vec<Value>)>,
    pub banks: Vec<Vec<Value>>,
    pub spots: Vec<Vec<Value>>,
    pub likes: Vec<Vec<Value>>,
    pub seven: Option<[Value; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    pub library: Library,
    pub rest: Rest,
}

pub const PLAIN: [&str; 6] = ["isKuvoDeliverStatusOn", "kuvoDeliveryComment", "hasModified", "cueUpdateCount", "analysisDataUpdateCount", "informationUpdateCount"];
pub const ROLES: [&str; 4] = ["artist_id_remixer", "artist_id_originalArtist", "artist_id_composer", "artist_id_lyricist"];

fn number(row: &Row, at: usize) -> rusqlite::Result<i64> {
    Ok(match row.get(at)? {
        Value::Integer(value) => value,
        Value::Real(value) => value as i64,
        _ => 0,
    })
}

fn small<T: TryFrom<i64> + Default>(row: &Row, at: usize) -> rusqlite::Result<T> {
    Ok(number(row, at)?.try_into().unwrap_or_default())
}

fn low(row: &Row, at: usize) -> rusqlite::Result<u32> {
    Ok(number(row, at)? as u32)
}

fn text(row: &Row, at: usize) -> rusqlite::Result<String> {
    Ok(row.get::<_, Option<String>>(at).unwrap_or_default().unwrap_or_default())
}

fn all<T>(db: &Connection, sql: &str, read: impl FnMut(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>> {
    let mut query = db.prepare(sql)?;
    let rows = query.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn whole<T: FromSql>(row: &Row, count: usize) -> rusqlite::Result<Vec<T>> {
    (0..count).map(|at| row.get(at)).collect()
}

fn pairs(db: &Connection, table: &str) -> Result<BTreeMap<u32, String>> {
    let rows = all(db, &format!("SELECT {table}_id,name FROM {table}"), |row| Ok((low(row, 0)?, text(row, 1)?)))?;
    Ok(rows.into_iter().collect())
}

fn stars(value: i64) -> u8 {
    if value > 5 { (value / 51).min(5) as u8 } else { value.max(0) as u8 }
}

const SONG: &str = "SELECT content_id,title,artist_id_artist,album_id,genre_id,label_id,key_id,djComment,isrc,path,analysisDataFilePath,image_id,fileSize,fileType,samplingRate,bitDepth,bitrate,length,bpmx100,rating,color_id,releaseYear,trackNo,discNo,djPlayCount,releaseDate,dateCreated,dateAdded,contentLink,isHotCueAutoLoadOn,masterDbId,masterContentId,subtitle,artist_id_remixer,artist_id_originalArtist,artist_id_composer,artist_id_lyricist FROM content ORDER BY content_id";

fn songs(db: &Connection, names: &Names, artists: &BTreeMap<u32, u32>) -> Result<Vec<Song>> {
    let mut tags: HashMap<u32, Vec<u32>> = HashMap::new();
    for (song, tag) in all(db, "SELECT content_id,myTag_id FROM myTag_content ORDER BY rowid", |row| Ok((low(row, 0)?, low(row, 1)?)))? {
        tags.entry(song).or_default().push(tag);
    }
    let name = |table: &BTreeMap<u32, String>, id: u32| table.get(&id).cloned().unwrap_or_default();
    all(db, SONG, |row| {
        let id = low(row, 0)?;
        let album = low(row, 3)?;
        let person = |at| Ok::<_, rusqlite::Error>(name(&names.artists, low(row, at)?));
        let (tempo, color) = (number(row, 18)?, number(row, 20)?);
        Ok(Song {
            id,
            title: text(row, 1)?,
            artist: person(2)?,
            album: name(&names.albums, album),
            genre: name(&names.genres, low(row, 4)?),
            label: name(&names.labels, low(row, 5)?),
            key: name(&names.keys, low(row, 6)?),
            comment: text(row, 7)?,
            isrc: text(row, 8)?,
            path: text(row, 9)?,
            analysis: text(row, 10)?,
            cover: small(row, 11)?,
            size: small(row, 12)?,
            kind: small(row, 13)?,
            rate: small(row, 14)?,
            bits: small(row, 15)?,
            bitrate: small(row, 16)?,
            seconds: small(row, 17)?,
            tempo: tempo.try_into().unwrap_or(0),
            rating: stars(number(row, 19)?),
            color: color.try_into().unwrap_or(0),
            year: small(row, 21)?,
            track: small(row, 22)?,
            disc: small(row, 23)?,
            plays: small(row, 24)?,
            released: text(row, 25)?,
            created: text(row, 26)?,
            added: text(row, 27)?,
            link: low(row, 28)?,
            loads: number(row, 29)? != 0,
            owner: number(row, 30)? as u64,
            content: number(row, 31)? as u64,
            subtitle: text(row, 32)?,
            people: People {
                album: artists.get(&album).map(|artist| name(&names.artists, *artist)).unwrap_or_default(),
                remixer: person(33)?,
                original: person(34)?,
                composer: person(35)?,
                lyricist: person(36)?,
            },
            tags: tags.remove(&id).unwrap_or_default(),
            converted: false,
            cues: None,
        })
    })
}

fn lists(db: &Connection) -> Result<Vec<List>> {
    let mut inside: HashMap<u32, Vec<u32>> = HashMap::new();
    for (list, song) in all(db, "SELECT playlist_id,content_id FROM playlist_content ORDER BY playlist_id,sequenceNo,rowid", |row| Ok((low(row, 0)?, low(row, 1)?)))? {
        inside.entry(list).or_default().push(song);
    }
    all(db, "SELECT playlist_id,COALESCE(playlist_id_parent,0),name,attribute,COALESCE(sequenceNo,0) FROM playlist ORDER BY 2,5,1", |row| {
        let (id, parent, order) = (low(row, 0)?, low(row, 1)?, number(row, 4)?.clamp(0, u32::MAX.into()) as u32);
        Ok(List { id, parent, order, name: text(row, 2)?, folder: number(row, 3)? == 1, songs: inside.remove(&id).unwrap_or_default() })
    })
}

fn sessions(db: &Connection) -> Result<Vec<Session>> {
    let mut inside: HashMap<u32, Vec<u32>> = HashMap::new();
    for (session, song) in all(db, "SELECT history_id,content_id FROM history_content ORDER BY history_id,sequenceNo,rowid", |row| Ok((low(row, 0)?, low(row, 1)?)))? {
        inside.entry(session).or_default().push(song);
    }
    all(db, "SELECT history_id,sequenceNo,name,attribute,history_id_parent FROM history ORDER BY history_id", |row| {
        let id = low(row, 0)?;
        Ok(Session { id, order: number(row, 1)?, name: text(row, 2)?, folder: number(row, 3)? == 1, parent: low(row, 4)?, songs: inside.remove(&id).unwrap_or_default() })
    })
}

fn tags(db: &Connection) -> Result<Vec<Tag>> {
    let mut tags = all(db, "SELECT myTag_id,sequenceNo,name,attribute,myTag_id_parent FROM myTag ORDER BY myTag_id", |row| {
        let group = number(row, 3)? == 1;
        Ok(Tag { id: low(row, 0)?, order: number(row, 1)?, name: text(row, 2)?, group, parent: low(row, 4)? })
    })?;
    let early: BTreeSet<(bool, u32)> = tags.iter().filter(|tag| tag.order == -1).map(|tag| (tag.group, tag.parent)).collect();
    for tag in &mut tags {
        tag.order += if early.contains(&(tag.group, tag.parent)) { 2 } else { 1 };
        if !(1..=i64::from(u32::MAX)).contains(&tag.order) {
            return refuse("The tags on this USB cannot be read");
        }
    }
    Ok(tags)
}

pub fn look(db: &Connection) -> Result<Look> {
    let mut look = Look::default();
    let slot = |row: &Row| {
        let order = number(row, 2)?;
        Ok(Slot { id: small(row, 0)?, item: small(row, 1)?, order: order.clamp(0, 65_535) as u16, shown: number(row, 3)? != 0 })
    };
    let menus = all(db, "SELECT category_id,menuItem_id,sequenceNo,isVisible FROM category ORDER BY category_id", slot)?;
    let sorts = all(db, "SELECT sort_id,menuItem_id,sequenceNo,isVisible FROM sort ORDER BY sort_id", slot)?;
    look.column = all(db, "SELECT menuItem_id FROM sort WHERE isSelectedAsSubColumn<>0 ORDER BY sort_id LIMIT 1", |row| small(row, 0))?.pop();
    (look.menus, look.sorts) = (menus, sorts);
    for (id, name) in pairs(db, "color")? {
        if let Some(own) = (id as usize).checked_sub(1).and_then(|at| look.colors.get_mut(at)) {
            *own = name;
        }
    }
    if let Some((name, background)) = all(db, "SELECT deviceName,backGroundColorType FROM property LIMIT 1", |row| Ok((text(row, 0)?, small(row, 1)?)))?.pop() {
        (look.name, look.background) = (name, background);
    }
    Ok(look)
}

fn whole_number(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Integer(value)) => *value,
        Some(Value::Real(value)) => *value as i64,
        _ => 0,
    }
}

fn cue(row: &[Value]) -> Cue {
    let number = |at: usize| whole_number(row.get(at));
    let end = row.get(9).filter(|end| **end != Value::Null).map(|end| whole_number(Some(end))).filter(|end| *end >= 0);
    Cue {
        kind: number(2).try_into().unwrap_or(0),
        at: (number(8).max(0) / 1000).try_into().unwrap_or(0),
        end: end.map(|end| (end / 1000).try_into().unwrap_or(0)),
        shade: 0,
        code: number(3).try_into().unwrap_or(0),
        note: match row.get(4) {
            Some(Value::Text(text)) => text.clone(),
            _ => String::new(),
        },
        active: number(5) != 0,
        beats: number(6).try_into().unwrap_or(0),
        per: number(7).try_into().unwrap_or(0),
    }
}

pub fn told<R: AsRef<[Value]>>(rows: impl Iterator<Item = (u32, R)>) -> BTreeMap<u32, Vec<Cue>> {
    let mut out: BTreeMap<u32, Vec<Cue>> = BTreeMap::new();
    for (song, row) in rows {
        out.entry(song).or_default().push(cue(row.as_ref()));
    }
    out
}

pub fn cues(rest: &Rest) -> BTreeMap<u32, Vec<Cue>> {
    told(rest.cues.iter().map(|(song, row)| (*song, row)))
}

fn rest(db: &Connection, names: &Names) -> Result<Rest> {
    let mut out = Rest::default();
    for (id, extra) in all(db, &format!("SELECT content_id,subtitle,{} FROM content ORDER BY content_id", PLAIN.join(",")), |row| {
        let plain = [row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?, row.get(7)?];
        Ok((low(row, 0)?, Extra { subtitle: row.get(1)?, plain }))
    })? {
        out.extras.insert(id, extra);
    }
    for (role, people) in ROLES.iter().zip(&mut out.people) {
        let rows = all(db, &format!("SELECT content_id,{role} FROM content WHERE {role}<>0 ORDER BY content_id"), |row| Ok((low(row, 0)?, low(row, 1)?)))?;
        people.extend(rows.into_iter().filter_map(|(id, artist)| Some((id, names.artists.get(&artist).filter(|name| !name.is_empty())?.clone()))));
    }
    let albums = all(db, "SELECT name,artist_id FROM album ORDER BY album_id", |row| Ok((text(row, 0)?, low(row, 1)?)))?;
    out.albums = albums.into_iter().filter_map(|(album, artist)| Some((album, names.artists.get(&artist).filter(|name| !name.is_empty())?.clone()))).collect();
    out.cues = all(db, &format!("SELECT {} FROM cue ORDER BY cue_id", list("cue").join(",")), |row| Ok((low(row, 1)?, whole(row, 22)?)))?;
    out.banks = all(db, &format!("SELECT {} FROM hotCueBankList ORDER BY rowid", list("hotCueBankList").join(",")), |row| whole(row, 6))?;
    out.spots = all(db, &format!("SELECT {} FROM hotCueBankList_cue ORDER BY rowid", list("hotCueBankList_cue").join(",")), |row| whole(row, 3))?;
    out.likes = all(db, &format!("SELECT {} FROM recommendedLike ORDER BY rowid", list("recommendedLike").join(",")), |row| whole(row, 4))?;
    if columns(db, "property")?.contains("appName") {
        out.seven = all(db, "SELECT appName,appVersion FROM property LIMIT 1", |row| Ok([row.get(0)?, row.get(1)?]))?.pop();
    }
    Ok(out)
}

pub fn read(path: &Path) -> Result<Shelf> {
    gather(&open(path, Mode::Read)?)
}

fn gather(db: &Connection) -> Result<Shelf> {
    let names = Names { artists: pairs(db, "artist")?, albums: pairs(db, "album")?, genres: pairs(db, "genre")?, labels: pairs(db, "label")?, keys: pairs(db, "key")? };
    let artists = all(db, "SELECT album_id,artist_id FROM album WHERE artist_id<>0", |row| Ok((low(row, 0)?, low(row, 1)?)))?.into_iter().collect();
    let library = Library {
        songs: songs(db, &names, &artists)?,
        lists: lists(db)?,
        sessions: sessions(db)?,
        tags: tags(db)?,
        covers: all(db, "SELECT image_id,path FROM image", |row| Ok((low(row, 0)?, text(row, 1)?)))?.into_iter().collect(),
        look: look(db)?,
        owner: all(db, "SELECT myTagMasterDBID FROM property LIMIT 1", |row| low(row, 0))?.pop().unwrap_or(0),
        names: Names::default(),
        ..Library::default()
    };
    Ok(Shelf { rest: rest(db, &names)?, library })
}
