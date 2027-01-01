use cue_kernel::stems::{
    book::{Book, Head},
    song::Song,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const SCHEMA: u32 = 1;
const SONG: u64 = 60 << 20;

#[derive(Serialize, Deserialize, Clone)]
struct Place {
    size: u64,
    changed: i64,
    key: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Default)]
struct Use {
    last: u64,
    wanted: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct List {
    schema: u32,
    songs: BTreeMap<PathBuf, Place>,
    books: BTreeMap<String, Use>,
}

pub struct Shelf {
    folder: PathBuf,
    list: List,
    pub limit: u64,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn stamp(path: &Path) -> Option<(u64, i64)> {
    let info = fs::metadata(path).ok()?;
    Some((info.len(), info.mtime() * 1_000_000_000 + info.mtime_nsec()))
}

impl Shelf {
    pub fn open(folder: &Path) -> Result<Self, String> {
        fs::create_dir_all(folder).map_err(|why| format!("The stems folder cannot be used. {why}"))?;
        let file = folder.join("songs.json");
        let list = match fs::read(&file) {
            Ok(text) => match serde_json::from_slice::<List>(&text) {
                Ok(list) if list.schema == SCHEMA => list,
                Ok(list) if list.schema > SCHEMA => return Err("The stems need a newer NU CRATE.".into()),
                _ => {
                    let _ = fs::rename(&file, folder.join("songs.damaged.json"));
                    List::default()
                }
            },
            Err(_) => List::default(),
        };
        for name in fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
            if name.extension().is_some_and(|kind| kind == "part") {
                let _ = fs::remove_file(name);
            }
        }
        Ok(Shelf { folder: folder.into(), list: List { schema: SCHEMA, ..list }, limit: u64::MAX })
    }

    fn save(&self) {
        let part = self.folder.join("songs.json.part");
        if let Ok(text) = serde_json::to_vec(&self.list) {
            let _ = fs::write(&part, text).and_then(|_| fs::rename(&part, self.folder.join("songs.json")));
        }
    }

    fn file(&self, key: &str) -> PathBuf {
        self.folder.join(format!("{key}.stems"))
    }

    fn mark(&mut self, key: &str, wanted: bool) {
        let entry = self.list.books.entry(key.into()).or_default();
        (entry.last, entry.wanted) = (now(), entry.wanted || wanted);
        self.save();
    }

    pub fn known(&mut self, path: &Path, wanted: bool) -> Option<Book> {
        let place = self.list.songs.get(path)?.clone();
        if stamp(path) != Some((place.size, place.changed)) {
            return None;
        }
        let book = Book::open(&self.file(&place.key), true)?;
        self.mark(&place.key, wanted);
        Some(book)
    }

    pub fn take(&mut self, path: &Path, song: &Song, wanted: bool) -> io::Result<Book> {
        let key = song.key();
        if let Some((size, changed)) = stamp(path) {
            self.list.songs.insert(path.into(), Place { size, changed, key: key.clone() });
        }
        let head = Head { rate: song.rate, frames: song.frames() as u64 };
        let file = self.file(&key);
        let book = match Book::open(&file, true).filter(|book| book.head == head) {
            Some(book) => {
                book.mend()?;
                book
            }
            None => Book::create(&file, head)?,
        };
        self.mark(&key, wanted);
        Ok(book)
    }

    fn sizes(&self) -> Vec<(String, u64)> {
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        files
            .filter_map(|file| {
                let key = file.file_name().to_str()?.strip_suffix(".stems")?.to_owned();
                Some((key, file.metadata().ok()?.blocks() * 512))
            })
            .collect()
    }

    pub fn used(&self) -> (u64, usize) {
        let sizes = self.sizes();
        (sizes.iter().map(|(_, size)| size).sum(), sizes.len())
    }

    pub fn full(&self) -> bool {
        let old = now().saturating_sub(30 * 86400);
        let spare: u64 = self
            .sizes()
            .iter()
            .filter(|(key, _)| self.list.books.get(key).is_none_or(|book| !book.wanted || book.last < old))
            .map(|(_, size)| size)
            .sum();
        self.used().0 - spare + SONG > self.limit
    }

    pub fn tidy(&mut self, kept: &HashSet<PathBuf>) -> Vec<PathBuf> {
        let held: HashSet<&String> = self.list.songs.iter().filter(|(path, _)| kept.contains(*path)).map(|(_, place)| &place.key).collect();
        let mut sizes = self.sizes();
        let mut used: u64 = sizes.iter().map(|(_, size)| size).sum();
        if used <= self.limit {
            return vec![];
        }
        sizes.retain(|(key, _)| !held.contains(key));
        sizes.sort_by_key(|(key, _)| self.list.books.get(key).map_or((false, 0), |book| (book.wanted, book.last)));
        let mut gone = HashSet::new();
        for (key, size) in sizes {
            if used <= self.limit {
                break;
            }
            if fs::remove_file(self.file(&key)).is_ok() {
                used -= size;
                gone.insert(key);
            }
        }
        self.forget(|key| gone.contains(key))
    }

    fn forget(&mut self, gone: impl Fn(&String) -> bool) -> Vec<PathBuf> {
        let paths = self.list.songs.iter().filter(|(_, place)| gone(&place.key)).map(|(path, _)| path.clone()).collect();
        self.list.songs.retain(|_, place| !gone(&place.key));
        self.list.books.retain(|key, _| !gone(key));
        self.save();
        paths
    }

    pub fn delete(&mut self) {
        for (key, _) in self.sizes() {
            let _ = fs::remove_file(self.file(&key));
        }
        self.forget(|_| true);
    }
}
