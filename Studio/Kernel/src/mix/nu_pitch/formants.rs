use std::f32::consts::{LN_2, LOG2_E};
use std::ops::RangeInclusive;

use super::Pair;

pub const FRAME: usize = 2048;
pub const SIGHT: i64 = 1536;
const BIN: f32 = 44100. / FRAME as f32;
const CELL: f32 = 2. * BIN;
const KNEE: f32 = 96.;
const GRID: usize = 184;
const CELLS: usize = 420;
const ROWS: usize = 8;
const PAST: usize = 12;
const MOST: usize = 180;
const SIEVE: usize = 512;
const FINE: f32 = 4.;
const VOICE: [f32; 2] = [80. / CELL, 1100. / CELL];
const HIGHEST: f32 = 8000. / CELL;
const SUNG: f32 = 2.;
const LONE: f32 = 0.02;
const FALL: [f32; 17] = fall();
const SPIKE: f32 = 1.8;
const STIFF: f64 = 0.4;
const TIGHT: f64 = 0.05;
const NEAR: f32 = 1600.;
const MEMORY: f32 = 0.1;
const SAME: f32 = 0.4;
const DOUBT: f32 = 80.;
const MORE: f32 = 4.;
const LEAST: f32 = 0.1;
const CUT: f32 = 4.;
const BOOST: f32 = 3.;

type Line = [f32; MOST];

#[derive(Clone, Copy)]
struct Frame {
    center: f64,
    loud: f32,
    count: usize,
    at: Line,
    cell: [u16; MOST],
    part: Line,
    level: Line,
    power: Line,
    trust: Line,
    lone: Line,
    tones: usize,
    whole: [[f32; 4]; GRID],
}

pub struct Formants {
    power: Vec<f32>,
    frames: Vec<Frame>,
    next: usize,
    seen: Vec<Line>,
    both: Vec<[f32; 4]>,
    sums: Vec<[[f32; 4]; 2]>,
    mass: Vec<f32>,
    pull: Vec<f32>,
    ties: Vec<[f64; 3]>,
    bend: Vec<[f64; 3]>,
    curve: Vec<f32>,
    sure: Vec<f32>,
    share: Vec<f32>,
    rows: Vec<[f32; CELLS + 1]>,
    shaped: [bool; ROWS],
    tune: [f64; 2],
}

fn log(x: f32) -> f32 {
    let bits = x.to_bits() as i32;
    let power = (bits - 0x3f3504f3) >> 23;
    let part = f32::from_bits((bits - (power << 23)) as u32);
    let s = (part - 1.) / (part + 1.);
    let z = s * s;
    power as f32 * LN_2 + 2. * s * (1. + z * (1. / 3. + z * (1. / 5. + z * (1. / 7. + z / 9.))))
}

fn exp(x: f32) -> f32 {
    let whole = (x * LOG2_E).round_ties_even();
    let r = x - whole * LN_2;
    let sum = 1. / 24. + r * (1. / 120. + r * (1. / 720. + r / 5040.));
    let sum = 1. + r * (1. + r * (0.5 + r * (1. / 6. + r * sum)));
    f32::from_bits(((whole as i32 + 127) << 23) as u32) * sum
}

const fn fall() -> [f32; 17] {
    let mut x = [1.; 17];
    let mut i = 1;
    while i < 17 {
        x[i] = 0.92 * x[i - 1];
        i += 1;
    }
    x
}

fn warp(at: f32) -> f32 {
    if at < KNEE { at } else { KNEE + (at - KNEE) / 4. }
}

fn unwarp(slot: f32) -> f32 {
    if slot < KNEE { slot } else { KNEE + (slot - KNEE) * 4. }
}

fn ramp(x: f32, from: f32, to: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn read(curve: &[f32], at: f32) -> f32 {
    let at = at.min(GRID as f32 - 1.01);
    let slot = at as usize;
    curve[slot] + (curve[slot + 1] - curve[slot]) * (at - slot as f32)
}

crate::mix::wakes!(Formants: power, frames, seen, both, sums, mass, pull, ties, bend, curve, sure, share, rows);

impl Formants {
    pub fn new() -> Self {
        let line = [0.; MOST];
        let blank = Frame { center: 0., loud: 0., count: 0, at: line, cell: [0; MOST], part: line, level: line, power: line, trust: line, lone: line, tones: 0, whole: [[0.; 4]; GRID] };
        let inner = |i: usize| if i > 1 && i < GRID { STIFF } else { 0. };
        let step = |i: usize| if i > 0 && i < GRID { TIGHT } else { 0. };
        let ties = |i: usize| {
            let main = inner(i) + 4. * inner(i + 1) + inner(i + 2) + step(i) + step(i + 1);
            [main, -2. * (inner(i + 1) + inner(i + 2)) - step(i + 1), inner(i + 2)]
        };
        Formants {
            power: vec![0.; FRAME / 2 + 1],
            frames: vec![blank; PAST],
            next: 0,
            seen: vec![line; PAST],
            both: vec![[0.; 4]; MOST],
            sums: vec![[[0.; 4]; 2]; GRID],
            mass: vec![0.; GRID],
            pull: vec![0.; GRID],
            ties: (0..GRID).map(ties).collect(),
            bend: vec![[0.; 3]; GRID],
            curve: vec![0.; GRID],
            sure: vec![1.; GRID],
            share: (0..GRID).map(|i| unwarp(i as f32) * CELL).map(|f| ramp(f, 50., 150.) * (1. - ramp(f, 14_000., 18_000.))).collect(),
            rows: vec![[1.; CELLS + 1]; ROWS],
            shaped: [false; ROWS],
            tune: [1., 0.],
        }
    }

    pub fn copy(&mut self, other: &Formants) {
        self.rows.copy_from_slice(&other.rows);
        self.frames.copy_from_slice(&other.frames);
        self.next = other.next;
        (self.shaped, self.tune) = (other.shaped, other.tune);
    }

    pub fn clear(&mut self) {
        // Restart in a consistent summation order after seeks and engine changes.
        self.next = 0;
        self.frames.iter_mut().for_each(|frame| frame.count = 0);
    }

    pub fn lost(&self, at: f64) -> bool {
        !self.frames.iter().any(|frame| frame.count > 0 && (frame.center - at).abs() <= SIGHT as f64)
    }

    pub fn skip(&mut self, row: usize) {
        self.shaped[row % ROWS] = false;
    }

    pub fn keep(&mut self, row: usize, tune: [f64; 2]) -> bool {
        let last = (row + ROWS - 1) % ROWS;
        if row % 4 == 0 || row > 5 || !self.shaped[last] || self.tune != tune {
            self.tune = tune;
            return false;
        }
        self.rows.copy_within(last..=last, row % ROWS);
        self.shaped[row % ROWS] = true;
        true
    }

    pub fn hear(&mut self, center: f64, spectrum: &Pair, key: f64) {
        let [re, im] = spectrum;
        let mut most = [0f32; FRAME / 16 + 3];
        self.power[0] = 0.;
        let (re, im) = (&re[1..FRAME], &im[1..FRAME]);
        let pairs = re.iter().zip(im).zip(re.iter().zip(im).rev());
        for (x, ((a, b), (c, d))) in self.power[1..].iter_mut().zip(pairs) {
            *x = a * a + b * b + c * c + d * d;
        }
        for (most, part) in most[1..].iter_mut().zip(self.power.as_chunks::<8>().0) {
            let [a, b, c, d, e, f, g, h] = *part;
            *most = a.max(b).max(c.max(d)).max(e.max(f).max(g.max(h)));
        }
        let top = most.iter().fold(0f32, |a, &b| a.max(b));
        let scale = BIN / CELL / key as f32;
        let last = ((unwarp(GRID as f32 - 3.) / scale) as usize).min(FRAME / 2 - 2);
        let power = &self.power;
        let frame = &mut self.frames[self.next % PAST];
        self.next += 1;
        (frame.center, frame.count) = (center, 0);
        let (mut sum, mut bins, mut near) = (1e-12, [[0f32; 3]; MOST], [0f32; MOST]);
        for (i, x) in power[1..=last + 1].windows(5).enumerate() {
            let &[before, last, x, next, after] = x else { unreachable!() };
            if !(x > last && x > before && x >= next && x >= after) {
                continue;
            }
            let k = i + 3;
            let high = most[k / 8].max(most[k / 8 + 1]).max(most[k / 8 + 2]);
            let trust = ramp(x / high, 7e-4, 0.012) * ramp(x / top, 1e-10, 1e-8);
            if trust < 0.01 || x < 1e-10 {
                continue;
            }
            if frame.count == MOST {
                break;
            }
            (bins[frame.count], near[frame.count]) = ([last, x, next], k as f32);
            (frame.power[frame.count], frame.trust[frame.count]) = (x, trust);
            frame.count += 1;
            sum += x;
        }
        for i in 0..MOST {
            let [a, b, c] = bins[i].map(|x| 0.5 * log(x + 1e-12));
            let off = 0.5 * (a - c) / (a - 2. * b + c).min(-1e-6);
            let at = (near[i] + off) * scale;
            let slot = warp(at);
            let cell = slot as i32;
            (frame.at[i], frame.level[i]) = (at, b - 0.25 * (a - c) * off);
            (frame.cell[i], frame.part[i]) = (cell as u16, slot - cell as f32);
        }
        frame.loud = 0.5 * sum.ln();
        frame.lone.fill(1.);
        frame.trust[frame.count..].fill(0.);
        frame.sort();
        frame.whole.fill([0.; 4]);
        for i in 0..frame.count {
            let (part, level, trust) = (frame.part[i], frame.level[i] - frame.loud, 0.03 * frame.trust[i]);
            let (near, far) = (trust * (1. - part), trust * part);
            let sum = &mut frame.whole[frame.cell[i] as usize];
            *sum = [sum[0] + near, sum[1] + far, sum[2] + near * level, sum[3] + far * level];
        }
    }
}

impl Frame {
    fn sort(&mut self) {
        let count = self.count;
        let top = self.level[..count].iter().fold(f32::MIN, |a, &b| a.max(b));
        let mut sieve = [0f32; SIEVE + 2];
        let mut tops = [(0f32, 0f32); 10];
        let mut least = 0;
        for i in 0..count {
            let slot = (self.at[i] * FINE + 0.5) as usize;
            if slot >= SIEVE {
                break;
            }
            let worth = self.trust[i] * (1. + (self.level[i] - top) / 7.).max(0.);
            for (slot, worth) in [(slot.max(1) - 1, 0.7 * worth), (slot, worth), (slot + 1, 0.7 * worth)] {
                sieve[slot] = sieve[slot].max(worth);
            }
            if worth > tops[least].0 && self.at[i] > VOICE[0] && self.at[i] < 3. * VOICE[1] {
                tops[least] = (worth, self.at[i]);
                least = (0..tops.len()).min_by(|&a, &b| tops[a].0.total_cmp(&tops[b].0)).unwrap();
            }
        }
        tops.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        self.tones = 0;
        for _ in 0..3 {
            let mut best = (SUNG, 0f32);
            for &(worth, at) in &tops {
                for part in 1..=6 {
                    let base = at / part as f32;
                    if worth == 0. || base > VOICE[1] {
                        continue;
                    }
                    if base < VOICE[0] {
                        break;
                    }
                    let last = 16.min(((SIEVE - 2) as f32 / FINE / base) as usize);
                    let end = FALL[last];
                    let (mut sum, mut hits) = (0., 0);
                    for order in 1..=last {
                        let place = base * FINE * order as f32 + 0.5;
                        let (on, off) = (sieve[place as usize], sieve[(place - 0.5 * base * FINE) as usize]);
                        sum += FALL[order - 1] * (on - 0.7 * off);
                        hits += (on > 0.2) as usize;
                        if sum + 12.5 * (FALL[order] - end) <= best.0 {
                            break;
                        }
                    }
                    if hits >= 3 && 2 * hits >= last.min(10) && sum > best.0 {
                        best = (sum, base);
                    }
                }
            }
            let (_, mut base) = best;
            if base == 0. {
                break;
            }
            self.tones += 1;
            let mut line = [0usize; 3];
            for i in 0..count {
                let at = self.at[i];
                if at > HIGHEST {
                    break;
                }
                let order = (at / base).round().max(1.);
                if (at - order * base).abs() >= (0.007 * at).max(0.3).min(0.25 * base) {
                    continue;
                }
                base += (at / order - base) * 0.3;
                self.lone[i] = 0.;
                line = [line[1], line[2], i + 1];
                if line[0] > 0 {
                    let [a, b, c] = line.map(|i| self.level[i - 1]);
                    if b > a.max(c) + SPIKE {
                        self.lone[line[1] - 1] = 1.;
                    }
                }
                let slot = (at * FINE + 0.5) as usize;
                if slot < SIEVE {
                    sieve[slot.max(1) - 1..=slot + 1].fill(0.);
                }
            }
        }
        for (trust, lone) in self.trust.iter_mut().zip(&self.lone) {
            *trust *= 1. - (1. - LONE) * lone;
        }
    }
}

impl Formants {
    fn solve(&mut self) {
        let (mut one, mut two) = ([0f64; 4], [0f64; 4]);
        for (i, &[main, side, far]) in self.ties.iter().enumerate() {
            let depth = main + self.mass[i] as f64 - one[0] * one[1] * one[1] - two[0] * two[2] * two[2];
            let flat = 1. / depth;
            let near = (side - one[0] * one[1] * one[2]) * flat;
            let value = self.pull[i] as f64 - one[1] * one[3] - two[2] * two[3];
            two = one;
            one = [depth, near, far * flat, value];
            self.bend[i] = [near, far * flat, value * flat];
        }
        let (mut one, mut two) = (0., 0.);
        for (curve, &[near, far, value]) in self.curve.iter_mut().zip(&self.bend).rev() {
            (one, two) = (value - near * one - far * two, one);
            *curve = one as f32;
        }
    }

    fn look(&mut self, parts: &[[f32; 2]; PAST], round: usize) {
        for ((seen, frame), _) in self.seen.iter_mut().zip(&self.frames).zip(parts).filter(|(_, part)| part[0] > 1e-3 || round > 1) {
            for (seen, (&cell, part)) in seen.iter_mut().zip(frame.cell.iter().zip(&frame.part)).take(frame.count) {
                let [a, b] = [self.curve[cell as usize], self.curve[cell as usize + 1]];
                *seen = a + (b - a) * part;
            }
        }
    }

    fn doubt(&mut self, parts: &[[f32; 2]; PAST]) {
        self.sums.fill([[0.; 4]; 2]);
        for ((frame, seen), &[share, loud]) in self.frames.iter().zip(&self.seen).zip(parts).filter(|(_, part)| part[0] > 1e-3) {
            let both: &mut [_; MOST] = (&mut self.both[..]).try_into().unwrap();
            for i in 0..MOST {
                let (miss, trust) = (frame.level[i] - loud - seen[i], share * frame.trust[i]);
                both[i] = [trust, trust * miss * miss, 0., 0.];
            }
            for (i, [trust, miss, ..]) in both[..frame.count].iter().enumerate() {
                let slot = frame.cell[i] as usize + (frame.part[i] >= 0.5) as usize;
                let sum = &mut self.sums[slot][i % 2];
                (sum[0], sum[1]) = (sum[0] + trust, sum[1] + miss);
            }
        }
        for ((mass, pull), [one, two]) in self.mass.iter_mut().zip(&mut self.pull).zip(&self.sums) {
            (*mass, *pull) = (1e-6 + one[0] + two[0], one[1] + two[1]);
        }
        self.spread(0.92);
        let tones = self.frames.iter().filter(|frame| frame.count > 0).fold([1e-6, 0.], |a, frame| [a[0] + 1., a[1] + frame.tones as f32]);
        let doubt = DOUBT * (1. + MORE * ramp(tones[1] / tones[0], 1.2, 2.2));
        for (sure, (mass, pull)) in self.sure.iter_mut().zip(self.mass.iter().zip(&self.pull)) {
            *sure = 1. / (1. + pull / mass * doubt);
        }
    }

    fn sung(&mut self, at: f64, key: f32) -> f32 {
        self.mass.fill(1e-12);
        self.pull.fill(0.);
        for frame in self.frames.iter().filter(|frame| (frame.center - at).abs() < NEAR as f64) {
            let both: &mut [_; MOST] = (&mut self.both[..]).try_into().unwrap();
            for i in 0..MOST {
                let power = frame.power[i].sqrt();
                both[i] = [warp(frame.at[i] * key) + 0.5, power, power * (1. - frame.lone[i]), 0.];
            }
            for &[slot, power, sung, _] in both.iter().take(frame.count) {
                if slot < GRID as f32 {
                    self.mass[slot as usize] += power;
                    self.pull[slot as usize] += sung;
                }
            }
        }
        let share = self.pull[4..].iter().sum::<f32>() / self.mass[4..].iter().sum::<f32>();
        self.spread(0.85);
        LEAST + (1. - LEAST) * ramp(share, 0.6, 0.85)
    }

    fn spread(&mut self, keep: f32) {
        let mut sums = [0f32; 2];
        for (mass, pull) in self.mass.iter_mut().zip(&mut self.pull) {
            sums = [*mass + sums[0] * keep, *pull + sums[1] * keep];
            [*mass, *pull] = sums;
        }
        for (mass, pull) in self.mass.iter_mut().zip(&mut self.pull).rev() {
            sums = [*mass + (sums[0] - *mass) * keep, *pull + (sums[1] - *pull) * keep];
            [*mass, *pull] = sums;
        }
    }

    fn trace(&mut self, at: f64, again: bool) {
        let mut parts = [[0f32; 2]; PAST];
        for ((part, frame), seen) in parts.iter_mut().zip(&self.frames).zip(&self.seen).filter(|((_, frame), _)| frame.count > 0) {
            let away = ((frame.center - at) as f32 / NEAR).powi(2);
            *part = [(-0.5 * away).exp(), frame.loud];
            if !again && part[0] < 0.5 {
                part[0] = 0.;
            }
            if again {
                let mut sums = [[0f32; 4]; 3];
                let lines = frame.trust.as_chunks::<4>().0.iter().zip(frame.level.as_chunks::<4>().0).zip(seen.as_chunks::<4>().0);
                for (_, ((trust, level), seen)) in (0..frame.count.div_ceil(4)).zip(lines) {
                    for i in 0..4 {
                        let miss = level[i] - seen[i];
                        sums[0][i] += trust[i];
                        sums[1][i] += trust[i] * miss;
                        sums[2][i] += trust[i] * miss * miss;
                    }
                }
                let [trust, miss, square] = sums.map(|x| x.iter().sum::<f32>());
                let level = miss / (trust + 1e-6);
                let miss = (square / (trust + 1e-6) - level * level).max(0.);
                *part = [part[0].max(MEMORY * (-0.125 * away).exp()) * (-miss / SAME).exp(), level];
            }
        }
        for round in 0..2 - again as usize {
            self.sums.fill([[0.; 4]; 2]);
            for ((frame, seen), &[share, loud]) in self.frames.iter().zip(&self.seen).zip(&parts).filter(|(_, part)| part[0] > 1e-3) {
                if !again && round == 0 {
                    for (sums, whole) in self.sums.iter_mut().zip(&frame.whole) {
                        for (sum, x) in sums[0].iter_mut().zip(whole) {
                            *sum += share * x;
                        }
                    }
                    continue;
                }
                let both: &mut [_; MOST] = (&mut self.both[..]).try_into().unwrap();
                for i in 0..MOST {
                    let (level, lone, part) = (frame.level[i] - loud, frame.lone[i], frame.part[i]);
                    let under = seen[i] - level;
                    let square = under * under;
                    let member = if under > 0. { 1. + square * (1. + square) } else { 1. };
                    let other = 1. + 4. * square;
                    let trust = share * frame.trust[i] / (member + (other - member) * lone);
                    both[i] = [trust * (1. - part), trust * part, trust * (1. - part) * level, trust * part * level];
                }
                for (i, (&cell, &[a, b, c, d])) in frame.cell.iter().zip(&*both).take(frame.count).enumerate() {
                    let (cell, sure) = (cell as usize, self.sure[cell as usize]);
                    let sum = &mut self.sums[cell][i % 2];
                    *sum = [sum[0] + a * sure, sum[1] + b * sure, sum[2] + c * sure, sum[3] + d * sure];
                }
            }
            let mut last = [0f32; 4];
            for ((mass, pull), [one, two]) in self.mass.iter_mut().zip(&mut self.pull).zip(&self.sums) {
                let sum: [f32; 4] = std::array::from_fn(|i| one[i] + two[i]);
                (*mass, *pull) = (1e-6 + sum[0] + last[1], sum[2] + last[3]);
                last = sum;
            }
            self.solve();
            if !again {
                self.look(&parts, round + 1);
                self.doubt(&parts);
            }
        }
    }

    pub fn learn(&mut self, row: usize, at: f64, key: f64, amount: f64) {
        self.sure.fill(1.);
        self.trace(at, false);
        self.trace(at, true);
        let least = self.sung(at, key as f32);
        let turn = &mut self.sure;
        for (k, turn) in turn.iter_mut().enumerate() {
            let slot = unwarp(k as f32);
            let change = self.curve[k] - read(&self.curve, warp(slot / key as f32));
            let most = BOOST - 1.8 * ramp(slot * CELL, 6000., 12_000.);
            let voice = least + (1. - least) * self.pull[k] / self.mass[k];
            self.mass[k] = voice * self.share[k] * amount as f32;
            *turn = (change * self.mass[k]).clamp(-CUT, most);
        }
        let [mut before, mut after, mut sung] = [1e-12; 3];
        let away = |frame: &&Frame| (frame.center - at).abs();
        if let Some(frame) = self.frames.iter().filter(|frame| frame.count > 0).min_by(|a, b| away(a).total_cmp(&away(b))) {
            let key = key as f32;
            let mut gain = [0f32; MOST];
            for (gain, at) in gain.iter_mut().zip(&frame.at).take(frame.count) {
                *gain = read(turn, warp(at * key));
            }
            for ((power, gain), lone) in frame.power.iter().zip(&gain).zip(&frame.lone).take(frame.count) {
                before += power;
                after += power * exp(2. * gain);
                sung += power * (1. - lone);
            }
        }
        let source = (0.6 * key.ln() as f32).clamp(-0.17, 0.17) * sung / before;
        let even = 0.15 * (before / after).ln() + source;
        turn.iter_mut().zip(&self.mass).for_each(|(x, &share)| *x = exp(*x + even * share));
        let row = row % ROWS;
        self.shaped[row] = true;
        for (k, x) in self.rows[row].iter_mut().enumerate() {
            *x = read(turn, warp(k as f32));
        }
    }

    pub fn apply(&self, row: usize, spectrum: &mut Pair, size: usize, bins: RangeInclusive<usize>) {
        if !self.shaped[row % ROWS] {
            return;
        }
        let row = &self.rows[row % ROWS];
        match size {
            1024 => shape::<1>(row, spectrum, size, bins),
            2048 => shape::<2>(row, spectrum, size, bins),
            4096 => shape::<4>(row, spectrum, size, bins),
            _ => unreachable!(),
        }
    }
}

fn shape<const WIDE: usize>(row: &[f32; CELLS + 1], spectrum: &mut Pair, size: usize, bins: RangeInclusive<usize>) {
    let mut level = [row[CELLS]; 2048];
    for ((level, now), next) in level.as_chunks_mut::<WIDE>().0.iter_mut().zip(row).zip(&row[1..]) {
        for (i, x) in level.iter_mut().enumerate() {
            *x = now + (next - now) * (i as f32 / WIDE as f32);
        }
    }
    let (first, last) = bins.into_inner();
    let level = &level[first..=last];
    for part in spectrum {
        part[first..=last].iter_mut().zip(level).for_each(|(x, level)| *x *= level);
        part[size - last..=size - first].iter_mut().rev().zip(level).for_each(|(x, level)| *x *= level);
    }
}
