mod formants;
mod turn;

use std::arch::aarch64::*;
use std::f64::consts::PI;
use std::hint::select_unpredictable;
use std::ops::Range;
use std::sync::OnceLock;

use super::{Glide, Head, Reel, Tape, Wave, FEED, TICK, TRAIL};
use formants::{Formants, FRAME, SIGHT};
use turn::{lay, lift, Turn};

type Pair = [Wave; 2];
type Bins = [Wave; 4];

fn bins(count: usize) -> Bins {
    [0; 4].map(|_| Wave::new(count))
}

struct Plan {
    size: usize,
    hop: usize,
    turn: Turn,
    window: Vec<f32>,
    fade: Vec<f32>,
    opening: Vec<f32>,
    prior: Vec<f32>,
    weight: Vec<f32>,
    patch: Vec<f32>,
    plain: Vec<f32>,
    lead: Vec<f32>,
    share: Vec<f32>,
    tie: usize,
    ease: Vec<[f32; 2]>,
    low: usize,
    high: usize,
}

static PLANS: OnceLock<[Plan; 3]> = OnceLock::new();

impl Plan {
    fn all() -> [Plan; 3] {
        let edge = |f: f64, center: f64, width: f64| 0.5 - 0.5 * (PI * ((f - center) / width + 0.5).clamp(0., 1.)).cos();
        let low = move |f: f64| edge(f, 900., 600.);
        let high = move |f: f64| edge(f, 12000., 4000.);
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
        let prior = (0..size).map(|i| {
            let before = (i + hop..size).step_by(hop).map(|j| window[j].powi(2)).sum::<f64>() / total;
            (window[i] * before) as f32
        });
        let ease = (0..=half).map(|k| {
            let turn = 2. * PI * hop as f64 * (0.001 * k as f64 / size as f64).min(0.2 / 44100.);
            [turn.cos() as f32, turn.sin() as f32]
        });
        Plan {
            size,
            hop,
            turn: Turn::new(size),
            opening: opening.collect(),
            prior: prior.collect(),
            ease: ease.collect(),
            low: (1..half).find(used).unwrap(),
            high: (1..half).rev().find(used).unwrap(),
            patch: (0..size)
                .map(|i| {
                    let away = (i as f64 / half as f64 - 1.).abs() * 2.;
                    if away < 1. { ((0.5 + 0.5 * (PI * away).cos()) / window[i] / size as f64) as f32 } else { 0. }
                })
                .collect(),
            fade: window.iter().map(|x| (x / total / size as f64) as f32).collect(),
            window: window.iter().map(|&x| x as f32).collect(),
            weight: weight.iter().map(|&x| x as f32).collect(),
            plain: plain.iter().map(|&x| x as f32).collect(),
            lead: (0..size).map(|k| plain[k.min(size - k)] as f32 / size as f32).collect(),
            tie: (0..half / 2).rev().find(|k| plain[2 * k] as f32 > 0.01).unwrap() + 1,
            share: (0..half).map(|k| ((k as f32 - 8.) / 10.).clamp(0., 1.)).collect(),
        }
    }

    unsafe fn turn(&self, data: &mut Pair, direction: i32) {
        self.turn.place(direction < 0, data);
    }

    fn row(&self, beat: u64) -> usize {
        beat as usize / self.hop % TRAIL
    }

    unsafe fn load(&self, feed: &Pair, start: i64, window: &[f32], to: &mut Pair) {
        self.turn.load(feed, start.rem_euclid(FEED as i64) as usize, window, to);
    }
}

fn part(from: &Pair, size: usize, count: usize, to: &mut Bins) {
    let [re, im] = from;
    let [a, b, c, d] = to;
    a[..count].copy_from_slice(&re[..count]);
    b[..count].copy_from_slice(&im[..count]);
    (c[0], d[0]) = (re[0], -im[0]);
    c[1..count].iter_mut().zip(re[size + 1 - count..size].iter().rev()).for_each(|(to, x)| *to = *x);
    d[1..count].iter_mut().zip(im[size + 1 - count..size].iter().rev()).for_each(|(to, x)| *to = -x);
}

fn join(from: &Bins, level: &[f32], size: usize, bins: Range<usize>, to: &mut Pair) {
    let (first, end) = (bins.start, bins.end);
    let level = &level[bins.clone()];
    let [a, b, c, d] = from.each_ref().map(|part| part[bins.clone()].iter().zip(level));
    let [re, im] = to;
    for part in [&mut *re, &mut *im] {
        part[1..first].fill(0.);
        part[end..size + 1 - end].fill(0.);
        part[size + 1 - first..size].fill(0.);
    }
    re[first..end].iter_mut().zip(a).for_each(|(to, (x, w))| *to = x * w);
    im[first..end].iter_mut().zip(b).for_each(|(to, (x, w))| *to = x * w);
    re[size + 1 - end..size + 1 - first].iter_mut().rev().zip(c).for_each(|(to, (x, w))| *to = x * w);
    im[size + 1 - end..size + 1 - first].iter_mut().rev().zip(d).for_each(|(to, (x, w))| *to = -x * w);
}

struct Band {
    plan: &'static Plan,
    held: Bins,
    past: Bins,
    seen: i64,
    trail: [Bins; TRAIL],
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
            held: bins(plan.size / 2),
            past: bins(plan.size / 2),
            seen: i64::MIN,
            trail: std::array::from_fn(|_| bins(plan.size / 4 + 8)),
            at: 0.,
            center: 0,
            next: 0,
            rest: 0,
            calm: 0,
        }
    }

    fn copy(&mut self, other: &Band) {
        for (to, from) in self.held.iter_mut().chain(&mut self.past).zip(other.held.iter().chain(&other.past)) {
            to.copy_from_slice(from);
        }
        for (row, other) in self.trail.iter_mut().flatten().zip(other.trail.iter().flatten()) {
            row.copy_from_slice(other);
        }
        (self.at, self.center, self.next, self.seen) = (other.at, other.center, other.next, other.seen);
        (self.rest, self.calm) = (other.rest, other.calm);
    }
}

const ROWS: usize = 8;
const AHEAD: u64 = 1024;
const STEP: u64 = 512;
static ONES: [f32; 2048] = [1.; 2048];

struct Bench {
    now: Pair,
    past: Pair,
    rows: Bins,
    was: Bins,
    power: Wave,
    before: Wave,
    sums: [Vec<f64>; 2],
    cross: Pair,
    led: Pair,
    turn: Pair,
    peaks: Vec<u32>,
}

fn measure(spectrum: &Bins, power: &mut [f32]) {
    let [a, b, c, d] = spectrum;
    for ((((x, a), b), c), d) in power.iter_mut().zip(&a[..]).zip(&b[..]).zip(&c[..]).zip(&d[..]) {
        *x = a * a + b * b + c * c + d * d;
    }
}

fn gather(held: &Bins, past: &Bins, count: usize, cross: &mut Pair) {
    let ([a, b, c, d], [e, f, g, h]) = (held.each_ref().map(|part| &part[..count]), past.each_ref().map(|part| &part[..count]));
    let [x, y] = cross.each_mut().map(|part| &mut part[..count]);
    for k in 0..count {
        x[k] = a[k] * e[k] + b[k] * f[k] + c[k] * g[k] + d[k] * h[k];
        y[k] = b[k] * e[k] - a[k] * f[k] + d[k] * g[k] - c[k] * h[k];
    }
}

fn growth(power: &[f32], before: &[f32], by: f64, to: &mut [f64]) {
    let count = power.len();
    assert!(count % 4 == 0 && before.len() == count && to.len() == count + 1);
    unsafe {
        let none = vdupq_n_f64(0.);
        let mut sum = none;
        for k in (0..count).step_by(4) {
            let (x, y) = (vld1q_f32(power.as_ptr().add(k)), vld1q_f32(before.as_ptr().add(k)));
            let one = vfmaq_n_f64(vcvt_f64_f32(vget_low_f32(x)), vcvt_f64_f32(vget_low_f32(y)), by);
            let two = vfmaq_n_f64(vcvt_high_f64_f32(x), vcvt_high_f64_f32(y), by);
            let (half, rest) = (vpaddq_f64(one, one), vpaddq_f64(two, two));
            vst1q_f64(to.as_mut_ptr().add(k), vaddq_f64(sum, vextq_f64::<1>(none, one)));
            vst1q_f64(to.as_mut_ptr().add(k + 2), vaddq_f64(sum, vaddq_f64(half, vextq_f64::<1>(none, two))));
            sum = vaddq_f64(sum, vaddq_f64(half, rest));
        }
        to[count] = vgetq_lane_f64::<0>(sum);
    }
}

fn unit(cross: &Pair, turn: &mut Pair, bins: Range<usize>) {
    let [x, y] = cross.each_ref().map(|part| &part[bins.clone()]);
    let [cos, sin] = turn.each_mut().map(|part| &mut part[bins.clone()]);
    for (((c, s), x), y) in cos.iter_mut().zip(sin).zip(x).zip(y) {
        let length = (x * x + y * y).sqrt();
        let still = length < 1e-20;
        (*c, *s) = (if still { 1. } else { x / length }, if still { 0. } else { y / length });
    }
}

fn crests<'a>(power: &[f32], first: usize, end: usize, peaks: &'a mut [u32]) -> &'a [u32] {
    let mut count = 0;
    assert!(first >= 2 && end + 2 <= power.len() && peaks.len() >= end + 4);
    for k in (first..end).step_by(4) {
        let mut above = [0u32; 4];
        unsafe {
            if k + 6 <= power.len() {
                let near = |shift: usize| vld1q_f32(power.as_ptr().add(k + shift - 2));
                let x = near(2);
                let before = vandq_u32(vcgtq_f32(x, near(0)), vcgtq_f32(x, near(1)));
                let after = vandq_u32(vcgeq_f32(x, near(3)), vcgeq_f32(x, near(4)));
                vst1q_u32(above.as_mut_ptr(), vshrq_n_u32::<31>(vandq_u32(before, after)));
            } else {
                for (k, above) in (k..end).zip(&mut above) {
                    let x = power[k];
                    *above = (x > power[k - 1] && x > power[k - 2] && x >= power[k + 1] && x >= power[k + 2]) as u32;
                }
            }
        }
        for (i, above) in above.into_iter().enumerate() {
            peaks[count] = (k + i) as u32;
            count += above as usize;
        }
    }
    count -= peaks[..count].iter().rev().take_while(|&&k| k as usize >= end).count();
    &peaks[..count]
}

fn valley(power: &[f32], peak: usize, next: usize) -> usize {
    const KEEP: [u32; 16] = [!0, !0, !0, !0, !0, !0, !0, !0, 0, 0, 0, 0, 0, 0, 0, 0];
    assert!(next + 8 <= power.len());
    let (mut to, mut least) = (peak, f32::MAX);
    for k in (peak..next).step_by(8) {
        unsafe {
            let keep = KEEP.as_ptr().add(8 - (next - k).min(8));
            let part = |at: usize| {
                let x = vreinterpretq_u32_f32(vld1q_f32(power.as_ptr().add(k + at)));
                vreinterpretq_f32_u32(vbslq_u32(vld1q_u32(keep.add(at)), x, vdupq_n_u32(f32::MAX.to_bits())))
            };
            let (one, two) = (part(0), part(4));
            let most = vminvq_f32(vminq_f32(one, two));
            let same = vdupq_n_f32(most);
            let both = vcombine_u16(vmovn_u32(vceqq_f32(one, same)), vmovn_u32(vceqq_f32(two, same)));
            let slot = vget_lane_u64::<0>(vreinterpret_u64_u8(vmovn_u16(both))).trailing_zeros() as usize / 8;
            to = select_unpredictable(most < least, k + slot, to);
            least = least.min(most);
        }
    }
    to
}

fn spin(from: &Bins, turn: &Pair, count: usize, to: &mut Bins) {
    let [cos, sin] = turn;
    let ([a, b, c, d], [e, f, g, h]) = (from, to);
    for (re, im, to_re, to_im) in [(a, b, e, f), (c, d, g, h)] {
        let parts = re[..count].iter().zip(&im[..count]).zip(&cos[..count]).zip(&sin[..count]);
        for ((((re, im), c), s), (to_re, to_im)) in parts.zip(to_re[..count].iter_mut().zip(&mut to_im[..count])) {
            (*to_re, *to_im) = (re * c - im * s, re * s + im * c);
        }
    }
}

struct Ear {
    energy: [[f32; 16]; 3],
    last: [[f32; 2]; 2],
    count: usize,
    held: Option<(i64, f32)>,
}

impl Ear {
    fn hear(&mut self, at: i64, left: &[f32], right: &[f32]) -> Option<f64> {
        const FLOOR: [f32; 3] = [6.4e-5, 3.2e-6, 1e-6];
        let mut energy = [0f32; 3];
        for (side, data) in [left, right].into_iter().enumerate() {
            for &x in data {
                energy[0] += x * x;
                let [last, older] = self.last[side];
                energy[1] += (x - last).powi(2);
                energy[2] += (x - 2. * last + older).powi(2);
                self.last[side] = [x, last];
            }
        }
        let mut rise = 0.;
        for ((past, now), floor) in self.energy.iter_mut().zip(energy).zip(FLOOR) {
            let most = (1..=8).map(|back| past[(self.count + 16 - back) % 16]).fold(0., f32::max);
            rise += ((now + floor) / (most + floor)).ln().max(0.);
            past[self.count % 16] = now;
        }
        self.count += 1;
        if rise > 2. && self.held.is_none_or(|(_, best)| rise > best) {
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

#[derive(Clone, Copy)]
pub struct Tune {
    pub pitch: f64,
    pub key: f64,
    pub shape: f64,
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
    marks: Vec<[f64; 2]>,
    bands: [Band; 3],
    bench: Bench,
    out: Pair,
    goals: Vec<Bins>,
    centers: [i64; ROWS],
    opened: u64,
    ahead: u64,
    mended: u64,
    made: u64,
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
            ear: Ear { energy: [[0.; 16]; 3], last: [[0.; 2]; 2], count: 0, held: None },
            marks: Vec::with_capacity(32),
            bands: std::array::from_fn(|i| Band::new(&plans[i])),
            bench: Bench {
                now: pair(4096),
                past: pair(4096),
                rows: bins(2048),
                was: bins(2048),
                power: Wave::new(2064),
                before: Wave::new(2064),
                sums: [0; 2].map(|_| vec![0.; 2049]),
                cross: pair(2048),
                led: pair(2048),
                turn: pair(2064),
                peaks: vec![0; 2064],
            },
            out: pair(FEED),
            goals: (0..ROWS).map(|_| bins(1024)).collect(),
            centers: [0; ROWS],
            opened: 0,
            ahead: 0,
            mended: 0,
            made: 0,
        }
    }

    pub fn copy(&mut self, other: &NuPitch) {
        for side in 0..2 {
            self.feed[side].copy_from_slice(&other.feed[side]);
            self.out[side].copy_from_slice(&other.out[side]);
        }
        for (goal, other) in self.goals.iter_mut().zip(&other.goals) {
            goal.iter_mut().zip(other).for_each(|(goal, other)| goal.copy_from_slice(other));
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
        (self.ahead, self.mended, self.made, self.centers) = (other.ahead, other.mended, other.made, other.centers);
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
        let last = self.filled / TICK as i64;
        let [end, pace] = self.place(self.filled);
        let guess = ((end - place) / pace / TICK as f64) as i64;
        let first = self.oldest() / TICK as i64;
        let mut tick = last - guess.clamp(0, last - first);
        while tick < last && self.place((tick + 1) * TICK as i64)[0] <= place {
            tick += 1;
        }
        while tick > first && self.place(tick * TICK as i64)[0] > place {
            tick -= 1;
        }
        let at = tick * TICK as i64;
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
            tune.key = if turn.abs() <= limit / 3. { goal.key } else { tune.key * (limit / 3.).copysign(turn).exp2() };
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
                if self.marks.last().is_none_or(|last| mark - last[0] > 1200.) {
                    if self.marks.len() == 32 {
                        self.marks.remove(0);
                    }
                    self.marks.push([mark, f64::NAN]);
                }
            }
            self.filled += TICK as i64;
            let slot = self.filled as usize / TICK % (FEED / TICK);
            self.places[slot] = [start + TICK as f64 * (speed + next) / 2., next];
            self.keys[slot] = self.tune.key;
        }
    }

    fn pull(&mut self, glide: &Glide, time: f64, at: f64, zone: f64) -> f64 {
        let next = self.marks.partition_point(|mark| mark[0] <= at);
        let half = match self.marks.get(next.wrapping_sub(1)..=next) {
            Some(&[last, next]) => (next[0] - last[0]) / 2.,
            _ => f64::MAX,
        };
        let (near, far) = (zone.min(half * 0.6), (zone * 3.).min(half));
        let mut total = 0.;
        for i in next.saturating_sub(1)..(next + 1).min(self.marks.len()) {
            let [mark, set] = self.marks[i];
            let away = mark - at;
            if away.abs() >= far {
                continue;
            }
            let mut due = time + away;
            for _ in 0..4 {
                let found = self.index(self.path(glide, due));
                let speed = self.place((found as i64).clamp(self.oldest(), self.filled))[1];
                due += (mark - found) * speed / (self.base * glide.speed(due));
            }
            if (due - set).abs() < 16. {
                due = set;
            } else if away.abs() < 512. {
                self.marks[i][1] = due;
            }
            let shift = away - (due - time);
            total += if away.abs() <= near { shift } else { shift * near / away.abs() * (far - away.abs()) / (far - near) };
        }
        total
    }

    unsafe fn hear(&mut self, center: i64) {
        let plan = self.bands[1].plan;
        plan.load(&self.feed, center - FRAME as i64 / 2, &plan.window, &mut self.bench.now);
        self.formants.hear(center as f64, &self.bench.now, self.keys[center as usize / TICK % (FEED / TICK)]);
    }

    unsafe fn learn(&mut self, time: u64, at: f64, key: f64, amount: f64) {
        let row = self.row(time);
        if self.tune.shape == 0. || key == 1. {
            return self.formants.skip(row);
        }
        if self.formants.keep(row, [key, amount]) {
            return;
        }
        if self.formants.lost(at) {
            self.formants.clear();
            self.hear(at as i64 - SIGHT);
            self.hear(at as i64);
        }
        self.hear(at as i64 + SIGHT);
        self.formants.learn(row, at, key, amount);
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
        self.ear = Ear { energy: [[0.; 16]; 3], last: [[0.; 2]; 2], count: 0, held: None };
        self.opened = now;
        (self.ahead, self.mended, self.made) = (0, now + 2 * STEP, now);
        self.out.iter_mut().for_each(|out| out.fill(0.));
        self.fill((Self::LEAD + 2048) as f64 + Self::MARGIN, glide, tune);
        self.formants.clear();
        self.learn(now, Self::LEAD as f64, tune.key, tune.shape);
        for band in &mut self.bands {
            let plan = band.plan;
            let (half, size) = (plan.size / 2, plan.size);
            let start = Self::LEAD - half as i64;
            plan.load(&self.feed, start, &plan.opening, &mut self.bench.now);
            for part in &mut self.bench.now {
                part[..size].iter_mut().zip(&plan.lead).for_each(|(x, level)| *x *= level);
            }
            self.formants.apply(0, &mut self.bench.now, size, 1..=half - 1);
            plan.turn(&mut self.bench.now, -1);
            for (out, x) in self.out.iter_mut().zip(&self.bench.now) {
                lay(&x[half..size], &ONES[..half], out, now as usize);
            }
            plan.load(&self.feed, start, &plan.window, &mut self.bench.now);
            part(&self.bench.now, size, half, &mut band.held);
            band.past.iter_mut().zip(&band.held).for_each(|(past, held)| past.copy_from_slice(held));
            band.seen = Self::LEAD;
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
        let aim = aim.max(self.oldest() as f64 + (half + hop) as f64);
        self.fill(aim + half as f64 + 1., glide, goal);
        let near = |at: f64| self.keys[(at / TICK as f64) as usize % (FEED / TICK)];
        let key = near(at);
        let steady = [near(at - half as f64), near(at + half as f64)] == [key; 2];
        let (mut lowest, mut highest) = (key, key);
        for i in (at as i64 - half as i64) / TICK as i64..=(at as i64 + half as i64) / TICK as i64 {
            let key = self.keys[i as usize % (FEED / TICK)];
            (lowest, highest) = (lowest.min(key), highest.max(key));
        }
        let spread = highest - lowest;
        let moving = spread > 0.002;
        if which == 0 {
            self.learn(time, at, key, self.tune.shape / (1. + 18. * spread));
        }
        let tied = self.bands[which].rest * hop <= 44100;
        let row = self.row(time);
        let (lower, upper) = self.bands.split_at_mut(which);
        let band = &mut upper[0];
        let beat = time - self.opened;
        let lower = lower.last().filter(|lower| tied && beat % lower.plan.hop as u64 == 0);
        let bench = &mut self.bench;
        let even = band.center + hop as i64;
        band.center = if (aim - even as f64).abs() < 0.6 { even } else { aim.round() as i64 };
        band.rest = if (at - band.at - hop as f64).abs() < 1e-6 { band.rest + 1 } else { 0 };
        band.at = at;
        band.next += hop as u64;
        let start = band.center - half as i64;
        let (first, last) = (plan.low.saturating_sub(3).max(1), (plan.high + 3).min(half - 1));
        let count = (last + 1).next_multiple_of(8);
        if moving {
            let skip = (self.opened + half as u64).saturating_sub(time) as usize;
            for side in 0..2 {
                let (now, past) = (&mut bench.now[side], &mut bench.past[side]);
                now[..skip].fill(0.);
                past[..skip].fill(0.);
                lift(&self.out[side], time as usize + skip - half, &plan.window[skip..size], &mut now[skip..size]);
                lift(&self.feed[side], (start + skip as i64).rem_euclid(FEED as i64) as usize, &plan.prior[skip..size], &mut past[skip..size]);
            }
            plan.turn(&mut bench.now, 1);
            part(&bench.now, size, count, &mut band.held);
            plan.turn(&mut bench.past, 1);
        }
        let was = if !moving && band.seen == band.center - hop as i64 {
            &band.past
        } else {
            if !moving {
                plan.load(&self.feed, start - hop as i64, &plan.window, &mut bench.past);
            }
            part(&bench.past, size, count, &mut bench.was);
            &bench.was
        };
        plan.load(&self.feed, start, &plan.window, &mut bench.now);
        part(&bench.now, size, count, &mut bench.rows);
        if which == 1 && beat % STEP == 0 {
            let slot = (beat / STEP) as usize % ROWS;
            bench.past.iter_mut().zip(&bench.now).for_each(|(to, x)| to[..size].copy_from_slice(&x[..size]));
            self.formants.apply(row, &mut bench.past, size, 1..=half - 1);
            part(&bench.past, size, half, &mut self.goals[slot]);
            let sounds = self.goals[slot].iter().any(|part| part.iter().any(|&x| x != 0.));
            self.centers[slot] = if steady && sounds { band.center } else { i64::MIN };
        }
        measure(&bench.rows, &mut bench.power[..count]);
        gather(&band.held, was, count, &mut bench.cross);
        let power = &bench.power[..];
        let peaks = crests(power, first + 2, last - 1, &mut bench.peaks);
        let [x, y] = &mut bench.cross;
        if peaks.is_empty() {
            bench.turn[0][first..=last].fill(1.);
            bench.turn[1][first..=last].fill(0.);
        } else if moving {
            let width = (50. * spread as f32 * size as f32 / 4096.).clamp(1., 10.);
            let decay = (-1. / width).exp();
            let mut sum = [0f32; 2];
            for k in (first..=last).chain((first..=last).rev()) {
                sum = [x[k] + sum[0] * decay, y[k] + sum[1] * decay];
                [x[k], y[k]] = sum;
            }
            unit(&bench.cross, &mut bench.turn, first..last + 1);
        } else {
            measure(was, &mut bench.before[..count]);
            let low = first & !3;
            for (by, sums) in [-2., 2.].into_iter().zip(&mut bench.sums) {
                growth(&power[low..count], &bench.before[low..count], by, &mut sums[low..=count]);
            }
            if let Some(lower) = lower {
                gather(&lower.trail[lower.plan.row(beat)], &bench.rows, (lower.plan.tie + 1).next_multiple_of(8), &mut bench.led);
            }
            let ([p, q], [cos, sin]) = (&bench.led, &mut bench.turn);
            let mut from = first;
            for (i, &peak) in peaks.iter().enumerate() {
                let peak = peak as usize;
                let to = peaks.get(i + 1).map_or(last, |&next| valley(power, peak, next as usize));
                let core = if tied { from.max(peak - 2)..=to.min(peak + 2) } else { from..=to };
                let sum = |x: &[f32]| if core.clone().count() == 5 { x[peak - 2] + x[peak - 1] + x[peak] + x[peak + 1] + x[peak + 2] } else { x[core.clone()].iter().sum() };
                let (u, v) = (sum(x), sum(y));
                let wide = from.min(peak.saturating_sub(8)).max(first)..to.max(peak + 8).min(last) + 1;
                let [more, all] = bench.sums.each_ref().map(|sums| sums[wide.end] - sums[wide.start]);
                let grown = if more.abs() > 1e-5 * all + 1e-12 * bench.sums[1][count] {
                    more > 0.
                } else {
                    power[wide.clone()].iter().sum::<f32>() > 2. * bench.before[wide].iter().sum::<f32>()
                };
                let length = (u * u + v * v).sqrt();
                let mut turn = if grown || length < 1e-20 { [1., 0.] } else { [u / length, v / length] };
                if let Some(lower) = lower.filter(|_| !grown) {
                    let share = lower.plan.plain[2 * peak];
                    if share > 0.01 {
                        let [x, y] = [p, q].map(|led| led[peak] - led[peak - 1] - led[peak + 1]);
                        let sign = if peak % 2 == 0 { share } else { -share };
                        let scale = sign / (x * x + y * y).sqrt().max(1e-20);
                        let [x, y] = [turn[0] * (1. - share) + x * scale, turn[1] * (1. - share) + y * scale];
                        let length = (x * x + y * y).sqrt();
                        if length > 1e-3 {
                            turn = [x / length, y / length];
                        }
                    }
                }
                for k in (from..=to).step_by(8) {
                    cos[k..k + 8].copy_from_slice(&[turn[0]; 8]);
                    sin[k..k + 8].copy_from_slice(&[turn[1]; 8]);
                }
                from = to + 1;
            }
        }
        let mut calm = band.rest * hop > 44100;
        if calm {
            let [cos, sin] = &mut bench.turn;
            for ((x, y), &[c, s]) in cos[first..=last].iter_mut().zip(&mut sin[first..=last]).zip(&plan.ease[first..=last]) {
                (*x, *y) = if *x >= c {
                    (1., 0.)
                } else {
                    calm = false;
                    let s = s.copysign(*y);
                    (*x * c + *y * s, *y * c - *x * s)
                };
            }
        }
        band.calm = if calm { band.calm + 1 } else { 0 };
        spin(&bench.rows, &bench.turn, count, &mut band.held);
        band.seen = if band.rest > 0 { band.center } else { i64::MIN };
        if band.rest > 0 {
            band.past.iter_mut().zip(&bench.rows).for_each(|(past, now)| past[..count].copy_from_slice(&now[..count]));
        }
        if tied && which < 2 {
            let even = first.div_ceil(2)..last / 2 + 1;
            for (to, part) in band.trail[plan.row(beat)].iter_mut().zip(&band.held) {
                let pairs = part[2 * even.start..2 * even.end].as_chunks::<2>().0;
                to[even.clone()].iter_mut().zip(pairs).for_each(|(to, x)| *to = x[0]);
            }
        }
        let level = plan.weight[0];
        let [re, im] = &mut bench.now;
        (re[0], im[0]) = (re[0] * level, im[0] * level);
        join(&band.held, &plan.weight, size, plan.low..plan.high + 1, &mut bench.now);
        self.formants.apply(row, &mut bench.now, size, plan.low..=plan.high);
        plan.turn(&mut bench.now, -1);
        let skip = (self.opened + half as u64).saturating_sub(time) as usize;
        for (out, x) in self.out.iter_mut().zip(&bench.now) {
            lay(&x[skip..size], &plan.fade[skip..size], out, time as usize + skip - half);
        }
    }

    unsafe fn mend(&mut self) {
        let row = ((self.mended - self.opened) / STEP) as usize % ROWS;
        let center = self.centers[row];
        if center == i64::MIN {
            return;
        }
        let plan = self.bands[1].plan;
        let (size, half) = (plan.size, plan.size / 2);
        let start = self.mended as i64 - half as i64;
        let bench = &mut self.bench;
        plan.load(&self.out, start, &plan.window, &mut bench.now);
        part(&bench.now, size, half, &mut bench.rows);
        gather(&bench.rows, &self.goals[row], half, &mut bench.cross);
        {
            let [a, b, c, d] = bench.rows.each_mut().map(|part| &mut part[..half]);
            let [e, f, g, h] = self.goals[row].each_ref().map(|part| &part[..half]);
            let [x, y] = bench.cross.each_ref().map(|part| &part[..half]);
            for k in 0..half {
                let length = (x[k] * x[k] + y[k] * y[k]).sqrt().max(1e-20);
                let (cos, sin) = (x[k] / length, y[k] / length);
                a[k] = e[k] * cos - f[k] * sin - a[k];
                b[k] = e[k] * sin + f[k] * cos - b[k];
                c[k] = g[k] * cos - h[k] * sin - c[k];
                d[k] = h[k] * cos + g[k] * sin - d[k];
            }
        }
        (bench.now[0][0], bench.now[1][0]) = (0., 0.);
        join(&bench.rows, &plan.share, size, 1..half, &mut bench.now);
        plan.turn(&mut bench.now, -1);
        let mut patch = [0f32; 2 * STEP as usize];
        patch.copy_from_slice(&plan.patch[half / 2..half * 3 / 2]);
        for [mark, _] in &self.marks {
            let due = (mark - center as f64) as f32 + STEP as f32;
            if due > 0. && due < 2048. {
                for (i, level) in patch.iter_mut().enumerate() {
                    let away = due - i as f32;
                    *level *= if away < 0. { -away / 64. } else { (away - 768.) / 256. }.clamp(0., 1.);
                }
            }
        }
        for (out, x) in self.out.iter_mut().zip(&self.bench.now) {
            lay(&x[half / 2..half * 3 / 2], &patch, out, start as usize + half / 2);
        }
    }

    unsafe fn work(&mut self, glide: &Glide, goal: Tune, now: u64, steady: bool, count: u64) {
        let end = now + count;
        for which in 0..3 {
            while self.bands[which].next < end + self.ahead + self.bands[which].plan.size as u64 / 2 {
                self.hop(which, glide, goal);
            }
        }
        while self.mended + 2 * STEP <= end + self.ahead {
            if self.mended >= now + STEP {
                self.mend();
            }
            self.mended += STEP;
        }
        self.ahead = if steady { AHEAD.min(self.ahead + count) } else { self.ahead.saturating_sub(count) };
        self.made = end;
    }

    pub unsafe fn render(&mut self, glide: &Glide, goal: Tune, now: u64, left: &mut [f32], right: &mut [f32]) {
        let steady = (glide.speed(f64::MAX) - glide.target).abs() < 0.002;
        let mut done = 0;
        while done < left.len() {
            let time = now + done as u64;
            let rest = STEP - (time - self.opened) % STEP;
            let most = rest.min((left.len() - done) as u64);
            if !steady || time >= self.made {
                self.work(glide, goal, time, steady, if steady { rest } else { most });
            }
            let slot = time as usize % FEED;
            let count = most.min(self.made - time).min((FEED - slot) as u64) as usize;
            for (out, to) in self.out.iter_mut().zip([&mut *left, &mut *right]) {
                to[done..done + count].copy_from_slice(&out[slot..slot + count]);
                let old = (slot + FEED - 2 * STEP as usize) % FEED;
                let split = count.min(FEED - old);
                out[old..old + split].fill(0.);
                out[..count - split].fill(0.);
            }
            done += count;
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

super::wakes!(Band: held, past, trail);
super::wakes!(Bench: now, past, rows, was, power, before, sums, cross, led, turn, peaks);
impl super::Wake for NuPitch {
    unsafe fn wake(&self) {
        super::wake((self as *const Self).cast(), std::mem::size_of::<Self>());
        for part in [&self.feed, &self.out] {
            part.wake();
        }
        self.tape.wake();
        self.places.wake();
        self.keys.wake();
        self.formants.wake();
        self.marks.wake();
        self.bands.wake();
        self.bench.wake();
        self.goals.wake();
        for goal in &self.goals {
            goal.wake();
        }
    }
}

pub fn warm() {
    PLANS.get_or_init(Plan::all);
}
