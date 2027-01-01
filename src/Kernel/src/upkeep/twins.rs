use super::carry::{adds, Add};
use super::files::{lossless, words, Stamp};
use super::job::Job;
use super::pair::{compare, Pair, Verdict};
use super::scan::{Memory, Track};
use super::shape::alike;
use super::sound::{facts, Facts, Sound, RATE};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

const CLOSE: f32 = 0.8;
const CLEAR: f32 = 0.985;
const NEAR: f64 = 3.;
const NAMED: f64 = 12.;
const DRIFT: i64 = 66;
const VERSIONS: [&str; 22] = [
    "instrumental", "acapella", "acappella", "accapella", "vip", "remix", "rmx", "dub", "edit", "clean", "explicit", "dirty", "live", "bootleg", "flip",
    "rework", "remaster", "remastered", "sped", "slowed", "demo", "reprise",
];

pub struct Kept<'a> {
    pub track: &'a Track,
    pub stamp: Option<Stamp>,
    pub mark: u64,
}

#[derive(Serialize, Debug)]
pub struct Member {
    pub id: String,
    pub here: bool,
    pub start: Option<f64>,
    pub facts: Option<Facts>,
    pub comment: String,
    pub adds: Vec<Add>,
}

#[derive(Serialize, Debug)]
pub struct Group {
    pub kind: Verdict,
    pub sure: bool,
    pub why: Vec<String>,
    pub keep: String,
    pub file: String,
    pub tracks: Vec<Member>,
}

fn core(title: &str) -> String {
    words(title.split(['(', '[']).next().unwrap_or_default()).join(" ")
}

fn people(artist: &str) -> HashSet<String> {
    artist.to_lowercase().split([',', '&']).map(|a| a.trim().to_owned()).filter(|a| a.chars().count() > 2).collect()
}

pub fn near(job: &Job, all: &[Kept]) -> Option<Vec<(usize, usize)>> {
    let mut order: Vec<usize> = (0..all.len()).filter(|&n| all[n].track.shape.is_some()).collect();
    order.sort_by(|a, b| all[*a].track.length().total_cmp(&all[*b].track.length()));
    let starts: Vec<usize> = (0..order.len()).step_by(64).collect();
    let mut found: BTreeSet<(usize, usize)> = job
        .each(&starts, |&start| {
            let mut found = Vec::new();
            for at in start..(start + 64).min(order.len()) {
                let one = all[order[at]].track;
                let Some(shape) = &one.shape else { continue };
                for &other in order[at + 1..].iter().take_while(|&&o| all[o].track.length() - one.length() < NEAR) {
                    if all[other].track.shape.as_ref().is_some_and(|s| alike(shape, s) > CLOSE) {
                        found.push((order[at].min(other), order[at].max(other)));
                    }
                }
            }
            found
        })?
        .into_iter()
        .flatten()
        .collect();
    let mut named: HashMap<String, Vec<usize>> = HashMap::new();
    let mut paths: HashMap<&str, Vec<usize>> = HashMap::new();
    for (n, kept) in all.iter().enumerate() {
        named.entry(core(&kept.track.title)).or_default().push(n);
        paths.entry(&kept.track.path).or_default().push(n);
    }
    named.remove("");
    for set in named.values() {
        let who: Vec<_> = set.iter().map(|&n| people(&all[n].track.artist)).collect();
        for (i, &a) in set.iter().enumerate() {
            for (j, &b) in set.iter().enumerate().skip(i + 1) {
                let known = all[a].track.length() > 0. && all[b].track.length() > 0.;
                if known && (all[a].track.length() - all[b].track.length()).abs() < NAMED && !who[i].is_disjoint(&who[j]) {
                    found.insert((a.min(b), a.max(b)));
                }
            }
        }
    }
    for set in paths.values() {
        for (i, &a) in set.iter().enumerate() {
            found.extend(set[i + 1..].iter().map(|&b| (a.min(b), a.max(b))));
        }
    }
    Some(found.into_iter().collect())
}

fn versions(title: &str) -> BTreeSet<String> {
    words(title).into_iter().filter(|w| VERSIONS.contains(&&**w)).collect()
}

fn titled(a: &Track, b: &Track) -> bool {
    let (x, y) = (core(&a.title), core(&b.title));
    (x == y || x.len() > 3 && y.contains(&x) || y.len() > 3 && x.contains(&y)) && versions(&a.title) == versions(&b.title)
}

fn hear(a: &Kept, b: &Kept, memory: &Mutex<Memory>) -> Option<Pair> {
    if a.track.path == b.track.path {
        return Some(Pair { agree: 1., least: 1., exact: true, ..Pair::default() });
    }
    if a.stamp.is_none() || b.stamp.is_none() {
        let clear = alike(a.track.shape.as_ref()?, b.track.shape.as_ref()?) > CLEAR && (a.track.length() - b.track.length()).abs() < 0.05;
        return clear.then(|| Pair { agree: 1., least: 1., ..Pair::default() });
    }
    let (low, high) = (a.mark.min(b.mark), a.mark.max(b.mark));
    let key = format!("{low:016x}:{high:016x}");
    let turned = |p: Pair| if a.mark > b.mark { Pair { offset: -p.offset, gain: -p.gain, ..p } } else { p };
    if let Some(known) = memory.lock().unwrap().pair(&key) {
        return known.map(turned);
    }
    let found = Sound::read(Path::new(&a.track.path)).zip(Sound::read(Path::new(&b.track.path))).and_then(|(x, y)| compare(&x, &y));
    memory.lock().unwrap().keep(key, found.map(turned));
    found
}

fn cues(track: &Track) -> (bool, usize, bool, u8) {
    (track.edited || track.protected, track.hot + track.memory, track.loops > 0, track.rating)
}

pub fn group(job: &Job, all: &[Kept], near: &[(usize, usize)], memory: &Mutex<Memory>) -> Option<Vec<Group>> {
    let heard: BTreeMap<(usize, usize), Pair> =
        job.each(near, |&(a, b)| hear(&all[a], &all[b], memory).map(|p| ((a, b), p)))?.into_iter().flatten().collect();
    let mut groups = Vec::new();
    let mut taken = HashSet::new();
    for kind in [Verdict::Same, Verdict::Master] {
        let mut home: Vec<usize> = (0..all.len()).collect();
        fn top(home: &mut [usize], mut n: usize) -> usize {
            while home[n] != n {
                home[n] = home[home[n]];
                n = home[n];
            }
            n
        }
        for (&(a, b), pair) in &heard {
            if pair.verdict() == kind {
                let (a, b) = (top(&mut home, a), top(&mut home, b));
                home[a.max(b)] = a.min(b);
            }
        }
        let mut sets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for n in 0..all.len() {
            let to = top(&mut home, n);
            sets.entry(to).or_default().push(n);
        }
        for set in sets.into_values().filter(|s| s.len() > 1) {
            if kind == Verdict::Master && set.iter().any(|n| taken.contains(n)) {
                continue;
            }
            taken.extend(set.iter().copied());
            groups.push(settle(kind, &set, all, &heard));
        }
    }
    Some(groups)
}

fn settle(kind: Verdict, set: &[usize], all: &[Kept], heard: &BTreeMap<(usize, usize), Pair>) -> Group {
    let files: HashMap<usize, Facts> = set.iter().filter_map(|&n| Some((n, all[n].stamp.and_then(|_| facts(Path::new(&all[n].track.path)))?))).collect();
    let whole = |n: &usize| files.get(n).is_some_and(|f| lossless(f.kind));
    let keep = *set.iter().max_by(|a, b| cues(all[**a].track).cmp(&cues(all[**b].track)).then(whole(a).cmp(&whole(b))).then(a.cmp(b))).unwrap();
    let rank = |n: usize| (files.contains_key(&n), whole(&n), n == keep, n);
    let mut file = *set.iter().max_by_key(|n| rank(**n)).unwrap();
    let pair = |a: usize, b: usize| heard.get(&(a.min(b), a.max(b))).map(|p| if a > b { Pair { offset: -p.offset, ..*p } } else { *p });
    let mut why = Vec::new();
    let mut sure = kind == Verdict::Same;
    let mut doubt = |text: &str| {
        sure = false;
        why.push(text.to_owned());
    };
    if set.iter().any(|&n| all[n].stamp.is_none()) {
        doubt("A file is missing");
    }
    let pairs: Vec<(usize, usize)> = set.iter().enumerate().flat_map(|(i, &a)| set[i + 1..].iter().map(move |&b| (a, b))).collect();
    if pairs.iter().any(|&(a, b)| pair(a, b).is_none_or(|p| p.verdict() != kind)) {
        doubt("Not every copy matches the others");
    }
    if pairs.iter().any(|&(a, b)| !titled(all[a].track, all[b].track)) {
        doubt("The titles differ");
    }
    if file != keep && files.contains_key(&keep) {
        let late = pair(keep, file).map_or(i64::MAX, |p| p.offset);
        if late.abs() > DRIFT {
            doubt("The start differs, so the cues keep their own file");
            file = keep;
        } else if files.get(&keep).is_some_and(|k| !lossless(k.kind)) {
            doubt("The cues come from a compressed file");
        }
    }
    let kept = all[keep].track;
    if kept.hot + kept.memory > 0 && kept.loops == 0 && set.iter().any(|&n| all[n].track.loops > 0) {
        doubt("The other copy has saved loops");
    }
    if kind == Verdict::Master {
        doubt("The sound differs");
    }
    if sure {
        let exact = pairs.iter().all(|&(a, b)| pair(a, b).is_some_and(|p| p.exact));
        why.push(if exact { "The audio is identical" } else { "The audio is the same" }.to_owned());
    }
    let mut ranked: Vec<&Track> = set.iter().map(|&n| all[n].track).collect();
    ranked.sort_by_key(|t| std::cmp::Reverse(cues(t)));
    let gains = |keep: &Track| adds(keep, &ranked.iter().copied().filter(|t| t.id != keep.id).collect::<Vec<_>>());
    Group {
        kind,
        sure,
        why,
        keep: all[keep].track.id.clone(),
        file: all[file].track.id.clone(),
        tracks: set
            .iter()
            .map(|&n| Member {
                id: all[n].track.id.clone(),
                here: all[n].stamp.is_some(),
                start: if n == set[0] { Some(0.) } else { pair(set[0], n).map(|p| p.offset as f64 / RATE as f64) },
                facts: files.get(&n).cloned(),
                comment: all[n].track.comment.clone(),
                adds: gains(all[n].track),
            })
            .collect(),
    }
}
