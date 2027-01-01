mod bring;
mod proof;

use crate::{
    anlz::{self, Change, File as Sheet},
    files::{self, Phase, Step, Watch},
    hand,
    library,
    model::{broken, refuse, Fault, Library, List, Look, Result, Song, Tag, Trio},
    names::{turned, Places},
    one,
    sound::{self, Aim},
    work::each,
};
use bring::{created, unread};
use rustix::fs as at;
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

pub use bring::bring;
pub use proof::check;

const TURNED: u16 = 12;
const FOLDERS: [&str; 3] = ["Contents", "PIONEER/USBANLZ", "PIONEER/rekordbox"];

#[derive(Clone, Debug)]
pub struct Item {
    pub song: Song,
    pub from: PathBuf,
    pub cover: Option<PathBuf>,
    pub turn: Option<Aim>,
}

#[derive(Clone, Debug, Default)]
pub struct Order {
    pub items: Vec<Item>,
    pub lists: Vec<List>,
    pub tags: Vec<Tag>,
    pub look: Look,
    pub owner: u32,
    pub files: Vec<(String, Vec<u8>)>,
    pub day: String,
    pub settled: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Made {
    pub library: Library,
    pub bytes: u64,
    pub sheets: usize,
}

pub type Sheets<'a> = &'a (dyn Fn(usize) -> Result<Trio> + Sync);

pub fn pictures(image: &Path) -> [PathBuf; 2] {
    ["artwork_s.jpg", "artwork_m.jpg"].map(|name| Some(image.with_file_name(name)).filter(|file| file.is_file()).unwrap_or_else(|| image.to_owned()))
}

pub fn cover_path(number: u32) -> String {
    format!("/PIONEER/Artwork/{:05}/a{number}.jpg", number / 20 + 1)
}

pub fn cover_files(path: &str) -> [String; 4] {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let number = name.trim_start_matches('a').trim_end_matches(".jpg");
    ["a", "a", "b", "b"].iter().zip(["", "_m", "", "_m"]).map(|(kind, size)| format!("{folder}/{kind}{number}{size}.jpg")).collect::<Vec<_>>().try_into().unwrap_or_default()
}

fn inside(stage: &Path, path: &str) -> PathBuf {
    stage.join(path.trim_start_matches('/'))
}

fn put(stage: &Path, path: &str, bytes: &[u8], settled: bool) -> Result<()> {
    let mut file = created(&inside(stage, path))?;
    file.write_all(bytes)?;
    if settled {
        at::fsync(&file).map_err(io::Error::from)?;
    }
    Ok(())
}

pub fn sheet_files(folder: &str) -> [String; 3] {
    ["DAT", "EXT", "2EX"].map(|end| format!("{folder}/ANLZ0000.{end}"))
}

pub fn sheets(trio: &Trio, song: &Song, from: &Path) -> Result<Trio> {
    let flac = !song.converted && song.path.len() > 5 && song.path.to_ascii_lowercase().ends_with(".flac");
    let seek = match flac && Sheet::read(&trio.ext)?.find(b"PVB2").is_none() {
        true => anlz::seek(from)?,
        false => None,
    };
    anlz::turn(trio, &Change { path: &song.path, cues: song.cues.as_deref(), beats: None, converted: song.converted, seek: seek.as_deref() })
}

fn named(title: &str, fault: Fault) -> Fault {
    match fault {
        Fault::Stopped | Fault::Full | Fault::Locked | Fault::Gone => fault,
        other => Fault::Refused(format!("{title} — {other}")),
    }
}

fn planned(order: Order) -> Result<(Library, Vec<(PathBuf, Option<Aim>)>, Vec<PathBuf>)> {
    if order.items.is_empty() {
        return refuse("No tracks selected");
    }
    let mut contents = HashSet::with_capacity(order.items.len());
    let (mut places, mut images) = (Places::default(), HashMap::<PathBuf, u32>::new());
    let (mut library, mut sources, mut covers) = (Library { lists: order.lists, tags: order.tags, look: order.look, owner: order.owner, ..Default::default() }, vec![], vec![]);
    for (id, item) in (1_u32..).zip(order.items) {
        let Item { mut song, from, cover, turn } = item;
        if !contents.insert(song.content) {
            return refuse(format!("{} is there twice", song.title));
        }
        let name = from.file_name().and_then(|name| name.to_str()).ok_or_else(|| Fault::Refused(format!("The file name of {} cannot be read", song.title)))?;
        let place = places.give(&song.artist, &song.album, name, id)?;
        song.id = id;
        song.path = place.audio;
        song.analysis = format!("{}/ANLZ0000.DAT", place.analysis);
        song.converted = turn.is_some();
        if let Some(aim) = &turn {
            (song.kind, song.rate, song.bits) = (TURNED, aim.rate, aim.bits as u16);
            song.bitrate = aim.kilobits();
        }
        song.cover = match cover {
            Some(image) => {
                let next = covers.len() as u32 + 1;
                *images.entry(image).or_insert_with_key(|image| {
                    covers.push(image.clone());
                    next
                })
            }
            None => 0,
        };
        library.songs.push(song);
        sources.push((from, turn));
    }
    for song in library.songs.iter().filter(|song| song.converted) {
        places.leave(&song.path);
    }
    for (song, (from, turn)) in library.songs.iter_mut().zip(&sources) {
        if let Some(aim) = turn {
            let name = from.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            let place = places.give(&song.artist, &song.album, &turned(name, aim.extension()), song.id)?;
            (song.path, song.analysis) = (place.audio, format!("{}/ANLZ0000.DAT", place.analysis));
        }
    }
    library.covers = (1..).zip(&covers).map(|(number, _)| (number, cover_path(number))).collect();
    Ok((library, sources, covers))
}

fn folders(stage: &Path, library: &Library) -> Result<()> {
    let above = |path: &str| path.rsplit_once('/').map_or(String::new(), |(folder, _)| folder.to_owned());
    let main = FOLDERS.iter().map(|folder| format!("/{folder}"));
    let songs = library.songs.iter().flat_map(|song| [above(&song.path), above(&song.analysis)]);
    let covers = library.covers.values().map(|path| above(path));
    let mut made = HashSet::new();
    for folder in main.chain(songs).chain(covers) {
        if !made.contains(&folder) {
            hand::folders(&inside(stage, &folder))?;
            made.insert(folder);
        }
    }
    Ok(())
}

fn bases(library: &Library, day: &str) -> Result<(library::Books, Vec<u8>)> {
    std::thread::scope(|scope| {
        let one = scope.spawn(|| one::write(library, None, day, None));
        let books = library::write(library, day);
        let one = one.join().map_err(|_| Fault::Unreadable("The library could not be written".into()))?;
        Ok((books?, one?))
    })
}

pub fn make(stage: &Path, mut order: Order, sheets_of: Sheets, watch: &dyn Watch) -> Result<Made> {
    let (settled, day, extra) = (order.settled, std::mem::take(&mut order.day), std::mem::take(&mut order.files));
    let (mut library, sources, covers) = planned(order)?;
    folders(stage, &library)?;
    let turned = sources.iter().any(|(_, aim)| aim.is_some());
    let (sizes, bases_early) = std::thread::scope(|scope| {
        let early = (!turned).then(|| scope.spawn(|| bases(&library, &day)));
        let one = |at: usize, watch: &dyn Watch| {
            watch.check()?;
            let (song, (from, aim)) = (&library.songs[at], &sources[at]);
            let to = inside(stage, &song.path);
            let phase = if aim.is_some() { Phase::Converting } else { Phase::Copying };
            let told = |done: u64, total: u64| watch.step(Step { phase, song: at, done, total });
            let size = match aim {
                Some(aim) => sound::turn(from, &to, *aim, Some(u32::MAX.into()), watch, &mut |done| told(done, u64::from(song.seconds) * 1000))?,
                None => bring(from, &to, watch, &|done| told(done, song.size.into()))?,
            };
            if settled {
                at::fsync(&File::open(&to)?).map_err(io::Error::from)?;
            }
            let trio = sheets(&sheets_of(at)?, song, from)?;
            let folder = song.analysis.rsplit_once('/').map_or("", |(folder, _)| folder);
            for (path, bytes) in sheet_files(folder).iter().zip([&trio.dat, &trio.ext, &trio.two]) {
                put(stage, path, bytes, settled)?;
            }
            u32::try_from(size).or_else(|_| refuse("Larger than 4 GB. A USB cannot hold it"))
        };
        let sizes = each(library.songs.len(), watch, &|at, watch| one(at, watch).map_err(|fault| named(&library.songs[at].title, fault)));
        let early = early.map(|job| job.join().unwrap_or_else(|_| broken("The library could not be written")));
        (sizes, early)
    });
    for (song, size) in library.songs.iter_mut().zip(sizes?) {
        if !song.converted && song.size != size {
            return broken(format!("{} changed during the export", song.title));
        }
        song.size = size;
    }
    each(covers.len(), watch, &|at, watch| {
        watch.check()?;
        let [small, medium] = pictures(&covers[at]).map(|file| fs::read(&file).map_err(unread(&file)));
        let (small, medium) = (small?, medium?);
        for (path, bytes) in cover_files(&library.covers[&(at as u32 + 1)]).iter().zip([&small, &medium, &small, &medium]) {
            put(stage, path, bytes, settled)?;
        }
        Ok(())
    })?;
    let (books, one) = match bases_early {
        Some(made) => made?,
        None => bases(&library, &day)?,
    };
    for (name, bytes) in [("export.pdb", &books.main), ("exportExt.pdb", &books.tags), ("exportLibrary.db", &one)] {
        put(stage, &format!("/PIONEER/rekordbox/{name}"), bytes, settled)?;
    }
    for (name, bytes) in &extra {
        put(stage, &format!("/PIONEER/{name}"), bytes, settled)?;
    }
    check(stage, &library, watch)?;
    if settled {
        files::settle(&File::open(stage.join("PIONEER/rekordbox/exportLibrary.db"))?)?;
    }
    let bytes = library.songs.iter().map(|song| u64::from(song.size)).sum();
    Ok(Made { sheets: 3 * library.songs.len(), library, bytes })
}

#[cfg(test)]
mod tests;
