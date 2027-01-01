#[allow(dead_code)]
#[path = "kin/people.rs"]
mod people;
#[path = "flow/ffi.rs"]
mod ffi;
#[path = "flow/path.rs"]
mod path;

use crate::kin::rank::{Ask, Pool, UNKNOWN};
use crate::matching;
use path::{Board, REACH};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

const MOST: usize = 3_000;
const FAR: u8 = 4;

#[derive(Clone, Copy, Debug, Default)]
pub struct Item<'a> {
    pub song: Option<usize>,
    pub bpm: f64,
    pub artist: &'a str,
    pub title: &'a str,
}

#[derive(Clone, Copy, Debug)]
pub struct Taste {
    pub fade: [f64; REACH - 1],
    pub clash: f32,
    pub again: f32,
    pub twice: f32,
    pub drift: f32,
    pub lift: f64,
    pub peak: f64,
    pub opens: f64,
    pub kicks: usize,
}

pub const TASTE: Taste = Taste {
    fade: [0.15, 0.1],
    clash: 4.5,
    again: 6.,
    twice: 30.,
    drift: 0.3,
    lift: 1.,
    peak: 0.55,
    opens: 0.6,
    kicks: 400,
};

#[derive(Default)]
struct Kin {
    group: Vec<u32>,
    names: Vec<Vec<u32>>,
}

impl Kin {
    fn new(items: &[Item]) -> Self {
        let (mut groups, mut codes) = (HashMap::new(), HashMap::new());
        let mut kin = Self::default();
        for item in items {
            let found = people::people(item.artist, item.title);
            let title = item.title.trim().to_lowercase();
            let first = found.first().cloned().unwrap_or_default();
            let next = kin.group.len() as u32;
            let song = item.song.map(|s| *groups.entry((s, String::new(), String::new())).or_insert(next));
            let name = (!title.is_empty()).then(|| *groups.entry((usize::MAX, title, first)).or_insert(song.unwrap_or(next)));
            kin.group.push(song.map_or(name.unwrap_or(next), |s| name.map_or(s, |n| s.min(n))));
            kin.names.push(found.into_iter().map(|p| { let next = codes.len() as u32; *codes.entry(p).or_insert(next) }).collect());
        }
        kin
    }

    fn same(&self, a: usize, b: usize) -> bool {
        self.group[a] == self.group[b]
    }

    fn share(&self, a: usize, b: usize) -> bool {
        self.names[a].iter().any(|n| self.names[b].contains(n))
    }
}

struct Scores {
    size: usize,
    value: Vec<f32>,
    at: Vec<Option<usize>>,
    key: Vec<u8>,
}

impl Scores {
    fn new(pool: &Pool, items: &[Item], stop: &AtomicBool) -> Option<Self> {
        let mut local = HashMap::new();
        let mut songs = vec![];
        let at: Vec<Option<usize>> = items.iter().map(|i| i.song.filter(|s| *s < pool.len()).map(|s| *local.entry(s).or_insert_with(|| { songs.push((s, i.bpm)); songs.len() - 1 }))).collect();
        let size = songs.len();
        let mut candidates: Vec<_> = local.keys().copied().collect();
        candidates.sort_unstable();
        let mut value = vec![0f32; size * size];
        let mut alone = vec![0f32; size];
        let ask = |ask: Ask, out: &mut [f32]| {
            for (at, score) in pool.scores_for(&ask, &candidates) {
                out[local[&at]] = score;
            }
        };
        let hands = std::thread::available_parallelism().map_or(1, |n| n.get().min(4)).min(size.div_ceil(8)).max(1);
        let rows: Vec<_> = value.chunks_mut(size.max(1)).map(|row| std::sync::Mutex::new(Some(row))).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let work = || while !stop.load(Ordering::Relaxed) {
                let n = next.fetch_add(1, Ordering::Relaxed);
                let Some(row) = rows.get(n).and_then(|r| r.lock().ok()?.take()) else { break };
                let (song, bpm) = songs[n];
                ask(Ask { song: Some(song), bpm, key: pool.key(song), ..Ask::default() }, row);
            };
            (1..hands).for_each(|_| { scope.spawn(work); });
            work();
        });
        drop(rows);
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        ask(Ask::default(), &mut alone);
        let others = size.max(2) - 1;
        let mut own = vec![0f64; size];
        for (i, row) in value.chunks_exact(size.max(1)).enumerate() {
            for (j, s) in row.iter().enumerate().filter(|(j, _)| *j != i) {
                own[j] += f64::from(*s);
                own[i] -= f64::from(*s);
            }
        }
        for (i, row) in value.chunks_exact_mut(size.max(1)).enumerate() {
            let lift = (own[i] / others as f64) as f32 - alone[i];
            row.iter_mut().zip(&alone).for_each(|(s, a)| *s += lift - a);
        }
        let whole: f64 = value.iter().enumerate().filter(|(n, _)| n % (size + 1) != 0).map(|(_, s)| f64::from(*s)).sum();
        let mean = (whole / (size * others).max(1) as f64) as f32;
        value.iter_mut().for_each(|s| *s -= mean);
        Some(Self { size, value, at, key: songs.iter().map(|s| pool.key(s.0)).collect() })
    }

    fn get(&self, a: usize, b: usize) -> f32 {
        match (self.at[a], self.at[b]) {
            (Some(a), Some(b)) if a != b => self.value[a * self.size + b],
            _ => 0.,
        }
    }

    fn clash(&self, a: usize, b: usize) -> bool {
        let key = |i: usize| self.at[i].map_or(0, |s| self.key[s]);
        matching::relate(key(a), key(b)).is_some_and(|r| r.0 >= FAR)
    }
}

pub fn energies(pool: &Pool, items: &[Item]) -> Vec<Option<f64>> {
    items.iter().map(|i| i.song.map(|s| pool.energy(s)).filter(|e| *e != UNKNOWN).map(|e| f64::from(e) / 20.)).collect()
}

fn folded(items: &[Item]) -> Vec<f64> {
    let known = |b: f64| b.is_finite() && b > 0.;
    let mut all: Vec<f64> = items.iter().map(|i| i.bpm).filter(|b| known(*b)).collect();
    all.sort_unstable_by(f64::total_cmp);
    let middle = all.get(all.len() / 2).copied().unwrap_or(1.);
    items.iter().map(|i| if known(i.bpm) { 100. * (i.bpm * (middle / i.bpm).log2().round().exp2() / middle).ln() } else { 0. }).collect()
}

struct Whole<'a> {
    pool: &'a Pool,
    items: &'a [Item<'a>],
    pull: Vec<f64>,
    tempo: Vec<f64>,
    taste: &'a Taste,
    stop: &'a AtomicBool,
}

impl Whole<'_> {
    fn part(&self, slots: &[Option<u32>], runs: Vec<(usize, usize)>, at: &[usize]) -> Option<Vec<u32>> {
        let taste = self.taste;
        let songs: Vec<u32> = slots.iter().flatten().copied().collect();
        let items: Vec<Item> = songs.iter().map(|s| self.items[*s as usize]).collect();
        let scores = Scores::new(self.pool, &items, self.stop)?;
        let kin = Kin::new(&items);
        let (gaps, known) = (slots.len() - songs.len(), songs.len());
        let count = known + gaps;
        let (mut near, mut wide) = (vec![0f32; count * count], vec![0f32; count * count]);
        let mut opens = vec![0f64; count];
        let whole = known == self.items.len();
        for a in 0..known {
            let mut sum = 0.;
            for b in (0..known).filter(|b| *b != a) {
                let there = scores.get(a, b);
                sum += f64::from(there);
                let (mut close, mut far) = (there, (there + scores.get(b, a)) / 2.);
                if kin.same(a, b) {
                    (close, far) = (-taste.twice, -taste.twice);
                } else if kin.share(a, b) {
                    close -= taste.again;
                }
                if scores.clash(a, b) {
                    far -= taste.clash;
                }
                close -= taste.drift * (self.tempo[songs[a] as usize] - self.tempo[songs[b] as usize]).abs().min(40.) as f32;
                near[a * count + b] = close;
                wide[a * count + b] = far;
            }
            if whole {
                opens[a] = taste.opens * sum / (known.max(2) - 1) as f64;
            }
        }
        let last = (self.items.len().max(2) - 1) as f64;
        let (mut song, mut gap) = (0, known as u32);
        let order = slots.iter().map(|s| { let n = if s.is_some() { &mut song } else { &mut gap }; *n += 1; *n - 1 }).collect();
        let board = Board {
            count, near, wide, opens, runs,
            fade: taste.fade,
            pull: songs.iter().map(|s| self.pull[*s as usize]).chain(std::iter::repeat_n(0., gaps)).collect(),
            place: at.iter().map(|a| *a as f64 / last).collect(),
            curve: [0., 2. * taste.lift * taste.peak, -taste.lift],
        };
        let found = path::solve(&board, order, taste.kicks.min(known.max(60)), self.stop)?;
        Some(found.into_iter().map(|n| songs.get(n as usize).copied().unwrap_or(u32::MAX)).collect())
    }

    fn all(&self, mut songs: Vec<u32>, first: Option<u32>) -> Option<Vec<u32>> {
        let tempo = |s: u32| self.tempo[s as usize];
        let size = if songs.len() > MOST {
            songs.sort_by(|a, b| tempo(*a).total_cmp(&tempo(*b)));
            songs.len().div_ceil(songs.len().div_ceil(MOST))
        } else { songs.len().max(1) };
        let mut done: Vec<u32> = first.into_iter().collect();
        for part in songs.chunks(size) {
            let before = done.len().min(REACH);
            let from = done.len() - before;
            let slots: Vec<Option<u32>> = done[from..].iter().chain(part).copied().map(Some).collect();
            let found = self.part(&slots, vec![(before, slots.len())], &(from..from + slots.len()).collect::<Vec<_>>())?;
            done.extend(&found[before..]);
        }
        Some(done)
    }

    fn some(&self, chosen: &[usize]) -> Option<Vec<u32>> {
        let n = self.items.len();
        let mut near = vec![false; n];
        chosen.iter().for_each(|c| near[c.saturating_sub(REACH)..(c + REACH + 1).min(n)].fill(true));
        let (mut slots, mut at, mut runs) = (vec![], vec![], Vec::<(usize, usize)>::new());
        for place in (0..n).filter(|p| near[*p]) {
            if at.last().is_some_and(|l| l + 1 != place) {
                (0..REACH).for_each(|_| { slots.push(None); at.push(place) });
            }
            if chosen.binary_search(&place).is_ok() {
                match runs.last_mut() {
                    Some(run) if run.1 == slots.len() => run.1 += 1,
                    _ => runs.push((slots.len(), slots.len() + 1)),
                }
            }
            slots.push(Some(place as u32));
            at.push(place);
        }
        let found = self.part(&slots, runs, &at)?;
        let mut order: Vec<u32> = (0..n as u32).collect();
        at.iter().zip(found).filter(|(_, song)| *song != u32::MAX).for_each(|(at, song)| order[*at] = song);
        Some(order)
    }
}

pub fn order(pool: &Pool, items: &[Item], first: Option<usize>, chosen: &[usize], taste: &Taste, stop: &AtomicBool) -> Option<Vec<u32>> {
    let n = items.len();
    let energy = energies(pool, items);
    let known: Vec<f64> = energy.iter().flatten().copied().collect();
    let usual = known.iter().sum::<f64>() / known.len().max(1) as f64;
    let whole = Whole { pool, items, taste, stop, tempo: folded(items), pull: energy.iter().map(|e| e.map_or(0., |e| e - usual)).collect() };
    let mut chosen: Vec<usize> = chosen.iter().copied().filter(|c| *c < n).collect();
    chosen.sort_unstable();
    chosen.dedup();
    if (1..=MOST).contains(&chosen.len()) && chosen.len() < n {
        return whole.some(&chosen);
    }
    let first = first.filter(|f| *f < n).map(|f| f as u32);
    let mut songs: Vec<u32> = (0..n as u32).filter(|s| Some(*s) != first).collect();
    songs.sort_by_key(|s| { let item = items[*s as usize]; (item.song, item.title, item.artist, *s) });
    whole.all(songs, first)
}

#[cfg(test)]
#[path = "flow/tests.rs"]
mod tests;
