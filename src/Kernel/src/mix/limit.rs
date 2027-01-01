use super::{Rack, Wave};
use crate::meter::Lane;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};

const AHEAD: f64 = 0.00125;
const SWAP: f64 = 0.02;
const HOLD: f64 = 0.012;
const FALL: f64 = 0.08;
const RISE: f64 = 0.25;
const SINK: f64 = 1.2;
const STEP: usize = 16;
const PART: usize = 256;
const CEILING: f32 = 1.;
const UNDER: f32 = 0.9999;
const REST: f32 = 1e-5;
const WILD: f32 = 1e6;

pub(super) fn peak(data: &[f32]) -> f32 {
    let mut tops = [0f32; STEP];
    let (parts, rest) = data.as_chunks::<STEP>();
    for part in parts {
        for (top, x) in tops.iter_mut().zip(part) {
            *top = top.max(x.abs());
        }
    }
    rest.iter().map(|x| x.abs()).chain(tops).fold(0., f32::max)
}

struct Mean {
    past: Vec<f64>,
    at: usize,
    sum: f64,
    share: f64,
}

impl Mean {
    fn new(size: usize) -> Self {
        Mean { past: vec![0.; size], at: 0, sum: 0., share: 1. / size as f64 }
    }

    #[inline]
    fn next(&mut self, x: f64) -> f64 {
        self.sum += x - self.past[self.at];
        self.past[self.at] = x;
        self.at = if self.at + 1 == self.past.len() { 0 } else { self.at + 1 };
        (self.sum * self.share).max(0.)
    }

    fn clear(&mut self) {
        self.past.fill(0.);
        self.sum = 0.;
    }
}

struct Trail {
    line: [Wave; 2],
    past: usize,
    still: usize,
}

impl Trail {
    fn new(past: usize) -> Self {
        Trail { line: [Wave::new(past + PART), Wave::new(past + PART)], past, still: past }
    }

    fn take(&mut self, data: [&[f32]; 2], clean: bool) -> bool {
        let count = data[0].len();
        for (line, data) in self.line.iter_mut().zip(data) {
            let to = &mut line[self.past..][..count];
            if clean {
                to.iter_mut().zip(data).for_each(|(to, x)| *to = if x.abs() < WILD { *x } else { 0. });
            } else {
                to.copy_from_slice(data);
            }
        }
        let empty = data.iter().all(|data| data.iter().all(|x| *x == 0.));
        let alive = !empty || self.still < self.past;
        self.still = if empty { (self.still + count).min(self.past) } else { 0 };
        alive
    }

    fn turn(&mut self, count: usize) {
        for line in &mut self.line {
            line.copy_within(count..count + self.past, 0);
        }
    }

    fn clear(&mut self) {
        if self.still < self.past {
            self.line.iter_mut().for_each(|line| line.fill(0.));
            self.still = self.past;
        }
    }
}

#[derive(Default)]
pub(super) struct Gauge {
    lanes: [Lane; 2],
    on: AtomicBool,
    fresh: AtomicBool,
    cut: AtomicU32,
}

impl Gauge {
    pub(super) fn show(&self, left: &[f32], right: &[f32], cut: f32, rate: f64) {
        if left.is_empty() || !self.on.load(Relaxed) {
            return;
        }
        let first = self.fresh.swap(false, Relaxed);
        for (lane, data) in self.lanes.iter().zip([left, right]) {
            lane.render(Some(data), data.len() as u32, rate as f32, first);
        }
        let old = if first { 0. } else { f32::from_bits(self.cut.load(Relaxed)) };
        let fade = (-(left.len() as f64) / (0.1 * rate)).exp() as f32;
        self.cut.store(cut.max(old * fade).to_bits(), Relaxed);
    }
}

pub(super) struct Limiter {
    main: Trail,
    side: Trail,
    lag: usize,
    fitted: bool,
    on: bool,
    depth: f64,
    swap: f64,
    near: f64,
    past: f64,
    fast: f64,
    slow: f64,
    held: usize,
    hold: usize,
    fall: f64,
    rise: f64,
    sink: f64,
    means: [Mean; 2],
    calm: usize,
    wide: usize,
    need: [f32; PART],
    gain: [f32; PART],
}

impl Limiter {
    pub(super) fn new(rate: f64) -> Self {
        let lag = ((AHEAD * rate).round() as usize).max(24);
        let wide = lag - 1;
        let first = wide.div_ceil(2);
        Limiter {
            main: Trail::new(lag),
            side: Trail::new(lag),
            lag,
            fitted: false,
            on: false,
            depth: 0.,
            swap: 1. / (SWAP * rate),
            near: 0.,
            past: 0.,
            fast: 0.,
            slow: 0.,
            held: 0,
            hold: ((HOLD * rate) as usize).max(lag + 2),
            fall: (-1. / (FALL * rate)).exp(),
            rise: 1. - (-1. / (RISE * rate)).exp(),
            sink: 1. - (-1. / (SINK * rate)).exp(),
            means: [Mean::new(first), Mean::new(wide + 1 - first)],
            calm: 0,
            wide,
            need: [0.; PART],
            gain: [1.; PART],
        }
    }

    pub(super) fn again(&self, rate: f64) -> Self {
        Limiter { fitted: self.fitted, on: self.on, depth: self.on as u8 as f64, ..Limiter::new(rate) }
    }

    pub(super) fn aim(&mut self, value: f64) {
        self.on = value == 1.;
        if self.fitted != (value >= 0.) {
            self.fitted = value >= 0.;
            self.main.clear();
            self.side.clear();
            self.clear();
            self.depth = self.on as u8 as f64;
        }
    }

    pub(super) fn fitted(&self) -> bool {
        self.fitted
    }

    pub(super) fn late(&self, rate: f64) -> f64 {
        if self.fitted { self.lag as f64 / rate } else { 0. }
    }

    pub(super) unsafe fn wake(&self) {
        super::wake((self as *const Self).cast(), std::mem::size_of::<Self>());
        for line in self.main.line.iter().chain(&self.side.line) {
            super::wake(line.as_ptr().cast(), line.len() * 4);
        }
        self.means.iter().for_each(|mean| super::wake(mean.past.as_ptr().cast(), mean.past.len() * 8));
    }

    fn clear(&mut self) {
        self.calm = self.wide;
        self.rest();
        self.means.iter_mut().for_each(Mean::clear);
    }

    fn rest(&mut self) {
        (self.near, self.past, self.fast, self.slow, self.held) = (0., 0., 0., 0., 0);
    }

    pub(super) fn cue(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.fitted {
            return;
        }
        for (left, right) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
            self.side.take([left, right], false);
            left.copy_from_slice(&self.side.line[0][..left.len()]);
            right.copy_from_slice(&self.side.line[1][..right.len()]);
            self.side.turn(left.len());
        }
    }

    pub(super) fn drop_cue(&mut self) {
        self.side.clear();
    }

    pub(super) fn render(&mut self, left: &mut [f32], right: &mut [f32]) -> (bool, f32) {
        if !self.fitted {
            return (true, 0.);
        }
        let (mut alive, mut cut) = (false, 0f64);
        for (left, right) in left.chunks_mut(PART).zip(right.chunks_mut(PART)) {
            let count = left.len();
            let live = self.on || self.depth > 0.;
            alive |= self.main.take([left, right], live);
            let deep = if live { self.follow(count) } else { 0. };
            cut = cut.max(deep);
            for (data, line) in [left, right].into_iter().zip(&self.main.line) {
                let line = &line[..count];
                if deep > 0. {
                    for ((out, x), gain) in data.iter_mut().zip(line).zip(&self.gain) {
                        *out = x * gain;
                    }
                } else {
                    data.copy_from_slice(line);
                }
            }
            self.main.turn(count);
        }
        (alive, cut as f32)
    }

    fn seek(&mut self, count: usize) -> bool {
        let [left, right] = [0, 1].map(|side| &self.main.line[side][self.lag..][..count]);
        if peak(left).max(peak(right)) <= CEILING {
            return false;
        }
        for ((need, l), r) in self.need.iter_mut().zip(left).zip(right) {
            let top = l.abs().max(r.abs());
            *need = if top > CEILING { 1. - UNDER / top } else { 0. };
        }
        true
    }

    fn follow(&mut self, count: usize) -> f64 {
        let found = self.seek(count);
        let goal = self.on as u8 as f64;
        if !found && self.fast == 0. && self.slow == 0. && self.calm >= self.wide {
            let most = self.swap * count as f64;
            self.depth += (goal - self.depth).clamp(-most, most);
            return 0.;
        }
        let mut deep = 0f64;
        for i in 0..count {
            let need = if found { self.need[i] as f64 } else { 0. };
            self.near = self.near.max(need);
            let top = self.near.max(self.past);
            self.fast = top + (self.fast - top).max(0.) * self.fall;
            self.held += 1;
            if self.held == self.hold {
                (self.past, self.near, self.held) = (self.near, 0., 0);
            }
            let pace = if self.fast > self.slow { self.rise } else { self.sink };
            self.slow += (self.fast - self.slow) * pace;
            let mut now = self.fast.max(self.slow);
            if now < REST as f64 {
                self.rest();
                now = 0.;
            }
            self.calm = if now == 0. { self.calm + 1 } else { 0 };
            if self.calm == self.wide {
                self.means.iter_mut().for_each(Mean::clear);
            }
            let [one, two] = &mut self.means;
            self.depth += (goal - self.depth).clamp(-self.swap, self.swap);
            let taken = two.next(one.next(now)) * self.depth * self.depth * (3. - 2. * self.depth);
            deep = deep.max(taken);
            self.gain[i] = (1. - taken) as f32;
        }
        if self.depth == 0. && !self.on {
            self.clear();
        }
        deep
    }
}

/// # Safety
/// The rack is alive.
#[no_mangle]
unsafe extern "C" fn nu_rack_gauge(rack: *const Rack, on: bool) {
    let gauge = &(*rack).side.gauge;
    gauge.fresh.store(true, Relaxed);
    gauge.on.store(on, Relaxed);
}

/// # Safety
/// The rack is alive and `out` has room for seven values.
#[no_mangle]
unsafe extern "C" fn nu_rack_master(rack: *const Rack, out: *mut f32) {
    let gauge = &(*rack).side.gauge;
    let out = std::slice::from_raw_parts_mut(out, 7);
    out.fill(0.);
    if gauge.fresh.load(Relaxed) || !gauge.on.load(Relaxed) {
        return;
    }
    for (lane, out) in gauge.lanes.iter().zip(out.chunks_mut(3)) {
        let (level, peak, over) = lane.read();
        out.copy_from_slice(&[level, peak, over as u8 as f32]);
    }
    out[6] = f32::from_bits(gauge.cut.load(Relaxed));
}

#[cfg(test)]
mod tests;
