use super::{
    choices,
    sheet::{u16_at, u32_at, Book, DAMAGED},
    text,
};
use crate::model::{broken, Library, List, Names, Result, Session, Song, Tag};
use std::collections::{BTreeMap, HashMap};

fn at(row: &[u8], offset: usize) -> Option<&[u8]> {
    row.get(offset..)
}

fn plain(book: &Book, kind: u32, name: usize) -> Result<BTreeMap<u32, String>> {
    Ok(book.rows(kind)?.into_iter().map(|row| (u32_at(row, 0), text::read(at(row, name)))).collect())
}

fn offset(row: &[u8], long: u16, near: usize, far: usize) -> usize {
    if u16_at(row, 0) == long { u16_at(row, far).into() } else { row.get(near).copied().unwrap_or(0).into() }
}

fn named(row: &[u8], offset: usize) -> String {
    if offset == 0 { String::new() } else { text::read(at(row, offset)) }
}

fn names(book: &Book) -> Result<Names> {
    Ok(Names {
        artists: book.rows(2)?.into_iter().map(|row| (u32_at(row, 4), named(row, offset(row, 0x64, 9, 10)))).collect(),
        albums: book.rows(3)?.into_iter().map(|row| (u32_at(row, 12), named(row, offset(row, 0x84, 0x15, 0x16)))).collect(),
        genres: plain(book, 1, 4)?,
        labels: plain(book, 4, 4)?,
        keys: plain(book, 5, 8)?,
    })
}

fn song(row: &[u8], names: &Names) -> Song {
    let word = |offset| u32_at(row, offset);
    let half = |offset| u16_at(row, offset);
    let words = |slot: usize| named(row, half(0x5e + 2 * slot).into());
    let name = |table: &BTreeMap<u32, String>, offset| table.get(&word(offset)).cloned().unwrap_or_default();
    let (added, created) = (words(15), words(10));
    Song {
        id: word(0x48),
        owner: word(0x18).into(),
        content: word(0x14).into(),
        title: words(17),
        artist: name(&names.artists, 0x44),
        album: name(&names.albums, 0x40),
        genre: name(&names.genres, 0x3c),
        label: name(&names.labels, 0x28),
        key: name(&names.keys, 0x20),
        comment: words(16),
        isrc: words(0),
        path: words(20),
        analysis: words(14),
        cover: word(0x1c),
        size: word(0x10),
        kind: half(0x5a),
        rate: word(8),
        bits: half(0x52),
        bitrate: word(0x30),
        seconds: half(0x54),
        tempo: word(0x38),
        rating: row.get(0x59).copied().unwrap_or(0),
        color: row.get(0x58).copied().unwrap_or(0),
        year: half(0x50),
        track: word(0x34),
        disc: half(0x4c),
        plays: half(0x4e),
        released: words(11),
        added: if added.is_empty() { created.clone() } else { added },
        created,
        link: word(4),
        loads: words(7) == "ON",
        ..Song::default()
    }
}

fn lists(book: &Book) -> Result<Vec<List>> {
    let mut inside: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for row in book.rows(8)? {
        inside.entry(u32_at(row, 8)).or_default().push((u32_at(row, 0), u32_at(row, 4)));
    }
    let list = |row: &[u8]| {
        let id = u32_at(row, 12);
        let mut songs = inside.remove(&id).unwrap_or_default();
        songs.sort_by_key(|(order, _)| *order);
        List {
            id,
            parent: u32_at(row, 0),
            order: u32_at(row, 8),
            name: text::read(at(row, 20)),
            folder: u32_at(row, 16) != 0,
            songs: songs.into_iter().map(|(_, song)| song).collect(),
        }
    };
    Ok(book.rows(7)?.into_iter().map(list).collect())
}

fn sessions(book: &Book) -> Result<Vec<Session>> {
    let mut inside: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
    for row in book.rows(12)? {
        inside.entry(u32_at(row, 4)).or_default().push((u32_at(row, 8), u32_at(row, 0)));
    }
    let session = |row: &[u8]| {
        let id = u32_at(row, 0);
        let mut songs = inside.remove(&id).unwrap_or_default();
        songs.sort_by_key(|(order, _)| *order);
        let whole = songs.len() > 65_535 && (1..).zip(&songs).all(|(order, song)| order == song.0);
        if !whole {
            songs.sort_by_key(|(order, _)| order & 0xffff);
        }
        Session { id, name: text::read(at(row, 4)), songs: songs.into_iter().map(|(_, song)| song).collect(), ..Session::default() }
    };
    Ok(book.rows(11)?.into_iter().map(session).collect())
}

pub struct Property {
    pub songs: u32,
    pub background: u8,
    pub day: String,
    pub name: String,
}

fn property(row: &[u8]) -> Option<Property> {
    let (day, length) = text::take(row.get(12..)?)?;
    let mut rest = row.get(12 + length..)?.strip_prefix(&[0x19, 0x1e])?;
    if length != 11 {
        return None;
    }
    let (_, version) = text::take(rest)?;
    rest = rest.get(version..)?;
    Some(Property { songs: u32_at(row, 4), background: row[9], day, name: text::read(Some(rest)) })
}

fn described(book: &Book) -> Result<Option<Property>> {
    Ok(book.rows(19)?.pop().and_then(property))
}

pub fn about(bytes: &[u8]) -> Result<Option<Property>> {
    described(&Book::open(bytes)?)
}

pub fn read(bytes: &[u8]) -> Result<Library> {
    let book = Book::open(bytes)?;
    let names = names(&book)?;
    let mut look = choices::read(&book)?;
    if let Some(property) = described(&book)? {
        (look.name, look.background) = (property.name, property.background);
    }
    let songs = book.rows(0)?.into_iter().map(|row| song(row, &names)).collect::<Vec<_>>();
    if songs.iter().any(|song| song.id == 0 || !song.path.starts_with('/')) {
        return broken(DAMAGED);
    }
    Ok(Library {
        songs,
        lists: lists(&book)?,
        sessions: sessions(&book)?,
        covers: plain(&book, 13, 4)?,
        look,
        names,
        ..Library::default()
    })
}

pub struct Tags {
    pub tags: Vec<Tag>,
    pub songs: Vec<(u32, u32)>,
    pub owner: u32,
}

pub fn tags(bytes: &[u8]) -> Result<Tags> {
    let book = Book::open(bytes)?;
    let tag = |row: &[u8]| Tag {
        id: u32_at(row, 20),
        parent: u32_at(row, 12),
        order: i64::from(u32_at(row, 16)) + 1,
        name: named(row, row.get(0x1d).copied().unwrap_or(0).into()),
        group: row.get(0x1b).is_some_and(|mark| *mark != 0),
    };
    Ok(Tags {
        tags: book.rows(3)?.into_iter().map(tag).collect(),
        songs: book.rows(4)?.into_iter().map(|row| (u32_at(row, 4), u32_at(row, 8))).collect(),
        owner: book.rows(7)?.last().map_or(0, |row| u32_at(row, 24)),
    })
}
