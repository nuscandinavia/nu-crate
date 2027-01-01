use super::files::room;
use super::picture::KINDS;
use super::text::mend;
use crate::added::files::{ending, SONGS};
use std::collections::HashSet;
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, Write};
use std::path::{Component, Path, PathBuf};
use zip::ZipArchive;

const ENTRIES: usize = 20_000;
const SONG: u64 = 4 << 30;
const PICTURE: u64 = 60 << 20;
const WHOLE: u64 = 60 << 30;
const EXPANSION: u64 = 100;
const NEST: usize = 2;

pub(super) fn limit(packed: u64) -> u64 {
    packed.saturating_mul(EXPANSION).min(WHOLE)
}

#[derive(Debug, PartialEq)]
pub enum Stop {
    Empty,
    Locked,
    Broken,
    Large,
    Full,
    Disk,
}

impl Stop {
    pub fn why(&self) -> &'static str {
        match self {
            Stop::Empty => "empty",
            Stop::Locked => "locked",
            Stop::Broken => "broken",
            Stop::Large => "large",
            Stop::Full => "full",
            Stop::Disk => "disk",
        }
    }
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        if super::files::full(&error) { Stop::Full } else if matches!(error.kind(), io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidInput) { Stop::Broken } else { Stop::Disk }
    }
}

enum Kind {
    Song,
    Picture,
    Zip,
}

fn kind(path: &Path) -> Option<Kind> {
    let end = ending(path);
    let end = end.as_str();
    if SONGS.contains(&end) {
        Some(Kind::Song)
    } else if KINDS.contains(&end) {
        Some(Kind::Picture)
    } else {
        (end == "zip").then_some(Kind::Zip)
    }
}

fn named(raw: &[u8], given: &str) -> Option<PathBuf> {
    let text = std::str::from_utf8(raw).unwrap_or(given).replace('\\', "/");
    if text.contains('\0') || text.starts_with('/') {
        return None;
    }
    let mut out = PathBuf::new();
    for part in Path::new(&text).components() {
        match part {
            Component::Normal(name) => {
                let name = name.to_string_lossy();
                if name == "__MACOSX" || name.starts_with('.') {
                    return None;
                }
                let (stem, end) = name.rsplit_once('.').map_or((name.as_ref(), None), |(stem, end)| (stem, Some(end)));
                let stem = if stem.contains('_') { super::text::composed(stem) } else { mend(stem) };
                let stem = super::place::clean(&stem, false);
                let stem = if stem.is_empty() { "Song".to_owned() } else { stem };
                out.push(end.map_or(stem.clone(), |end| format!("{stem}.{end}")));
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    (out.components().count() > 0 && out.components().count() <= 12).then_some(out)
}

struct Out<'a> {
    to: &'a Path,
    songs: usize,
    remaining: u64,
    taken: HashSet<String>,
}

impl Out<'_> {
    fn spot(&mut self, path: PathBuf) -> PathBuf {
        let mut path = path;
        let stem = crate::added::files::stem(&path);
        let end = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        let mut more = 'b'..='z';
        while !self.taken.insert(crate::added::files::key(&path.to_string_lossy())) {
            let Some(letter) = more.next() else { break };
            path.set_file_name(format!("{stem} {letter}{end}"));
        }
        path
    }

    fn read(&mut self, archive: &mut ZipArchive<impl Read + Seek>, base: &Path, depth: usize) -> Result<(), Stop> {
        if archive.len() > ENTRIES {
            return Err(Stop::Large);
        }
        let mut wanted = Vec::new();
        let mut packed = 0u64;
        for at in 0..archive.len() {
            let entry = archive.by_index_raw(at).map_err(|_| Stop::Broken)?;
            if entry.is_dir() || entry.unix_mode().is_some_and(|m| m & 0o170_000 == 0o120_000) {
                continue;
            }
            let Some(path) = named(entry.name_raw(), entry.name()) else { continue };
            let Some(kind) = kind(&path) else { continue };
            if entry.encrypted() {
                return Err(Stop::Locked);
            }
            if matches!(kind, Kind::Picture) && entry.size() > PICTURE {
                continue;
            }
            if entry.size() > SONG {
                return Err(Stop::Large);
            }
            packed = packed.saturating_add(entry.compressed_size());
            wanted.push((at, path, kind, entry.size()));
        }
        let need: u64 = wanted.iter().map(|w| w.3).sum();
        if need > self.remaining || need > limit(packed) {
            return Err(Stop::Large);
        }
        if !room(self.to, need) {
            return Err(Stop::Full);
        }
        self.remaining -= need;
        for (at, path, kind, size) in wanted {
            let mut entry = archive.by_index(at).map_err(|error| match error {
                zip::result::ZipError::UnsupportedArchive(_) => Stop::Locked,
                _ => Stop::Broken,
            })?;
            let nested = matches!(kind, Kind::Zip);
            let path = base.join(path);
            let inside = path.with_extension("");
            let spot = self.to.join(if nested { PathBuf::from(format!("nested-{depth}-{at}.zip")) } else { self.spot(path) });
            if let Some(folder) = spot.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let mut file = OpenOptions::new().write(true).create_new(true).open(&spot)?;
            let count = io::copy(&mut (&mut entry).take(size + 1), &mut file)?;
            if count != size {
                return Err(Stop::Broken);
            }
            file.flush()?;
            super::files::safe(&file)?;
            super::engine::stop("unpacking");
            drop(entry);
            if nested {
                self.remaining += count;
                let done = if depth < NEST { File::open(&spot).ok().and_then(|f| ZipArchive::new(BufReader::new(f)).ok()).map_or(Ok(()), |mut inner| self.read(&mut inner, &inside, depth + 1)) } else { Ok(()) };
                std::fs::remove_file(&spot)?;
                match done {
                    Err(Stop::Broken | Stop::Locked) => {}
                    done => done?,
                }
                continue;
            }
            if matches!(kind, Kind::Song) {
                self.songs += 1;
            }
        }
        Ok(())
    }
}

pub fn open(from: &Path, to: &Path) -> Result<usize, Stop> {
    let file = File::open(from)?;
    let remaining = limit(file.metadata()?.len());
    let mut archive = ZipArchive::new(BufReader::new(file)).map_err(|_| Stop::Broken)?;
    let any = archive.file_names().any(|name| kind(Path::new(name)).is_some_and(|k| !matches!(k, Kind::Picture)) && !name.starts_with("__MACOSX"));
    if !any {
        return Err(Stop::Empty);
    }
    std::fs::create_dir_all(to)?;
    let mut out = Out { to, songs: 0, remaining, taken: HashSet::new() };
    out.read(&mut archive, Path::new(""), 0)?;
    if out.songs == 0 { Err(Stop::Empty) } else { Ok(out.songs) }
}

pub fn songs(folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    let mut open = vec![folder.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                open.push(path);
            } else if SONGS.contains(&ending(&path).as_str()) {
                all.push(path);
            }
        }
    }
    all.sort();
    all
}
