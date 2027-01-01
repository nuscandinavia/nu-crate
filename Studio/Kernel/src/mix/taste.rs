use super::{Kernel, Rack, Reel, Smooth, KERNEL};
use std::ptr::null;
use std::sync::atomic::{AtomicU64, Ordering::*};

const PART: usize = 512;
const FADE: usize = 256;
const WINDOW: usize = PART * 20;

pub(super) struct Shown(AtomicU64);

impl Default for Shown {
    fn default() -> Self {
        Shown(AtomicU64::new(f64::NAN.to_bits()))
    }
}

pub(super) struct Taste {
    reel: *const Reel,
    at: f64,
    pub going: bool,
    open: bool,
    over: bool,
    pub met: bool,
    risen: usize,
    tail: [[f32; FADE]; 2],
    tailed: usize,
    level: Smooth,
    window: [Vec<f32>; 2],
    pub out: [Vec<f32>; 2],
}

impl Taste {
    pub(super) fn new() -> Self {
        Taste {
            reel: null(),
            at: 0.,
            going: false,
            open: false,
            over: false,
            met: false,
            risen: 0,
            tail: [[0.; FADE]; 2],
            tailed: FADE,
            level: Smooth { now: 0.5, target: 0.5 },
            window: [vec![0.; WINDOW], vec![0.; WINDOW]],
            out: [vec![0.; super::bus::WIDE], vec![0.; super::bus::WIDE]],
        }
    }

    pub(super) fn obey(&mut self, code: u32, [a, b, _]: [f64; 3], reel: *const Reel, rate: f64) {
        match code {
            72 => {
                self.hush(rate);
                self.reel = reel;
            }
            73 if !self.reel.is_null() => {
                self.hush(rate);
                if b != 0. && !self.open {
                    self.tailed = FADE;
                }
                self.at = (a * unsafe { (*self.reel).rate }).max(0.);
                (self.going, self.open, self.over, self.met, self.risen) = (true, b != 0., b == 2., false, 0);
            }
            74 => self.level.aim(a, self.going),
            75 => self.hush(rate),
            _ => {}
        }
    }

    pub(super) fn reset(&mut self) {
        (self.going, self.open, self.over, self.met) = (false, false, false, false);
        (self.risen, self.tailed) = (0, FADE);
    }

    pub(super) fn hush(&mut self, rate: f64) {
        if !std::mem::take(&mut self.going) || self.risen == 0 {
            return;
        }
        let mut next = [[0f32; FADE]; 2];
        let [left, right] = &mut next;
        read(unsafe { &*self.reel }, self.at, &mut self.window, left, right, rate);
        for i in 0..FADE {
            let fall = (FADE - i) as f32 / (FADE + 1) as f32;
            let climb = ((self.risen + i + 1) as f32 / FADE as f32).min(1.);
            for (next, old) in next.iter_mut().zip(&self.tail) {
                next[i] = next[i] * fall * climb + old.get(self.tailed + i).copied().unwrap_or(0.);
            }
        }
        (self.tail, self.tailed) = (next, 0);
    }

    pub(super) fn beside(&self) -> bool {
        self.going && self.met
    }

    pub(super) unsafe fn wake(&self) {
        self.window.iter().chain(&self.out).for_each(|part| super::wake(part.as_ptr().cast(), part.len() * 4));
    }

    pub(super) fn render(&mut self, count: usize, rate: f64, pace: f32, heard: bool, busy: bool, shown: &Shown) -> bool {
        if heard {
            self.open = false;
        } else if !self.open {
            (self.going, self.tailed) = (false, FADE);
        } else if busy {
            self.met |= self.over && self.risen == 0;
            if !self.met {
                self.hush(rate);
            }
        }
        if !self.going && self.tailed == FADE {
            shown.0.store(f64::NAN.to_bits(), Relaxed);
            return false;
        }
        let [one, two] = &mut self.out;
        for (left, right) in one[..count].chunks_mut(PART).zip(two[..count].chunks_mut(PART)) {
            left.fill(0.);
            right.fill(0.);
            if self.going {
                let reel = unsafe { &*self.reel };
                let span = left.len() as f64 * reel.rate / rate;
                if reel.has(self.at - 64., self.at + span + 64.) {
                    read(reel, self.at, &mut self.window, left, right, rate);
                    for (l, r) in left.iter_mut().zip(right.iter_mut()).take(FADE.saturating_sub(self.risen)) {
                        self.risen += 1;
                        let climb = self.risen as f32 / FADE as f32;
                        *l *= climb;
                        *r *= climb;
                    }
                    self.at += span;
                    self.going = self.at < reel.frames as f64;
                } else {
                    self.risen = 0;
                }
            }
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                if self.tailed < FADE {
                    *l += self.tail[0][self.tailed];
                    *r += self.tail[1][self.tailed];
                    self.tailed += 1;
                }
                let level = self.level.next(pace);
                *l *= level;
                *r *= level;
            }
        }
        let at = if self.going { self.at / unsafe { (*self.reel).rate } } else { f64::NAN };
        shown.0.store(at.to_bits(), Relaxed);
        true
    }
}

fn read(reel: &Reel, at: f64, window: &mut [Vec<f32>; 2], left: &mut [f32], right: &mut [f32], rate: f64) {
    let step = reel.rate / rate;
    if step == 1. && at.fract() == 0. {
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            [*l, *r] = reel.frame(at as i64 + i as i64);
        }
        return;
    }
    let cutoff = step.recip().min(1.);
    let edge = (Kernel::HALF / cutoff).ceil() as i64 + 4;
    let spare = window[0].len() as f64 - 2. * edge as f64 - 8.;
    if !(spare > step) {
        left.fill(0.);
        right.fill(0.);
        return;
    }
    let most = (spare / step) as usize;
    let kernel = KERNEL.get_or_init(Kernel::new);
    for (n, (left, right)) in left.chunks_mut(most).zip(right.chunks_mut(most)).enumerate() {
        let at = at + (n * most) as f64 * step;
        let first = at.floor() as i64 - edge;
        let size = (left.len() as f64 * step) as usize + 2 * edge as usize + 8;
        let [a, b] = &mut *window;
        for (i, (a, b)) in a.iter_mut().zip(b.iter_mut()).take(size).enumerate() {
            [*a, *b] = reel.frame(first + i as i64);
        }
        let from = at - first as f64;
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            [*l, *r] = kernel.sample(a, b, from + i as f64 * step, cutoff);
        }
    }
}

/// # Safety
/// The rack is alive.
#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_taste(rack: *const Rack) -> f64 {
    f64::from_bits((*rack).side.taste.0.load(Relaxed))
}
