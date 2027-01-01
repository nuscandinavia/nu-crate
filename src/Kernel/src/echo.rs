use super::{early, late, plan, Proposal, Request};

const PER: i64 = 4;
const SURE: f64 = 2.0;
const CLEAR: f64 = 1.0;
const SECOND: [f64; 19] = [
    0.8091, 2.1394, 1.3741, 2.5952, 1.052, 0.5494, 0.2962, 1.4773, -0.5592, 0.2801, 0.0177, 0.3829, 1.109, 0.6523,
    0.7063, 1.7542, 1.3543, 1.6329, 1.8638,
];
const ENDING: [f64; 16] = [
    0.0273, 0.2887, -0.8902, -2.2769, 0.1016, -0.6414, 0.3821, -0.1159, 1.1452, 0.3172, 0.3973, 0.3381, 1.0913, 0.7254,
    0.7391, 5.3984,
];

type Cell = [f64; 3];

pub struct Ears {
    cells: Vec<Cell>,
    sums: Vec<Cell>,
    beats: i64,
}

fn less(a: Cell, b: Cell) -> Cell {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn size(a: Cell) -> f64 {
    (a[0].abs() + a[1].abs() + a[2].abs()) / 3.
}

fn weigh(features: impl IntoIterator<Item = f64>, weights: &[f64]) -> f64 {
    features.into_iter().zip(weights).map(|(f, w)| f * w).sum()
}

impl Ears {
    pub fn hear(bands: &[u8], rate: f64, bpm: f64, first: f64, duration: f64) -> Option<Self> {
        let sane = rate.is_finite() && rate > 0. && (20.0..=400.0).contains(&bpm);
        if !sane || first < 0. || first >= duration || duration > 86400. {
            return None;
        }
        let beat = 60. / bpm;
        let beats = ((duration - first) / beat) as i64;
        let n = beats * PER;
        let (bands, _) = bands.as_chunks::<3>();
        if n < 64 * PER || (bands.len() as f64) < (duration * 0.98 - 1.) * rate {
            return None;
        }
        let edge = |i: i64| (((first + i as f64 * beat / PER as f64) * rate).round() as usize).min(bands.len());
        let mut cells = Vec::with_capacity(n as usize);
        let mut left = edge(0);
        for i in 1..=n {
            let right = edge(i);
            let mut sum = [0u32; 3];
            for b in &bands[left..right] {
                (0..3).for_each(|j| sum[j] += b[j] as u32);
            }
            let width = (right - left).max(1) as f64;
            cells.push(sum.map(|s| s as f64 / width));
            left = right;
        }
        let mut heard = false;
        for j in 0..3 {
            let mean = cells.iter().map(|c| c[j]).sum::<f64>() / n as f64;
            let spread = (cells.iter().map(|c| (c[j] - mean).powi(2)).sum::<f64>() / n as f64).sqrt() + 1e-3;
            heard |= spread > 1.;
            cells.iter_mut().for_each(|c| c[j] = (c[j] - mean) / spread);
        }
        let mut sums = Vec::with_capacity(cells.len() + 1);
        let mut total = [0.; 3];
        sums.push(total);
        for c in &cells {
            (0..3).for_each(|j| total[j] += c[j]);
            sums.push(total);
        }
        heard.then_some(Self { cells, sums, beats })
    }

    fn level(&self, a: i64, b: i64) -> Cell {
        let at = |k: i64| (k.max(0) * PER).min(self.cells.len() as i64) as usize;
        let (a, b) = (at(a), at(b));
        if b <= a {
            return [0.; 3];
        }
        less(self.sums[b], self.sums[a]).map(|v| v / (b - a) as f64)
    }

    fn step(&self, k: i64, before: i64, after: i64) -> Cell {
        less(self.level(k, k + after), self.level(k - before, k))
    }

    fn alike(&self, a: i64, b: i64, beats: i64) -> f64 {
        if a.min(b) < 0 || a.max(b) + beats > self.beats {
            return 0.;
        }
        let part = |k: i64| &self.cells[(k * PER) as usize..((k + beats) * PER) as usize];
        let (p, q) = (self.level(a, a + beats), self.level(b, b + beats));
        let (mut both, mut left, mut right) = (0., 0., 0.);
        for (x, y) in part(a).iter().zip(part(b)) {
            let (x, y) = (less(*x, p), less(*y, q));
            for j in 0..3 {
                both += x[j] * y[j];
                left += x[j] * x[j];
                right += y[j] * y[j];
            }
        }
        let scale = (left * right).sqrt();
        if scale > 0. { both / scale } else { 0. }
    }

    fn echoes(&self, c: i64, k: i64) -> f64 {
        let (short, wide) = (self.step(k, 4, 8), self.step(k, 16, 16));
        let flag = |on: bool| if on { 1. } else { 0. };
        let gap = k - c;
        let mut f = vec![
            self.alike(c, k, 16),
            self.alike(c, k, 32),
            self.alike(c - 8, k - 8, 16),
            self.alike(c - 16, k - 16, 16),
        ];
        f.extend(short);
        f.extend(wide);
        f.push(-size(less(self.step(c, 4, 8), short)));
        f.push(-size(less(self.step(c, 16, 16), wide)));
        f.push(-size(less(self.level(c, c + 16), self.level(k, k + 16))));
        f.push(-size(less(self.level(c - 8, c), self.level(k - 8, k))));
        f.extend([64, 32, 16, 4].map(|m| flag(gap % m == 0)));
        f.push(flag(gap >= 128));
        weigh(f, &SECOND)
    }

    fn turns(&self, e: i64, k: i64, h: i64) -> f64 {
        let steps = [8, 16, 4].map(|b| self.step(k, b, b));
        let mut f: Vec<f64> = steps.iter().flatten().copied().collect();
        f.extend(steps.map(size));
        f.push(1. - self.alike(k - 16, k, 16));
        f.push(if (k - e) % 64 == 0 { 1. } else { 0. });
        f.push(if k - e >= 128 { 1. } else { 0. });
        f.push(-((k - h).abs() as f64) / 64.);
        weigh(f, &ENDING)
    }

    pub fn second(&self, c: i64, e: i64, moved: i64) -> Option<i64> {
        if c < 8 || e + 36 > self.beats {
            return None;
        }
        let by = (moved + 32).rem_euclid(64) - 32;
        let stay = self.echoes(c, e);
        [e + by, e + by - 64, e + by + 64]
            .into_iter()
            .filter(|&k| k != e && k >= (c + 64).max(16) && k < self.beats - 20)
            .map(|k| (self.echoes(c, k), k))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .filter(|best| best.0 - stay > SURE)
            .map(|best| best.1)
    }

    pub fn ending(&self, e: i64, h: i64) -> Option<i64> {
        if (h - e) % 32 == 0 {
            return None;
        }
        let mut all: Vec<_> = (1..)
            .map(|m| e + 32 * m)
            .take_while(|k| *k <= h + 64 && k + 16 < self.beats)
            .filter(|k| *k >= h - 64)
            .map(|k| (self.turns(e, k, h), k))
            .collect();
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        (all.len() > 1 && all[0].0 - all[1].0 > CLEAR).then(|| all[0].1)
    }
}

fn shifted(r: &Request, now: &Proposal, slot: char, k: i64) -> Option<Proposal> {
    let beat = 60. / now.bpm;
    let at = |t: f64| ((t - now.first) / beat).round() as i64;
    let mut q = r.clone();
    q.hot = now.hot.clone();
    q.first = now.first;
    q.locks.extend(r.slot);
    let cue = |s: char| now.hot.get(&s).map(|t| at(*t));
    let marked = |k: i64| now.memory.iter().any(|t| at(*t) == k);
    let (gap, one) = cue('C').map_or((64, 0), |c| early(cue('B'), c, marked));
    let two = cue('E').map_or(0, |e| late(cue('D'), cue('C'), e, marked));
    let mut starts = vec![];
    if let Some(c) = cue('C').filter(|_| one > 0) {
        starts.extend([c - one, c - one - gap]);
    }
    if let Some(e) = cue('E').filter(|_| two > 0) {
        starts.extend([e - two, e - two - 64]);
    }
    starts.extend(cue('E').map(|e| e - two - 128).filter(|f| marked(*f)));
    q.memory = starts.into_iter().map(|k| now.first + k as f64 * beat).filter(|t| (0.0..r.duration).contains(t)).collect();
    let (slot, k) = if slot == 'E' && two > 0 { ('D', k - 64 - two) } else { (slot, k) };
    q.led = true;
    q.slot = Some(slot);
    q.at = Some(now.first + k as f64 * beat);
    plan(q)
}

pub(super) fn follow(r: Request, ears: impl FnOnce() -> Option<Ears>) -> Option<Proposal> {
    let base = plan(r.clone())?;
    let (Some(slot), None, None) = (r.slot, r.source, r.grid) else { return Some(base) };
    let beat = 60. / base.bpm;
    let first = base.first;
    let at = |t: f64| ((t - first) / beat).round() as i64;
    let old = |s: char| r.hot.get(&s).map(|t| at(*t));
    let free = |slots: &[char]| {
        slots.iter().all(|s| *s != slot && !r.locks.contains(s) && !(r.settled.contains(s) && r.hot.contains_key(s)))
    };
    let new = |p: &Proposal, s: char| p.hot.get(&s).map(|t| at(*t));
    let lead = matches!(slot, 'A' | 'B' | 'C') && old('C').is_some() && old('C') != new(&base, 'C');
    let later = matches!(slot, 'D' | 'E' | 'F') && old('E').is_some() && old('E') != new(&base, 'E');
    if !(lead && free(&['D', 'E', 'F']) && old('E').is_some() || later && free(&['H'])) {
        return Some(base);
    }
    let Some(ears) = ears() else { return Some(base) };
    let mut now = None;
    if let (true, Some(was), Some(c), Some(e)) = (lead, old('C'), new(&base, 'C'), new(&base, 'E')) {
        now = ears.second(c, e, c - was).and_then(|k| shifted(&r, &base, 'E', k));
        if now.is_none() {
            return Some(base);
        }
    }
    let settled = now.as_ref().unwrap_or(&base);
    if let (true, Some(e), Some(h)) = (free(&['H']), new(settled, 'E'), new(settled, 'H')) {
        now = ears.ending(e, h).and_then(|k| shifted(&r, settled, 'H', k)).or(now);
    }
    let Some(mut now) = now else { return Some(base) };
    now.followed = now.hot.iter().filter(|(s, t)| base.hot.get(s).is_none_or(|b| at(*b) != at(**t))).map(|(s, _)| *s).collect();
    Some(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap as Map, BTreeSet as Set};

    const RATE: f64 = 100.;

    fn song(drops: [i64; 2], end: i64) -> Vec<u8> {
        let mut seed = 9u32;
        let mut dice = |n: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % n) as i64
        };
        let bar: Vec<[i64; 3]> = (0..128).map(|_| [dice(90), dice(90), dice(90)]).collect();
        let mut out = Vec::new();
        for cell in 0..(620 * 50) {
            let beat = cell / 50;
            let sub = (cell % 50) * 4 / 50;
            let since = drops.iter().rev().find(|d| **d <= beat).map(|d| beat - d);
            let drums = since.is_some_and(|s| s < 128) && beat < end;
            let step = |k: i64| bar[(k.rem_euclid(32) * 4 + sub) as usize];
            let v = match (drums, drops.iter().find(|d| **d > beat && **d - beat <= 16)) {
                (true, _) => step(since.unwrap()).map(|v| 120 + v),
                (_, Some(d)) => step(beat - d).map(|v| 10 + (16 - (d - beat)) * 4 + v / 3),
                _ => step(beat * 7 + 3).map(|v| 20 + v / 4),
            };
            out.extend(v.map(|v| (v + dice(12)).clamp(0, 255) as u8));
        }
        out
    }

    fn time(k: i64) -> f64 {
        k as f64 / 2.
    }

    fn cues(c: i64, e: i64, h: i64) -> Map<char, f64> {
        [('A', c - 128), ('B', c - 64), ('C', c), ('F', e - 128), ('D', e - 64), ('E', e), ('H', h)]
            .into_iter()
            .filter(|(_, k)| *k >= 0)
            .map(|(s, k)| (s, time(k)))
            .collect()
    }

    fn set(hot: Map<char, f64>, slot: char, k: i64) -> Request {
        Request { bpm: 120., duration: 310., hot, slot: Some(slot), at: Some(time(k)), ..Default::default() }
    }

    fn run(r: Request, bands: &[u8]) -> Proposal {
        follow(r, || Ears::hear(bands, RATE, 120., 0., 310.)).unwrap()
    }

    fn at(p: &Proposal, s: char) -> i64 {
        (p.hot[&s] * 2.).round() as i64
    }

    #[test]
    fn a_corrected_drop_carries_the_same_mistake_out_of_the_second() {
        let bands = song([130, 386], 514);
        for by in [-14, -6, -2, 2, 6, 14] {
            let p = run(set(cues(130 - by, 386 - by, 514 - by), 'C', 130), &bands);
            assert_eq!([at(&p, 'B'), at(&p, 'C'), at(&p, 'F'), at(&p, 'D'), at(&p, 'E')], [66, 130, 258, 322, 386], "{by}");
            assert_eq!(at(&p, 'H'), 514, "{by}");
            assert_eq!(p.followed, vec!['D', 'E', 'F', 'H']);
            assert!([66, 130, 258, 322, 386, 514].iter().all(|k| p.memory.contains(&time(*k))));
        }
        let p = run(set(cues(144, 464, 528), 'C', 130), &bands);
        assert_eq!((at(&p, 'E'), at(&p, 'H')), (386, 514));
        let p = run(set(cues(130, 400, 528), 'E', 386), &bands);
        assert_eq!((at(&p, 'C'), at(&p, 'D'), at(&p, 'H')), (130, 322, 514));
        assert_eq!(p.followed, vec!['H']);
    }

    #[test]
    fn cues_that_are_right_or_were_set_by_hand_stay() {
        let bands = song([130, 386], 514);
        let p = run(set(cues(144, 386, 514), 'C', 130), &bands);
        assert_eq!((at(&p, 'E'), at(&p, 'H')), (386, 514));
        assert!(p.followed.is_empty());
        for slot in ['D', 'E', 'F'] {
            let mut r = set(cues(144, 400, 528), 'C', 130);
            r.settled = Set::from([slot]);
            assert_eq!((at(&run(r.clone(), &bands), 'E'), 'E'), (400, 'E'));
            r.settled.clear();
            r.locks = Set::from([slot]);
            assert_eq!(at(&run(r, &bands), 'E'), 400);
        }
        let mut r = set(cues(144, 400, 528), 'C', 130);
        r.settled = Set::from(['H']);
        let p = run(r, &bands);
        assert_eq!((at(&p, 'E'), at(&p, 'H')), (386, 528));
    }

    #[test]
    fn without_sound_only_the_known_rules_apply() {
        let r = set(cues(144, 400, 528), 'C', 130);
        let plain = plan(r.clone()).unwrap();
        let p = follow(r.clone(), || None).unwrap();
        assert_eq!((p.hot, p.memory), (plain.hot.clone(), plain.memory.clone()));
        let quiet = run(r.clone(), &vec![0; 93_000]);
        assert_eq!(quiet.hot, plain.hot);
        assert!(Ears::hear(&[], RATE, 120., 0., 20.).is_none());
        assert_eq!(run(r, &[1, 2, 3]).hot, plain.hot);
    }

    #[test]
    fn extra_bars_before_the_second_drop_survive() {
        let bands = song([130, 386], 514);
        let mut hot = cues(144, 400, 528);
        hot.insert('D', time(400 - 72));
        hot.insert('F', time(400 - 136));
        let mut r = set(hot, 'C', 130);
        r.memory = vec![time(400 - 8)];
        let p = run(r, &bands);
        assert_eq!([at(&p, 'F'), at(&p, 'D'), at(&p, 'E')], [250, 314, 386]);
        assert!(p.memory.contains(&time(378)));
    }

    #[test]
    fn odd_numbers_never_break_it() {
        let bands = song([130, 386], 514);
        let mut seed = 77u64;
        let mut dice = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..4000 {
            let hot: Map<char, f64> = "ABCDEFGH".chars().filter(|_| dice(4) > 0).map(|s| (s, s)).collect::<Vec<_>>()
                .into_iter().map(|(s, _)| (s, dice(3099) as f64 / 10.)).collect();
            let r = Request {
                bpm: 60. + dice(1400) as f64 / 10.,
                first: dice(40) as f64 / 10.,
                duration: 310.,
                hot,
                slot: Some((b'A' + dice(8) as u8) as char),
                at: Some(dice(3099) as f64 / 10.),
                ..Default::default()
            };
            let (bpm, first) = (r.bpm, r.first);
            let plain = plan(r.clone());
            let done = follow(r, || Ears::hear(&bands, RATE, bpm, first.rem_euclid(240. / bpm), 310.));
            assert_eq!(plain.is_some(), done.is_some());
            if let Some(p) = done {
                assert!(p.memory.len() <= 10 && p.hot.values().chain(&p.memory).all(|t| (0.0..310.).contains(t)));
                assert!(p.memory.windows(2).all(|w| w[0] < w[1]));
            }
        }
    }
}
