use crate::journal::hand;
use crate::loops::{letter, Loops, Mark, Span, ACTIVE};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap as Map, BTreeSet, HashMap};
use std::panic::catch_unwind;
use std::path::PathBuf;

const NEAR: f64 = 0.002;
const MEMORIES: usize = 10;
const PINK_HOT: u8 = 45;
const PINK: u8 = 1;

#[derive(Deserialize)]
struct Ask {
    file: PathBuf,
    rows: Vec<Row>,
    #[serde(default)]
    kinds: Kinds,
    songs: HashMap<String, Song>,
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(default)]
struct Kinds {
    rating: bool,
    color: bool,
    cues: bool,
}

type Change<T> = (Option<T>, T);

#[derive(Deserialize)]
struct Row {
    content: String,
    #[serde(default)]
    owner: u64,
    #[serde(default)]
    path: String,
    rating: Option<Change<u8>>,
    color: Option<Change<u8>>,
    cues: Option<Points>,
}

#[derive(Deserialize)]
struct Points {
    was: Option<Vec<Point>>,
    now: Vec<Point>,
}

#[derive(Deserialize, Clone)]
struct Point {
    kind: i64,
    time_ms: i64,
    #[serde(default)]
    loop_time_ms: Option<i64>,
    #[serde(default)]
    color_id: u8,
    #[serde(default)]
    color_code: u8,
    #[serde(default)]
    active_loop: bool,
    #[serde(default)]
    loop_numerator: u16,
    #[serde(default)]
    loop_denominator: u16,
}

#[derive(Deserialize, Default)]
struct Song {
    path: String,
    rating: u8,
    color: u8,
    duration: f64,
    #[serde(flatten)]
    cues: Cues,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default, rename_all = "camelCase")]
struct Cues {
    hot: Map<String, f64>,
    memory: Vec<f64>,
    pink_hot: BTreeSet<String>,
    pink_memory: Vec<f64>,
    manual_colors: Map<String, bool>,
    cue_colors: Colors,
    loops: Loops,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
struct Colors {
    hot: Map<String, u8>,
    memory: Vec<Shade>,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
struct Shade {
    at: f64,
    color: u8,
}

#[derive(Serialize, Default, Debug, PartialEq)]
struct Home {
    songs: Vec<Edit>,
    left: Vec<Left>,
    known: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq)]
struct Edit {
    id: String,
    rating: Option<u8>,
    color: Option<u8>,
    cues: Option<Cues>,
}

#[derive(Serialize, Debug, PartialEq)]
struct Left {
    id: String,
    kinds: Vec<&'static str>,
}

enum Verdict<T> {
    Same,
    Take(T),
    Leave,
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < NEAR
}

fn seconds(ms: i64) -> f64 {
    ms as f64 / 1000.
}

impl Point {
    fn at(&self) -> f64 {
        seconds(self.time_ms)
    }

    fn end(&self) -> Option<f64> {
        self.loop_time_ms.filter(|end| *end > self.time_ms).map(seconds)
    }

    fn beats(&self) -> f64 {
        if self.loop_numerator > 0 && self.loop_denominator > 0 { f64::from(self.loop_numerator) / f64::from(self.loop_denominator) } else { 0. }
    }
}

struct Sorted<'a> {
    hot: Map<String, &'a Point>,
    memory: Vec<&'a Point>,
    active: Option<f64>,
}

fn sort(points: &[Point]) -> Sorted<'_> {
    let (mut hot, mut memory) = (Map::new(), Vec::<&Point>::new());
    for point in points {
        if let Some(slot) = letter(point.kind) {
            hot.entry(slot.to_string()).or_insert(point);
        } else if point.kind == 0 && !memory.iter().any(|other| other.time_ms == point.time_ms) {
            memory.push(point);
        }
    }
    memory.sort_by_key(|point| point.time_ms);
    let flagged = points.iter().find(|point| point.kind == ACTIVE || point.active_loop).filter(|point| point.end().is_some());
    Sorted { hot, memory, active: flagged.map(Point::at) }
}

fn holds(cues: &Cues, points: &Sorted) -> bool {
    let ends = |own: Option<f64>, point: &Point| match (own, point.end()) {
        (None, None) => true,
        (Some(a), Some(b)) => near(a, b),
        _ => false,
    };
    cues.hot.len() == points.hot.len()
        && cues.memory.len() == points.memory.len()
        && cues.hot.iter().all(|(slot, at)| points.hot.get(slot).is_some_and(|point| near(*at, point.at()) && ends(cues.loops.hot.get(slot).map(|span| span.end), point)))
        && cues.memory.iter().zip(&points.memory).all(|(at, point)| near(*at, point.at()) && ends(cues.loops.memory(*at).map(|mark| mark.end), point))
}

fn blend(own: &Cues, was: &Sorted, now: &Sorted) -> Cues {
    let mut next = Cues::default();
    for (slot, point) in &now.hot {
        let before = was.hot.get(slot);
        let at = own.hot.get(slot).copied().filter(|at| near(*at, point.at())).unwrap_or(point.at());
        next.hot.insert(slot.clone(), at);
        match before {
            Some(before) if before.color_code == point.color_code => {
                if own.pink_hot.contains(slot) {
                    next.pink_hot.insert(slot.clone());
                }
                if let Some(pink) = own.manual_colors.get(slot) {
                    next.manual_colors.insert(slot.clone(), *pink);
                }
                if let Some(code) = own.cue_colors.hot.get(slot) {
                    next.cue_colors.hot.insert(slot.clone(), *code);
                }
            }
            Some(_) => match point.color_code {
                PINK_HOT => {
                    next.pink_hot.insert(slot.clone());
                    next.manual_colors.insert(slot.clone(), true);
                }
                0 | 1 => {
                    next.manual_colors.insert(slot.clone(), false);
                }
                code => {
                    next.cue_colors.hot.insert(slot.clone(), code);
                }
            },
            None => {}
        }
        if let Some(end) = point.end() {
            let old = own.loops.hot.get(slot).filter(|span| near(span.end, end)).copied();
            next.loops.hot.insert(slot.clone(), old.unwrap_or(Span { end, beats: point.beats() }));
        }
    }
    for point in &now.memory {
        let kept = own.memory.iter().copied().find(|at| near(*at, point.at()));
        let before = was.memory.iter().find(|before| before.time_ms == point.time_ms);
        let at = kept.unwrap_or(point.at());
        next.memory.push(at);
        let same = kept.is_some() && before.is_some_and(|before| before.color_id == point.color_id);
        if same {
            if own.pink_memory.iter().any(|other| near(*other, at)) {
                next.pink_memory.push(at);
            }
            next.cue_colors.memory.extend(own.cue_colors.memory.iter().find(|shade| near(shade.at, at)));
        } else {
            match point.color_id {
                PINK => next.pink_memory.push(at),
                0 | 7 => {}
                color => next.cue_colors.memory.push(Shade { at, color }),
            }
        }
        if let Some(end) = point.end() {
            let old = own.loops.memory(at).filter(|mark| near(mark.end, end)).copied();
            next.loops.memory.push(old.unwrap_or(Mark { at, end, beats: point.beats() }));
        }
    }
    let marks = || next.loops.hot.iter().filter_map(|(slot, span)| Some(Mark { at: *next.hot.get(slot)?, end: span.end, beats: span.beats })).chain(next.loops.memory.iter().copied());
    next.loops.active = match (was.active, now.active) {
        (a, b) if a == b => own.loops.active.filter(|mark| marks().any(|other| near(other.at, mark.at)) || now.active.is_some()),
        (_, Some(at)) => marks().find(|mark| near(mark.at, at)),
        _ => None,
    };
    next
}

fn cues(own: &Song, points: &Points) -> Verdict<Cues> {
    let now = sort(&points.now);
    if holds(&own.cues, &now) && points.was.is_none() {
        return Verdict::Same;
    }
    let was = sort(points.was.as_deref().unwrap_or_default());
    if !holds(&own.cues, &was) {
        return if holds(&own.cues, &now) { Verdict::Same } else { Verdict::Leave };
    }
    let fits = |at: f64| (0. ..own.duration + 1.).contains(&at);
    if now.memory.len() > MEMORIES || !now.memory.iter().chain(now.hot.values()).all(|point| fits(point.at()) && point.end().is_none_or(fits)) {
        return Verdict::Leave;
    }
    let next = blend(&own.cues, &was, &now);
    if next == own.cues { Verdict::Same } else { Verdict::Take(next) }
}

fn plain(own: u8, change: Change<u8>, most: u8) -> Verdict<u8> {
    let (was, now) = change;
    if own == now {
        Verdict::Same
    } else if now <= most && own == was.unwrap_or(0) {
        Verdict::Take(now)
    } else {
        Verdict::Leave
    }
}

fn library(file: &PathBuf) -> u64 {
    std::fs::read(file).ok().and_then(|data| serde_json::from_slice::<Value>(&data).ok()).and_then(|all| all["usb"]["db"].as_u64()).unwrap_or(0)
}

fn answer(ask: &[u8]) -> Option<Vec<u8>> {
    let ask: Ask = serde_json::from_slice(ask).ok()?;
    serde_json::to_vec(&home(&ask, library(&ask.file))).ok()
}

fn home(ask: &Ask, library: u64) -> Home {
    let mut out = Home::default();
    let mut times: HashMap<&str, usize> = HashMap::new();
    for row in &ask.rows {
        *times.entry(&row.content).or_default() += 1;
    }
    for row in &ask.rows {
        let Some(song) = ask.songs.get(&row.content) else { continue };
        let ours = if row.path.is_empty() { library != 0 && row.owner == library } else { row.path.to_lowercase() == song.path.to_lowercase() };
        if !ours || times[row.content.as_str()] > 1 {
            continue;
        }
        let mut left = vec![];
        fn settle<T>(name: &'static str, verdict: Option<Verdict<T>>, left: &mut Vec<&'static str>) -> Option<T> {
            match verdict? {
                Verdict::Take(value) => return Some(value),
                Verdict::Leave => left.push(name),
                Verdict::Same => {}
            }
            None
        }
        let edit = Edit {
            id: row.content.clone(),
            rating: settle("rating", row.rating.filter(|_| ask.kinds.rating).map(|change| plain(song.rating, change, 5)), &mut left),
            color: settle("color", row.color.filter(|_| ask.kinds.color).map(|change| plain(song.color, change, 8)), &mut left),
            cues: settle("cues", row.cues.as_ref().filter(|_| ask.kinds.cues).map(|points| cues(song, points)), &mut left),
        };
        out.known.push(row.content.clone());
        if edit.rating.is_some() || edit.color.is_some() || edit.cues.is_some() {
            out.songs.push(edit);
        }
        if !left.is_empty() {
            out.left.push(Left { id: row.content.clone(), kinds: left });
        }
    }
    out
}

#[no_mangle]
pub unsafe extern "C" fn nu_stick_returns(ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if ask.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let ask = std::slice::from_raw_parts(ask, length);
    catch_unwind(|| answer(ask)).ok().flatten().map_or(std::ptr::null_mut(), |reply| hand(reply, size))
}

#[cfg(test)]
mod tests;
