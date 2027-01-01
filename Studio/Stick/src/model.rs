use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fmt, io, path::PathBuf};

pub type Result<T> = std::result::Result<T, Fault>;

#[derive(Debug)]
pub enum Fault {
    Stopped,
    Full,
    Locked,
    Gone,
    Source(PathBuf, io::Error),
    Disk(io::Error),
    Base(rusqlite::Error),
    Sound(String),
    Unreadable(String),
    Long { kind: &'static str, name: String },
    Refused(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped => out.write_str("Canceled"),
            Self::Full => out.write_str("Not enough room"),
            Self::Locked => out.write_str("The USB is write protected"),
            Self::Gone => out.write_str("The USB was removed"),
            Self::Source(path, error) => write!(out, "{} cannot be read. {error}", path.display()),
            Self::Disk(error) => error.fmt(out),
            Self::Base(error) => write!(out, "The library could not be read or written. {error}"),
            Self::Sound(text) | Self::Unreadable(text) | Self::Refused(text) => out.write_str(text),
            Self::Long { kind, name } => {
                let short: String = name.chars().take(60).collect();
                write!(out, "The text of the {kind} “{short}” is too long for older players")
            }
        }
    }
}

impl std::error::Error for Fault {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Source(_, error) | Self::Disk(error) => Some(error),
            Self::Base(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Fault {
    fn from(error: io::Error) -> Self {
        match error.raw_os_error() {
            Some(28) => Self::Full,
            Some(30) => Self::Locked,
            Some(5 | 6 | 19) => Self::Gone,
            _ => Self::Disk(error),
        }
    }
}

impl From<rusqlite::Error> for Fault {
    fn from(error: rusqlite::Error) -> Self {
        Self::Base(error)
    }
}

pub fn refuse<T>(text: impl Into<String>) -> Result<T> {
    Err(Fault::Refused(text.into()))
}

pub fn broken<T>(text: impl Into<String>) -> Result<T> {
    Err(Fault::Unreadable(text.into()))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cue {
    pub kind: u8,
    #[serde(rename = "time_ms")]
    pub at: u32,
    #[serde(rename = "loop_time_ms")]
    pub end: Option<u32>,
    #[serde(rename = "color_id")]
    pub shade: u8,
    #[serde(rename = "color_code")]
    pub code: u8,
    #[serde(rename = "comment")]
    pub note: String,
    #[serde(rename = "active_loop")]
    pub active: bool,
    #[serde(rename = "loop_numerator")]
    pub beats: u16,
    #[serde(rename = "loop_denominator")]
    pub per: u16,
}

impl Cue {
    pub fn plain(&self) -> bool {
        matches!(self.kind, 0 | 4)
    }

    pub fn slot(&self) -> u32 {
        match self.kind {
            0 | 4 => 0,
            1..=3 => self.kind.into(),
            kind => u32::from(kind) - 1,
        }
    }

    pub fn kind_of(slot: u32, active: bool) -> u8 {
        match slot {
            0 => if active { 4 } else { 0 },
            1..=3 => slot as u8,
            _ => (slot + 1).min(255) as u8,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Beat {
    pub at: u32,
    pub tempo: u16,
    pub count: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waves {
    pub pwav: Vec<u8>,
    pub pwv2: Vec<u8>,
    pub pwv3: Vec<u8>,
    pub pwv4: Vec<u8>,
    pub pwv5: Vec<u8>,
    pub pwv6: Vec<u8>,
    pub pwv7: Vec<u8>,
    pub gains: [u16; 3],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trio {
    pub dat: Vec<u8>,
    pub ext: Vec<u8>,
    pub two: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct People {
    pub album: String,
    pub remixer: String,
    pub original: String,
    pub composer: String,
    pub lyricist: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Song {
    pub id: u32,
    pub owner: u64,
    pub content: u64,
    pub title: String,
    pub subtitle: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub label: String,
    pub key: String,
    pub comment: String,
    pub isrc: String,
    pub people: People,
    pub path: String,
    pub analysis: String,
    pub cover: u32,
    pub size: u32,
    pub kind: u16,
    pub rate: u32,
    pub bits: u16,
    pub bitrate: u32,
    pub converted: bool,
    pub seconds: u16,
    pub tempo: u32,
    pub rating: u8,
    pub color: u8,
    pub year: u16,
    pub track: u32,
    pub disc: u16,
    pub plays: u16,
    pub released: String,
    pub created: String,
    pub added: String,
    pub link: u32,
    pub loads: bool,
    pub tags: Vec<u32>,
    pub cues: Option<Vec<Cue>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List {
    pub id: u32,
    pub parent: u32,
    pub order: u32,
    pub name: String,
    pub folder: bool,
    pub songs: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub id: u32,
    pub parent: u32,
    pub order: i64,
    pub name: String,
    pub folder: bool,
    pub songs: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tag {
    pub id: u32,
    pub parent: u32,
    pub order: i64,
    pub name: String,
    pub group: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Slot {
    pub id: u16,
    pub item: u16,
    pub order: u16,
    pub shown: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    pub name: String,
    pub background: u8,
    pub menus: Vec<Slot>,
    pub sorts: Vec<Slot>,
    pub column: Option<u16>,
    pub colors: [String; 8],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    pub songs: Vec<Song>,
    pub lists: Vec<List>,
    pub sessions: Vec<Session>,
    pub tags: Vec<Tag>,
    pub covers: BTreeMap<u32, String>,
    pub look: Look,
    pub owner: u32,
    pub names: Names,
    pub late: BTreeSet<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub artists: BTreeMap<u32, String>,
    pub albums: BTreeMap<u32, String>,
    pub genres: BTreeMap<u32, String>,
    pub labels: BTreeMap<u32, String>,
    pub keys: BTreeMap<u32, String>,
}
