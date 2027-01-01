use crate::profile::Profile;
use cue_kernel::beats::Beats;
use cue_kernel::guide::{Answer, Drops};
use cue_kernel::letters::{self, Letters};
use cue_kernel::span::Span;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap},
};

const BAR: i64 = 4;
pub const TEMPI: std::ops::RangeInclusive<f64> = 40.0..=256.0;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Anchors {
    pub drop1: i64,
    pub drop2: Option<i64>,
    pub outro: Option<i64>,
    #[serde(default)]
    pub extra1: i64,
    #[serde(default)]
    pub extra2: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Evidence {
    pub bpm: f64,
    pub first: f64,
    pub beats: i64,
    pub seconds: f64,
    #[serde(default)]
    pub family: String,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub phase: i64,
    #[serde(default)]
    pub duration: i64,
    pub anchors: Option<Anchors>,
    #[serde(default)]
    pub flat: bool,
    #[serde(default)]
    pub voice: String,
    #[serde(default)]
    pub light: String,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub proof: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tempo: Vec<[f64; 2]>,
    #[serde(skip)]
    pub fixed: BTreeMap<String, i64>,
}

pub struct Forest;
impl Forest {
    pub fn open(_: &std::path::Path) -> Option<Self> {
        cue_kernel::ask::program().map(|_| Self)
    }

    fn score(&self, rows: &[f32], count: usize) -> Option<Vec<f64>> {
        if count == 0 { Some(vec![]) } else { cue_kernel::ask::score(rows, count) }
    }
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub bpm: f64,
    pub first: f64,
    pub hot: BTreeMap<String, f64>,
    pub memory: Vec<f64>,
    pub pink_hot: Vec<String>,
    pub pink_memory: Vec<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub beats: Vec<[f64; 2]>,
}

impl Plan {
    pub fn written(mut self, own: Letters) -> Plan {
        self.hot = letters::turned(self.hot, Letters::ZK, own);
        self.pink_hot = letters::listed(self.pink_hot, Letters::ZK, own);
        self
    }
}

impl Evidence {
    pub fn bent(&self) -> Option<Plan> {
        let map = Beats::from_knots(&self.tempo).filter(Beats::varies)?;
        let first = map.time((map.beat(0.) / 4.).ceil().max(0.) * 4.);
        Some(Plan { bpm: self.bpm, first, beats: self.tempo.clone(), ..Plan::default() })
    }

    pub fn sane(&self) -> bool {
        let bits = |s: &str| !s.is_empty() && s.bytes().all(|b| (b'0'..b'8').contains(&b));
        let end = self.seconds * 1000.;
        self.bpm.is_finite()
            && TEMPI.contains(&self.bpm)
            && self.seconds.is_finite()
            && (0.0..=36000.0).contains(&self.seconds)
            && self.first.is_finite()
            && (0.0..end).contains(&self.first)
            && (0..BAR).contains(&self.phase)
            && (self.tempo.is_empty() || self.bent().is_some())
            && ((self.beats as f64) * 60000. / self.bpm + self.first - end).abs() < 3000.
            && self.anchors.as_ref().is_none_or(|a| {
                let bars = self.beats / BAR;
                (self.duration as f64 - end).abs() < 1000.
                    && bits(&self.voice)
                    && bits(&self.light)
                    && (0..bars).contains(&a.drop1)
                    && a.drop2.is_none_or(|d| d > a.drop1 && d < bars)
                    && a.outro.is_none_or(|d| d > a.drop2.unwrap_or(a.drop1) && d <= bars)
                    && (0..=16).contains(&a.extra1)
                    && (0..=16).contains(&a.extra2)
            })
    }

    pub fn downbeat(&self) -> f64 {
        (self.first + self.phase as f64 * 60000. / self.bpm) / 1000.
    }

    pub fn moved(&self, bpm: f64, first: f64) -> Option<(Evidence, bool)> {
        self.laid(bpm, first, 0)
    }

    pub fn onto(&self, bpm: f64, first: f64, own: bool) -> Option<Evidence> {
        self.across(bpm, first, own).map(|laid| laid.0)
    }

    fn across(&self, bpm: f64, first: f64, own: bool) -> Option<(Evidence, bool)> {
        let bar = 240000. / self.bpm;
        let ms = self.downbeat() * 1000. + self.anchors.as_ref().map_or(0., |a| a.drop1 as f64 * bar);
        let beats = (ms - (first * 1000.).rem_euclid(240000. / bpm)) * bpm / 60000.;
        let phase = if own { 0 } else { (beats.round() as i64).rem_euclid(BAR) };
        self.laid(bpm, first, phase)
    }

    fn turned(&self, turn: f64) -> Option<Evidence> {
        let mut base = self.clone();
        base.tempo.iter_mut().for_each(|knot| knot[0] *= turn);
        if let Some(a) = &mut base.anchors {
            for extra in [&mut a.extra1, &mut a.extra2] {
                if *extra as f64 * turn > 16. {
                    *extra = 0;
                }
            }
        }
        for less in 0..4 {
            match (less, &mut base.anchors) {
                (1, Some(a)) => a.outro = None,
                (2, Some(a)) => (a.drop2, a.extra2) = (None, 0),
                (3, all) => *all = None,
                _ => {}
            }
            if let Some((mut next, clean)) = base.across(self.bpm * turn, self.downbeat(), false) {
                if !clean && !next.notes.iter().any(|n| n == "bar alignment") {
                    next.notes.push("bar alignment".into());
                }
                return Some(next);
            }
        }
        None
    }

    pub fn counted(&self, span: Span) -> Evidence {
        let options = |e: &Evidence| -> Vec<(f64, f64)> {
            e.proof["options"].as_array().into_iter().flatten().filter_map(|o| Some((o[0].as_f64()?, o[1].as_f64()?))).collect()
        };
        let turn = span.turn(self.bpm, &options(self));
        let Some(mut next) = turn.and_then(|turn| if turn == 1. { Some(self.clone()) } else { self.turned(turn) }) else { return self.clone() };
        if next.proof["options"].is_array() {
            let mut held: Vec<_> = options(self).into_iter().filter(|o| span.holds(o.0)).collect();
            if held.is_empty() {
                held.push((next.bpm, 1.));
            }
            next.proof["options"] = serde_json::json!(held);
        }
        next
    }

    fn laid(&self, bpm: f64, first: f64, phase: i64) -> Option<(Evidence, bool)> {
        let mut next = self.clone();
        let (old, new) = (240000. / self.bpm, 240000. / bpm);
        let end = self.seconds * 1000.;
        let start = (first * 1000.).rem_euclid(new);
        next.bpm = bpm;
        next.first = start;
        next.phase = phase;
        next.beats = ((end - start) / (60000. / bpm)).ceil() as i64;
        let mut clean = true;
        if let Some(a) = &mut next.anchors {
            let mut at = |bar: i64| {
                let ms = self.downbeat() * 1000. + bar as f64 * old;
                let bars = (ms - start) / new - phase as f64 / BAR as f64;
                clean &= (bars - bars.round()).abs() * 4. < 0.5;
                bars.round() as i64
            };
            let (d1, d2) = (a.drop1, a.drop2);
            a.extra1 = at(d1) - at(d1 - a.extra1);
            a.extra2 = d2.map_or(0, |d| at(d) - at(d - a.extra2));
            a.drop1 = at(d1);
            a.drop2 = d2.map(&mut at);
            a.outro = a.outro.map(at);
        }
        next.sane().then_some((next, clean))
    }

    pub fn drops(&self) -> Option<Drops> {
        let a = self.anchors.as_ref()?;
        Some(Drops { first: a.drop1, lead: a.extra1, second: a.drop2, again: a.extra2, outro: a.outro })
    }

    pub fn led(&self, answer: &Answer) -> Option<Evidence> {
        let mut next = self.clone();
        let d = &answer.drops;
        next.phase = answer.phase;
        next.flat &= self.anchors.as_ref().is_some_and(|a| a.drop2 == d.second);
        next.anchors = Some(Anchors { drop1: d.first, drop2: d.second, outro: d.outro, extra1: d.lead, extra2: d.again });
        next.fixed = answer.fixed.iter().map(|(s, b)| (s.to_string(), *b)).collect();
        if self.anchors.is_none() {
            let bins = (self.seconds * 44100. / 1024.).ceil() as usize;
            next.duration = (self.seconds * 1000.) as i64;
            next.voice = "0".repeat(bins);
            next.light = "0".repeat(bins);
        }
        next.sane().then_some(next)
    }
}

struct Voices<'a> {
    voice: &'a [u8],
    light: &'a [u8],
    stamps: Vec<i64>,
    duration: i64,
    seen: RefCell<HashMap<(i64, i64), bool>>,
}

fn cut(z: &[u8], a: i64, b: i64) -> &[u8] {
    let bins = |ms: i64| {
        let at = |i: usize| (i * 10 + 5) as f64 * (1024. / 44100.) * 1000.;
        let mut i = ((ms as f64 / 10.) / (1024. / 44.1)) as usize;
        i = i.saturating_sub(2);
        while at(i) < ms as f64 {
            i += 1
        }
        i.min(z.len())
    };
    let (l, r) = (bins(a), bins(b));
    &z[l..r.max(l)]
}

fn present(z: &[u8], bit: u8) -> bool {
    cue_kernel::sung::long(z, bit)
}

fn share(z: &[u8], bit: u8) -> f64 {
    z.iter().filter(|b| **b & bit != 0).count() as f64 / z.len() as f64
}

impl Voices<'_> {
    fn at(&self, k: i64) -> i64 {
        self.stamps.get(k as usize).copied().unwrap_or(self.duration)
    }

    fn section(&self, a: i64, b: i64) -> &[u8] {
        cut(self.voice, self.at(a), self.at(b))
    }

    fn sung(&self, a: i64, b: i64) -> bool {
        let (a, b) = (self.at(a), self.at(b));
        if let Some(v) = self.seen.borrow().get(&(a, b)) {
            return *v;
        }
        let (p, s) = (cut(self.voice, a, b), cut(self.light, a, b));
        let (d, l) = (present(p, 1), present(s, 1));
        let v = if d == l {
            d
        } else if d {
            present(p, 2) || (share(p, 1) > 0.40 && share(s, 4) > 0.08)
        } else {
            share(s, 2) > 0.48 && share(p, 1) > 0.10 && share(p, 4) > 0.18
        };
        self.seen.borrow_mut().insert((a, b), v);
        v
    }

    fn clear(&self, a: i64, b: i64) -> bool {
        !self.sung(a, b)
            && !present(self.section(a, b), 1)
            && !present(cut(self.light, self.at(a), self.at(b)), 1)
    }
}

struct Frame<'a> {
    profile: &'a Profile,
    n: i64,
    phase: i64,
    long: i64,
    half: i64,
    hot: BTreeMap<&'a str, i64>,
    drops: [Option<i64>; 2],
    points: BTreeSet<i64>,
    near: BTreeSet<i64>,
    close: BTreeSet<&'a str>,
    spans: Vec<(i64, i64)>,
}

impl<'a> Frame<'a> {
    fn new(profile: &'a Profile, a: &Anchors, flat: bool, phase: i64, n: i64, fixed: &BTreeMap<String, i64>) -> Option<Self> {
        let anchored = |name: &str| profile.hot.iter().find(|h| h.anchor.as_deref() == Some(name)).map(|h| h.slot.as_str());
        let known = |extra: i64| if profile.extensions.contains(&extra) { extra } else { 0 };
        let extra = [known(a.extra1), known(a.extra2)];
        let mut bars: BTreeMap<_, _> = profile.hot.iter()
            .filter_map(|h| Some((h.slot.as_str(), *fixed.get(&h.slot)?)))
            .collect();
        let (mut nearer, mut close) = (BTreeSet::new(), BTreeSet::new());
        for turn in 0..=profile.hot.len() {
            for h in &profile.hot {
                if bars.contains_key(h.slot.as_str()) {
                    continue;
                }
                let at = match (h.anchor.as_deref(), h.from.as_deref()) {
                    (Some("drop1"), _) => Some(a.drop1),
                    (Some("drop2"), _) => a.drop2,
                    (Some("outro"), _) => a.outro.or_else(|| {
                        let tail = h.tail.filter(|_| turn > 0)?;
                        let last = ["drop2", "drop1"].into_iter().find_map(|name| bars.get(anchored(name)?).copied())?;
                        let half = profile.phrase / 2;
                        let at = last + ((n - phase) / BAR - tail - last).div_euclid(half) * half;
                        (at - last > h.apart.unwrap_or(0)).then_some(at)
                    }),
                    (_, Some(from)) => bars.get(from).map(|base| {
                        let gap = match profile.slot(from).and_then(|x| x.anchor.as_deref()) {
                            Some("drop1") if h.extended => extra[0],
                            Some("drop2") if h.extended => extra[1],
                            _ => 0,
                        };
                        let far = base + h.bars.unwrap_or(-profile.phrase) - gap;
                        let near = h.short.filter(|_| far < 0).map(|n| base + n - gap);
                        nearer.extend(near.map(|_| h.slot.as_str()));
                        close.extend(near.filter(|_| h.marker).map(|_| h.slot.as_str()));
                        near.unwrap_or(far)
                    }),
                    _ => None,
                };
                let Some(at) = at.filter(|b| *b >= 0 && phase + BAR * b < n) else { continue };
                if let Some(after) = &h.after {
                    match bars.get(after.as_str()) {
                        Some(b) if at > *b => close.extend(h.apart.filter(|gap| at - b <= *gap).map(|_| h.slot.as_str())),
                        None if h.anchor.is_some() && turn > 0 => {}
                        _ => continue,
                    }
                }
                close.extend(h.needs.as_ref().filter(|_| flat).map(|_| h.slot.as_str()));
                bars.insert(h.slot.as_str(), at);
            }
        }
        let beat = |b: i64| phase + BAR * b;
        let hot: BTreeMap<_, _> = bars.iter().map(|(s, b)| (*s, beat(*b))).collect();
        let marked = |name: &str| {
            let h = profile.hot.iter().find(|h| h.anchor.as_deref() == Some(name))?;
            hot.get(h.slot.as_str()).copied()
        };
        let drops = [marked("drop1"), marked("drop2")];
        let spans: Vec<_> = drops
            .iter()
            .zip(extra)
            .filter_map(|(d, x)| d.filter(|_| x > 0).map(|d| (d - BAR * x, d)))
            .filter(|(start, _)| *start >= 0)
            .collect();
        let near: BTreeSet<_> = nearer.iter().filter_map(|s| hot.get(s).copied()).collect();
        let mut points: BTreeSet<_> = hot.values().copied().filter(|k| !near.contains(k)).collect();
        points.extend(spans.iter().map(|s| s.0));
        drops[0]?;
        Some(Frame {
            profile,
            n,
            phase,
            long: BAR * profile.phrase,
            half: BAR * profile.phrase / 2,
            hot,
            drops,
            points,
            near,
            close,
            spans,
        })
    }

    fn pads(&self) -> impl Iterator<Item = (&'a str, i64)> + '_ {
        self.hot.iter().filter(|(s, _)| !self.close.contains(*s)).map(|(s, k)| (*s, *k))
    }

    fn room(&self) -> usize {
        self.profile.memory.limit + self.hidden().len()
    }

    fn hidden(&self) -> BTreeSet<i64> {
        let m = &self.profile.memory;
        let mut out = BTreeSet::new();
        if !m.on_hot_cues {
            out.extend(self.pads().map(|p| p.1));
        }
        if !m.on_extensions {
            out.extend(self.spans.iter().map(|s| s.0));
        }
        let kept = |k: &i64| {
            (m.on_hot_cues && self.pads().any(|p| p.1 == *k))
                || (m.on_extensions && self.spans.iter().any(|s| s.0 == *k))
        };
        out.retain(|k| !kept(k));
        out
    }

    fn boundary(&self, k: i64) -> bool {
        let right = self.points.range(k..).next().copied().unwrap_or(self.n);
        self.points.range(..k).next_back().is_some_and(|left| {
            (k - left) % self.half == 0
                && (right - k >= self.half || (right == self.n && right - k >= 12))
        })
    }

    fn fill(
        &self,
        keep: &BTreeSet<i64>,
        weights: &[(i64, f64)],
        valid: impl Fn(&BTreeSet<i64>) -> bool,
    ) -> BTreeSet<i64> {
        let mut keep = keep.clone();
        let limit = self.room();
        for bars in &self.profile.memory.fill {
            let step = BAR * bars;
            while keep.len() < limit {
                let mut options = Vec::new();
                for p in &keep {
                    for k in [p - step, p + step] {
                        if k < 0
                            || k > self.n - step.min(16)
                            || k % BAR != self.phase % BAR
                            || keep.range(k - step + 1..k + step).next().is_some()
                            || self.spans.iter().any(|(l, r)| *l < k && k < *r)
                        {
                            continue;
                        }
                        let left = keep.range(..k).next_back().copied().unwrap_or(0);
                        let right = keep.range(k..).next().copied().unwrap_or(self.n);
                        let middle = step == self.half
                            && keep.contains(&(k - step))
                            && keep.contains(&(k + step));
                        let near = |d: Option<i64>| d.is_some_and(|d| d - k == self.half);
                        let warning = if near(self.drops[0]) {
                            2
                        } else if near(self.drops[1]) {
                            1
                        } else {
                            0
                        };
                        let weight = weights.iter().find(|w| w.0 == k).map_or(0., |w| w.1);
                        options.push((middle, warning, weight, right - left, -k));
                    }
                }
                options.sort_unstable_by(|a, b| b.partial_cmp(a).unwrap());
                let pick = options.iter().map(|o| -o.4).find(|k| {
                    let mut next = keep.clone();
                    next.insert(*k);
                    valid(&next)
                });
                match pick {
                    Some(k) => keep.insert(k),
                    None => break,
                };
            }
        }
        keep
    }
}

struct Placed {
    memory: BTreeSet<i64>,
    entries: Vec<i64>,
    exits: Vec<(i64, i64)>,
}

fn neighbors(set: &BTreeSet<i64>, k: i64, n: i64) -> Option<(i64, i64)> {
    if !set.contains(&k) {
        return None;
    }
    let left = set.range(..k).next_back()?;
    Some((*left, set.range(k + 1..).next().copied().unwrap_or(n)))
}

fn markers(f: &Frame, v: &Voices) -> Placed {
    let (n, long, half) = (f.n, f.long, f.half);
    let points: Vec<i64> = f.points.iter().copied().collect();
    let pairs: Vec<(i64, i64)> =
        points.iter().copied().zip(points[1..].iter().copied().chain([n])).collect();
    let mut choices: Vec<(i64, f64)> = Vec::new();
    let mut offer = |k: i64, priority: f64| {
        if (0..n).contains(&k) && !f.points.contains(&k) {
            match choices.iter_mut().find(|c| c.0 == k) {
                Some(c) => c.1 = c.1.max(priority),
                None => choices.push((k, priority)),
            }
        }
    };
    let mut k = points[0] - long;
    while k >= 0 {
        offer(k, 80.);
        k -= long;
    }
    if (half..half + BAR).contains(&(points[0] % long)) {
        offer(points[0] % long - half, 73.);
    }
    for &(a, b) in &pairs {
        for k in (a + long..b).step_by(long as usize) {
            if k + half <= b {
                let edge = |hit: bool, x: f64| if hit { x } else { 0. };
                offer(k, 60. + edge(k == a + long, 10.) + edge(k == b - long, 6.) - 0.001 * k as f64);
            }
        }
    }
    let drop = |a: i64| f.drops.contains(&Some(a));
    let builds: Vec<i64> = f
        .profile
        .hot
        .iter()
        .filter(|h| {
            let from = h.from.as_ref().and_then(|s| f.profile.slot(s));
            from.is_some_and(|x| matches!(x.anchor.as_deref(), Some("drop1" | "drop2")))
        })
        .filter_map(|h| f.hot.get(h.slot.as_str()).copied())
        .collect();
    let mut events: Vec<(f64, i64, BTreeSet<i64>, bool)> = Vec::new();
    for &(a, b) in &pairs {
        for k in (a + half..b).step_by(half as usize) {
            if (drop(a) && (k - a) % long != 0) || !f.boundary(k) {
                continue;
            }
            let before = v.section(a.max(k - half), k);
            let after = v.section(k, b.min(k + half));
            if before.len() < 12
                || after.len() < 12
                || present(before, 1)
                || !present(after, 1)
                || share(before, 1) > 0.22
                || after.iter().position(|x| x & 1 != 0).is_none_or(|i| i > 7)
                || share(&after[..after.len().min(18)], 1) < 0.55
            {
                continue;
            }
            let score = 110. + if builds.contains(&a) { 10. } else { 0. } + share(after, 1);
            let mut needed = BTreeSet::from([k]);
            if present(v.section(a, k), 1) {
                let lead = a + (k - a - 1) / long * long;
                if lead == a || present(v.section(lead, k), 1) {
                    continue;
                }
                needed.insert(lead);
            }
            events.push((score, k, needed, false));
        }
    }
    for &(a, b) in pairs.iter().filter(|p| drop(p.0)) {
        for k in (a + long..=b - long).step_by(long as usize) {
            if !v.sung(k - long, k) || !v.clear(k, k + long) {
                continue;
            }
            let mut end = k + long;
            while end + long <= b && v.clear(end, end + long) {
                end += long;
            }
            let mut needed = BTreeSet::from([k]);
            if end < b && !v.clear(end, b) {
                if b - end < half {
                    continue;
                }
                needed.insert(end);
            }
            let score = 115. + 3.min((end - k) / long - 1) as f64 - 0.5 * (needed.len() - 1) as f64;
            events.push((score, k, needed, true));
        }
    }
    events.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let valid = |set: &BTreeSet<i64>, entering: &[i64], leaving: &[i64]| {
        leaving.iter().all(|&j| {
            neighbors(set, j, n).is_some_and(|(l, r)| {
                r - j >= long && j - l >= half && v.clear(j, r) && v.sung(l, j)
            })
        }) && entering.iter().all(|&j| {
            neighbors(set, j, n).is_some_and(|(l, r)| {
                j - l >= half
                    && (r == n || r - j >= half)
                    && !present(v.section(l, j), 1)
                    && present(v.section(j, r), 1)
                    && !v.sung(l, j)
                    && v.sung(j, r)
            })
        })
    };
    let mut memory = f.points.clone();
    let (mut entries, mut clean): (Vec<i64>, Vec<i64>) = (vec![], vec![]);
    for (_, k, needed, leaving) in events {
        let next: BTreeSet<_> = memory.union(&needed).copied().collect();
        let list = if leaving { &mut clean } else { &mut entries };
        list.push(k);
        if next.len() <= f.room() && valid(&next, &entries, &clean) {
            memory = next;
        } else {
            (if leaving { &mut clean } else { &mut entries }).pop();
        }
    }
    let exits = clean
        .iter()
        .map(|&j| (j, memory.range(j + 1..).next().copied().unwrap_or(n)))
        .collect();
    choices.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (k, _) in choices {
        if memory.len() >= f.room() {
            break;
        }
        memory.insert(k);
        if !valid(&memory, &entries, &clean) {
            memory.remove(&k);
        }
    }
    let memory = f.fill(&memory, &[], |set| valid(set, &entries, &clean));
    entries.sort_unstable();
    Placed { memory, entries, exits }
}

fn options(f: &Frame) -> (Vec<i64>, Vec<f32>) {
    let (n, half, long) = (f.n, f.half, f.long);
    let anchors: BTreeSet<i64> = f.hot.values().copied().filter(|k| !f.near.contains(k)).collect();
    let mut points = BTreeSet::new();
    for &a in &anchors {
        for i in -10..11 {
            let k = a + i * half;
            if (0..n - 12).contains(&k)
                && f.spans.iter().all(|(l, r)| a.max(k) <= *l || a.min(k) >= *r)
                && anchors.iter().all(|x| (x - k).abs() >= half / 2)
            {
                points.insert(k);
            }
        }
    }
    let mut rows = Vec::new();
    for &k in &points {
        let whole = [n, k, 0, n - k, anchors.len() as i64, k % long, k % half];
        rows.extend(whole.map(|x| x as f32));
        let at = rows.len() - 5;
        rows[at] = (k as f64 / n as f64) as f32;
        for slot in ["A", "B", "C", "D", "E"] {
            let d = k - f.hot.get(slot).copied().filter(|a| anchors.contains(a)).unwrap_or(-999);
            rows.extend([d, d.abs(), d.rem_euclid(long), d.rem_euclid(half)].map(|x| x as f32));
        }
        rows.push(anchors.range(..k).next_back().map_or(999, |a| k - a) as f32);
        rows.push(anchors.range(k + 1..).next().map_or(999, |a| a - k) as f32);
    }
    (points.into_iter().collect(), rows)
}

fn learned(f: &Frame, forest: &Forest, placed: &Placed) -> Option<BTreeSet<i64>> {
    let clear = |k: i64| !placed.exits.iter().any(|(a, b)| *a < k && k < *b);
    let mut chosen = f.points.clone();
    for &(left, right) in &placed.exits {
        chosen.insert(left);
        if right < f.n {
            chosen.insert(right);
        }
    }
    let mut accepted = vec![];
    for &k in &placed.entries {
        if clear(k)
            && chosen.len() < f.room()
            && f.boundary(k)
            && !f.spans.iter().any(|(l, r)| *l < k && k < *r)
        {
            chosen.insert(k);
            accepted.push(k);
        }
    }
    let (points, rows) = options(f);
    let scores = forest.score(&rows, points.len())?;
    let weights: Vec<_> = points.iter().copied().zip(scores).collect();
    let mut ranked = weights.clone();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    for (k, score) in ranked {
        if chosen.len() == f.room() || score < 0.42 {
            break;
        }
        if clear(k) && chosen.range(k - f.half + 1..k + f.half).next().is_none() {
            chosen.insert(k);
        }
    }
    Some(f.fill(&chosen, &weights, |set| {
        set.iter().all(|&k| {
            clear(k) && accepted.iter().all(|&j| j == k || (j - k).abs() >= f.half)
        })
    }))
}

fn preserved(f: &Frame, v: &Voices, set: &BTreeSet<i64>, placed: &Placed) -> bool {
    let entering = placed.entries.iter().map(|k| (*k, true));
    entering.chain(placed.exits.iter().map(|e| (e.0, false))).all(|(k, sung)| {
        neighbors(set, k, f.n).is_some_and(|(l, r)| {
            k - l >= f.half
                && (!sung || r == f.n || r - k >= f.half)
                && (sung || r >= k + f.long)
                && v.sung(l, k) != sung
                && v.sung(k, r) == sung
        })
    })
}

fn admit(f: &Frame, v: &Voices, set: &mut BTreeSet<i64>, k: i64) {
    if !set.insert(k) || set.len() <= f.room() {
        return;
    }
    let loss = |j: i64| {
        let left = set.range(..j).next_back().copied();
        let right = set.range(j + 1..).next().copied().unwrap_or(f.n);
        let turns = left.is_some_and(|l| v.sung(l, j) != v.sung(j, right) || v.sung(l, j) != v.sung(l, right));
        (turns, right - left.unwrap_or(0), -j)
    };
    let spare = set.iter().copied().filter(|j| *j != k && !f.points.contains(j));
    let gone = spare.min_by_key(|&j| loss(j)).unwrap_or(k);
    set.remove(&gone);
}

pub fn place(profile: &Profile, e: &Evidence, forest: Option<&Forest>) -> Option<Plan> {
    let anchors = e.anchors.as_ref()?;
    let stamps: Vec<i64> = (0..e.beats)
        .map(|k| (k as f64 * 60000. / e.bpm + e.first).round_ties_even() as i64)
        .take_while(|t| *t < e.duration)
        .collect();
    let v = Voices {
        voice: e.voice.as_bytes(),
        light: e.light.as_bytes(),
        stamps,
        duration: e.duration,
        seen: RefCell::default(),
    };
    let f = Frame::new(profile, anchors, e.flat, e.phase, v.stamps.len() as i64, &e.fixed)?;
    if f.points.len() > f.room() {
        return None;
    }
    let placed = markers(&f, &v);
    let mut memory = placed.memory.clone();
    if profile.memory.learned.contains(&e.family) {
        if let Some(set) = forest.and_then(|t| learned(&f, t, &placed)) {
            if preserved(&f, &v, &set, &placed) {
                memory = set;
            }
        }
    }
    for &k in &f.near {
        admit(&f, &v, &mut memory, k);
    }
    let hidden = f.hidden();
    memory.retain(|k| !hidden.contains(k));
    while memory.len() > profile.memory.limit {
        memory.pop_last();
    }
    let colored = |starts: &BTreeSet<i64>| -> Vec<(i64, i64, bool)> {
        let ends = starts.iter().skip(1).copied().chain([f.n]);
        starts.iter().copied().zip(ends).map(|(a, b)| (a, b, v.sung(a, b))).collect()
    };
    let parts = colored(&memory);
    let phrases = colored(&f.hot.values().copied().collect());
    let time = |k: i64| v.at(k) as f64 / 1000.;
    let pink = |sung: bool| profile.pink(sung);
    let pink_hot = f
        .pads()
        .filter(|(_, k)| {
            let part = parts.iter().rfind(|p| p.0 <= *k).or_else(|| phrases.iter().find(|p| p.0 == *k));
            pink(part.is_some_and(|p| p.2))
        })
        .map(|(s, _)| s.to_string())
        .collect();
    Some(Plan {
        beats: vec![],
        bpm: e.bpm,
        first: e.downbeat(),
        hot: f.pads().map(|(s, k)| (s.to_string(), time(k))).collect(),
        memory: parts.iter().map(|p| time(p.0)).collect(),
        pink_hot,
        pink_memory: parts.iter().filter(|p| pink(p.2)).map(|p| time(p.0)).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cue_kernel::guide::{Grid, Guide, Step};
    use serde_json::Value;
    use std::fs;

    const HOME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");

    fn text() -> String {
        fs::read_to_string(format!("{HOME}/Profiles/ZK.json")).unwrap()
    }

    fn changed(from: &str, to: &str) -> Profile {
        let text = text();
        assert!(text.contains(from));
        Profile::read(&text.replace(from, to)).unwrap()
    }

    fn compare(cases: &str, forest: Option<&Forest>) -> (usize, usize, Vec<String>) {
        let profile = Profile::read(&text()).unwrap();
        let (mut same, mut refused, mut wrong) = (0, 0, vec![]);
        for line in cases.lines() {
            let case: Value = serde_json::from_str(line).unwrap();
            let e: Evidence = serde_json::from_value(case["evidence"].clone()).unwrap();
            if forest.is_none() && e.family == "140-ukg" {
                continue;
            }
            let plan = place(&profile, &e, forest).map(|p| {
                let ms = |s: &f64| (s * 1000.).round() as i64;
                let hot = p.hot.iter().map(|(s, t)| (s.clone(), ms(t), p.pink_hot.contains(s)));
                let memory = p.memory.iter().map(|t| ("M".into(), ms(t), p.pink_memory.contains(t)));
                let mut all: Vec<(String, i64, bool)> = hot.chain(memory).collect();
                all.sort();
                all
            });
            if case["expected"]["error"].is_string() {
                refused += 1;
                continue;
            }
            let want: Vec<(String, i64, bool)> =
                serde_json::from_value(case["expected"]["cues"].clone()).unwrap();
            if plan.as_ref() == Some(&want) {
                same += 1
            } else {
                wrong.push(format!("{} {:?}\n{want:?}\n{plan:?}", e.family, e.anchors));
            }
        }
        (same, refused, wrong)
    }

    fn quiet(drop1: i64, drop2: Option<i64>, outro: Option<i64>, extra1: i64) -> Evidence {
        Evidence {
            bpm: 174.,
            first: 0.,
            beats: 870,
            seconds: 300.,
            family: "roll".into(),
            notes: vec![],
            phase: 0,
            duration: 300000,
            anchors: Some(Anchors { drop1, drop2, outro, extra1, extra2: 0 }),
            flat: false,
            voice: "0".repeat(1291),
            light: "0".repeat(1291),
            proof: serde_json::Value::Null,
            tempo: vec![],
            fixed: BTreeMap::new(),
        }
    }

    fn bars(times: impl IntoIterator<Item = f64>) -> Vec<i64> {
        times.into_iter().map(|t| (t * 174. / 240.).round() as i64).collect()
    }

    #[test]
    fn linear_is_the_same_profile_in_other_letters() {
        let plain = |text: &str| {
            let profile = Profile::read(text).unwrap().roles();
            (format!("{:?} {:?} {} {:?}", profile.hot, profile.memory, profile.phrase, profile.extensions), profile)
        };
        let (zk, linear) = (plain(&text()), plain(&fs::read_to_string(format!("{HOME}/Profiles/LINEAR.json")).unwrap()));
        assert_eq!(zk.0, linear.0);
        assert!(zk.1.letters.plain() && linear.1.letters.to_string() == "ABCEFDGH");
        let e = quiet(33, Some(97), Some(145), 1);
        let plan = place(&linear.1, &e, None).unwrap();
        assert_eq!(plan, place(&zk.1, &e, None).unwrap());
        let written = plan.clone().written(linear.1.letters);
        assert_eq!(bars(written.hot.values().copied()), [0, 16, 33, 65, 81, 97, 145]);
        assert_eq!((written.memory, written.first), (plan.memory, plan.first));
    }

    #[test]
    fn the_file_decides() {
        let e = quiet(33, Some(97), Some(145), 1);
        let zk = Profile::read(&text()).unwrap();
        let plan = place(&zk, &e, None).unwrap();
        assert_eq!(bars(plan.hot.values().copied()), [0, 16, 33, 81, 97, 65, 145]);
        assert!(bars(plan.memory.clone()).contains(&32));

        let short = text().replace("\"phrase\": 16", "\"phrase\": 8").replace("[1, 2, 4, 8]", "[1, 2, 4]").replace("\"bars\": -16", "\"bars\": -8");
        let short = Profile::read(&short).unwrap();
        let plan = place(&short, &e, None).unwrap();
        assert_eq!(bars(plan.hot.values().copied()), [16, 24, 33, 89, 97, 81, 145]);

        let file = text();
        let line = file.split_inclusive('\n').find(|line| line.contains("\"slot\": \"F\"")).unwrap();
        let plan = place(&changed(line, ""), &e, None).unwrap();
        assert_eq!(plan.hot.keys().collect::<Vec<_>>(), ["A", "B", "C", "D", "E", "H"]);

        let loose = changed("\"extensions\": [1, 2, 4, 8]", "\"extensions\": [2, 4]");
        assert_eq!(bars(place(&loose, &e, None).unwrap().hot.values().copied())[1], 17);

        let few = changed("\"limit\": 10", "\"limit\": 8");
        assert_eq!(place(&few, &e, None).unwrap().memory.len(), 8);

        let apart = changed("\"onHotCues\": true", "\"onHotCues\": false");
        let plan = place(&apart, &e, None).unwrap();
        assert!(!plan.memory.is_empty() && plan.memory.iter().all(|m| !plan.hot.values().any(|h| h == m)));

        let swapped = changed("\"vocal\": \"pink\", \"instrumental\": \"blue\"", "\"vocal\": \"blue\", \"instrumental\": \"pink\"");
        assert_eq!(place(&swapped, &e, None).unwrap().pink_hot.len(), 7);
        assert!(place(&zk, &e, None).unwrap().pink_hot.is_empty());
    }

    #[test]
    fn f_needs_more_than_sixteen_bars_after_c() {
        let zk = Profile::read(&text()).unwrap();
        let was = changed(", \"apart\": 16", "");
        for (gap, stays) in [(1, false), (8, false), (15, false), (16, false), (17, true), (24, true), (32, true)] {
            for extra2 in [0, 2] {
                let mut e = quiet(33, Some(33 + gap + 32 + extra2), Some(145), 1);
                e.anchors.as_mut().unwrap().extra2 = extra2;
                let (new, old) = (place(&zk, &e, None).unwrap(), place(&was, &e, None).unwrap());
                assert_eq!(new.hot.contains_key("F"), stays, "{gap} {extra2}");
                assert_eq!(bars([old.hot["F"]]), [33 + gap]);
                assert!(new.hot.iter().all(|(s, t)| old.hot[s] == *t) && new.hot.len() + usize::from(!stays) == old.hot.len());
                assert_eq!((&new.memory, &new.pink_memory), (&old.memory, &old.pink_memory));
            }
        }
        let mut own = quiet(33, Some(81), Some(145), 0);
        own.fixed.insert("F".into(), 49);
        assert_eq!(bars([place(&zk, &own, None).unwrap().hot["F"]]), [49]);
    }

    #[test]
    fn short_and_odd_tracks_fit() {
        let zk = Profile::read(&text()).unwrap();
        let near = place(&zk, &quiet(8, Some(25), None, 0), None).unwrap();
        assert_eq!(bars(near.hot.values().copied()), [8, 25, 201]);
        assert!([0, 9].iter().all(|b| bars(near.memory.clone()).contains(b)));
        let single = place(&zk, &quiet(32, None, None, 0), None).unwrap();
        assert_eq!(single.hot.keys().collect::<Vec<_>>(), ["A", "B", "C", "H"]);
        for drop1 in 0..60 {
            for drop2 in drop1 + 1..200 {
                let e = quiet(drop1, Some(drop2), None, 0);
                let plan = place(&zk, &e, None).unwrap();
                assert!(plan.memory.windows(2).all(|w| w[0] < w[1]) && plan.memory.len() <= 10);
            }
        }
    }

    fn intro(drop1: i64, extra1: i64) -> Evidence {
        Evidence {
            bpm: 140.,
            first: 57.,
            beats: 189,
            seconds: 81.,
            duration: 81000,
            voice: "0".repeat(349),
            light: "0".repeat(349),
            ..quiet(drop1, Some(28), Some(44), extra1)
        }
    }

    fn old() -> Profile {
        changed("\"short\": -8, \"marker\": true, ", "")
    }

    #[test]
    fn a_short_intro_gets_a_memory_cue_eight_bars_before_c() {
        let zk = Profile::read(&text()).unwrap();
        let (new, was) = (place(&zk, &intro(10, 0), None).unwrap(), place(&old(), &intro(10, 0), None).unwrap());
        assert_eq!((new.first, new.hot["C"]), (0.057, 17.2));
        assert_eq!((&new.hot, &new.memory), (&was.hot, &was.memory));
        assert!(!new.hot.contains_key("A") && !new.hot.contains_key("B") && new.memory.contains(&3.486));
        for (drop1, extra, b, mark) in [(16, 0, Some(0), 0), (17, 0, Some(1), 1), (15, 0, None, 7), (8, 0, None, 0), (17, 2, None, 7), (10, 2, None, 0)] {
            let plan = place(&zk, &quiet(drop1, Some(97), Some(145), extra), None).unwrap();
            assert_eq!(plan.hot.get("B").map(|t| bars([*t])[0]), b, "{drop1} {extra}");
            assert!(!plan.hot.contains_key("A") && bars(plan.memory.clone()).contains(&mark), "{drop1} {extra}");
            assert!(plan.hot.values().all(|h| plan.memory.contains(h)));
        }
        assert!(!place(&zk, &quiet(4, Some(97), Some(145), 0), None).unwrap().hot.contains_key("B"));
        assert_eq!(place(&zk, &quiet(31, Some(97), Some(145), 0), None).unwrap().hot.keys().map(String::as_str).collect::<String>(), "BCDEFH");
        let mut own = quiet(10, Some(97), Some(145), 0);
        own.fixed.insert("B".into(), 2);
        assert_eq!(bars([place(&zk, &own, None).unwrap().hot["B"]]), [2]);
    }

    #[test]
    fn a_short_intro_marker_takes_the_place_of_a_fill() {
        let zk = Profile::read(&text()).unwrap();
        let e = Evidence { beats: 1392, seconds: 480., duration: 480000, voice: "0".repeat(2068), light: "0".repeat(2068), ..quiet(12, Some(220), Some(300), 0) };
        let (new, was) = (place(&zk, &e, None).unwrap(), place(&old(), &e, None).unwrap());
        let gone: Vec<_> = was.memory.iter().filter(|m| !new.memory.contains(m)).collect();
        assert_eq!((new.memory.len(), gone.len()), (10, 1));
        assert!(bars(new.memory.clone()).contains(&4) && !was.hot.values().any(|h| h == gone[0]));
    }

    #[test]
    fn d_and_h_need_more_than_eight_bars() {
        let zk = Profile::read(&text()).unwrap();
        for (gap, stays) in [(1, false), (4, false), (8, false), (9, true), (12, true), (16, true)] {
            let plan = place(&zk, &quiet(33, Some(33 + gap + 16), Some(145), 0), None).unwrap();
            assert_eq!(plan.hot.contains_key("D"), stays, "{gap}");
            assert!(!plan.hot.contains_key("F") && bars(plan.memory).contains(&(33 + gap)));
            let plan = place(&zk, &quiet(33, Some(97), Some(97 + gap), 0), None).unwrap();
            assert_eq!(plan.hot.contains_key("H"), stays, "{gap}");
            assert!(bars(plan.memory).contains(&(97 + gap)));
        }
        for gap in [8, 12, 16] {
            let plan = place(&zk, &quiet(33, Some(33 + gap), Some(145), 0), None).unwrap();
            assert_eq!(plan.hot.keys().map(String::as_str).collect::<String>(), "ABCEH", "{gap}");
        }
        let mut own = quiet(33, Some(57), Some(65), 0);
        own.fixed.extend([("D".into(), 41), ("H".into(), 65)]);
        assert_eq!(place(&zk, &own, None).unwrap().hot.keys().map(String::as_str).collect::<String>(), "ABCDEH");
    }

    #[test]
    fn a_missing_outro_is_counted_from_the_last_drop() {
        let zk = Profile::read(&text()).unwrap();
        for (drop1, drop2, h) in [(33, Some(97), Some(201)), (33, Some(100), Some(196)), (33, None, Some(201)), (33, Some(186), None), (33, Some(184), Some(200)), (33, Some(210), None)] {
            let plan = place(&zk, &quiet(drop1, drop2, None, 0), None).unwrap();
            assert_eq!(plan.hot.get("H").map(|t| bars([*t])[0]), h, "{drop2:?}");
            assert!(h.is_none_or(|h| bars(plan.memory).contains(&h)));
        }
    }

    #[test]
    fn f_stays_out_without_a_break() {
        let zk = Profile::read(&text()).unwrap();
        let e = quiet(33, Some(97), Some(145), 0);
        let (flat, was) = (place(&zk, &Evidence { flat: true, ..e.clone() }, None).unwrap(), place(&zk, &e, None).unwrap());
        assert_eq!(flat.hot.keys().map(String::as_str).collect::<String>(), "ABCDEH");
        assert_eq!(flat.memory, was.memory);
        let mut own = Evidence { flat: true, ..e };
        own.fixed.insert("F".into(), 65);
        assert_eq!(place(&zk, &own, None).unwrap().hot, was.hot);
    }

    #[test]
    fn another_grid_keeps_the_places() {
        let e = quiet(33, Some(97), Some(145), 1);
        let (same, clean) = e.moved(174., e.downbeat()).unwrap();
        let zk = Profile::read(&text()).unwrap();
        assert!(clean && place(&zk, &same, None) == place(&zk, &e, None));
        let (half, clean) = e.moved(87., 0.).unwrap();
        assert!(!clean && half.anchors.as_ref().unwrap().drop1 == 17);
        assert!(e.moved(f64::NAN, 0.).is_none() && e.moved(9000., 0.).is_none());
    }

    #[test]
    fn corrected_cues_lead_the_rest() {
        let zk = Profile::read(&text()).unwrap();
        let e = quiet(35, Some(115), Some(139), 0);
        let bar = 240. / 174.;
        let laid = |sets: &[(&str, f64)]| {
            let mut now = Grid { bpm: 174., first: 0., hot: BTreeMap::new() };
            let story: Vec<Step> = sets.iter().map(|(name, b)| {
                let before = now.clone();
                now.hot.insert(name.chars().next().unwrap(), b * bar);
                Step { action: format!("Set {name}"), before, after: now.clone() }
            }).collect();
            let answer = Guide::read(&story, &now).reason(&now, &[], 0, e.drops(), 217).unwrap();
            place(&zk, &e.onto(174., 0., false).unwrap().led(&answer).unwrap(), None).unwrap()
        };
        let at = |plan: &Plan, s: &str| plan.hot.get(s).map(|t| t / bar).map(|b| (b * 4.).round() / 4.);
        let plan = laid(&[("C", 31.5), ("E", 95.5)]);
        assert_eq!(["B", "C", "F", "D", "E"].map(|s| at(&plan, s)), [15.5, 31.5, 63.5, 79.5, 95.5].map(Some));
        assert!((plan.first - 0.5 * bar).abs() < 1e-9);
        let plan = laid(&[("C", 35.)]);
        assert_eq!(["B", "C"].map(|s| at(&plan, s)), [19., 35.].map(Some));
        for lead in [2., 4., 8.] {
            let plan = laid(&[("B", 19.), ("C", 35. + lead)]);
            assert_eq!(["A", "B", "C"].map(|s| at(&plan, s)), [3., 19., 35. + lead].map(Some), "{lead}");
            assert!(plan.memory.iter().any(|t| ((t / bar) - 35.).abs() < 0.01), "{lead}");
            let plan = laid(&[("B", 19. + lead), ("C", 35.)]);
            assert_eq!(["A", "B", "C"].map(|s| at(&plan, s)), [3. + lead, 19. + lead, 35.].map(Some), "{lead}");
        }
    }

    #[test]
    fn a_track_without_drops_takes_them_from_the_user() {
        let zk = Profile::read(&text()).unwrap();
        let bare = Evidence { anchors: None, voice: String::new(), light: String::new(), duration: 0, ..quiet(35, None, None, 0) };
        let answer = Answer { phase: 1, drops: Drops { first: 33, second: Some(97), ..Drops::default() }, ..Answer::default() };
        let plan = place(&zk, &bare.led(&answer).unwrap(), None).unwrap();
        assert_eq!(plan.hot.keys().collect::<Vec<_>>(), ["A", "B", "C", "D", "E", "F", "H"]);
        assert!(plan.memory.len() >= 6 && plan.pink_hot.is_empty());
    }

    #[test]
    fn damaged_profiles_say_what_is_wrong() {
        let text = text();
        let why = |from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            Profile::read(&text.replacen(from, to, 1)).unwrap_err()
        };
        assert!(why("\"schema\": 1", "\"schema\": 9").contains("newer NU CRATE"));
        assert!(why("\"phrase\": 16", "\"phrase\": 0").contains("phrase"));
        assert!(why("\"limit\": 10", "\"limit\": 99").contains("1 to 10"));
        assert!(why("[16, 8, 4, 2, 1]", "[1, 2]").contains("long to short"));
        assert!(why("[1, 2, 4, 8]", "[16]").contains("extension"));
        assert!(why("\"short\": -8", "\"short\": -24").contains("short intro"));
        assert!(why("\"short\": -8", "\"short\": 8").contains("short intro"));
        assert!(why("\"apart\": 16", "\"apart\": 0").contains("F has no clear distance"));
        assert!(why("\"after\": \"C\", \"apart\": 16", "\"apart\": 16").contains("F has no clear distance"));
        assert!(why("\"short\": -8, ", "").contains("short intro"));
        assert!(why("\"tail\": 16", "\"tail\": 0").contains("distance to the end"));
        assert!(why("\"needs\": \"break\"", "\"needs\": \"luck\"").contains("something unknown"));
        assert!(why("\"slot\": \"A\"", "\"slot\": \"Z\"").contains("Z is not"));
        assert!(why("\"slot\": \"A\"", "\"slot\": \"H\"").contains("H is there twice"));
        assert!(why("\"from\": \"C\"", "\"from\": \"A\"").contains("counts from itself"));
        assert!(why("\"anchor\": \"drop1\"", "\"anchor\": \"drop3\"").contains("no clear position"));
        assert!(why("\"anchor\": \"drop1\"", "\"anchor\": \"outro\"").contains("first drop"));
        assert!(why("\"vocal\": \"pink\"", "\"vocal\": \"green\"").contains("pink or blue"));
        assert!(Profile::read(&text[..200]).unwrap_err().contains("damaged"));
    }

    #[test]
    fn matches_the_planner() {
        let evidence = Evidence {
            bpm: 120., first: 125., beats: 16, seconds: 8., duration: 8000,
            voice: "0".repeat(35), light: "0".repeat(35), ..quiet(1, None, Some(3), 0)
        };
        let case = serde_json::json!({"evidence": evidence, "expected": {"cues": [
            ["C", 2125, false], ["H", 6125, false], ["M", 125, false], ["M", 2125, false],
            ["M", 4125, false], ["M", 6125, false]
        ]}});
        assert_eq!(compare(&case.to_string(), None), (1, 0, vec![]));
    }

}
