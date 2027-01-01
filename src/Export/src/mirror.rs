use crate::{
    audio::Ready,
    look::{self, fold, sibling, Held},
    owned::Owned,
    plan::{Act, Plan, Put, Row},
    pool::{self, Song},
    progress::{self, Canceled},
    stick::Stick,
    Result,
};
use ::stick::{
    anlz::{self, Change},
    files, fresh, hand, library,
    model::{self, Fault, Library, List, Look, Tag, Trio},
    names::{analysis_folder, Places},
    one, tags,
    work::each,
};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::Arc,
};

pub const ANLZ: u64 = 64 * 1024 * 1024;
const KINDS: [&str; 3] = ["DAT", "EXT", "2EX"];
const AT_ONCE: usize = 32;
const LAST: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum From {
    File(PathBuf),
    Bytes(Vec<u8>),
    Part { file: PathBuf, at: u64, size: usize },
}

impl From {
    pub fn read(&self) -> io::Result<Vec<u8>> {
        Ok(match self {
            Self::File(path) => fs::read(path)?,
            Self::Bytes(data) => data.clone(),
            Self::Part { file, at, size } => {
                let mut data = vec![0; *size];
                File::open(file)?.read_exact_at(&mut data, *at)?;
                data
            }
        })
    }

    pub fn open(&self) -> io::Result<Box<dyn Read + '_>> {
        Ok(match self {
            Self::File(path) => Box::new(File::open(path)?),
            Self::Bytes(data) => Box::new(&data[..]),
            Self::Part { .. } => Box::new(io::Cursor::new(self.read()?)),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Item {
    pub path: String,
    pub from: From,
    pub size: u64,
    pub audio: bool,
}

pub struct Made {
    pub held: Held,
    pub ids: Vec<u32>,
    pub items: Vec<Item>,
    pub databases: BTreeMap<&'static str, Vec<u8>>,
}

pub struct Home<'a> {
    pub db: u64,
    pub tags: &'a [Tag],
    pub look: &'a Look,
    pub convert: bool,
    pub shared: &'a Path,
}

impl Home<'_> {
    fn owner(&self) -> u32 {
        u32::try_from(self.db).unwrap_or(0)
    }
}

fn number(path: &str) -> u32 {
    let stem = path.rsplit('/').next().unwrap_or_default().trim_start_matches(['a', 'b']);
    stem.split(['.', '_']).next().and_then(|digits| digits.parse().ok()).unwrap_or(0)
}

pub fn pictures(path: &str) -> Vec<String> {
    let id = number(path);
    let Some((folder, _)) = path.trim_start_matches('/').rsplit_once('/').filter(|_| id != 0) else { return vec![] };
    ["a", "b"].iter().flat_map(|side| ["", "_m"].map(|size| format!("{folder}/{side}{id}{size}.jpg"))).collect()
}

fn occupied(stick: &Stick, held: &Held) -> Result<Vec<String>> {
    let known = held.library.songs.iter().map(|song| fold(&song.path)).collect::<HashSet<_>>();
    let mut out = vec![];
    let mut open = vec!["Contents".to_owned()];
    while let Some(folder) = open.pop() {
        for (name, inner) in stick.list(&folder)? {
            let path = format!("{folder}/{name}");
            if inner {
                open.push(path);
            } else if !name.starts_with("._") && name != ".DS_Store" && !known.contains(&fold(&path)) {
                out.push(format!("/{path}"));
            }
        }
    }
    Ok(out)
}

pub fn align(stick: &Stick, held: &mut Held) -> Result<()> {
    for song in held.library.songs.iter().filter(|song| !song.analysis.is_empty()) {
        if held.known(song.id) || held.cues.contains_key(&song.id) {
            continue;
        }
        progress::check()?;
        if let Some(seen) = look::analysis(stick, &song.analysis)? {
            held.cues.insert(song.id, seen.cues);
        }
    }
    Ok(())
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

struct Strangers<'a> {
    stick: &'a Stick,
    owned: &'a Owned<'a>,
    known: BTreeSet<String>,
}

fn belongs(stick: &Stick, path: &str, song: &str) -> Result<bool> {
    let Some(data) = stick.read(path, ANLZ)? else { return Ok(true) };
    Ok(anlz::File::read(&data).ok().and_then(|file| file.path()).is_some_and(|own| fold(&own) == fold(song)))
}

impl Strangers<'_> {
    fn there(&self, path: &str) -> Result<bool> {
        Ok(self.stick.holds(path)? && !(self.known.contains(&fold(path)) && self.owned.ours(path)?))
    }

    fn any(&self, paths: &[String]) -> Result<bool> {
        for path in paths {
            if self.there(path)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn renewed(&self, song: &model::Song) -> Result<bool> {
        for path in KINDS.map(|kind| sibling(&song.analysis, kind)) {
            if self.there(&path)? && !(self.known.contains(&fold(&path)) && belongs(self.stick, &path, &song.path)?) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn sheet(&self, folder: &str, title: &str, fits: &dyn Fn(&str) -> Result<Option<bool>>) -> Result<String> {
        for n in 0..=LAST {
            let path = format!("{folder}/ANLZ{n:04}.DAT");
            let free = match fits(&path)? {
                Some(free) => free,
                None => !self.any(&KINDS.map(|kind| sibling(&path, kind)))?,
            };
            if free {
                return Ok(path);
            }
        }
        Err(format!("{title} — Files of another program are where its analysis belongs, in {}. The USB was not changed", folder.trim_start_matches('/')).into())
    }
}

struct Homes {
    places: Places,
    files: HashSet<String>,
    folders: HashMap<String, usize>,
}

impl Homes {
    fn new<'a>(stay: impl Iterator<Item = &'a model::Song>, taken: Vec<String>) -> Self {
        let mut out = Self { places: Places::default(), files: HashSet::new(), folders: HashMap::new() };
        for path in taken {
            out.places.hold_file(&path);
        }
        for song in stay {
            out.places.hold_file(&song.path);
            if !song.analysis.is_empty() {
                out.files.insert(fold(&song.analysis));
                out.places.hold_folder(folder_of(&song.analysis));
                *out.folders.entry(fold(folder_of(&song.analysis))).or_default() += 1;
            }
        }
        out
    }

    fn settle(&mut self, song: &model::Song, strangers: &Strangers, renew: bool) -> Result<String> {
        let folder = analysis_folder(&song.path);
        let own = fold(folder_of(&song.analysis)) == fold(&folder);
        let stays = !song.analysis.is_empty() && (!renew || strangers.renewed(song)?);
        let others = self.folders.get(&fold(&folder)).copied().unwrap_or(0) - usize::from(own);
        if others > 0 && stays {
            return Ok(song.analysis.clone());
        }
        let path = strangers.sheet(&folder, &song.title, &|path| {
            let mine = fold(path) == fold(&song.analysis);
            Ok(if mine { Some(stays) } else { (others > 0 && self.files.contains(&fold(path))).then_some(false) })
        })?;
        self.files.insert(fold(&path));
        self.places.hold_folder(&folder);
        if !own {
            *self.folders.entry(fold(&folder)).or_default() += 1;
        }
        Ok(path)
    }
}

#[derive(Default)]
struct Covers {
    paths: BTreeMap<u32, String>,
    files: HashSet<String>,
    images: HashMap<PathBuf, u32>,
}

impl Covers {
    fn keep(&mut self, held: &Held, song: &model::Song) {
        let path = held.cover(song);
        if !path.is_empty() && self.paths.insert(song.cover, path.to_owned()).is_none() {
            self.files.extend(pictures(path).iter().map(|file| fold(file)));
        }
    }

    fn give(&mut self, image: &Path, strangers: &Strangers) -> Result<(u32, bool)> {
        if let Some(number) = self.images.get(image) {
            return Ok((*number, false));
        }
        let mut number = 1;
        while self.paths.contains_key(&number) || self.files.contains(&fold(&fresh::cover_path(number))) || strangers.any(&pictures(&fresh::cover_path(number)))? {
            number += 1;
        }
        self.paths.insert(number, fresh::cover_path(number));
        self.images.insert(image.to_owned(), number);
        Ok((number, true))
    }
}

struct Store {
    path: PathBuf,
    file: File,
    end: u64,
}

impl Store {
    fn new(work: &Path) -> Result<Self> {
        let path = work.join("sheets");
        Ok(Self { file: hand::create(&path)?, path, end: 0 })
    }

    fn keep(&mut self, data: &[u8]) -> Result<From> {
        self.file.write_all(data)?;
        let at = self.end;
        self.end += data.len() as u64;
        Ok(From::Part { file: self.path.clone(), at, size: data.len() })
    }
}

struct Items<'a> {
    stick: &'a Stick,
    seen: HashSet<String>,
    all: Vec<Item>,
}

impl Items<'_> {
    fn add(&mut self, path: &str, from: From, size: u64, audio: bool) -> Result<()> {
        let path = crate::stick::clean(path)?.to_owned();
        if self.seen.insert(fold(&path)) {
            self.all.push(Item { path, from, size, audio });
        }
        Ok(())
    }

    fn there(&self, path: &str, data: &[u8]) -> Result<bool> {
        let same = self.stick.mark(path)?.is_some_and(|mark| mark.size == data.len() as u64);
        Ok(same && self.stick.read(path, ANLZ)?.as_deref() == Some(data))
    }

    fn sheets(&mut self, song: &model::Song, made: &[Option<Vec<u8>>; 3], store: &mut Store) -> Result<()> {
        for (kind, data) in KINDS.iter().zip(made) {
            let path = sibling(&song.analysis, kind);
            if let Some(data) = data.as_ref() {
                if !self.there(&path, data)? {
                    self.add(&path, store.keep(data)?, data.len() as u64, false)?;
                }
            }
        }
        Ok(())
    }

    fn cover(&mut self, path: &str, image: &Path) -> Result<()> {
        let [small, medium] = fresh::pictures(image);
        for (path, file) in fresh::cover_files(path).iter().zip([&small, &medium, &small, &medium]) {
            let data = fs::read(file)?;
            if !self.there(path, &data)? {
                self.add(path, From::File(file.clone()), data.len() as u64, false)?;
            }
        }
        Ok(())
    }
}

struct Next<'a> {
    song: model::Song,
    put: &'a Put,
    base: &'a Song,
    ready: Arc<Ready>,
    was: Option<&'a model::Song>,
}

fn ending(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

fn renamed(there: &str) -> PathBuf {
    let name = Path::new(there);
    let stem = name.file_stem().unwrap_or_default().to_string_lossy();
    PathBuf::from(name.extension().map_or_else(|| format!("{stem}-1"), |ext| format!("{stem}-1.{}", ext.to_string_lossy())))
}

impl Next<'_> {
    fn trio(&self, stick: &Stick) -> Result<Trio> {
        if let Some(was) = self.was.filter(|_| self.put.held_grid) {
            let read = |kind: &str| stick.read(&sibling(&was.analysis, kind), ANLZ);
            if let Some(dat) = read("DAT")? {
                if let (Some(ext), Some(two)) = (read("EXT")?, read("2EX")?) {
                    return Ok(Trio { dat, ext, two });
                }
                let beats = anlz::File::read(&dat)?.beats();
                let own = self.base.ready(true)?.trio()?.ok_or("Missing grid source")?;
                return Ok(anlz::turn(&own, &Change { path: &self.song.path, beats: beats.as_deref(), ..Change::default() })?);
            }
        }
        Ok(self.ready.trio()?.ok_or("Missing grid source")?)
    }

    fn sheets(&self, stick: &Stick) -> Result<[Option<Vec<u8>>; 3]> {
        if self.put.anlz {
            let Trio { dat, ext, two } = fresh::sheets(&self.trio(stick)?, &self.song, &self.base.track.path)?;
            return Ok([Some(dat), Some(ext), Some(two)]);
        }
        let Some(was) = self.was.filter(|was| fold(&was.analysis) != fold(&self.song.analysis)) else { return Ok([None, None, None]) };
        let [dat, ext, two] = KINDS.map(|kind| stick.read(&sibling(&was.analysis, kind), ANLZ));
        Ok([dat?, ext?, two?])
    }
}

fn kept(stick: &Stick, held: &Held, row: &Row, id: u32, home: &Home) -> Result<model::Song> {
    let mut song = held.track(id).ok_or("A song on the USB is missing")?.clone();
    if song.owner == 0 {
        song.owner = home.db;
        if row.entry.is_some() && home.db != 0 {
            song.content = row.content;
        }
    }
    song.cues = if held.one.is_none() {
        Some(look::analysis(stick, &song.analysis)?.map(|seen| seen.cues).unwrap_or_default())
    } else if held.known(id) {
        None
    } else {
        held.cues.get(&id).cloned()
    };
    Ok(song)
}

fn stopped(fault: Fault) -> Box<dyn std::error::Error> {
    progress::check().err().unwrap_or_else(|| fault.into())
}

#[allow(clippy::too_many_arguments)]
pub fn make(stick: &Stick, owned: &Owned, held: &Held, plan: &Plan, songs: &[Song], home: &Home, others: &[String], work: &Path, step: &mut dyn FnMut(usize, usize, &str) -> Result<()>) -> Result<Made> {
    let count = plan.rows.len();
    let on_stick = |row: &Row| row.id.map(|id| held.track(id).ok_or("A song on the USB is missing")).transpose();
    let known = held.library.songs.iter().map(|song| song.id).collect::<BTreeSet<_>>();
    let mut free = (1..).filter(|id| !known.contains(id));
    let stay = plan.rows.iter().filter_map(|row| row.id).collect::<HashSet<_>>();
    let mut left = held.library.songs.iter().filter(|song| home.db != 0 && song.owner == home.db && !stay.contains(&song.id)).map(|song| (song.content, song.id)).collect::<HashMap<_, _>>();
    let ids = plan.rows.iter().map(|row| row.id.or_else(|| left.remove(&row.content)).or_else(|| free.next()).ok_or("No free song number")).collect::<std::result::Result<Vec<_>, _>>()?;

    let mut covers = Covers::default();
    let mut stay = vec![];
    let mut sounds = false;
    for row in &plan.rows {
        let there = on_stick(row)?;
        let (sound, cover) = match &row.act { Act::Keep => (false, false), Act::Put(put) => (put.sound, put.cover) };
        sounds |= sound;
        stay.extend(there.filter(|_| !sound));
        if let Some(song) = there.filter(|_| !cover) {
            covers.keep(held, song);
        }
    }
    let mut taken = if sounds { occupied(stick, held)? } else { vec![] };
    taken.extend(others.iter().cloned());
    let strangers = Strangers { stick, owned, known: crate::swap::used(held) };
    let mut homes = Homes::new(stay.into_iter(), taken);
    let mut settled = HashMap::new();
    for row in &plan.rows {
        let Act::Put(put) = &row.act else { continue };
        if let Some(there) = on_stick(row)?.filter(|_| !put.sound) {
            settled.insert(there.id, homes.settle(there, &strangers, put.anlz)?);
        }
    }

    let mut items = Items { stick, seen: HashSet::new(), all: vec![] };
    let mut store = Store::new(work)?;
    let mut out = Vec::with_capacity(count);
    for (start, rows) in plan.rows.chunks(AT_ONCE).enumerate().map(|(at, rows)| (at * AT_ONCE, rows)) {
        let puts = rows.iter().filter_map(|row| match &row.act { Act::Put(put) => Some((put, &songs[put.song])), Act::Keep => None }).collect::<Vec<_>>();
        pool::prepare(&puts.iter().map(|(put, song)| (&***song, put.anlz && !put.held_grid, false)).collect::<Vec<_>>(), home.shared)?;
        let mut turned = vec![];
        for (put, song) in puts.iter().filter(|(put, _)| home.convert && put.sound) {
            if song.ready(put.anlz && !put.held_grid).is_ok_and(|ready| !ready.plays) {
                turned.push((&***song, put.anlz && !put.held_grid, true));
            }
        }
        pool::prepare(&turned, home.shared)?;
        let mut next = vec![];
        for (row, (index, id)) in rows.iter().zip((start..).zip(&ids[start..])) {
            let put = match &row.act {
                Act::Put(put) => put,
                Act::Keep => {
                    out.push(kept(stick, held, row, *id, home)?);
                    continue;
                }
            };
            let base = &songs[put.song];
            let title = &base.track.title;
            step(index, count, title)?;
            let was = on_stick(row)?;
            let ready = base.ready(put.anlz && !put.held_grid).map_err(|error| format!("{title} — {error}"))?;
            let mut song = model::Song { id: *id, owner: home.db, rating: put.rating, color: put.color, cues: Some(put.cues.clone().unwrap_or_default()), ..ready.song.clone() };
            put.names.put(&mut song);
            song.loads = song.cues.iter().flatten().any(|cue| !cue.plain());
            if base.track.my_tags.is_none() {
                song.tags = was.map(|was| was.tags.clone()).unwrap_or_default();
            }
            if put.sound {
                let mut sound = base.track.path.clone();
                if home.convert && !ready.plays {
                    let (file, aim) = base.turned(home.shared).map_err(|error| format!("{title} — {error}"))?;
                    (sound, song.converted) = (file, true);
                    (song.kind, song.rate, song.bits) = (12, aim.rate, u16::try_from(aim.bits)?);
                }
                let size = fs::metadata(&sound)?.len();
                song.size = u32::try_from(size).map_err(|_| format!("{title} — Files over 4 GB do not fit on this USB"))?;
                let mut name = sound.file_name().ok_or("Unnamed song")?.to_string_lossy().into_owned();
                if was.is_some_and(|was| fold(&was.path).rsplit('/').next() == Some(&fold(&name))) {
                    name = renamed(&name).to_string_lossy().into_owned();
                }
                let place = homes.places.give(&song.artist, &song.album, &name, *id)?;
                (song.path, song.analysis) = (place.audio, strangers.sheet(&place.analysis, title, &|_| Ok(None))?);
                items.add(&song.path, From::File(sound), size, true)?;
            } else {
                let was = was.ok_or("Missing song")?;
                song.path.clone_from(&was.path);
                if ending(Path::new(&was.path)) != ending(&base.track.path) {
                    song.kind = was.kind;
                }
                song.analysis = settled.remove(&was.id).ok_or("Missing song")?;
                let size = stick.mark(&was.path)?.map_or(0, |mark| mark.size);
                song.size = if size == 0 { was.size } else { u32::try_from(size).unwrap_or(0) };
            }
            song.cover = if put.cover {
                match &ready.cover {
                    Some(image) => {
                        let (number, new) = covers.give(image, &strangers)?;
                        if new {
                            items.cover(&fresh::cover_path(number), image)?;
                        }
                        number
                    }
                    None => 0,
                }
            } else {
                was.map_or(0, |was| was.cover)
            };
            out.push(song.clone());
            next.push(Next { song, put, base, ready, was });
        }
        let made = each(next.len(), &Canceled, &|at, _| next[at].sheets(stick).map_err(|error| Fault::Refused(format!("{} — {error}", next[at].song.title)))).map_err(stopped)?;
        for (next, sheets) in next.iter().zip(&made) {
            items.sheets(&next.song, sheets, &mut store)?;
        }
    }
    step(count, count, "")?;

    let mut orders = HashMap::<u32, u32>::new();
    let lists = plan.lists.iter().map(|list| {
        let order = orders.entry(list.parent).or_default();
        *order += 1;
        List { id: list.id, parent: list.parent, order: *order - 1, name: list.name.clone(), folder: list.folder, songs: list.rows.iter().map(|row| ids[*row]).collect() }
    });
    let library = Library {
        lists: lists.collect(),
        songs: out,
        sessions: held.library.sessions.clone(),
        tags: tags::merge(&held.library.tags, home.tags),
        covers: covers.paths,
        look: home.look.clone(),
        owner: home.owner(),
        late: ids.iter().zip(&plan.rows).filter(|(_, row)| matches!(row.act, Act::Keep)).map(|(id, _)| *id).collect(),
        ..Library::default()
    };
    let (after, databases) = written(held, &library, work)?;
    Ok(Made { held: after, ids, items: items.all, databases })
}

fn written(held: &Held, library: &Library, work: &Path) -> Result<(Held, BTreeMap<&'static str, Vec<u8>>)> {
    let day = files::today();
    let path = work.join("exportLibrary.db");
    let salt = held.files.get(look::ONE).filter(|_| held.one.is_some()).and_then(|data| data.first_chunk::<16>()).copied();
    let rest = held.one.as_ref().map(|one| &one.rest);
    let (books, one) = std::thread::scope(|scope| {
        let one = scope.spawn(|| one::save(&path, library, rest, &day, salt).and_then(|()| one::read(&path)));
        let books = library::write(library, &day);
        (books, one.join().unwrap_or_else(|_| model::broken("The library did not verify")))
    });
    let books = books.map_err(|fault| format!("The USB was not changed. {fault}"))?;
    let one = one.map_err(|fault| format!("The USB was not changed. {fault}"))?;
    let mut after = Held::from(Some(look::legacy(&books.main, Some(&books.tags))?), Some(one))?;
    after.token.clone_from(&held.token);
    let databases = BTreeMap::from([(look::ONE, fs::read(&path)?), (look::EXTRA, books.tags), (look::LEGACY, books.main)]);
    Ok((after, databases))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{known::Past, ledger::Ledger};

    fn empty() -> (tempfile::TempDir, Stick) {
        let room = tempfile::tempdir_in("target").unwrap();
        let stick = Stick::open(&room.path().canonicalize().unwrap(), None, true).unwrap();
        (room, stick)
    }

    fn song(id: u32, path: &str, analysis: String) -> model::Song {
        model::Song { id, path: path.into(), analysis, ..model::Song::default() }
    }

    #[test]
    fn a_song_goes_to_the_folder_its_player_looks_in() {
        let right = |path: &str| format!("{}/ANLZ0000.DAT", analysis_folder(path));
        let songs = [song(1, "/Contents/a.wav", "/PIONEER/USBANLZ/P001/00000001/ANLZ0003.DAT".into()), song(2, "/Contents/b.wav", right("/Contents/b.wav")), song(3, "/Contents/c.wav", right("/Contents/a.wav"))];
        let (room, stick) = empty();
        let held = Held::default();
        let past = Past::new(Ledger::default(), room.path(), &held).unwrap();
        let owned = Owned::new(&stick, &held, &past);
        let strangers = Strangers { stick: &stick, owned: &owned, known: BTreeSet::new() };
        let mut homes = Homes::new(songs.iter(), vec![]);
        assert_eq!(homes.settle(&songs[0], &strangers, true).unwrap(), songs[0].analysis);
        assert_eq!(homes.settle(&songs[1], &strangers, true).unwrap(), songs[1].analysis);
        assert_eq!(homes.settle(&songs[2], &strangers, true).unwrap(), right("/Contents/c.wav"));
        let mut homes = Homes::new(songs[..2].iter(), vec![]);
        assert_eq!(homes.settle(&songs[0], &strangers, true).unwrap(), right("/Contents/a.wav"));
        let bare = song(4, "/Contents/a.wav", String::new());
        assert_eq!(homes.settle(&bare, &strangers, true).unwrap(), right("/Contents/a.wav").replace("ANLZ0000", "ANLZ0001"));
    }

    #[test]
    fn a_cover_takes_the_lowest_free_number() {
        let mut held = Held::default();
        held.library.covers = BTreeMap::from([(1, "/PIONEER/Artwork/00001/a1.jpg".into()), (3, "/PIONEER/Artwork/00001/a4.jpg".into())]);
        let mut covers = Covers::default();
        for cover in [1, 3, 0, 1] {
            covers.keep(&held, &model::Song { cover, ..model::Song::default() });
        }
        let (room, stick) = empty();
        let held = Held::default();
        let past = Past::new(Ledger::default(), room.path(), &held).unwrap();
        let owned = Owned::new(&stick, &held, &past);
        let strangers = Strangers { stick: &stick, owned: &owned, known: BTreeSet::new() };
        assert_eq!(["/x", "/y", "/x"].map(|image| covers.give(Path::new(image), &strangers).unwrap()), [(2, true), (5, true), (2, false)]);
    }

    #[test]
    fn a_new_sound_gets_a_new_name() {
        assert_eq!(["a.wav", "a", "a.b.aiff"].map(|name| renamed(name).to_string_lossy().into_owned()), ["a-1.wav", "a-1", "a.b-1.aiff"]);
    }
}
