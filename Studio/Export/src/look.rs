use crate::{audio, both::{self, Both}, known::Was, names::Names, stick::{Mark, Stick}, Result};
use ::stick::{
    anlz,
    hand,
    library,
    model::{Cue, Library, Song},
    names,
    one::{self, Shelf},
    receipt::{self, Receipt, View},
    sync,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

pub const LEGACY: &str = "PIONEER/rekordbox/export.pdb";
pub const EXTRA: &str = "PIONEER/rekordbox/exportExt.pdb";
pub const ONE: &str = "PIONEER/rekordbox/exportLibrary.db";
pub const WAL: &str = "PIONEER/rekordbox/exportLibrary.db-wal";
pub const SHM: &str = "PIONEER/rekordbox/exportLibrary.db-shm";
pub const MANIFEST: &str = "PIONEER/rbxport/manifest.json";
pub const SYNC: [&str; 2] = ["PIONEER/rekordbox/playlists3.sync", "PIONEER/rekordbox/playlists3Plus.sync"];
pub const CORE: [&str; 4] = [
    "PIONEER/rekordbox/exportSyncCore.db",
    "PIONEER/rekordbox/exportSyncCore.db-wal",
    "PIONEER/rekordbox/exportSyncCore.db-shm",
    "PIONEER/rekordbox/exportSyncCore.db-journal",
];
pub const SETTINGS: [&str; 4] = ["PIONEER/DEVSETTING.DAT", "PIONEER/MYSETTING.DAT", "PIONEER/MYSETTING2.DAT", "PIONEER/DJMMYSETTING.DAT"];
const LIMIT: u64 = 512 * 1024 * 1024;
const ANLZ: u64 = 64 * 1024 * 1024;

pub fn fold(path: &str) -> String {
    names::composed(path.trim_start_matches('/')).to_lowercase()
}

pub fn sibling(dat: &str, ext: &str) -> String {
    let path = dat.trim_start_matches('/');
    format!("{}.{ext}", path.rsplit_once('.').map_or(path, |(stem, _)| stem))
}

#[derive(Default)]
pub struct Held {
    pub files: BTreeMap<String, Vec<u8>>,
    pub token: String,
    pub old: Option<Library>,
    pub one: Option<Shelf>,
    pub library: Library,
    pub cues: BTreeMap<u32, Vec<Cue>>,
    pub manifest: Option<Receipt>,
    pub sync: Option<sync::Record>,
    pub crossed: bool,
    pub apart: bool,
    pub repairs: BTreeMap<u32, (u8, u8)>,
    traces: HashMap<u32, [Trace; 2]>,
    places: HashMap<u32, usize>,
    newer: HashMap<u32, usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trace {
    pub old: u8,
    pub new: u8,
    pub left: u8,
}

impl Trace {
    pub fn even(value: u8) -> Self {
        Self { old: value, new: value, left: value }
    }

    pub fn calm(self) -> bool {
        self == Self::even(self.left)
    }

    fn of(old: u8, new: u8, base: Option<Self>) -> Self {
        let left = match base {
            _ if old == new => new,
            Some(base) if new == base.new && old == base.old => base.left,
            Some(base) if new == base.new => old,
            Some(_) => new,
            None if new == 0 => old,
            None => new,
        };
        Self { old, new, left }
    }
}

type Before<'a> = &'a dyn Fn(u32) -> [Option<Trace>; 2];

fn traces(old: &Library, one: &Library, base: Before) -> HashMap<u32, [Trace; 2]> {
    let one = one.songs.iter().map(|song| (song.id, song)).collect::<HashMap<_, _>>();
    let split = old.songs.iter().filter_map(|old| {
        let new = one.get(&old.id).filter(|new| (new.rating, new.color) != (old.rating, old.color))?;
        let [rating, color] = base(old.id);
        Some((old.id, [Trace::of(old.rating, new.rating, rating), Trace::of(old.color, new.color, color)]))
    });
    split.collect()
}

fn files(stick: &Stick) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for name in [LEGACY, EXTRA, ONE, WAL, SHM, MANIFEST].into_iter().chain(SYNC).chain(CORE).chain(SETTINGS) {
        if let Some(data) = stick.read(name, LIMIT)? {
            files.insert(name.to_owned(), data);
        }
    }
    Ok(files)
}

fn stamp(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut token = blake3::Hasher::new();
    for (name, data) in files.iter().filter(|(name, _)| *name != SHM) {
        token.update(name.as_bytes());
        token.update(blake3::hash(data).as_bytes());
    }
    token.finalize().to_hex().to_string()
}

pub fn token(stick: &Stick) -> Result<String> {
    Ok(stamp(&files(stick)?))
}

pub fn legacy(main: &[u8], extra: Option<&[u8]>) -> Result<Library> {
    let mut out = library::read(main)?;
    let mut ids = BTreeSet::new();
    if out.songs.iter().any(|song| !ids.insert(song.id)) {
        return Err("Two songs share one number".into());
    }
    if let Some(found) = extra.map(library::tags).transpose()? {
        (out.tags, out.owner) = (found.tags, found.owner);
        let places = out.songs.iter().enumerate().map(|(at, song)| (song.id, at)).collect::<HashMap<_, _>>();
        for (song, tag) in found.songs {
            if let Some(at) = places.get(&song) {
                out.songs[*at].tags.push(tag);
            }
        }
    }
    Ok(out)
}

fn newer(files: &BTreeMap<String, Vec<u8>>, room: &Path) -> Result<Option<Shelf>> {
    let Some(data) = files.get(ONE) else { return Ok(None) };
    let path = room.join(ONE);
    hand::folders(path.parent().ok_or("Missing folder")?)?;
    hand::write(&path, data)?;
    if let Some(data) = files.get(WAL).filter(|data| !data.is_empty()) {
        hand::write(&room.join(WAL), data)?;
        one::settle(&path)?;
    }
    Ok(Some(one::read(&path)?))
}

impl Held {
    pub fn read(stick: &Stick, room: &Path) -> Result<Self> {
        Self::load(stick, room, &|_, error| format!("The library on this USB cannot be read. {error}"))
    }

    pub fn load(stick: &Stick, room: &Path, unread: &dyn Fn(&str, Box<dyn std::error::Error>) -> String) -> Result<Self> {
        let files = files(stick)?;
        let old = files.get(LEGACY).map(|main| legacy(main, files.get(EXTRA).map(Vec::as_slice))).transpose().map_err(|error| unread(LEGACY, error))?;
        let one = newer(&files, room).map_err(|error| unread(ONE, error))?;
        let mut held = Self::from(old, one)?;
        held.token = stamp(&files);
        held.manifest = files.get(MANIFEST).and_then(|data| receipt::read(data));
        held.sync = files.get(SYNC[1]).or_else(|| files.get(SYNC[0])).and_then(|data| sync::read(data));
        held.files = files;
        Ok(held)
    }

    pub fn from(old: Option<Library>, one: Option<Shelf>) -> Result<Self> {
        let Both { mut library, crossed } = both::both(old.as_ref(), one.as_ref().map(|one| &one.library))?;
        let place = |library: &Library| library.songs.iter().enumerate().map(|(at, song)| (song.id, at)).collect::<HashMap<_, _>>();
        let newer = one.as_ref().map(|one| place(&one.library)).unwrap_or_default();
        let albums = one.iter().flat_map(|one| one.rest.albums.iter().rev()).map(|(album, artist)| (album.as_str(), artist)).collect::<HashMap<_, _>>();
        for song in library.songs.iter_mut().filter(|song| !newer.contains_key(&song.id)) {
            song.people.album = albums.get(song.album.as_str()).map_or_else(String::new, |artist| (*artist).clone());
        }
        let view = |library: Option<&Library>| library.map(View::of);
        Ok(Self {
            places: place(&library),
            newer,
            cues: one.as_ref().map(|one| one::cues(&one.rest)).unwrap_or_default(),
            apart: crossed || view(old.as_ref()) != view(one.as_ref().map(|one| &one.library)),
            library,
            crossed,
            old,
            one,
            ..Self::default()
        })
    }

    pub fn settle(&mut self, base: Before, decks: &BTreeMap<u32, u8>) {
        let Some(one) = &mut self.one else { return };
        if let Some(old) = self.old.as_ref().filter(|_| !self.crossed) {
            self.traces = traces(old, &one.library, base);
            let split = self.traces.iter().filter(|(_, both)| both.iter().any(|trace| trace.left != trace.new));
            self.repairs = split.map(|(id, [rating, color])| (*id, (rating.left, color.left))).collect();
        }
        for (id, rating) in decks {
            if let Some(at) = self.places.get(id) {
                self.repairs.entry(*id).or_insert((*rating, self.library.songs[*at].color));
            }
        }
        for (id, wanted) in &self.repairs {
            if let Some(at) = self.newer.get(id) {
                let own = &mut one.library.songs[*at];
                let [rating, color] = self.traces.entry(*id).or_insert([Trace::even(own.rating), Trace::even(own.color)]);
                (rating.left, color.left) = *wanted;
                (own.rating, own.color) = *wanted;
                let song = &mut self.library.songs[self.places[id]];
                (song.rating, song.color) = *wanted;
            }
        }
    }

    pub fn trace(&self, song: &Song) -> [Trace; 2] {
        self.traces.get(&song.id).copied().unwrap_or([Trace::even(song.rating), Trace::even(song.color)])
    }

    pub fn blank(&self) -> bool {
        self.old.is_none() && self.one.is_none()
    }

    pub fn track(&self, id: u32) -> Option<&Song> {
        self.places.get(&id).map(|at| &self.library.songs[*at])
    }

    pub fn known(&self, id: u32) -> bool {
        self.newer.contains_key(&id)
    }

    pub fn cover(&self, song: &Song) -> &str {
        self.library.covers.get(&song.cover).map_or("", String::as_str)
    }

    pub fn names(&self, id: u32) -> Names {
        self.track(id).filter(|_| self.known(id)).map(Names::of).unwrap_or_default()
    }
}

pub struct Seen {
    pub cues: Vec<Cue>,
    pub grid: String,
    pub wave: String,
    pub marks: BTreeMap<String, Mark>,
    pub newest: i64,
}

pub fn cue(mut cue: Cue) -> Cue {
    (cue.beats, cue.per) = (0, 0);
    if !cue.plain() {
        cue.shade = 0;
    }
    cue
}

fn sections(file: &mut File, wanted: &[&[u8; 4]]) -> Result<Vec<u8>> {
    let size = file.metadata()?.len();
    let mut head = vec![0; 12];
    file.read_exact(&mut head)?;
    let start = u64::from(u32::from_be_bytes(head[4..8].try_into()?));
    if &head[..4] != b"PMAI" || start < 12 || start > size.min(4096) {
        return Err("Unreadable analysis on the USB".into());
    }
    file.seek(SeekFrom::Start(0))?;
    let mut out = vec![];
    file.take(start).read_to_end(&mut out)?;
    let mut pos = start;
    while pos + 12 <= size {
        file.seek(SeekFrom::Start(pos))?;
        file.read_exact(&mut head)?;
        let len = u64::from(u32::from_be_bytes(head[8..12].try_into()?));
        if len < 12 || len > size - pos {
            return Err("Unreadable analysis on the USB".into());
        }
        if wanted.iter().any(|tag| &head[..4] == *tag) {
            file.seek(SeekFrom::Start(pos))?;
            file.take(len).read_to_end(&mut out)?;
        }
        pos += len;
    }
    let len = u32::try_from(out.len())?;
    out[8..12].copy_from_slice(&len.to_be_bytes());
    Ok(out)
}

pub fn marks(stick: &Stick, dat: &str) -> Result<BTreeMap<String, Mark>> {
    let mut out = BTreeMap::new();
    if dat.is_empty() {
        return Ok(out);
    }
    for ext in ["DAT", "EXT", "2EX"] {
        if let Some(mark) = stick.mark(&sibling(dat, ext))? {
            out.insert(ext.to_owned(), mark);
        }
    }
    Ok(out)
}

pub fn analysis(stick: &Stick, dat: &str) -> Result<Option<Seen>> {
    let marks = marks(stick, dat)?;
    if !marks.contains_key("DAT") {
        return Ok(None);
    }
    let file = stick.read(&sibling(dat, "DAT"), ANLZ)?.ok_or("Unreadable analysis on the USB")?;
    let Ok(parsed) = anlz::File::read(&file) else { return Ok(None) };
    let part = match stick.open_file(&sibling(dat, "EXT"))? {
        Some(mut file) => sections(&mut file, &[b"PCO2"]).ok(),
        None => None,
    };
    let modern = part.as_deref().and_then(|bytes| anlz::File::read(bytes).ok());
    let old = parsed.old_cues();
    let mut cues = match &modern {
        Some(file) if file.modern() => file.cues(),
        _ => old.clone(),
    };
    let time = |ext: &str| marks.get(ext).map_or(0, |mark: &Mark| mark.time);
    let spots = |list: &[Cue]| list.iter().filter(|cue| cue.slot() < 4).map(|cue| (cue.slot(), cue.at, cue.end)).collect::<BTreeSet<_>>();
    if modern.is_some() && time("DAT") > time("EXT") && spots(&old) != spots(&cues) {
        let mut newer = old.clone();
        for cue in &mut newer {
            if let Some(was) = cues.iter().find(|was| was.slot() == cue.slot() && was.at == cue.at) {
                (cue.shade, cue.code, cue.note) = (was.shade, was.code, was.note.clone());
            }
        }
        newer.extend(cues.into_iter().filter(|cue| cue.slot() >= 4));
        cues = newer;
    }
    for cue in &mut cues {
        if old.iter().any(|was| was.active && was.slot() == cue.slot() && was.at.abs_diff(cue.at) <= 1) {
            cue.active = true;
            cue.kind = Cue::kind_of(cue.slot(), cue.end.is_some());
        }
    }
    Ok(Some(Seen {
        cues: cues.into_iter().map(cue).collect(),
        grid: audio::beats(&parsed.beats().unwrap_or_default()),
        wave: audio::wave(&parsed),
        newest: marks.iter().filter(|(ext, _)| *ext != "2EX").map(|(_, mark)| mark.time).max().unwrap_or(0),
        marks,
    }))
}

type Sketch = (u32, u32, Option<u32>, u8, String);

fn sketch(cues: &[Cue], tints: bool) -> Vec<Sketch> {
    let tint = |cue: &Cue| if !cue.plain() { cue.code } else if tints { cue.shade } else { 0 };
    let mut out = cues.iter().map(|cue| (cue.slot(), cue.at, cue.end, tint(cue), cue.note.clone())).collect::<Vec<_>>();
    out.sort();
    out
}

pub fn same(a: &[Cue], b: &[Cue], tints: bool) -> bool {
    let (a, b) = (sketch(a, tints), sketch(b, tints));
    a.len() == b.len()
        && a.iter().zip(&b).all(|(a, b)| {
            let near = match (a.2, b.2) {
                (Some(a), Some(b)) => a.abs_diff(b) <= 1,
                (a, b) => a == b,
            };
            a.0 == b.0 && a.1.abs_diff(b.1) <= 1 && near && a.3 == b.3 && a.4 == b.4
        })
}

pub fn sum(cues: &[Cue], tints: bool) -> u32 {
    let hash = blake3::hash(format!("{:?}", sketch(cues, tints)).as_bytes());
    hash.as_bytes()[..4].iter().fold(0, |sum, byte| sum << 8 | u32::from(*byte))
}

pub struct Base<'a> {
    pub left: &'a [Cue],
    pub tints: bool,
    pub apart: Option<(u32, u32)>,
    pub marks: Option<&'a BTreeMap<String, Mark>>,
    pub open: Option<&'a Was<Vec<Cue>>>,
}

impl Base<'_> {
    fn anlz(&self, cues: &[Cue]) -> bool {
        self.apart.map_or_else(|| same(cues, self.left, self.tints), |(was, _)| was == sum(cues, true))
    }

    pub fn one(&self, cues: &[Cue]) -> bool {
        self.apart.map_or_else(|| same(cues, self.left, false), |(_, was)| was == sum(cues, false))
    }
}

pub fn there(anlz: Option<&[Cue]>, one: Option<&[Cue]>, base: Option<&Base>) -> Vec<Cue> {
    let tinted = |cues: &[Cue]| {
        let mut cues = cues.to_vec();
        for cue in cues.iter_mut().filter(|cue| cue.plain()) {
            let was = anlz.into_iter().chain(base.map(|base| base.left)).flatten().find(|was| was.plain() && was.at.abs_diff(cue.at) <= 1);
            cue.shade = was.map_or(0, |was| was.shade);
        }
        cues
    };
    match (anlz, one, base) {
        (Some(anlz), Some(one), Some(base)) if base.anlz(anlz) && !base.one(one) => tinted(one),
        (Some(anlz), Some(_), Some(base)) if base.apart.is_some() && base.anlz(anlz) => base.left.to_vec(),
        (Some(anlz), Some(one), base) if base.is_none_or(|base| !base.tints) && same(anlz, one, false) => tinted(one),
        (Some(anlz), Some(one), _) if anlz.is_empty() && !one.is_empty() => tinted(one),
        (Some(anlz), _, _) => anlz.to_vec(),
        (None, Some(one), _) => tinted(one),
        (None, None, _) => vec![],
    }
}
