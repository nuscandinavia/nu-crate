use super::names::People;
use crate::added::files::key;
use crate::smart::fold;
use crate::upkeep::files::{kind, lossless};
use crate::upkeep::pair::{compare, dot, Verdict};
use crate::upkeep::shape::{alike, signature, COLUMNS};
use crate::upkeep::sound::{facts, Facts, Sound};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

const NEAR: f64 = 4.0;
const BARE: f64 = 0.5;
const CLOSE: f32 = 0.8;
const COARSE: f32 = 0.6;
const CLEAR: f32 = 0.985;
const SMALL: usize = 150;
const MOST: usize = 6;
pub const DRIFT: i64 = 66;

#[derive(Deserialize, Clone, Debug)]
pub struct Known(pub String, pub String, pub String, pub String, pub f64, pub String);

type Little = Option<Box<[i8]>>;

pub struct Shelf {
    pub songs: Vec<Known>,
    pub people: People,
    pub paths: HashMap<String, usize>,
    pub plain: bool,
    order: Vec<usize>,
    named: HashMap<String, Vec<usize>>,
    little: Mutex<HashMap<usize, Little>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Twin {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<u64>,
    pub better: bool,
    pub gone: bool,
    pub was: String,
}

pub fn small(shape: &[f32]) -> Box<[i8]> {
    let step = COLUMNS / SMALL;
    let mut out: Vec<f32> = Vec::with_capacity(SMALL * 3);
    for band in shape.chunks_exact(COLUMNS) {
        out.extend(band.chunks_exact(step).map(|c| c.iter().sum::<f32>()));
    }
    let size = dot(&out, &out).sqrt().max(1e-6);
    out.iter().map(|x| (x / size * 900.0).clamp(-127.0, 127.0) as i8).collect()
}

pub fn close(a: &[i8], b: &[i8]) -> f32 {
    let size = |x: &[i8]| x.iter().map(|v| f32::from(*v).powi(2)).sum::<f32>().sqrt();
    let sum: i32 = a.iter().zip(b).map(|(x, y)| i32::from(*x) * i32::from(*y)).sum();
    sum as f32 / (size(a) * size(b)).max(1.0)
}

fn shape(song: &Known) -> Option<Vec<f32>> {
    if song.5.is_empty() {
        return None;
    }
    signature(&crate::preview::load(Path::new(&song.5), song.4)?.bars)
}

fn name(title: &str) -> String {
    fold(title.split(['(', '[']).next().unwrap_or("")).split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

impl Shelf {
    pub fn new(songs: Vec<Known>) -> Self {
        let mut people = People::default();
        let (mut whole, mut named) = (0, HashMap::<String, Vec<usize>>::new());
        for (at, song) in songs.iter().enumerate() {
            people.put(&song.3);
            whole += usize::from(super::names::has_original(&song.2));
            named.entry(name(&song.2)).or_default().push(at);
        }
        named.remove("");
        let mut order: Vec<usize> = (0..songs.len()).filter(|&n| songs[n].4 > 0.0).collect();
        order.sort_by(|a, b| songs[*a].4.total_cmp(&songs[*b].4));
        let paths = songs.iter().enumerate().map(|(at, song)| (key(&song.1), at)).collect();
        Self { people, paths, plain: whole < 20 || whole * 50 < songs.len(), order, named, little: Mutex::default(), songs }
    }

    pub fn ids(&self) -> HashSet<&str> {
        self.songs.iter().map(|s| s.0.as_str()).collect()
    }

    pub fn like(&self, sound: &Sound, drawn: Option<&[f32]>, seconds: f64, title: &str) -> Option<(usize, i64, bool)> {
        let mut found: Vec<(usize, f32)> = Vec::new();
        if let Some(drawn) = drawn {
            let little = small(drawn);
            let from = self.order.partition_point(|&n| self.songs[n].4 < seconds - NEAR);
            for &at in self.order[from..].iter().take_while(|&&n| self.songs[n].4 <= seconds + NEAR) {
                let held = self.little.lock().unwrap().get(&at).cloned();
                let one = held.unwrap_or_else(|| {
                    let made = shape(&self.songs[at]).map(|s| small(&s));
                    self.little.lock().unwrap().insert(at, made.clone());
                    made
                });
                if one.is_some_and(|one| close(&one, &little) > COARSE) {
                    let score = shape(&self.songs[at]).map_or(0.0, |s| alike(drawn, &s));
                    if score > CLOSE {
                        found.push((at, score));
                    }
                }
            }
        }
        found.sort_by(|a, b| b.1.total_cmp(&a.1));
        found.truncate(MOST);
        let from = self.order.partition_point(|&n| self.songs[n].4 < seconds - BARE);
        let mut bare: Vec<usize> = self.order[from..].iter().take_while(|&&n| self.songs[n].4 <= seconds + BARE).copied().filter(|&n| self.songs[n].5.is_empty()).collect();
        bare.sort_by(|a, b| (self.songs[*a].4 - seconds).abs().total_cmp(&(self.songs[*b].4 - seconds).abs()));
        found.extend(bare.into_iter().take(3).map(|at| (at, 0.0)));
        for &at in self.named.get(&name(title)).into_iter().flatten() {
            if (self.songs[at].4 - seconds).abs() < NEAR * 2.0 && !found.iter().any(|f| f.0 == at) {
                found.push((at, 0.0));
            }
        }
        found.truncate(MOST + 3);
        for (at, score) in found {
            let path = Path::new(&self.songs[at].1);
            if !path.is_file() {
                if score > CLEAR && (self.songs[at].4 - seconds.floor()).abs() <= 1.0 {
                    return Some((at, 0, true));
                }
                continue;
            }
            if super::files::seen(path).is_ok_and(|s| s.cloud) {
                if score > CLEAR && (self.songs[at].4 - seconds.floor()).abs() <= 1.0 {
                    return Some((at, i64::MAX, false));
                }
                continue;
            }
            if let Some(pair) = Sound::read(path).and_then(|other| compare(&other, sound)).filter(|p| p.verdict() == Verdict::Same) {
                return Some((at, pair.offset, false));
            }
        }
        None
    }
}

pub fn worth(facts: &Facts, low: bool) -> u32 {
    if low {
        return 128;
    }
    if lossless(facts.kind) { 2000 + facts.bits.min(24) } else if facts.kind == 4 { facts.kbps * 5 / 4 } else { facts.kbps }
}

pub fn better(new: &Facts, low: bool, old: &str) -> bool {
    let Some(was) = facts(Path::new(old)) else { return true };
    let (new, mut was) = (worth(new, low), worth(&was, false));
    if was > 200 && new > 200 && new * 4 > was * 5 && lossless(kind(old)) {
        was = u32::MAX;
    }
    if new <= 200 {
        return new > was * 3 / 2;
    }
    if new >= 2000 && was >= 250 && was < 2000 {
        return true;
    }
    was < 2000 && new * 4 > was * 5
}
