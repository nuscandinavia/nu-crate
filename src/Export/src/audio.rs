use crate::{loops::{self, CueLoops, CueName}, names::Names, Result};
use serde::{Deserialize, Serialize};
use stick::{
    anlz::{self, Change, File as Anlz},
    model::{Beat, Cue, People, Song, Trio},
    sound::{self, Aim, Block, Kind, Stream},
    waves::Waver,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    id: serde_json::Value,
    pub path: PathBuf,
    pub title: String,
    bpm: f64,
    duration: f64,
    first: Option<f64>,
    first_number: Option<u16>,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    album: String,
    #[serde(default)]
    genre: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    comment: String,
    #[serde(default)]
    rating: u8,
    #[serde(default)]
    color: u8,
    #[serde(default)]
    released: String,
    #[serde(default)]
    album_artist: Option<String>,
    #[serde(default)]
    remixer: Option<String>,
    #[serde(default)]
    original_artist: Option<String>,
    #[serde(default)]
    composer: Option<String>,
    #[serde(default)]
    lyricist: Option<String>,
    #[serde(default)]
    subtitle: Option<String>,
    #[serde(default)]
    isrc: Option<String>,
    #[serde(default)]
    year: Option<u16>,
    #[serde(default)]
    track: Option<u32>,
    #[serde(default)]
    disc: Option<u16>,
    #[serde(default)]
    date_added: String,
    #[serde(default)]
    protected: bool,
    artwork: Option<PathBuf>,
    anlz: Option<PathBuf>,
    hot: Option<BTreeMap<String, f64>>,
    memory: Option<Vec<f64>>,
    #[serde(default)]
    pink_hot: Vec<String>,
    #[serde(default)]
    pink_memory: Vec<f64>,
    raw_cues: Option<Vec<Cue>>,
    #[serde(default)]
    cue_colors: Option<CueColors>,
    #[serde(default)]
    cue_loops: Option<CueLoops>,
    #[serde(default)]
    manual_colors: Option<BTreeMap<String, bool>>,
    #[serde(default)]
    cue_names: Option<Vec<CueName>>,
    #[serde(default)]
    pub my_tags: Option<Vec<u64>>,
    #[serde(default)]
    pub changed: Option<f64>,
    #[serde(skip)]
    pub edited: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Facts {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub genre: String,
    pub label: String,
    pub key: String,
    pub comment: String,
    pub released: String,
    pub added: String,
    pub bpm: u32,
    pub rating: u8,
    pub color: u8,
    pub tags: Option<Vec<u64>>,
    pub cues: Option<Vec<Cue>>,
    pub grid: String,
    pub wave: String,
    pub cover: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub names: Option<Names>,
}

pub fn beats(grid: &[Beat]) -> String {
    let mut hash = blake3::Hasher::new();
    for beat in grid {
        hash.update(&beat.at.to_le_bytes());
        hash.update(&beat.tempo.to_le_bytes());
        hash.update(&beat.count.to_le_bytes());
    }
    hash.finalize().to_hex().to_string()
}

pub fn wave(dat: &Anlz) -> String {
    dat.part(b"PWAV").map_or_else(String::new, |bytes| blake3::hash(bytes).to_hex().to_string())
}

pub fn picture(image: &Path, medium: bool) -> PathBuf {
    let other = image.with_file_name(if medium { "artwork_m.jpg" } else { "artwork_s.jpg" });
    if other.is_file() { other } else { image.to_owned() }
}

#[derive(Deserialize, Clone)]
struct CueColors {
    hot: BTreeMap<String, u8>,
    memory: Vec<CueMark>,
}
#[derive(Deserialize, Clone)]
struct CueMark {
    at: f64,
    color: u8,
}
impl CueColors {
    fn paint(&self, cues: &mut [Cue]) -> Result<()> {
        if self.hot.values().any(|&code| code > 62) || self.memory.iter().any(|mark| mark.color > 8) {
            return Err("Unsupported cue color".into());
        }
        for cue in cues {
            if cue.kind == 0 {
                let mark = self.memory.iter().find(|mark| (mark.at * 1000.).round() == f64::from(cue.at));
                cue.shade = mark.map_or(cue.shade, |mark| mark.color);
            } else if !cue.plain() {
                let slot = char::from(b'@' + cue.slot() as u8).to_string();
                cue.code = self.hot.get(&slot).copied().unwrap_or(cue.code);
            }
        }
        Ok(())
    }
}

const LINK: u32 = 0x000c_0700;

#[derive(Default)]
pub struct Checked {
    pub bytes: u64,
    pub limited: bool,
    pub bare: bool,
    pub seconds: u32,
    pub problem: Option<(&'static str, String)>,
}

pub type Stamp = (u64, u64, u64, i64, i64);

pub fn stamp(path: &Path) -> Result<Stamp> {
    let m = fs::symlink_metadata(path)?;
    if !path.is_absolute() || !m.is_file() || m.len() == 0 {
        return Err("Expected an absolute regular file path".into());
    }
    Ok((m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}

pub(crate) fn grid(anchor: f64, number: u16, tempo: u16, duration_ms: u32) -> Result<Vec<Beat>> {
    if !(1..=4).contains(&number)
        || !anchor.is_finite()
        || anchor.abs() > f64::from(duration_ms) / 1000.0
        || tempo == 0
    {
        return Err("Invalid static beat anchor".into());
    }
    let step = 6_000_000.0 / f64::from(tempo);
    // Calculate absolute times from the downbeat. Never add rounded intervals.
    let ms = anchor * 1000.0;
    let start = (-ms / step).floor() as i64;
    let mut beats = vec![];
    for i in start.. {
        let time = (ms + i as f64 * step).round();
        if time < 0.0 {
            continue;
        }
        if time >= f64::from(duration_ms) {
            break;
        }
        beats.push(Beat {
            at: time as u32,
            tempo,
            count: ((i + i64::from(number) - 1).rem_euclid(4) + 1) as u16,
        });
    }
    if beats.is_empty() {
        return Err("No beats in this track".into());
    }
    Ok(beats)
}

enum Analysis {
    Reuse(Trio),
    Regrid(Trio, Vec<Beat>),
    Generate(Vec<Beat>),
}

#[derive(Clone)]
pub enum Sheets {
    Kept(PathBuf),
    Moved(PathBuf, Arc<Vec<Beat>>),
    Made(Arc<Trio>),
}

fn trio(source: &Path) -> Result<Trio> {
    let part = |kind: &str| read_analysis(&source.with_extension(kind));
    Ok(Trio { dat: read_analysis(source)?, ext: part("EXT")?, two: part("2EX")? })
}

impl Sheets {
    pub fn read(&self) -> Result<Trio> {
        match self {
            Self::Kept(source) => trio(source),
            Self::Moved(source, beats) => {
                let old = trio(source)?;
                let path = Anlz::read(&old.dat)?.path().unwrap_or_default();
                Ok(anlz::turn(&old, &Change { path: &path, beats: Some(beats), ..Default::default() })?)
            }
            Self::Made(made) => Ok(Trio::clone(made)),
        }
    }
}

fn read_analysis(path: &Path) -> Result<Vec<u8>> {
    if stamp(path)?.2 > 64 * 1024 * 1024 {
        return Err("Oversized analysis file".into());
    }
    Ok(fs::read(path)?)
}

fn generated(path: &Path, beats: &[Beat], facts: &sound::Facts, duration_ms: u32) -> Result<Trio> {
    let mut stream = Stream::open(path)?;
    let rate = u64::from(facts.rate);
    if stream.rate() != facts.rate {
        return Err("Sample rate changed".into());
    }
    let mut waver = Waver::new(facts.rate);
    let (mut block, mut pairs, mut count) = (Block::default(), vec![], 0);
    while stream.next(&mut block)? {
        crate::progress::check()?;
        count += block.len() as u64;
        if count > rate * (u64::from(duration_ms) / 1000 + 2) {
            return Err("Audio exceeds declared length".into());
        }
        block.pairs(&mut pairs);
        waver.push(&pairs);
    }
    let exact = !matches!(facts.kind, Kind::Mp3 | Kind::Aac);
    let millis = count * 1000 / rate;
    if count == 0
        || facts.frames.is_some_and(|n| exact && n.abs_diff(count) > 2048)
        || millis.abs_diff(u64::from(duration_ms)) > 1050
    {
        return Err("Audio and declared track duration disagree".into());
    }
    author(path, beats, &waver.finish())
}

pub(crate) fn author(path: &Path, beats: &[Beat], waves: &stick::model::Waves) -> Result<Trio> {
    let name = path.file_name().and_then(|name| name.to_str()).ok_or("Invalid audio path")?;
    Ok(anlz::fresh(&format!("?/{name}"), beats, waves))
}

#[derive(Clone)]
pub struct Ready {
    pub song: Song,
    pub sheets: Option<Sheets>,
    pub cover: Option<PathBuf>,
    pub plays: bool,
    pub aim: Aim,
}

impl Ready {
    pub fn trio(&self) -> Result<Option<Trio>> {
        self.sheets.as_ref().map(Sheets::read).transpose()
    }
}

impl Track {
    pub fn names(&self) -> Names {
        let text = |value: &Option<String>| value.as_deref().unwrap_or("").trim().to_owned();
        Names {
            album_artist: if self.album.is_empty() { String::new() } else { text(&self.album_artist) },
            remixer: text(&self.remixer),
            original_artist: text(&self.original_artist),
            composer: text(&self.composer),
            lyricist: text(&self.lyricist),
            subtitle: text(&self.subtitle),
            isrc: text(&self.isrc),
            year: self.year.filter(|year| *year > 0).or_else(|| self.released.get(..4)?.parse().ok()).unwrap_or(0),
            track: self.track.unwrap_or(0),
            disc: self.disc.unwrap_or(0),
        }
    }
    pub fn content_id(&self) -> Result<u64> {
        let id = match self.id.as_str() {
            Some(s) => s.parse()?,
            None => self.id.as_u64().ok_or("Invalid content ID")?,
        };
        if id == 0 || id > u64::from(u32::MAX) {
            return Err("Content ID is outside the Device Library range".into());
        }
        Ok(id)
    }

    pub fn companions(&self) -> u64 {
        17 * crate::CLUSTER + match self.analyzed(crate::CLUSTER) { 0 => 5 * crate::CLUSTER, size => size }
    }

    pub fn extras(&self, cluster: u64) -> u64 {
        10 * cluster + 256 * 1024 + match self.analyzed(cluster) { 0 => 384 * 1024, size => size }
    }

    fn analyzed(&self, cluster: u64) -> u64 {
        let files = self.anlz.iter().flat_map(|dat| ["DAT", "EXT", "2EX"].map(|kind| dat.with_extension(kind)));
        files.filter_map(|file| fs::metadata(file).ok()).map(|m| m.len().div_ceil(cluster) * cluster).sum()
    }

    pub fn cues(&self, end: u32, tempo: u16) -> Result<Option<Vec<Cue>>> {
        let mut cues = self.placed(end, tempo)?;
        let Some(cues) = cues.as_mut().filter(|_| !self.fixed()) else { return Ok(cues) };
        let raw = self.raw_cues.as_deref();
        if self.protected {
            loops::carry(cues, raw.ok_or("Protected track requires original cue data")?, self.manual_colors.as_ref().unwrap_or(&BTreeMap::new()))?;
        }
        if let Some(colors) = &self.cue_colors {
            colors.paint(cues)?;
        }
        if self.protected || self.cue_loops.is_some() {
            loops::stretch(cues, self.cue_loops.as_ref(), raw.unwrap_or_default(), end)?;
        }
        loops::name(cues, raw.unwrap_or_default(), self.cue_names.as_deref());
        Ok(Some(std::mem::take(cues)))
    }

    fn fixed(&self) -> bool {
        self.protected && !self.edited
    }

    fn placed(&self, end: u32, tempo: u16) -> Result<Option<Vec<Cue>>> {
        if self.fixed() {
            let mut cues = self
                .raw_cues
                .clone()
                .ok_or("Protected track requires original cue data")?;
            for c in &mut cues {
                c.note = loops::whole(std::mem::take(&mut c.note));
                if c.kind > 17 || c.at >= end || c.shade > 8 {
                    return Err("Unsupported protected cue".into());
                }
                if c.end.is_none() && c.per > 0 && c.beats > 0 {
                    let divisor = u64::from(c.per) * u64::from(tempo);
                    let len = (u64::from(c.beats) * 6_000_000 + divisor / 2) / divisor;
                    c.end = Some((u64::from(c.at) + len).try_into()?);
                }
                if c.end.is_some_and(|v| v <= c.at || v > end)
                    || (c.active && c.end.is_none())
                {
                    return Err("Invalid protected loop".into());
                }
            }
            return Ok(Some(cues));
        }
        if self.hot.is_none()
            && self.memory.is_none()
            && self.pink_memory.is_empty()
            && self.pink_hot.is_empty()
        {
            return Ok(None);
        }
        let hot = self.hot.as_ref().ok_or("Supply both hot and memory cues")?;
        let memory = self
            .memory
            .as_ref()
            .ok_or("Supply both hot and memory cues")?;
        let to_ms = |v: f64| -> Result<u32> {
            let ms = (v * 1000.).round();
            if !v.is_finite() || v < 0. || ms >= f64::from(end) {
                return Err("Cue outside audio duration".into());
            }
            Ok(ms as u32)
        };
        let mut out = vec![];
        if memory.len() > 10 || self.pink_hot.iter().any(|k| !hot.contains_key(k)) {
            return Err("Inconsistent cue layout".into());
        }
        let mut pink = self
            .pink_memory
            .iter()
            .map(|&t| to_ms(t))
            .collect::<Result<BTreeSet<_>>>()?;
        let mut times = BTreeSet::new();
        for &time in memory {
            let time_ms = to_ms(time)?;
            if !times.insert(time_ms) {
                return Err("Duplicate memory cue".into());
            }
            out.push(Cue {
                kind: 0,
                at: time_ms,
                shade: if pink.remove(&time_ms) { 1 } else { 7 },
                ..Default::default()
            });
        }
        if !pink.is_empty() {
            return Err("Unknown pink memory cue".into());
        }
        out.sort_by_key(|q| q.at);
        for (k, &time) in hot {
            let [b'A'..=b'H'] = k.as_bytes() else {
                return Err("Unsupported hot cue slot".into());
            };
            let slot = k.as_bytes()[0] - b'A' + 1;
            out.push(Cue {
                kind: slot + u8::from(slot >= 4),
                at: to_ms(time)?,
                code: if self.pink_hot.contains(k) { 45 } else { 1 },
                ..Default::default()
            });
        }
        // The editor represents the two NU colors. Preserve the user's other
        // palette entries when the compact layout still matches its source.
        if let Some(raw) = &self.raw_cues {
            let describe = |c: &Cue| {
                (
                    c.kind,
                    c.at,
                    if c.plain() {
                        c.shade == 1
                    } else {
                        c.code == 45
                    },
                )
            };
            if raw.len() == out.len()
                && raw.iter().all(|q| {
                    q.shade <= 8
                        && q.end.is_none()
                        && !q.active
                        && q.note.is_empty()
                        && q.beats == 0
                        && q.per == 0
                })
                && raw.iter().map(describe).collect::<BTreeSet<_>>()
                    == out.iter().map(describe).collect::<BTreeSet<_>>()
            {
                return Ok(Some(raw.clone()));
            }
        }
        Ok(Some(out))
    }

    fn plan(&self, tempo: u16, duration_ms: u32) -> Result<Analysis> {
        let grid = self
            .first
            .map(|v| grid(v, self.first_number.unwrap_or(1), tempo, duration_ms))
            .transpose()?;
        if let Some(source) = self.anlz() {
            let trio = trio(source)?;
            let [dat, ext, two] = [&trio.dat, &trio.ext, &trio.two].map(|bytes| Anlz::read(bytes));
            let (dat, ext, two) = (dat?, ext?, two?);
            let old = dat.beats().ok_or("No beatgrid in provided analysis")?;
            if old.is_empty() {
                return Err("Empty analysis grid".into());
            }
            if dat.path().as_deref().and_then(|p| Path::new(p).file_name()) != self.path.file_name() {
                return Err("Analysis belongs to another file".into());
            }
            if old.iter().any(|b| b.tempo != old[0].tempo)
                || (old[0].tempo != tempo && (grid.is_none() || self.fixed()))
            {
                return Err("Different original tempo or a variable grid needs review".into());
            }
            if dat.part(b"PWAV").is_none() || ext.part(b"PWV5").is_none() || two.part(b"PWV7").is_none() {
                return Err("Missing source waveforms".into());
            }
            let Some(new) = grid.filter(|proposed| !anlz::same_grid(&old, proposed)) else {
                return Ok(Analysis::Reuse(trio));
            };
            if self.fixed() {
                return Err("Protected track requires its original grid".into());
            }
            Ok(Analysis::Regrid(trio, new))
        } else if self.protected {
            Err("Protected track lacks original analysis".into())
        } else {
            Ok(Analysis::Generate(
                grid.ok_or("Supply a downbeat or original analysis")?,
            ))
        }
    }

    fn sheets(&self, facts: &sound::Facts, tempo: u16, duration_ms: u32) -> Result<Sheets> {
        let source = || self.anlz().cloned().unwrap_or_default();
        Ok(match self.plan(tempo, duration_ms)? {
            Analysis::Reuse(_) => Sheets::Kept(source()),
            Analysis::Regrid(_, beats) => Sheets::Moved(source(), Arc::new(beats)),
            Analysis::Generate(beats) => Sheets::Made(Arc::new(generated(&self.path, &beats, facts, duration_ms)?)),
        })
    }

    fn probe(&self) -> Result<(sound::Facts, u32)> {
        if self.title.is_empty()
            || self.rating > 5
            || self.color > 8
            || !(10.0..=500.0).contains(&self.bpm)
            || !(1.0..=65535.).contains(&self.duration)
        {
            return Err("Invalid title, rating, color, tempo or duration".into());
        }
        let facts = sound::look(&self.path)?;
        let actual = facts.frames.map_or(self.duration, |frames| frames as f64 / f64::from(facts.rate));
        if (actual - self.duration).abs() > 1.05 {
            return Err("Track and audio durations disagree".into());
        }
        Ok((facts, (actual * 1000.).round() as u32))
    }

    pub fn rating(&self) -> u32 {
        self.rating.into()
    }

    pub fn color(&self) -> u32 {
        self.color.into()
    }

    pub fn cover(&self) -> Option<PathBuf> {
        let beside = || self.path.parent().map(|folder| folder.join("cover.jpg"));
        let chosen = self.artwork.clone().filter(|file| !file.as_os_str().is_empty());
        chosen.into_iter().chain(beside()).find(|file| stamp(file).is_ok())
    }

    pub fn tags(&self) -> Option<Vec<u64>> {
        let mut tags = self.my_tags.clone()?;
        tags.sort_unstable();
        tags.dedup();
        Some(tags)
    }

    pub fn anlz(&self) -> Option<&PathBuf> {
        self.anlz.as_ref().filter(|file| !file.as_os_str().is_empty())
    }

    fn facts(&self, analysis: &Analysis, cues: Option<Vec<Cue>>) -> Result<Facts> {
        let (grid, wave) = match analysis {
            Analysis::Reuse(trio) => {
                let dat = Anlz::read(&trio.dat)?;
                (beats(&dat.beats().unwrap_or_default()), wave(&dat))
            }
            Analysis::Regrid(trio, new) => (beats(new), wave(&Anlz::read(&trio.dat)?)),
            Analysis::Generate(new) => (beats(new), String::new()),
        };
        let cover = self.cover().map(|file| fs::read(picture(&file, true))).transpose()?;
        Ok(Facts {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            genre: self.genre.clone(),
            label: self.label.clone(),
            key: self.key.clone(),
            comment: self.comment.clone(),
            released: self.released.clone(),
            added: self.date_added.clone(),
            bpm: (self.bpm * 100.).round() as u32,
            rating: self.rating,
            color: self.color,
            tags: self.tags(),
            names: Some(self.names()),
            cues,
            grid,
            wave,
            cover: cover.map_or_else(String::new, |bytes| blake3::hash(&bytes).to_hex().to_string()),
        })
    }

    pub fn examine(&self) -> (Checked, Option<Facts>) {
        let Ok((_, _, size, ..)) = stamp(&self.path) else {
            let problem = Some(("missing", "File not found".into()));
            return (Checked { problem, ..Default::default() }, None);
        };
        let mut out = Checked {
            bytes: size,
            bare: !self.title.trim().is_empty()
                && self.hot.as_ref().is_none_or(BTreeMap::is_empty)
                && self.memory.as_ref().is_none_or(Vec::is_empty),
            ..Default::default()
        };
        let (facts, end) = match self.probe() {
            Ok(found) => found,
            Err(e) => {
                out.problem = Some(("audio", e.to_string()));
                return (out, None);
            }
        };
        out.limited = !facts.plays;
        out.seconds = end / 1000;
        let tempo = (self.bpm * 100.).round() as u16;
        let facts = match (self.plan(tempo, end), self.cues(end, tempo)) {
            (Err(e), _) => Err(("grid", e.to_string())),
            (_, Err(e)) => Err(("cues", e.to_string())),
            (Ok(plan), Ok(cues)) => self.facts(&plan, cues).map_err(|e| ("grid", e.to_string())),
        };
        match facts {
            Ok(facts) => (out, Some(facts)),
            Err(problem) => {
                out.problem = Some(problem);
                (out, None)
            }
        }
    }

    pub fn check(&self) -> Checked {
        self.examine().0
    }

    pub fn ready(&self, analyzed: bool) -> Result<Ready> {
        let (facts, end) = self.probe()?;
        let tempo = (self.bpm * 100.).round() as u16;
        let cues = self.cues(end, tempo)?;
        let sheets = analyzed.then(|| self.sheets(&facts, tempo, end)).transpose()?;
        let names = self.names();
        let song = Song {
            content: u32::try_from(self.content_id()?)?.into(),
            title: self.title.clone(),
            subtitle: names.subtitle,
            artist: self.artist.clone(),
            album: self.album.clone(),
            genre: self.genre.clone(),
            label: self.label.clone(),
            key: self.key.clone(),
            comment: self.comment.clone(),
            isrc: names.isrc,
            people: People {
                album: names.album_artist,
                remixer: names.remixer,
                original: names.original_artist,
                composer: names.composer,
                lyricist: names.lyricist,
            },
            size: u32::try_from(fs::metadata(&self.path)?.len()).unwrap_or(0),
            kind: sound::number(&self.path, &facts),
            rate: facts.rate,
            bits: facts.bits.unwrap_or(0).try_into()?,
            seconds: self.duration.round() as u16,
            tempo: u32::from(tempo),
            rating: self.rating,
            color: self.color,
            year: names.year,
            track: names.track,
            disc: names.disc,
            released: self.released.clone(),
            added: self.date_added.clone(),
            link: LINK,
            loads: cues.iter().flatten().any(|cue| !cue.plain()),
            tags: self.tags().unwrap_or_default().into_iter().map(u32::try_from).collect::<std::result::Result<_, _>>()?,
            cues,
            ..Default::default()
        };
        Ok(Ready { song, sheets, cover: self.cover(), plays: facts.plays, aim: Aim::of(&facts) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn grid_handles_late_and_negative_downbeats() {
        let beats = grid(1.0, 1, 12000, 4000).unwrap();
        assert_eq!((beats[0].count, beats[0].at), (3, 0));
        assert_eq!(beats, grid(-1.0, 1, 12000, 4000).unwrap());
        assert_eq!(beats, grid(0.0, 3, 12000, 4000).unwrap());
        let long = grid(0.171, 1, 17400, 600000).unwrap();
        assert_eq!(long[1653].at, 570171);
    }

    #[test]
    fn preserves_late_original_grid_and_honors_small_edits() {
        let original = grid(1.0, 1, 12000, 4000).unwrap();
        let late = &original[3..7];
        assert!(anlz::same_grid(late, &original));
        assert!(!anlz::same_grid(late, &grid(1.001, 1, 12000, 4000).unwrap()));
        assert!(!anlz::same_grid(late, &grid(1.0, 2, 12000, 4000).unwrap()));
    }

    #[test]
    fn manual_colors_survive_unedited_slots() {
        let t: Track = serde_json::from_value(json!({
            "id":1,"path":"/unused","title":"fixture","bpm":140,"duration":12,
            "hot":{"D":1.0},"memory":[1.0],"rawCues":[
                Cue{kind:5,at:1000,code:21,..Default::default()},
                Cue{kind:0,at:1000,shade:2,..Default::default()}
            ]
        }))
        .unwrap();
        let cues = t.cues(12000, 14000).unwrap().unwrap();
        assert_eq!(
            (cues[0].slot(), cues[0].code, cues[1].shade),
            (4, 21, 2)
        );
        let mut changed = t;
        changed.pink_hot.push("D".into());
        let cues = changed.cues(12000, 14000).unwrap().unwrap();
        assert_eq!(cues[1].code, 45);
    }

    #[test]
    fn chosen_colors_use_the_codes_of_rekordbox() {
        let make = |more: serde_json::Value| -> Track {
            let mut track = json!({"id":1,"path":"/unused","title":"fixture","bpm":140,"duration":12,
                "hot":{"C":0.5,"D":1.0},"memory":[0.5,1.0,2.0004],"pinkHot":["C"],"pinkMemory":[1.0]});
            track.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            serde_json::from_value(track).unwrap()
        };
        let read = |track: &Track| track.cues(12000, 14000).unwrap().unwrap().iter()
            .map(|c| (c.slot(), if c.plain() { c.shade } else { c.code })).collect::<Vec<_>>();
        let plain = [(0, 7), (0, 1), (0, 7), (3, 45), (4, 1)];
        assert_eq!(read(&make(json!({}))), plain);
        assert_eq!(read(&make(json!({"cueColors": null}))), plain);
        let colors = json!({"hot":{"C":42,"D":22},"memory":[{"at":0.5,"color":0},{"at":2.0004,"color":3}]});
        assert_eq!(read(&make(json!({"cueColors": colors}))), [(0, 0), (0, 1), (0, 3), (3, 42), (4, 22)]);
        let raw = [(3, 500, 0, 45), (5, 1000, 0, 21), (0, 500, 5, 0), (0, 1000, 1, 0), (0, 2000, 6, 0)]
            .map(|(kind, at, shade, code)| Cue{kind,at,shade,code,..Default::default()});
        assert_eq!(read(&make(json!({"rawCues": raw}))), [(3, 45), (4, 21), (0, 5), (0, 1), (0, 6)]);
        let one = json!({"hot":{"C":42},"memory":[{"at":1.0,"color":8}]});
        assert_eq!(read(&make(json!({"rawCues": raw, "cueColors": one}))), [(3, 42), (4, 21), (0, 5), (0, 8), (0, 6)]);
        assert_eq!(read(&make(json!({"rawCues": raw, "cueColors": one, "protected": true}))), [(3, 45), (4, 21), (0, 5), (0, 1), (0, 6)]);
        for bad in [json!({"hot":{"C":63},"memory":[]}), json!({"hot":{},"memory":[{"at":1.0,"color":9}]})] {
            assert!(make(json!({"cueColors": bad})).cues(12000, 14000).is_err());
        }
    }

    #[test]
    fn preserves_active_loop_duration_and_comment() {
        let t:Track=serde_json::from_value(json!({
            "id":1,"path":"/unused","title":"fixture","bpm":140,"duration":12,"protected":true,
            "rawCues":[Cue{kind:4,at:1000,active:true,beats:4,per:1,note:"out".into(),..Default::default()}]
        })).unwrap();
        let cues = t.cues(12000, 14000).unwrap().unwrap();
        assert_eq!(cues[0].end, Some(2714));
        assert_eq!(cues[0].note, "out");
    }
}
