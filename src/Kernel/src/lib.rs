//! Static-grid planning, metering and bounded artwork and preview reads.
mod added;
pub mod arrive;
pub mod art;
pub mod ask;
mod bands;
pub mod beats;
mod bond;
mod pcm;
mod catalog;
mod compare;
pub mod correction;
mod cover;
mod cuenames;
mod cuetrail;
mod echo;
mod ending;
pub mod journal;
mod intro;
mod iso;
mod keep;
mod keynames;
mod keyplan;
mod keys;
pub mod keyfind;
mod listfile;
pub mod kin;
mod loud;
mod meter;
mod midi;
mod matching;
pub mod sets;
mod difference;
mod drive;
mod mix;
mod nearest;
pub mod mytags;
mod fetching;
mod filter;
mod fit;
pub mod flow;
mod follows;
mod notes;
mod offer;
mod orders;
mod overall;
mod preview;
mod range;
mod removal;
pub mod rest;
pub mod returns;
mod resume;
pub mod publish;
pub mod guide;
pub mod letters;
mod history;
mod home;
pub mod second;
pub mod section;
pub mod smart;
pub mod stems;
pub mod songtags;
pub mod span;
mod stick;
mod slots;
pub mod sung;
mod sweep;
pub mod tagfile;
mod tags;
mod takeover;
mod tempo;
mod loops;
mod loopedit;
mod loophand;
mod pairs;
pub mod place;
mod quick;
mod tints;
mod tones;
mod tracklist;
mod turns;
mod unsaved;
mod upkeep;
pub mod updates;
pub mod watch;
mod wave;
use letters::Letters;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
use std::panic::catch_unwind;

#[derive(Deserialize, Default, Clone)]
struct Request {
    bpm: f64,
    previous_bpm: Option<f64>,
    first: f64,
    duration: f64,
    hot: Map<char, f64>,
    memory: Vec<f64>,
    slot: Option<char>,
    at: Option<f64>,
    grid: Option<f64>,
    locks: Set<char>,
    vocals: Vec<[f64; 2]>,
    genre: String,
    source: Option<char>,
    #[serde(default)]
    settled: Set<char>,
    #[serde(default)]
    letters: Option<String>,
    #[serde(skip)]
    led: bool,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Proposal {
    bpm: f64,
    first: f64,
    hot: Map<char, f64>,
    memory: Vec<f64>,
    pink_hot: Vec<char>,
    pink_memory: Vec<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    followed: Vec<char>,
}

impl Request {
    fn roles(&mut self) -> Letters {
        let chosen = self.letters.as_deref().and_then(Letters::parse).unwrap_or_default();
        let own = Letters::read(&self.hot, self.previous_bpm.filter(|bpm| *bpm > 0.).unwrap_or(self.bpm), chosen);
        if !own.plain() {
            self.hot = letters::turned(std::mem::take(&mut self.hot), own, Letters::ZK);
            for set in [&mut self.locks, &mut self.settled] {
                *set = std::mem::take(set).into_iter().map(|slot| own.role(slot)).collect();
            }
            (self.slot, self.source) = (self.slot.map(|slot| own.role(slot)), self.source.map(|slot| own.role(slot)));
        }
        own
    }
}

impl Proposal {
    fn written(mut self, own: Letters) -> Self {
        self.hot = letters::turned(self.hot, Letters::ZK, own);
        (self.pink_hot, self.followed) = (letters::listed(self.pink_hot, Letters::ZK, own), letters::listed(self.followed, Letters::ZK, own));
        self
    }
}

fn bpm_ok(b: f64) -> bool {
    (20.0..=400.0).contains(&b)
}
fn time_ok(t: f64) -> bool {
    (0.0..=86400.).contains(&t)
}

/// # Safety
/// result points to two writable doubles. Project to the nearest bar phase
/// using nominal source clocks. Do not allocate on the audio path.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_sync(
    m: f64,
    m0: f64,
    mb: f64,
    f: f64,
    f0: f64,
    fb: f64,
    result: *mut f64,
) -> i32 {
    if result.is_null() || ![m, f, m0, f0].into_iter().all(time_ok) || !bpm_ok(mb) || !bpm_ok(fb) {
        return 0;
    }
    let phase = ((m - m0) * mb / 240.).rem_euclid(1.);
    let mut position = f0 + (((f - f0) * fb / 240. - phase).round() + phase) * 240. / fb;
    if position < -1e-9 {
        position += 240. / fb;
    }
    result.write(position.max(0.));
    result.add(1).write(mb / fb);
    1
}

/// # Safety
/// src and dst are non-overlapping valid buffers of len and cap bytes respectively.
/// Failure returns zero and leaves the destination untouched.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_plan(
    src: *const u8,
    len: usize,
    dst: *mut u8,
    cap: usize,
) -> usize {
    answer(src, len, dst, cap, plan)
}

/// # Safety
/// As nu_studio_plan. bands points to count cells of three bytes at rate cells per second, or is null.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_follow(
    src: *const u8,
    len: usize,
    bands: *const u8,
    count: usize,
    rate: f64,
    dst: *mut u8,
    cap: usize,
) -> usize {
    let known = !bands.is_null() && (1..=20_000_000).contains(&count);
    answer(src, len, dst, cap, |r| {
        let (bpm, first, duration) = (r.bpm, r.first, r.duration);
        echo::follow(r, || {
            let bands = known.then(|| std::slice::from_raw_parts(bands, count * 3))?;
            echo::Ears::hear(bands, rate, bpm, first.rem_euclid(240. / bpm), duration)
        })
    })
}

unsafe fn answer(
    src: *const u8,
    len: usize,
    dst: *mut u8,
    cap: usize,
    work: impl FnOnce(Request) -> Option<Proposal> + std::panic::UnwindSafe,
) -> usize {
    if src.is_null() || dst.is_null() || !(1..=1_048_576).contains(&len) {
        return 0;
    }
    catch_unwind(|| {
        let mut req: Request = serde_json::from_slice(std::slice::from_raw_parts(src, len)).ok()?;
        let own = req.roles();
        let bytes = serde_json::to_vec(&work(req)?.written(own)).ok()?;
        if bytes.len() > cap {
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        Some(bytes.len())
    })
    .ok()
    .flatten()
    .unwrap_or(0)
}

type Points = Map<char, i64>;

const APART: i64 = 64;
const TIGHT: i64 = 32;
const EXTRAS: [i64; 3] = [4, 8, 16];

fn lead(b: i64, c: i64, marked: impl Fn(i64) -> bool) -> i64 {
    let extra = c - b - 32;
    let near = extra == 0 || matches!(extra, 4 | 8 | 16) && marked(b + 32);
    if b < 32 && near { 32 } else { 64 }
}

fn early(b: Option<i64>, c: i64, marked: impl Fn(i64) -> bool) -> (i64, i64) {
    let Some(b) = b else {
        let hidden = |x: &i64| (32 + x..64 + x).contains(&c) && marked(c - x) && marked(c - 32 - x) && !marked(c - 32);
        let x = EXTRAS.into_iter().find(hidden).unwrap_or(0);
        return (if c < 64 + x { 32 } else { 64 }, x);
    };
    let gap = lead(b, c, &marked);
    let x = c - b - gap;
    (gap, if matches!(x, 4 | 8 | 16 | 32) && marked(b + gap) { x } else { 0 })
}

fn late(d: Option<i64>, c: Option<i64>, e: i64, marked: impl Fn(i64) -> bool) -> i64 {
    let Some(d) = d else {
        let tight = |k: i64| c.is_some_and(|c| (1..=TIGHT).contains(&(k - c)));
        let hidden = |y: &i64| tight(e - 64 - y) && marked(e - y) && marked(e - 64 - y) && !marked(e - 64);
        return EXTRAS.into_iter().find(hidden).unwrap_or(0);
    };
    let y = e - d - 64;
    if matches!(y, 4 | 8 | 16 | 32) && marked(d + 64) { y } else { 0 }
}

// Times in seconds outside this boundary, integer beats within.
fn plan(mut r: Request) -> Option<Proposal> {
    // A metadata edit operates on the unloaded track. Work on its saved grid
    // and keep the user's free G anchor fixed in absolute time.
    if let Some(old) = r.previous_bpm {
        let gridded = old != 0.;
        let old = if gridded {old} else {r.bpm};
        if !bpm_ok(r.bpm) || !bpm_ok(old) || !time_ok(r.first)
            || !time_ok(r.duration) || r.first >= r.duration || r.memory.len() > 10
            || r.grid.is_some() || r.slot.is_some() || r.at.is_some() {
            return None;
        }
        let scale = |t: &mut f64| {
            if !time_ok(*t) || *t >= r.duration {return None;}
            *t = r.first + (*t-r.first)*old/r.bpm;
            (time_ok(*t) && *t < r.duration).then_some(())
        };
        for (&slot,t) in &mut r.hot {
            if slot != 'G' { scale(t)?; }
        }
        for t in &mut r.memory { scale(t)?; }
        if r.hot.is_empty() || !gridded {
            let sung = |t: f64| r.vocals.iter().any(|[a,b]| t>=*a && t<*b);
            let start = |t: f64| section::under(&r.memory, t).map_or(t, |i| r.memory[i]);
            let pink_memory = r.memory.iter().copied().filter(|t| sung(*t)).collect();
            let pink_hot = r.hot.iter().filter(|(_,t)| sung(start(**t))).map(|(slot,_)| *slot).collect();
            return Some(Proposal {bpm:r.bpm,first:r.first,hot:r.hot,memory:r.memory,
                pink_hot,pink_memory,followed:vec![]});
        }
    }
    let valid = |t: f64| time_ok(t) && t < r.duration;
    if !bpm_ok(r.bpm)
        || !time_ok(r.duration)
        || !valid(r.first)
        || r.grid.is_some_and(|x| !valid(x))
        || r.at.is_some_and(|x| !valid(x))
        || r.slot.is_some() != r.at.is_some()
        || r.memory.len() > 10
        || r.vocals.len() > 10000
        || r.hot
            .keys()
            .chain(&r.slot)
            .any(|&s| !('A'..='H').contains(&s))
        || r.hot.values().chain(&r.memory).any(|&x| !valid(x))
        || r.locks.iter().any(|s| !r.hot.contains_key(s))
        || r.vocals
            .iter()
            .any(|&[a, b]| !time_ok(a) || !time_ok(b) || a >= b)
    {
        return None;
    }
    let beat = 60. / r.bpm;
    let bar = beat * 4.;
    let phase = |t: f64| {
        let p = t.rem_euclid(bar);
        if p < 1e-8 || bar - p < 1e-8 {
            0.
        } else {
            p
        }
    };
    let old = phase(r.first);
    let first = phase(r.grid.unwrap_or(r.first));
    let offset = ((old - first) / bar).round() as i64 * 4;
    let from_old = |t: f64| ((t - old) / beat).round() as i64 + offset;
    let from_new = |t: f64| ((t - first) / beat).round() as i64;
    let time = |k: i64| first + k as f64 * beat;
    let n = (((r.duration - first) / beat) - 1e-8).ceil() as i64;
    if n <= 0 {
        return None;
    }
    let mut raw: Points = r.hot.iter().map(|(&s, &t)| (s, from_old(t))).collect();
    if let Some(s) = r.source {
        if s == r.slot? || (r.hot.get(&s)? - r.at?).abs() > 0.0005 || r.locks.contains(&s) {
            return None;
        }
        // G and H have no generative rule. Only explicit reassignment releases them.
        if matches!(s, 'G' | 'H') {
            raw.remove(&s);
        }
    }
    let prev: Set<_> = r.memory.iter().map(|&t| from_old(t)).collect();
    // A prior extension needs both the longer lead-in and the separate marker.
    // Never infer a fake-out from a silent gap or a changed C/E alone.
    let marked = |k: i64| prev.contains(&k);
    let cue = |s: char| raw.get(&s).copied();
    let (gap, mut x) = cue('C').map_or((64, 0), |c| early(cue('B'), c, marked));
    let mut y = cue('E').map_or(0, |e| late(cue('D'), cue('C'), e, marked));
    let rest = cue('E').map(|e| e - 128 - y);
    let flat = !raw.contains_key(&'F')
        && raw.contains_key(&'D')
        && rest.zip(cue('C')).is_some_and(|(f, c)| f - c > APART && marked(f));
    if let (Some(s), Some(t)) = (r.slot, r.at) {
        let k = from_new(t);
        if !(0..n).contains(&k) {
            return None;
        }
        // Moving C/E onto a different phrase revokes an inherited extension.
        if s == 'C' && raw.get(&'C') != Some(&k) {
            x = 0;
        }
        if s == 'E' && raw.get(&'E') != Some(&k) {
            y = 0;
        }
        raw.insert(s, k);
        match s {
            'A' | 'B' => {
                raw.insert('C', k + if s == 'A' { 128 } else if k < gap { gap } else { 64 } + x);
            }
            'F' | 'D' => {
                raw.insert('E', k + if s == 'F' { 128 } else { 64 } + y);
            }
            _ => {}
        }
    }
    let mut hot = Points::new();
    let mut fake = Vec::new();
    // Confirmed independent E and H stay anchored.
    if let Some(&c) = raw.get(&'C') {
        if c < x {
            return None;
        }
        hot.insert('C', c);
        if c >= 64 + x {
            hot.insert('B', c - 64 - x);
        } else if c >= 32 + x {
            hot.insert('B', c - 32 - x);
        }
        if c >= 128 + x {
            hot.insert('A', c - 128 - x);
        }
        if x > 0 {
            fake.push((c - x, c));
        }
    }
    if let Some(&e) = raw.get(&'E') {
        let c = hot.get(&'C').copied().unwrap_or(-1);
        if e - TIGHT < c {
            return None;
        }
        if e - y <= c {
            y = 0;
        }
        hot.insert('E', e);
        if e - 64 - y > c {
            hot.insert('D', e - 64 - y);
        }
        if e - 128 - y > c {
            hot.insert('F', e - 128 - y);
        }
        if y > 0 {
            fake.push((e - y, e));
        }
    }
    // Preserve surviving manual or legacy points in tracks with only one
    // known drop. Do not invent the missing drop from an unconfirmed lead-in.
    for (s, anchor) in [('A', 'C'), ('B', 'C'), ('F', 'E'), ('D', 'E')] {
        if !raw.contains_key(&anchor) {
            if let Some(&k) = raw.get(&s) {
                hot.insert(s, k);
            }
        }
    }
    for s in ['H', 'G'] {
        if let Some(&k) = raw.get(&s) {
            hot.insert(s, k);
        }
    }
    if let Some(&h) = hot.get(&'H') {
        if ['C', 'E']
            .iter()
            .filter_map(|s| hot.get(s))
            .any(|&k| k >= h)
        {
            return None;
        }
    }
    // Existing manual marks are exact rather than snapped. Reject conflicts.
    let mut exact = Map::new();
    for (&s, &t) in &r.hot {
        if (s == 'G' || r.locks.contains(&s)) && r.slot != Some(s) && r.source != Some(s) {
            let k = from_new(t);
            if s == 'G' {
                hot.insert(s, k);
            }
            if hot.get(&s) != Some(&k) {
                return None;
            }
            exact.insert(k, t);
        }
    }
    let own = |s: char| r.slot == Some(s) && !r.led || r.locks.contains(&s) || r.settled.contains(&s);
    let within = |a: char, b: char, most: i64| hot.get(&a).zip(hot.get(&b)).is_some_and(|(a, b)| (1..=most).contains(&(b - a)));
    let left = [
        ('B', within('B', 'C', 63 + x) && !within('B', 'C', 31 + x) && hot[&'C'] < 64 + x),
        ('D', within('C', 'D', TIGHT)),
        ('F', within('C', 'F', APART) || flat),
        ('H', within('E', 'H', TIGHT)),
    ];
    let close: Points = left.into_iter().filter(|(s, out)| *out && !own(*s)).filter_map(|(s, _)| Some((s, *hot.get(&s)?))).collect();
    hot.retain(|s, _| !close.contains_key(s));
    let taken = |(c, g): (&i64, &i64)| c - g < 64 && hot.get(&'B') == Some(g);
    if hot.get(&'C').zip(hot.get(&'G')).is_some_and(taken) {
        hot.remove(&'B');
    }
    if hot.is_empty()
        || hot.values().any(|k| !(0..n).contains(k))
        || hot.values().collect::<Set<_>>().len() != hot.len()
        || fake
            .iter()
            .any(|&(a, b)| hot.values().any(|&k| a <= k && k < b))
    {
        return None;
    }
    let stamp = |k: i64| exact.get(&k).copied().unwrap_or_else(|| time(k));
    let mut voiced = r.vocals;
    voiced.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    let pink = |a: i64, b: i64| {
        let end = if b == n { r.duration } else { stamp(b) };
        voiced
            .iter()
            .take_while(|q| q[0] < end)
            .any(|q| q[1].min(end) - q[0].max(stamp(a)) >= 1.0)
    };
    let mut laid = hot.clone();
    laid.extend(close);
    let mem = markers(&laid, &fake, n, &pink, &r.genre)?;
    let seconds: Map<_, _> = hot.iter().map(|(&s, &k)| (s, stamp(k))).collect();
    let sung: Vec<i64> = mem
        .iter()
        .enumerate()
        .filter(|(i, k)| pink(**k, mem.get(i + 1).copied().unwrap_or(n)))
        .map(|(_, k)| *k)
        .collect();
    let pink_memory = sung.iter().map(|k| stamp(*k)).collect();
    let pink_hot = hot
        .iter()
        .filter(|(_, k)| mem.iter().rfind(|m| m <= k).is_some_and(|m| sung.contains(m)))
        .map(|(&s, _)| s)
        .collect();
    Some(Proposal {
        bpm: r.bpm,
        first,
        hot: seconds,
        memory: mem.into_iter().map(stamp).collect(),
        pink_hot,
        pink_memory,
        followed: vec![],
    })
}

// Vocal sections are optional and classified before. A 16-bar
// instrumental window requires its return marker when later voices resume.
fn markers(
    hot: &Points,
    fake: &[(i64, i64)],
    n: i64,
    pink: &impl Fn(i64, i64) -> bool,
    genre: &str,
) -> Option<Vec<i64>> {
    let mut mem: Set<i64> = hot
        .values()
        .copied()
        .chain(fake.iter().map(|p| p.0))
        .collect();
    let mut structural: Set<i64> = hot
        .iter()
        .filter(|(s, _)| **s != 'G')
        .map(|(_, k)| *k)
        .chain(fake.iter().map(|p| p.0))
        .collect();
    if mem.len() > 10 {
        return None;
    }
    if structural.is_empty() {
        return Some(Vec::from_iter(mem));
    }
    let first = *structural.first()?;
    let mut offers = Vec::new();
    let mut events = Vec::new();
    let genre = genre.to_uppercase();
    let slow = matches!(genre.as_str(), "140" | "DUB" | "UKG" | "GAR" | "GARAGE");
    let slow = slow || matches!(genre.as_str(), "DUBSTEP" | "UK GARAGE");
    for k in (0..first).rev().skip(63).step_by(64) {
        offers.push((80, k));
    }
    if (32..=35).contains(&(first % 64)) {
        offers.push((73, first % 64 - 32));
    }
    structural.insert(n);
    let points: Vec<_> = structural.into_iter().collect();
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let drop = ['C', 'E'].iter().any(|s| hot.get(s) == Some(&a));
        let pre = ['B', 'D'].iter().any(|s| hot.get(s) == Some(&a));
        for k in (a + 32..b).step_by(32) {
            let full = (k - a) % 64 == 0;
            if b - k < 32 {
                continue;
            }
            if full {
                offers.push((
                    60 + 10 * i32::from(k == a + 64) + 6 * i32::from(k == b - 64),
                    k,
                ));
            } else if slow && !drop && pre {
                offers.push((78, k));
            }
            if !full && drop {
                continue;
            }
            if !pink(k - 32, k) && pink(k, k + 8) && !pink(a, k) {
                events.push((if pre { 120 } else { 110 }, k, false, None));
            }
            if drop && k + 64 <= b && pink(k - 64, k) && !pink(k, k + 64) {
                let mut end = k + 64;
                while end + 64 <= b && !pink(end, end + 64) {
                    end += 64;
                }
                let restore = end < b && pink(end, b);
                if !restore || b - end >= 32 {
                    events.push((115, k, true, restore.then_some(end)));
                }
            }
        }
    }
    events.sort_by_key(|(p, k, _, _)| (-p, *k));
    let mut checks = vec![];
    let valid = |choices: &Set<i64>, checks: &[(i64, bool)]| {
        checks.iter().all(|&(k, exit)| {
            let Some(&l) = choices.range(..k).next_back() else { return false; };
            let right = choices.range(k + 1..).next().copied().unwrap_or(n);
            k - l >= 32
                && right - k >= if exit { 64 } else { 32 }
                && pink(l, k) == exit
                && pink(k, right) != exit
        })
    };
    for (_, k, exit, ret) in events {
        let mut trial = mem.clone();
        trial.insert(k);
        trial.extend(ret);
        checks.push((k, exit));
        if trial.len() <= 10 && valid(&trial, &checks) {
            mem = trial;
        } else {
            checks.pop();
        }
    }
    offers.sort_by_key(|(p, k)| (-p, *k));
    for (_, k) in offers {
        if mem.len() == 10 {
            break;
        }
        if mem.insert(k) && !valid(&mem, &checks) {
            mem.remove(&k);
        }
    }
    // Protect every selected transition
    // against further subdivision as well as both sides of each fake-out.
    let mut spans: Vec<i64> = fake.iter().flat_map(|&(a, b)| [a, b]).collect();
    for &(k, exit) in &checks {
        // A full protected neighbor may include other usable beats. Keep
        // only the shortest contiguous interval preserving each side.
        let left = *mem.range(..k).next_back()?;
        let right = mem.range(k + 1..).next().copied().unwrap_or(n);
        let nearest = |min: i64, max: i64, good: &dyn Fn(i64) -> bool| {
            let (mut lo, mut hi) = (min, max);
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                if good(mid) {
                    hi = mid;
                } else {
                    lo = mid + 1;
                }
            }
            hi
        };
        let l = nearest(32, k - left, &|d| pink(k - d, k) == exit);
        let r = nearest(if exit { 64 } else { 32 }, right - k, &|d| {
            pink(k, k + d) != exit
        });
        spans.extend([k - l, k + r]);
    }
    let c = hot.get(&'C').copied().unwrap_or(first);
    let e = hot.get(&'E').copied().unwrap_or(-1);
    let filled = slots::fill(Vec::from_iter(mem), c, e, n, &spans)?;
    if !valid(&filled.iter().copied().collect(), &checks) {
        return None;
    }
    Some(filled)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_tempo_recalculates_beats_without_moving_free_cue() {
        let mut r = base();
        r.previous_bpm = Some(120.);
        r.bpm = 120.25;
        r.hot.insert('G', 82.25);
        let p = plan(r).unwrap();
        check(&p,400.);
        assert!((p.hot[&'C'] - 64.*120./120.25).abs() < 1e-6);
        assert!((p.hot[&'G'] - 82.25).abs() < 1e-6);
        assert!(plan(Request { previous_bpm:Some(120.), bpm:60., ..base() }).is_none());
        let empty = plan(Request { previous_bpm:Some(120.), bpm:140., duration:30., ..Default::default() }).unwrap();
        assert!(empty.hot.is_empty() && empty.memory.is_empty());
        let unset = plan(Request { previous_bpm:Some(0.), hot:Map::from([('A',3.1)]), memory:vec![1.7], vocals:vec![[3.,4.]], ..base() }).unwrap();
        assert_eq!((unset.bpm, unset.hot[&'A'], unset.memory, unset.pink_hot), (120., 3.1, vec![1.7], vec![]));
    }
    fn base() -> Request {
        Request {
            bpm: 120.,
            duration: 400.,
            hot: Map::from([
                ('A', 0.),
                ('B', 32.),
                ('C', 64.),
                ('F', 192.),
                ('D', 224.),
                ('E', 256.),
                ('H', 352.),
            ]),
            ..Default::default()
        }
    }

    fn check(p: &Proposal, d: f64) {
        assert!(p.memory.len() <= 10);
        assert!(p.hot.values().all(|&x| p.memory.contains(&x)));
        assert!(p.memory.windows(2).all(|w| w[0] < w[1]));
        assert!(p.memory.iter().all(|&x| x >= 0. && x < d));
        assert!(p.pink_memory.iter().all(|&x| p.memory.contains(&x)));
        assert!(p.pink_hot.iter().all(|x| p.hot.contains_key(x)));
    }

    #[test]
    fn reassign_b_as_c_removes_negative_a() {
        let p = plan(Request {
            slot: Some('C'),
            at: Some(32.),
            ..base()
        })
        .unwrap();
        check(&p, 400.);
        assert_eq!(
            p.hot,
            Map::from([
                ('B', 0.),
                ('C', 32.),
                ('F', 192.),
                ('D', 224.),
                ('E', 256.),
                ('H', 352.)
            ])
        );
        assert_eq!(p.memory.len(), 10);
    }
    #[test]
    fn explicit_g_reassignment_and_missing_anchor() {
        let mut r = base();
        r.hot.insert('G', 96.);
        r.source = Some('G');
        r.slot = Some('C');
        r.at = Some(96.);
        let p = plan(r).unwrap();
        assert!(!p.hot.contains_key(&'G'));
        assert_eq!(p.hot[&'C'], 96.);
        let p = plan(Request {
            grid: Some(0.002),
            hot: Map::from([('B', 32.), ('E', 256.)]),
            ..base()
        })
        .unwrap();
        assert!(!p.hot.contains_key(&'C'));
        assert_eq!(p.hot[&'B'], 32.002);
    }
    #[test]
    fn reassign_b_c_and_undo_translation() {
        let p = plan(Request {
            slot: Some('C'),
            at: Some(32.),
            source: Some('B'),
            ..base()
        })
        .unwrap();
        assert_eq!(p.hot[&'B'], 0.);
        assert_eq!(p.hot[&'C'], 32.);
        let q = plan(Request {
            slot: Some('B'),
            at: Some(32.),
            source: Some('C'),
            hot: p.hot,
            memory: p.memory,
            ..base()
        })
        .unwrap();
        assert_eq!(q.hot, base().hot);
        assert!(plan(Request {
            slot: Some('C'),
            at: Some(24.),
            source: Some('B'),
            ..base()
        })
        .is_none());
    }
    #[test]
    fn f_leaves_when_c_comes_within_sixteen_bars() {
        let set = |slot: char, at: f64| plan(Request { slot: Some(slot), at: Some(at), ..base() }).unwrap();
        let far = set('C', 158.);
        assert_eq!((far.hot[&'C'], far.hot[&'F']), (158., 192.));
        for c in [160., 176., 190.] {
            let p = set('C', c);
            assert!(!p.hot.contains_key(&'F') && p.hot[&'D'] == 224., "{c}");
            assert!(p.memory.contains(&192.) && !p.pink_hot.contains(&'F'));
        }
        let near = set('E', 160.);
        assert!(!near.hot.contains_key(&'F') && near.hot[&'D'] == 128. && near.memory.contains(&96.));
        let own = set('F', 80.);
        assert_eq!((own.hot[&'F'], own.hot[&'D'], own.hot[&'E']), (80., 112., 144.));
        let held = plan(Request { locks: Set::from(['F']), hot: own.hot.clone(), memory: own.memory.clone(), ..base() }).unwrap();
        assert_eq!(held.hot[&'F'], 80.);
        let again = plan(Request { hot: own.hot, memory: own.memory, slot: Some('H'), at: Some(300.), ..base() }).unwrap();
        assert!(!again.hot.contains_key(&'F') && again.hot[&'H'] == 300.);
        let g = plan(Request { slot: Some('G'), at: Some(96.), hot: near.hot, ..base() }).unwrap();
        assert_eq!(g.hot[&'G'], 96.);
    }
    #[test]
    fn d_and_h_leave_when_a_drop_comes_within_eight_bars() {
        let set = |slot: char, at: f64| plan(Request { slot: Some(slot), at: Some(at), ..base() }).unwrap();
        for (c, stays) in [(204., true), (207., true), (208., false), (220., false), (224., false), (240., false)] {
            let p = set('C', c);
            assert_eq!((p.hot.contains_key(&'D'), p.hot[&'E']), (stays, 256.), "{c}");
            assert!(p.memory.contains(&224.) == (c <= 224.) && !p.pink_hot.contains(&'D'));
        }
        assert_eq!(set('E', 80.).hot.keys().collect::<String>(), "ABCEH");
        let near = set('E', 112.);
        assert!(!near.hot.contains_key(&'D') && !near.hot.contains_key(&'F') && near.memory.contains(&80.));
        let own = set('D', 80.);
        assert_eq!((own.hot[&'D'], own.hot[&'E']), (80., 112.));
        let held = plan(Request { settled: Set::from(['D']), hot: own.hot, memory: own.memory, slot: Some('G'), at: Some(300.), ..base() }).unwrap();
        assert_eq!(held.hot[&'D'], 80.);
        let end = set('E', 336.);
        assert!(!end.hot.contains_key(&'H') && end.memory.contains(&352.));
        assert_eq!(set('H', 272.).hot[&'H'], 272.);
        assert!(plan(Request { slot: Some('E'), at: Some(336.), settled: Set::from(['H']), ..base() }).unwrap().hot.contains_key(&'H'));
    }
    #[test]
    fn hidden_cues_keep_their_extension() {
        for more in [2., 4.] {
            let hot = Map::from([('C', 16. + more), ('E', 58. + 2. * more), ('H', 352.)]);
            let r = Request { hot, memory: vec![0., 16., 16. + more, 26. + more, 58. + more, 58. + 2. * more, 352.], ..base() };
            let p = plan(Request { slot: Some('H'), at: Some(320.), ..r }).unwrap();
            assert_eq!(p.hot.keys().collect::<String>(), "CEH");
            assert!([0., 16., 26. + more, 58. + more].iter().all(|t| p.memory.contains(t)), "{more} {:?}", p.memory);
        }
    }
    #[test]
    fn a_missing_f_stays_out_until_it_is_set() {
        let mut r = base();
        r.hot.remove(&'F');
        r.memory = vec![0., 32., 64., 192., 224., 256., 352.];
        let p = plan(Request { slot: Some('H'), at: Some(320.), ..r.clone() }).unwrap();
        assert!(!p.hot.contains_key(&'F') && p.memory.contains(&192.));
        let p = plan(Request { slot: Some('F'), at: Some(192.), ..r.clone() }).unwrap();
        assert_eq!(p.hot[&'F'], 192.);
        r.memory.retain(|t| *t != 192.);
        assert_eq!(plan(Request { slot: Some('H'), at: Some(320.), ..r }).unwrap().hot[&'F'], 192.);
    }
    #[test]
    fn eight_bar_intro_gets_a_memory_cue_at_the_start() {
        let p = plan(Request {
            hot: Map::from([('C', 16.), ('E', 128.)]),
            ..base()
        })
        .unwrap();
        assert_eq!(
            p.hot,
            Map::from([('C', 16.), ('F', 64.), ('D', 96.), ('E', 128.)])
        );
        assert!(p.memory.contains(&0.));
        let p = plan(Request { hot: Map::from([('C', 14.), ('E', 128.)]), ..base() }).unwrap();
        assert!(!p.hot.contains_key(&'B'));
    }
    #[test]
    fn a_short_intro_keeps_a_b_set_by_hand() {
        let bar = 240. / 140.;
        let at = |bars: f64| 0.057 + bars * bar;
        let song = |hot: &[(char, f64)], memory: &[f64]| Request {
            bpm: 140.,
            first: 0.057,
            duration: 200.,
            hot: hot.iter().map(|(s, b)| (*s, at(*b))).collect(),
            memory: memory.iter().map(|b| at(*b)).collect(),
            ..Default::default()
        };
        let near = |p: &Proposal, s: char, want: f64| assert!((p.hot[&s] - want).abs() < 1e-6, "{s} {:?}", p.hot);
        let p = plan(song(&[('C', 10.), ('E', 58.)], &[])).unwrap();
        check(&p, 200.);
        assert!(!p.hot.contains_key(&'B') && p.memory.iter().any(|m| (m * 1000.).round() == 3486.));
        let bare = song(&[('C', 10.), ('E', 58.)], &[2., 10.]);
        let p = plan(Request { slot: Some('B'), at: Some(at(2.25)), ..bare }).unwrap();
        near(&p, 'C', at(10.25));
        near(&p, 'B', at(2.25));
        let known = song(&[('B', 2.), ('C', 10.), ('E', 58.)], &[2., 10.]);
        let p = plan(Request { slot: Some('B'), at: Some(at(2.25)), ..known.clone() }).unwrap();
        near(&p, 'C', at(10.25));
        near(&p, 'B', at(2.25));
        let p = plan(Request { slot: Some('B'), at: Some(at(9.)), ..known.clone() }).unwrap();
        near(&p, 'C', at(25.));
        near(&p, 'B', at(9.));
        let longer = song(&[('B', 0.), ('C', 10.), ('E', 58.)], &[0., 8., 10.]);
        let p = plan(Request { grid: Some(0.067), settled: Set::from(['B']), ..longer.clone() }).unwrap();
        near(&p, 'B', 0.067);
        let p = plan(Request { grid: Some(0.067), ..longer }).unwrap();
        assert!(!p.hot.contains_key(&'B') && p.memory.iter().any(|m| (m - 0.067).abs() < 1e-6));
        let p = plan(Request { hot: p.hot, memory: p.memory, first: 0.067, slot: Some('G'), at: Some(at(30.)), ..song(&[], &[]) }).unwrap();
        assert!(p.memory.iter().any(|m| (m - 0.067 - 8. * bar).abs() < 1e-6));
        let own = plan(song(&[('C', 10.), ('E', 58.), ('G', 2.)], &[])).unwrap();
        assert!(!own.hot.contains_key(&'B') && own.hot.contains_key(&'G'));
    }
    #[test]
    fn validated_extension_has_its_own_marker_and_resets_count() {
        for l in [2., 4., 8.] {
            let mut r = base();
            r.hot.insert('C', 64. + l);
            r.hot.insert('E', 256. + l);
            r.memory = vec![64., 256.];
            let p = plan(r).unwrap();
            check(&p, 400.);
            for (start, s) in [(64., 'C'), (256., 'E')] {
                assert_eq!(p.hot[&s], start + l);
                assert!(p.memory.contains(&start));
                assert!(!p.memory.iter().any(|&v| v > start && v < start + l));
            }
            assert_eq!(p.hot[&'A'], 0.);
            assert_eq!(p.hot[&'F'], 192.);
            assert!(p.memory.contains(&(96. + l)));
        }
    }
    #[test]
    fn no_extension_without_marker_and_with_reposition() {
        let mut r = base();
        r.hot.insert('C', 68.);
        let p = plan(r).unwrap();
        assert_eq!(p.hot[&'B'], 36.);
        let mut r = base();
        r.hot.insert('C', 68.);
        r.memory = vec![64.];
        r.slot = Some('C');
        r.at = Some(64.);
        let p = plan(r).unwrap();
        assert_eq!(p.hot[&'B'], 32.);
    }
    #[test]
    fn a_hot_cue_stays_blue_when_the_vocal_starts_at_a_later_memory() {
        let p = plan(Request {
            vocals: vec![[48., 64.]],
            ..base()
        })
        .unwrap();
        check(&p, 400.);
        assert!(p.pink_hot.is_empty());
        assert_eq!(p.pink_memory, [48.]);
        for start in [52., 56., 60., 63.75] {
            let p = plan(Request {
                vocals: vec![[start, 64.]],
                ..base()
            })
            .unwrap();
            assert!(!p.memory.contains(&start));
            assert!(!p.memory.contains(&48.));
        }
    }
    #[test]
    fn drop_exits_and_return() {
        let p = plan(Request {
            vocals: vec![[64., 112.], [176., 192.], [256., 304.]],
            ..base()
        })
        .unwrap();
        assert_eq!(
            p.memory,
            [0., 32., 64., 128., 160., 192., 224., 256., 320., 352.]
        );
        assert_eq!(p.pink_memory, [64., 160., 256.]);
    }
    #[test]
    fn midpoint_does_not_displace_china_blue_intro() {
        let p = plan(Request {
            duration: 578.,
            hot: Map::from([('C', 128.), ('E', 320.), ('H', 544.)]),
            ..base()
        })
        .unwrap();
        assert!(p.memory.contains(&0.) && p.memory.contains(&32.));
        assert!(!p.memory.contains(&112.));
    }
    #[test]
    fn grid_reanchor_and_protected_g() {
        let mut r = base();
        r.grid = Some(144.012);
        r.hot.insert('G', 158.123);
        let p = plan(r).unwrap();
        assert!((p.first - 0.012).abs() < 1e-9);
        assert!((p.hot[&'C'] - 64.012).abs() < 1e-9);
        assert_eq!(p.hot[&'G'], 158.123);
        check(&p, 400.);
    }
    #[test]
    fn incompatible_lock_rejected() {
        assert!(plan(Request {
            locks: Set::from(['B']),
            slot: Some('C'),
            at: Some(32.),
            ..base()
        })
        .is_none());
        assert!(plan(Request {
            slot: Some('H'),
            at: Some(256.),
            ..base()
        })
        .is_none());
        assert!(plan(Request {
            slot: Some('E'),
            at: Some(78.),
            ..base()
        })
        .is_none());
    }
    #[test]
    fn malformed_fails_without_partial_output() {
        let mut out = [42; 64];
        for payload in [b"{}".as_slice(), b"bad", b""] {
            let n = unsafe {
                nu_studio_plan(payload.as_ptr(), payload.len(), out.as_mut_ptr(), out.len())
            };
            assert_eq!(n, 0);
            assert_eq!(out, [42; 64]);
        }
        for bpm in [f64::NAN, 0., -120., f64::INFINITY] {
            assert!(plan(Request { bpm, ..base() }).is_none());
        }
    }
    #[test]
    fn phase_correct_at_every_beat() {
        for (mb, fb) in [(174., 140.), (140., 172.), (87.5, 175.), (115., 132.16)] {
            for m in [0., 1., 5.6, 12.3, 102.9] {
                for f in [0., 1., 16., 92.] {
                    let mut out = [0.; 2];
                    let n = unsafe { nu_studio_sync(m, 0.271, mb, f, 0.124, fb, out.as_mut_ptr()) };
                    assert_eq!(n, 1);
                    let diff = (m - 0.271) * mb / 240. - (out[0] - 0.124) * fb / 240.;
                    assert!((diff - diff.round()).abs() < 1e-9);
                    assert!(out[0] >= 0.);
                    assert!((out[1] * fb - mb).abs() < 1e-9);
                }
            }
        }
    }

}
