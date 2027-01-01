//! NU PITCH 1, the original three-band vocoder and voice envelope.
pub(super) mod formants;

use std::f64::consts::PI;
use std::ffi::c_void;
use std::ops::Range;
use std::sync::OnceLock;

use super::{nu_pitch::Tune, Glide, Head, Reel, Tape, Wave, FEED, TICK, TRAIL};
use formants::{Formants, FRAME};

type Pair = [Wave; 2];

#[repr(C)]
pub(super) struct Split {
    pub real: *mut f32,
    pub imag: *mut f32,
}

#[link(name = "Accelerate", kind = "framework")]
extern "C" {
    fn vDSP_create_fftsetup(log: usize, radix: i32) -> *const c_void;
    fn vDSP_destroy_fftsetup(setup: *const c_void);
    pub(super) fn vDSP_fft_zip(setup: *const c_void, data: *const Split, stride: isize, log: usize, direction: i32);
}

pub(super) struct Fft(pub *const c_void);

impl Fft {
    pub fn new(log: usize) -> Self {
        let setup = unsafe { vDSP_create_fftsetup(log, 0) };
        assert!(!setup.is_null());
        Self(setup)
    }
}

impl Drop for Fft {
    fn drop(&mut self) {
        unsafe { vDSP_destroy_fftsetup(self.0) }
    }
}

struct Plan {
    size: usize,
    hop: usize,
    setup: Fft,
    window: Vec<f32>,
    fade: Vec<f32>,
    opening: Vec<f32>,
    weight: Vec<f32>,
    plain: Vec<f32>,
    ease: Vec<[f32; 2]>,
    low: usize,
    high: usize,
}

unsafe impl Sync for Plan {}
unsafe impl Send for Plan {}

static PLANS: OnceLock<[Plan; 3]> = OnceLock::new();

impl Plan {
    fn all() -> [Plan; 3] {
        let edge = |f: f64, center: f64, width: f64| 0.5 - 0.5 * (PI * ((f - center) / width + 0.5).clamp(0., 1.)).cos();
        let low = move |f: f64| edge(f, 600., 500.);
        let high = move |f: f64| edge(f, 4000., 2400.);
        [
            Plan::new(4096, |f| 1. - low(f)),
            Plan::new(2048, |f| low(f) * (1. - high(f))),
            Plan::new(1024, high),
        ]
    }

    fn new(size: usize, share: impl Fn(f64) -> f64) -> Self {
        let (half, hop) = (size / 2, size / 8);
        let circle: Vec<_> = (0..size).map(|k| (2. * PI * k as f64 / size as f64).cos()).collect();
        let turn = |k: usize| circle[k % size];
        let window: Vec<f64> = (0..size).map(|i| 0.5 - 0.5 * turn(i)).collect();
        let total: f64 = window.iter().step_by(hop).map(|x| x * x).sum();
        let plain: Vec<f64> = (0..=half).map(|k| share(k as f64 * 44100. / size as f64)).collect();
        let overlap = |lag: usize| -> f64 { window[lag..].iter().zip(&window).map(|(a, b)| a * b).sum() };
        let energy = overlap(0);
        let reach = size / 4;
        let response: Vec<f64> = (0..=reach)
            .map(|lag| {
                let ends = plain[0] + plain[half] * turn(half * lag);
                let sum = ends + 2. * (1..half).map(|k| plain[k] * turn(k * lag)).sum::<f64>();
                let taper = (0.5 + 0.5 * (PI * lag as f64 / reach as f64).cos()).powf(0.25);
                sum / size as f64 * energy / overlap(lag) * taper
            })
            .collect();
        let weight: Vec<f64> = (0..=half)
            .map(|k| response[0] + 2. * (1..=reach).map(|lag| response[lag] * turn(k * lag)).sum::<f64>())
            .collect();
        let used = |k: &usize| weight[*k].abs() > 1e-5;
        let opening = (0..size).map(|i| {
            let later = (1..8).map(|m| i.checked_sub(m * hop).map_or(0., |j| window[j].powi(2))).sum::<f64>() / total;
            let lead = if i < size / 4 { 0.5 - 0.5 * (4. * PI * i as f64 / size as f64).cos() } else { 1. };
            ((1. - later) * lead) as f32
        });
        let ease = (0..=half).map(|k| {
            let turn = 2. * PI * hop as f64 * (0.001 * k as f64 / size as f64).min(0.2 / 44100.);
            [turn.cos() as f32, turn.sin() as f32]
        });
        Plan {
            size,
            hop,
            setup: Fft::new(size.trailing_zeros() as usize),
            opening: opening.collect(),
            ease: ease.collect(),
            low: (1..half).find(used).unwrap(),
            high: (1..half).rev().find(used).unwrap(),
            fade: window.iter().map(|x| (x / total / size as f64) as f32).collect(),
            window: window.iter().map(|&x| x as f32).collect(),
            weight: weight.iter().map(|&x| x as f32).collect(),
            plain: plain.iter().map(|&x| x as f32).collect(),
        }
    }

    unsafe fn turn(&self, data: &mut Pair, direction: i32) {
        let split = Split { real: data[0].as_mut_ptr(), imag: data[1].as_mut_ptr() };
        vDSP_fft_zip(self.setup.0, &split, 1, self.size.trailing_zeros() as usize, direction);
    }

    fn row(&self, beat: u64) -> Range<usize> {
        let start = beat as usize / self.hop % TRAIL * (self.high + 4);
        start..start + self.high + 4
    }

    unsafe fn load(&self, feed: &Pair, start: i64, window: &[f32], to: &mut Pair) {
        let first = start.rem_euclid(FEED as i64) as usize;
        let split = (FEED - first).min(self.size);
        for (feed, to) in feed.iter().zip(to.iter_mut()) {
            let parts = feed[first..first + split].iter().chain(&feed[..self.size - split]);
            for ((to, x), w) in to.iter_mut().zip(parts).zip(window) {
                *to = x * w;
            }
        }
        self.turn(to, 1);
    }
}

struct Band {
    plan: &'static Plan,
    held: Pair,
    trail: Vec<[f32; 4]>,
    turn: Vec<[f32; 2]>,
    at: f64,
    center: i64,
    next: u64,
    rest: usize,
    calm: usize,
}

impl Band {
    fn new(plan: &'static Plan) -> Self {
        Band {
            plan,
            held: [Wave::new(plan.size), Wave::new(plan.size)],
            trail: vec![[0.; 4]; TRAIL * (plan.high + 4)],
            turn: vec![[1., 0.]; plan.size / 2 + 1],
            at: 0.,
            center: 0,
            next: 0,
            rest: 0,
            calm: 0,
        }
    }

    fn copy(&mut self, other: &Band) {
        self.held[0].copy_from_slice(&other.held[0]);
        self.held[1].copy_from_slice(&other.held[1]);
        self.trail.copy_from_slice(&other.trail);
        self.turn.copy_from_slice(&other.turn);
        (self.at, self.center, self.next) = (other.at, other.center, other.next);
        (self.rest, self.calm) = (other.rest, other.calm);
    }
}

struct Bench {
    now: Pair,
    past: Pair,
    power: Vec<f32>,
    before: Vec<f32>,
    peaks: Vec<usize>,
}

struct Ear {
    energy: [[f32; 16]; 2],
    last: [f32; 2],
    count: usize,
    held: Option<(i64, f32)>,
}

impl Ear {
    fn hear(&mut self, at: i64, left: &[f32], right: &[f32]) -> Option<f64> {
        const FLOOR: [f32; 2] = [6.4e-5, 3.2e-6];
        let mut energy = [0f32; 2];
        for (side, data) in [left, right].into_iter().enumerate() {
            for &x in data {
                energy[0] += x * x;
                energy[1] += (x - self.last[side]).powi(2);
                self.last[side] = x;
            }
        }
        let mut rise = 0.;
        for ((past, now), floor) in self.energy.iter_mut().zip(energy).zip(FLOOR) {
            let most = (1..=8).map(|back| past[(self.count + 16 - back) % 16]).fold(0., f32::max);
            rise += ((now + floor) / (most + floor)).ln().max(0.);
            past[self.count % 16] = now;
        }
        self.count += 1;
        if rise > 0.9 && self.held.is_none_or(|(_, best)| rise > best) {
            self.held = Some((at, rise));
        }
        let (found, _) = self.held?;
        if at - found < 512 {
            return None;
        }
        self.held = None;
        Some(found as f64 + 16.)
    }
}

pub struct NuPitch {
    pub tape: Tape,
    head: Head,
    base: f64,
    pub tune: Tune,
    offset: f64,
    origin: [f64; 2],
    edge: f64,
    feed: Pair,
    places: Vec<[f64; 2]>,
    keys: Vec<f64>,
    formants: Formants,
    filled: i64,
    ear: Ear,
    marks: Vec<f64>,
    bands: [Band; 3],
    bench: Bench,
    out: Pair,
    opened: u64,
}

impl NuPitch {
    const LEAD: i64 = 2688;
    const MARGIN: f64 = 640.;

    pub fn new() -> Self {
        let plans = PLANS.get_or_init(Plan::all);
        let pair = |size: usize| [Wave::new(size), Wave::new(size)];
        NuPitch {
            tape: Tape::new(),
            head: Head::default(),
            base: 1.,
            tune: Tune { pitch: 1., key: 1., shape: 0. },
            offset: 0.,
            origin: [0.; 2],
            edge: 0.,
            feed: pair(FEED),
            places: vec![[0.; 2]; FEED / TICK],
            keys: vec![1.; FEED / TICK],
            formants: Formants::new(),
            filled: 0,
            ear: Ear { energy: [[0.; 16]; 2], last: [0.; 2], count: 0, held: None },
            marks: Vec::with_capacity(32),
            bands: std::array::from_fn(|i| Band::new(&plans[i])),
            bench: Bench {
                now: pair(4096),
                past: pair(4096),
                power: vec![0.; 2049],
                before: vec![0.; 2049],
                peaks: Vec::with_capacity(2049),
            },
            out: pair(FEED / 2),
            opened: 0,
        }
    }

    pub fn copy(&mut self, other: &NuPitch) {
        for side in 0..2 {
            self.feed[side].copy_from_slice(&other.feed[side]);
            self.out[side].copy_from_slice(&other.out[side]);
        }
        self.places.copy_from_slice(&other.places);
        self.keys.copy_from_slice(&other.keys);
        self.formants.copy(&other.formants);
        self.marks.clear();
        self.marks.extend_from_slice(&other.marks);
        for (band, other) in self.bands.iter_mut().zip(&other.bands) {
            band.copy(other);
        }
        self.ear = Ear { ..other.ear };
        self.head = other.head;
        (self.base, self.tune, self.offset) = (other.base, other.tune, other.offset);
        (self.origin, self.edge) = (other.origin, other.edge);
        (self.filled, self.opened) = (other.filled, other.opened);
    }

    pub fn path(&self, glide: &Glide, time: f64) -> f64 {
        self.origin[1] + self.base * (glide.sum(time) - self.origin[0])
    }

    pub fn place(&self, index: i64) -> [f64; 2] {
        self.places[(index / TICK as i64) as usize % (FEED / TICK)]
    }

    fn oldest(&self) -> i64 {
        (self.filled - (FEED - TICK) as i64).max(0)
    }

    pub fn index(&self, place: f64) -> f64 {
        let mut at = self.filled;
        let oldest = self.oldest();
        while at > oldest && self.place(at)[0] > place {
            at -= TICK as i64;
        }
        let [start, speed] = self.place(at);
        let bend = if at < self.filled { (self.place(at + TICK as i64)[1] - speed) / (2 * TICK) as f64 } else { 0. };
        let mut x = (place - start) / speed;
        if bend != 0. {
            for _ in 0..3 {
                x -= (x * (speed + bend * x) - (place - start)) / (speed + 2. * bend * x);
            }
        }
        at as f64 + x
    }

    unsafe fn fill(&mut self, until: f64, glide: &Glide, goal: Tune) {
        while (self.filled as f64) < until {
            let [start, speed] = self.place(self.filled);
            let limit = TICK as f64 / (0.08 * 44100.);
            let tune = &mut self.tune;
            tune.pitch += (goal.pitch - tune.pitch).clamp(-limit, limit);
            tune.shape += (goal.shape - tune.shape).clamp(-limit, limit);
            let turn = (goal.key / tune.key).log2();
            tune.key = if turn.abs() <= limit / 2. { goal.key } else { tune.key * (limit / 2.).copysign(turn).exp2() };
            let mut next = self.base * self.tune.key;
            if self.tune.pitch != 1. {
                for _ in 0..4 {
                    self.edge += (start - self.path(glide, self.edge)) / (self.base * glide.speed(self.edge));
                }
                next *= self.tune.pitch + (1. - self.tune.pitch) * glide.speed(self.edge + TICK as f64);
            }
            let bend = (next - speed) / (2 * TICK) as f64;
            let slot = self.filled as usize % FEED;
            let [left, right] = &mut self.feed;
            let (left, right) = (&mut left[slot..slot + TICK], &mut right[slot..slot + TICK]);
            self.tape.read(&mut self.head, speed, bend, left, right);
            if let Some(mark) = self.ear.hear(self.filled, left, right) {
                if self.marks.last().is_none_or(|last| mark - last > 1200.) {
                    if self.marks.len() == 32 {
                        self.marks.remove(0);
                    }
                    self.marks.push(mark);
                }
            }
            self.filled += TICK as i64;
            let slot = self.filled as usize / TICK % (FEED / TICK);
            self.places[slot] = [start + TICK as f64 * (speed + next) / 2., next];
            self.keys[slot] = self.tune.key;
        }
    }

    fn pull(&self, glide: &Glide, time: f64, at: f64, zone: f64) -> f64 {
        let next = self.marks.partition_point(|&mark| mark <= at);
        let last = next.checked_sub(1).map(|i| self.marks[i]);
        let next = self.marks.get(next).copied();
        let half = last.zip(next).map_or(f64::MAX, |(a, b)| (b - a) / 2.);
        let (near, far) = (zone.min(half * 0.6), (zone * 3.).min(half));
        let shift = |mark: Option<f64>| {
            let Some(away) = mark.map(|mark| mark - at).filter(|away| away.abs() < far) else { return 0. };
            let mut due = time + away;
            for _ in 0..4 {
                let found = self.index(self.path(glide, due));
                let speed = self.place((found as i64).clamp(self.oldest(), self.filled))[1];
                // The original step contracts the error by |1 - ratio|.
                // Use the local slope when it would leave over half the error
                // per iteration, or even diverge at high tempo in a low key.
                let ratio = self.base * glide.speed(due) / speed;
                due += (at + away - found) / if (0.5..=1.5).contains(&ratio) { 1. } else { ratio };
            }
            let shift = away - (due - time);
            if away.abs() <= near { shift } else { shift * near / away.abs() * (far - away.abs()) / (far - near) }
        };
        shift(last) + shift(next)
    }

    unsafe fn learn(&mut self, time: u64, at: f64, key: f64) {
        let row = self.row(time);
        if self.tune.shape == 0. || key == 1. {
            return self.formants.skip(row);
        }
        let plan = self.bands[1].plan;
        plan.load(&self.feed, at.round() as i64 - FRAME as i64 / 2, &plan.window, &mut self.bench.now);
        self.formants.learn(row, &self.bench.now, key, self.tune.shape);
    }

    fn row(&self, time: u64) -> usize {
        let hop = self.bands[0].plan.hop;
        ((time - self.opened) as usize + hop / 2) / hop
    }

    pub unsafe fn start(&mut self, reel: *const Reel, head: Head, base: f64, tune: Tune, glide: &Glide, now: u64) {
        let speed = base * tune.key * (tune.pitch + (1. - tune.pitch) * glide.speed(now as f64));
        let lead = Self::LEAD as f64 * speed;
        self.tape.reel = reel;
        self.head = Head { at: head.at + head.skew - lead, skew: 0., ..head };
        (self.base, self.tune, self.offset) = (base, tune, head.skew);
        self.origin = [glide.sum(now as f64), lead];
        self.edge = now as f64 - Self::LEAD as f64;
        self.filled = 0;
        self.places[0] = [0., speed];
        self.keys[0] = tune.key;
        self.marks.clear();
        self.ear = Ear { energy: [[0.; 16]; 2], last: [0.; 2], count: 0, held: None };
        self.opened = now;
        self.out.iter_mut().for_each(|out| out.fill(0.));
        self.fill((Self::LEAD + 2048) as f64 + Self::MARGIN, glide, tune);
        self.learn(now, Self::LEAD as f64, tune.key);
        for band in &mut self.bands {
            let plan = band.plan;
            let (half, size) = (plan.size / 2, plan.size);
            let start = Self::LEAD - half as i64;
            plan.load(&self.feed, start, &plan.opening, &mut self.bench.now);
            for part in &mut self.bench.now {
                for (k, x) in part[..size].iter_mut().enumerate() {
                    *x *= plan.plain[k.min(size - k)] / size as f32;
                }
            }
            self.formants.apply(0, &mut self.bench.now, size, 1..=half - 1);
            plan.turn(&mut self.bench.now, -1);
            for (out, x) in self.out.iter_mut().zip(&self.bench.now) {
                for (i, x) in x[half..size].iter().enumerate() {
                    out[(now as usize + i) % (FEED / 2)] += x;
                }
            }
            plan.load(&self.feed, start, &plan.window, &mut band.held);
            band.turn.fill([1., 0.]);
            (band.at, band.center, band.next) = (Self::LEAD as f64, Self::LEAD, now + plan.hop as u64);
            (band.rest, band.calm) = (0, 0);
        }
    }

    unsafe fn hop(&mut self, which: usize, glide: &Glide, goal: Tune) {
        let plan = self.bands[which].plan;
        let (size, half, hop) = (plan.size, plan.size / 2, plan.hop);
        let time = self.bands[which].next;
        let at = self.index(self.path(glide, time as f64));
        self.fill(at + half as f64 + Self::MARGIN, glide, goal);
        let aim = at + self.pull(glide, time as f64, at, 0.45 * size as f64);
        // Keep both windows in the retained feed and bound the read-ahead
        // even when a moving tempo puts the estimated hit far in the future.
        let aim = aim.min(at + half as f64).max(self.oldest() as f64 + (half + hop) as f64);
        self.fill(aim + half as f64 + 1., glide, goal);
        let key = self.keys[(at / TICK as f64) as usize % (FEED / TICK)];
        if which == 0 {
            self.learn(time, at, key);
        }
        let keyed = key != 1.;
        let row = self.row(time);
        let (lower, upper) = self.bands.split_at_mut(which);
        let band = &mut upper[0];
        let beat = time - self.opened;
        let lower = lower.last().filter(|lower| keyed && beat % lower.plan.hop as u64 == 0);
        let bench = &mut self.bench;
        let even = band.center + hop as i64;
        band.center = if (aim - even as f64).abs() < 0.6 { even } else { aim.round() as i64 };
        band.rest = if (at - band.at - hop as f64).abs() < 1e-6 { band.rest + 1 } else { 0 };
        band.at = at;
        band.next += hop as u64;
        let start = band.center - half as i64;
        plan.load(&self.feed, start, &plan.window, &mut bench.now);
        plan.load(&self.feed, start - hop as i64, &plan.window, &mut bench.past);
        let (first, last) = (plan.low.saturating_sub(3).max(1), (plan.high + 3).min(half - 1));
        let [re, im] = &mut bench.now;
        let [past_re, past_im] = &bench.past;
        let [held_re, held_im] = &mut band.held;
        for k in first..=last {
            let j = size - k;
            bench.power[k] = re[k] * re[k] + im[k] * im[k] + re[j] * re[j] + im[j] * im[j];
            bench.before[k] = past_re[k] * past_re[k] + past_im[k] * past_im[k] + past_re[j] * past_re[j] + past_im[j] * past_im[j];
        }
        let power = &bench.power;
        bench.peaks.clear();
        for k in first + 2..=last - 2 {
            let x = power[k];
            if x > power[k - 1] && x > power[k - 2] && x >= power[k + 1] && x >= power[k + 2] {
                bench.peaks.push(k);
            }
        }
        let mut from = first;
        for (i, &peak) in bench.peaks.iter().enumerate() {
            let to = bench.peaks.get(i + 1).map_or(last, |&next| {
                (peak..next).min_by(|&a, &b| power[a].total_cmp(&power[b])).unwrap()
            });
            let (mut x, mut y) = (0f32, 0f32);
            let core = if keyed { from.max(peak - 2)..=to.min(peak + 2) } else { from..=to };
            for k in core {
                let j = size - k;
                x += held_re[k] * past_re[k] + held_im[k] * past_im[k] + held_re[j] * past_re[j] + held_im[j] * past_im[j];
                y += held_im[k] * past_re[k] - held_re[k] * past_im[k] - held_im[j] * past_re[j] + held_re[j] * past_im[j];
            }
            let wide = from.min(peak.saturating_sub(8)).max(first)..=to.max(peak + 8).min(last);
            let grown = power[wide.clone()].iter().sum::<f32>() > 2. * bench.before[wide].iter().sum::<f32>();
            let length = (x * x + y * y).sqrt();
            let mut turn = if grown || length < 1e-20 { [1., 0.] } else { [x / length, y / length] };
            if let Some(lower) = lower.filter(|_| !grown) {
                let share = lower.plan.plain[2 * peak];
                if share > 0.01 {
                    let led = &lower.trail[lower.plan.row(beat)];
                    let (mut x, mut y) = (0f32, 0f32);
                    for k in peak - 1..=peak + 1 {
                        let (j, sign) = (size - k, if k % 2 == 0 { 1. } else { -1. });
                        let [a, b, c, d] = led[2 * k].map(|x| x * sign);
                        x += a * re[k] + b * im[k] + c * re[j] + d * im[j];
                        y += b * re[k] - a * im[k] - d * re[j] + c * im[j];
                    }
                    let scale = share / (x * x + y * y).sqrt().max(1e-20);
                    let [x, y] = [turn[0] * (1. - share) + x * scale, turn[1] * (1. - share) + y * scale];
                    let length = (x * x + y * y).sqrt();
                    if length > 1e-3 {
                        turn = [x / length, y / length];
                    }
                }
            }
            band.turn[from..=to].fill(turn);
            from = to + 1;
        }
        if bench.peaks.is_empty() {
            band.turn.fill([1., 0.]);
        }
        let mut calm = band.rest * hop > 44100;
        if calm {
            for (turn, &[c, s]) in band.turn[first..=last].iter_mut().zip(&plan.ease[first..=last]) {
                let [x, y] = *turn;
                *turn = if x >= c {
                    [1., 0.]
                } else {
                    calm = false;
                    let s = s.copysign(y);
                    [x * c + y * s, y * c - x * s]
                };
            }
        }
        band.calm = if calm { band.calm + 1 } else { 0 };
        for k in first..=last {
            let (j, [c, s]) = (size - k, band.turn[k]);
            (held_re[k], held_im[k]) = (re[k] * c - im[k] * s, re[k] * s + im[k] * c);
            (held_re[j], held_im[j]) = (re[j] * c + im[j] * s, im[j] * c - re[j] * s);
        }
        if keyed && which < 2 {
            for (k, slot) in band.trail[plan.row(beat)].iter_mut().enumerate().take(last + 1).skip(first) {
                *slot = [held_re[k], held_im[k], held_re[size - k], held_im[size - k]];
            }
        }
        let level = plan.weight[0];
        (re[0], im[0]) = (re[0] * level, im[0] * level);
        re[1..size].fill(0.);
        im[1..size].fill(0.);
        for k in plan.low..=plan.high {
            let (j, level) = (size - k, plan.weight[k]);
            (re[k], im[k]) = (held_re[k] * level, held_im[k] * level);
            (re[j], im[j]) = (held_re[j] * level, held_im[j] * level);
        }
        self.formants.apply(row, &mut bench.now, size, plan.low..=plan.high);
        plan.turn(&mut bench.now, -1);
        let skip = (self.opened + half as u64).saturating_sub(time) as usize;
        for (out, x) in self.out.iter_mut().zip(&bench.now) {
            for i in skip..size {
                out[(time as usize + i - half) % (FEED / 2)] += x[i] * plan.fade[i];
            }
        }
    }

    pub unsafe fn render(&mut self, glide: &Glide, goal: Tune, now: u64, left: &mut [f32], right: &mut [f32]) {
        let end = now + left.len() as u64;
        for which in 0..3 {
            while self.bands[which].next < end + self.bands[which].plan.size as u64 / 2 {
                self.hop(which, glide, goal);
            }
        }
        for (out, to) in self.out.iter_mut().zip([left, right]) {
            for (i, to) in to.iter_mut().enumerate() {
                *to = std::mem::take(&mut out[(now as usize + i) % (FEED / 2)]);
            }
        }
    }

    pub fn clear(&self, glide: &Glide, goal: Tune, now: u64) -> Option<f64> {
        let settled = self.tune.pitch == goal.pitch
            && (self.tune.key, goal.key) == (1., 1.)
            && glide.flat(now as f64)
            && (goal.pitch == 0. || glide.target == 1.);
        if !settled || self.bands.iter().any(|band| band.calm < 8) {
            return None;
        }
        let band = &self.bands[0];
        let index = band.center + band.plan.hop as i64 - (band.next - now) as i64;
        let [start, speed] = self.place(index);
        let at = start + (index % TICK as i64) as f64 * speed;
        Some(self.offset + at - self.path(glide, now as f64))
    }

    pub fn follows(&mut self, mut head: Head, glide: &Glide, now: u64) -> bool {
        self.head.span = head.span;
        self.head.wrapped &= head.wrapped;
        head.advance(self.place(self.filled)[0] - self.path(glide, now as f64) + self.offset);
        (head.at - self.head.at - self.head.skew).abs() < 1.5
    }
}

super::wakes!(Band: held, trail, turn);
super::wakes!(Bench: now, past, power, before, peaks);
super::wakes!(NuPitch: tape, feed, places, keys, formants, marks, bands, bench, out);

pub fn warm() {
    PLANS.get_or_init(Plan::all);
}
