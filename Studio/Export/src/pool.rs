use crate::{
    audio::{Checked, Facts, Ready, Track},
    finger::{self, Print},
    ledger::Ledger,
    plan, private_folder,
    progress::Canceled,
    scratch, Result,
};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};
use stick::{
    hand::{self, Room},
    sound::{self, Aim},
    work::each,
};

type Once<T> = OnceLock<std::result::Result<T, String>>;

fn once<T: Clone>(cell: &Once<T>, make: impl FnOnce() -> Result<T>) -> Result<T> {
    cell.get_or_init(|| make().map_err(|error| error.to_string())).clone().map_err(Into::into)
}

pub struct Source {
    pub id: u64,
    pub track: Track,
    pub recipe: String,
    pub source: (PathBuf, u64, i64),
    checked: OnceLock<(Checked, Option<Facts>)>,
    print: Once<Print>,
    ready: [Once<Arc<Ready>>; 2],
    turned: Once<(PathBuf, Aim)>,
}

impl Source {
    pub fn print(&self) -> Result<Print> {
        once(&self.print, || finger::print(&mut File::open(&self.track.path)?))
    }

    pub fn ready(&self, analyzed: bool) -> Result<Arc<Ready>> {
        once(&self.ready[usize::from(analyzed)], || self.track.ready(analyzed).map(Arc::new))
    }

    pub fn turned(&self, folder: &Path) -> Result<(PathBuf, Aim)> {
        once(&self.turned, || {
            let path = &self.track.path;
            let aim = Aim::of(&sound::look(path)?);
            let folder = folder.join(format!("turned-{:010}", self.id));
            hand::folders(&folder)?;
            let output = folder.join(format!("{}.{}", path.file_stem().unwrap_or_default().to_string_lossy(), aim.extension()));
            sound::turn(path, &output, aim, Some(u32::MAX.into()), &Canceled, &mut |_| {})?;
            Ok((output, aim))
        })
    }
}

pub fn prepare(songs: &[(&Source, bool, bool)], folder: &Path) -> Result<()> {
    each(songs.len(), &Canceled, &|at, _| {
        let (song, analyzed, turned) = songs[at];
        let _ = song.ready(analyzed);
        if turned {
            let _ = song.turned(folder);
        }
        Ok(())
    })?;
    Ok(())
}

pub struct Song {
    base: Arc<Source>,
    known: bool,
}

impl Deref for Song {
    type Target = Source;
    fn deref(&self) -> &Source {
        &self.base
    }
}

impl Song {
    pub fn checked(&self) -> Option<&(Checked, Option<Facts>)> {
        (!self.known).then(|| self.base.checked.get_or_init(|| self.track.examine()))
    }
}

struct Slot {
    value: Mutex<Option<Value>>,
    made: Once<Arc<Source>>,
}

pub struct Pool {
    home: Room,
    edited: BTreeSet<String>,
    slots: BTreeMap<u64, Slot>,
}

pub fn number(value: &Value) -> Option<u64> {
    value["id"].as_str().and_then(|id| id.parse().ok()).or_else(|| value["id"].as_u64())
}

impl Pool {
    pub fn new(values: Vec<Value>, edited: BTreeSet<String>) -> Result<Self> {
        let home = private_folder(&scratch()?, "nu-crate-update-")?;
        let mut slots = BTreeMap::new();
        for value in values {
            let id = number(&value).filter(|id| *id != 0 && u32::try_from(*id).is_ok()).ok_or("Content ID is outside the Device Library range")?;
            if slots.insert(id, Slot { value: Mutex::new(Some(value)), made: OnceLock::new() }).is_some() {
                return Err("Include shared tracks just once in the track table".into());
            }
        }
        Ok(Self { home, edited, slots })
    }

    pub fn folder(&self) -> &Path {
        self.home.path()
    }

    fn source(&self, id: u64) -> Result<Arc<Source>> {
        let slot = self.slots.get(&id).ok_or("A chosen track is unavailable")?;
        once(&slot.made, || {
            let value = slot.value.lock().map_err(|_| "Could not read every song")?.take().ok_or("Could not read every song")?;
            let mut track = Track::deserialize(&value)?;
            track.edited = self.edited.contains(&id.to_string());
            let (recipe, source) = plan::recipe(&value, &track)?;
            Ok(Arc::new(Source { id, track, recipe, source, checked: OnceLock::new(), print: OnceLock::new(), ready: Default::default(), turned: OnceLock::new() }))
        })
    }

    pub fn songs(&self, ids: &[u64], ledger: &Ledger, again: &BTreeSet<u64>) -> Result<Vec<Song>> {
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6);
        let size = ids.len().div_ceil(workers).max(1);
        let one = |id: &u64| -> Result<Song> {
            crate::progress::check()?;
            let base = self.source(*id)?;
            let known = !again.contains(id) && ledger.tracks.get(&id.to_string()).is_some_and(|entry| entry.recipe == base.recipe);
            let song = Song { base, known };
            song.checked();
            Ok(song)
        };
        std::thread::scope(|scope| {
            let jobs = ids.chunks(size).map(|part| scope.spawn(|| part.iter().map(one).map(|song| song.map_err(|e| e.to_string())).collect::<Vec<_>>())).collect::<Vec<_>>();
            let mut out = Vec::with_capacity(ids.len());
            for job in jobs {
                for song in job.join().map_err(|_| "Could not read every song")? {
                    out.push(song?);
                }
            }
            Ok(out)
        })
    }
}
