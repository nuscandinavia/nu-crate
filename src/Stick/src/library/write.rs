use super::{
    rows::{self, Refs, LIMIT},
    sheet::{bind, Table, ROOM},
};
use crate::{
    look,
    model::{refuse, Fault, Library, Result, Tag},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Books {
    pub main: Vec<u8>,
    pub tags: Vec<u8>,
}

struct Ids<'a> {
    known: HashMap<&'a str, u32>,
    taken: BTreeSet<u32>,
    used: BTreeMap<u32, &'a str>,
    low: u32,
}

impl<'a> Ids<'a> {
    fn new(names: &'a BTreeMap<u32, String>) -> Self {
        let mut known = HashMap::with_capacity(names.len());
        names.iter().for_each(|(id, name)| {
            known.entry(name.as_str()).or_insert(*id);
        });
        Self { known, taken: names.keys().copied().collect(), used: BTreeMap::new(), low: 1 }
    }

    fn get(&mut self, name: &'a str) -> u32 {
        if name.is_empty() {
            return 0;
        }
        let id = *self.known.entry(name).or_insert_with(|| {
            while !self.taken.insert(self.low) {
                self.low += 1;
            }
            self.low
        });
        self.used.insert(id, name);
        id
    }
}

fn within(limit: usize, kind: &'static str, name: &str, length: usize) -> Result<()> {
    if length > limit { Err(Fault::Long { kind, name: name.to_owned() }) } else { Ok(()) }
}

fn fits(kind: &'static str, name: &str, length: usize) -> Result<()> {
    within(LIMIT, kind, name, length)
}

fn sound(library: &Library) -> Result<()> {
    let mut songs = HashSet::with_capacity(library.songs.len());
    if !library.songs.iter().all(|song| songs.insert(song.id)) {
        return refuse("Two songs have the same number");
    }
    if library.lists.len() > 16_384 {
        return refuse("Too many playlists");
    }
    let lists: HashMap<u32, _> = library.lists.iter().map(|list| (list.id, list)).collect();
    if lists.len() != library.lists.len() || lists.contains_key(&0) {
        return refuse("Two playlists have the same number");
    }
    for list in &library.lists {
        if list.folder && !list.songs.is_empty() {
            return refuse(format!("The folder {} holds songs", list.name));
        }
        if !list.songs.iter().all(|id| songs.contains(id)) {
            return refuse(format!("The playlist {} names a song that is missing", list.name));
        }
        let (mut at, mut depth) = (list.parent, 0);
        while at != 0 {
            let above = lists.get(&at).filter(|above| above.folder);
            depth += 1;
            let Some(above) = above.filter(|_| depth <= 64) else {
                return refuse(format!("The folder of the playlist {} is missing", list.name));
            };
            at = above.parent;
        }
    }
    Ok(())
}

pub fn write(library: &Library, day: &str) -> Result<Books> {
    sound(library)?;
    Ok(Books { main: main(library, day)?, tags: extra(library)? })
}

fn main(library: &Library, day: &str) -> Result<Vec<u8>> {
    let names = &library.names;
    let (mut artists, mut albums, mut genres) = (Ids::new(&names.artists), Ids::new(&names.albums), Ids::new(&names.genres));
    let (mut labels, mut keys) = (Ids::new(&names.labels), Ids::new(&names.keys));
    let mut tables: Vec<Table> = (0..20).map(Table::new).collect();
    for kind in [0, 2, 3] {
        tables[kind] = Table::new(kind as u32).numbered();
    }
    for song in &library.songs {
        let ids = Refs {
            artist: artists.get(&song.artist),
            album: albums.get(&song.album),
            genre: genres.get(&song.genre),
            label: labels.get(&song.label),
            key: keys.get(&song.key),
        };
        fits("track", &song.title, tables[0].row(|out| rows::song(out, song, &ids)))?;
    }
    type Fill = fn(&mut Vec<u8>, u32, &str);
    let named: [(usize, &Ids, &'static str, Fill); 5] = [
        (1, &genres, "genre", rows::word_row),
        (2, &artists, "artist", rows::person),
        (3, &albums, "album", rows::album),
        (4, &labels, "label", rows::word_row),
        (5, &keys, "key", rows::key),
    ];
    for (table, ids, kind, fill) in named {
        for (id, name) in &ids.used {
            fits(kind, name, tables[table].row(|out| fill(out, *id, name)))?;
        }
    }
    for (id, name) in (1..).zip(&library.look.colors) {
        fits("color", name, tables[6].row(|out| rows::color(out, id, name)))?;
    }
    for list in &library.lists {
        fits("playlist", &list.name, tables[7].row(|out| rows::list(out, list)))?;
        for (at, song) in (1..).zip(&list.songs) {
            tables[8].row(|out| rows::three(out, [at, *song, list.id]));
        }
    }
    for session in &library.sessions {
        within(ROOM, "play history", &session.name, tables[11].row(|out| rows::word_row(out, session.id, &session.name)))?;
        for (at, song) in (1..).zip(&session.songs) {
            tables[12].row(|out| rows::three(out, [*song, session.id, at]));
        }
    }
    for (id, path) in &library.covers {
        within(ROOM, "cover path", path, tables[13].row(|out| rows::word_row(out, *id, path)))?;
    }
    for item in &look::ITEMS {
        tables[16].row(|out| rows::heading(out, item.id, item.kind, item.name));
    }
    for slot in look::tidy(&library.look.menus) {
        tables[17].row(|out| rows::menu(out, &slot));
    }
    for slot in look::tidy(&library.look.sorts) {
        tables[18].row(|out| rows::sort(out, &slot, library.look.column == Some(slot.item)));
    }
    let look = &library.look;
    within(ROOM, "device name", &look.name, tables[19].row(|out| rows::property(out, library.songs.len() as u32, look.background, day, &look.name)))?;
    bind(&tables, std::iter::once(19).chain(0..19))
}

pub fn arranged(tags: &[Tag]) -> Vec<&Tag> {
    let mut sorted: Vec<&Tag> = tags.iter().collect();
    sorted.sort_by_key(|tag| (tag.order, tag.id));
    let groups: BTreeSet<u32> = tags.iter().filter(|tag| tag.group).map(|tag| tag.id).collect();
    let mut inside: BTreeMap<u32, Vec<&Tag>> = BTreeMap::new();
    for tag in sorted.iter().filter(|tag| !tag.group) {
        inside.entry(if groups.contains(&tag.parent) { tag.parent } else { 0 }).or_default().push(tag);
    }
    let mut out = Vec::with_capacity(tags.len());
    for group in sorted.iter().filter(|tag| tag.group) {
        out.push(*group);
        out.extend(inside.remove(&group.id).into_iter().flatten());
    }
    out.extend(inside.remove(&0).into_iter().flatten());
    out
}

fn extra(library: &Library) -> Result<Vec<u8>> {
    let mut tables: Vec<Table> = (0..9).map(Table::new).collect();
    tables[3] = Table::new(3).numbered();
    tables[4] = Table::new(4).tight();
    let tags = arranged(&library.tags);
    for tag in &tags {
        let long = if tag.name.is_ascii() { tag.name.len() > 125 } else { tag.name.encode_utf16().count() > 109 };
        if long {
            return Err(Fault::Long { kind: "tag", name: tag.name.clone() });
        }
        tables[3].row(|out| rows::tag(out, tag, tag.order.clamp(1, i64::from(u32::MAX)) as u32 - 1));
    }
    let places: HashMap<u32, usize> = tags.iter().enumerate().map(|(at, tag)| (tag.id, at)).collect();
    let mut songs: Vec<_> = library.songs.iter().filter(|song| song.id != 0 && !song.tags.is_empty()).collect();
    songs.sort_by_key(|song| song.id);
    for song in songs {
        let mine: BTreeMap<usize, u32> = song.tags.iter().filter(|id| **id != 0).filter_map(|id| Some((*places.get(id)?, *id))).collect();
        for id in mine.values() {
            tables[4].row(|out| {
                rows::three(out, [0, song.id, *id]);
                out.extend([3, 0, 0, 0]);
            });
        }
    }
    tables[7].row(|out| rows::owner(out, library.owner));
    bind(&tables, [7, 3, 0, 1, 2, 4, 5, 6, 8].into_iter())
}
