mod active;
mod nu_pitch;
mod nu_pitch_1;
mod bus;
mod chase;
mod chunk;
use chunk::Chunk;
mod fx;
mod glue;
mod hand;
mod limit;
mod mic;
mod phones;
mod record;
mod reverse;
mod seam;
mod slip;
mod stems;
mod taste;
#[cfg(test)]
mod trials;

use std::arch::aarch64::*;
use std::cell::UnsafeCell;
use std::f64::consts::PI;
use std::ffi::c_void;
use std::ops::{Deref, DerefMut};
use std::ptr::null_mut;
use std::slice::{from_raw_parts, from_raw_parts_mut};
use std::sync::atomic::{fence, AtomicU32, AtomicU64, Ordering::*};
use std::sync::OnceLock;

use nu_pitch::{Tune, NuPitch};
use crate::iso::State as Iso;
use crate::sweep::{nu_mix_filter_level, State as Sweep};

const DECKS: usize = 4;
const TAIL: usize = 256;
const ATTACK: usize = 64;
const SLICE: usize = 1024;
const TICK: usize = 64;
const LANE: usize = 256;
const AHEAD: usize = 2048 + TAIL + TICK;
const FEED: usize = 1 << 14;
const TRAIL: usize = 8;
const CHUNK: usize = 1 << 16;
const PAGE: usize = 1 << 14;
const RING: usize = 1024;
const TRACE: usize = 64;

#[no_mangle]
extern "C" fn nu_mix_can_unload(playing: bool, cue_held: bool) -> bool {
    !playing || cue_held
}

fn fader_db(position: f64) -> f64 {
    let p = position.clamp(0., 1.);
    if p == 0. {
        f64::NEG_INFINITY
    } else if p > 0.5 {
        (p - 1.) * 24.
    } else {
        p * 72. - 48.
    }
}

fn gain(db: f64) -> f64 {
    10f64.powf(db / 20.)
}

fn cross_gain(fader: f64, right: bool) -> f64 {
    let away = if right { -fader } else { fader }.clamp(0., 1.);
    0.5 * (1. + (PI * away).cos())
}

fn curve_gain(fader: f64, right: bool, curve: f64) -> f64 {
    let curve = if curve.is_finite() { curve.clamp(0., 1.) } else { 0.5 };
    let place = if right { -fader } else { fader };
    if curve <= 0.5 {
        let own = cross_gain(fader, right);
        if curve == 0.5 || place.abs() >= 1. {
            return own;
        }
        return own + (((place + 1.) * PI / 4.).cos() - own) * (1. - 2. * curve);
    }
    let sharp = 2. * curve - 1.;
    match (place - 0.94 * sharp) / (1. - 0.95 * sharp) {
        x if x <= 0. => 1.,
        x if x >= 1. => 0.,
        x => (x * PI / 2.).cos().powi(2),
    }
}

fn octave(leader: f64, follower: f64) -> f64 {
    (follower / leader).log2().round().clamp(-1., 1.).exp2()
}

fn doubled(old: f64, new: f64) -> f64 {
    let turn = (new / old).log2().round();
    let rest = old * turn.exp2() / new;
    if turn.abs() == 1. && (rest - 1.).abs() < 0.01 { rest } else { 0. }
}

fn density(bpm: f64) -> f64 {
    (bpm / 105.).log2().floor().exp2()
}

fn near(leader: f64, follower: f64) -> bool {
    let rate = octave(leader, follower) * leader / follower;
    rate.max(1. / rate) <= 1.2 + 1e-9
}

fn wrap(value: f64, period: f64) -> f64 {
    value - period * (value / period).round()
}

pub(crate) fn snap(at: f64, first: f64, step: f64, end: f64) -> f64 {
    let low = (-first / step - 1e-9).ceil();
    let high = ((end - first) / step - 1e-9).ceil() - 1.;
    if high < low {
        return at;
    }
    first + ((at - first) / step).round().clamp(low, high) * step
}

fn landing(now: f64, target: f64, step: f64) -> f64 {
    ((target - now) / step).round() * step
}

fn hold(now: f64, target: f64, step: f64, slack: f64, end: f64) -> f64 {
    let since = (now - target).rem_euclid(step);
    let wait = step - since;
    if since <= slack.clamp(0., step / 2.) || now + wait >= end {
        0.
    } else {
        wait
    }
}

#[no_mangle]
extern "C" fn nu_mix_fader_db(position: f64) -> f64 {
    fader_db(position)
}
#[no_mangle]
extern "C" fn nu_mix_gain(db: f64) -> f64 {
    gain(db)
}
#[no_mangle]
extern "C" fn nu_mix_cross(fader: f64, right: bool, curve: f64) -> f64 {
    curve_gain(fader, right, curve)
}
#[no_mangle]
extern "C" fn nu_mix_octave(leader: f64, follower: f64) -> f64 {
    octave(leader, follower)
}
#[no_mangle]
extern "C" fn nu_mix_doubled(old: f64, new: f64) -> f64 {
    doubled(old, new)
}

#[no_mangle]
extern "C" fn nu_mix_density(bpm: f64) -> f64 {
    density(bpm)
}

#[no_mangle]
extern "C" fn nu_mix_near(leader: f64, follower: f64) -> bool {
    near(leader, follower)
}
#[no_mangle]
extern "C" fn nu_mix_hold(now: f64, target: f64, step: f64, slack: f64, end: f64) -> f64 {
    hold(now, target, step, slack, end)
}
#[no_mangle]
extern "C" fn nu_mix_snap(at: f64, first: f64, step: f64, end: f64) -> f64 {
    snap(at, first, step, end)
}
#[no_mangle]
extern "C" fn nu_mix_landing(now: f64, target: f64, step: f64) -> f64 {
    landing(now, target, step)
}

const MADV_FREE_REUSABLE: i32 = 7;
const MADV_FREE_REUSE: i32 = 8;

struct Pages<T> {
    data: *mut T,
    bytes: usize,
}

impl<T> Pages<T> {
    fn new(frames: usize) -> Self {
        Self::try_new(frames).unwrap_or_else(|layout| std::alloc::handle_alloc_error(layout))
    }

    fn try_new(frames: usize) -> Result<Self, std::alloc::Layout> {
        const PROT_READ_WRITE: i32 = 3;
        const MAP_PRIVATE_ANON: i32 = 0x1002;
        let layout = std::alloc::Layout::array::<[T; 2]>(frames.max(1)).expect("capacity overflow");
        let bytes = layout.size();
        let data = unsafe { mmap(null_mut(), bytes, PROT_READ_WRITE, MAP_PRIVATE_ANON, -1, 0) };
        if data as isize == -1 || data.is_null() {
            return Err(layout);
        }
        Ok(Self { data: data.cast(), bytes })
    }

    unsafe fn add(&self, offset: usize) -> *mut T {
        self.data.add(offset)
    }

    unsafe fn advise(&self, chunk: usize, advice: i32) {
        let stride = CHUNK * std::mem::size_of::<[T; 2]>();
        let start = chunk * stride;
        madvise(self.data.byte_add(start).cast(), (self.bytes - start).min(stride), advice);
    }
}

impl<T> Drop for Pages<T> {
    fn drop(&mut self) {
        unsafe { munmap(self.data.cast(), self.bytes) };
    }
}

enum Samples {
    Short(Pages<i16>),
    Float(Pages<f32>),
}

impl Samples {
    unsafe fn advise(&self, chunk: usize, advice: i32) {
        match self {
            Self::Short(data) => data.advise(chunk, advice),
            Self::Float(data) => data.advise(chunk, advice),
        }
    }
}

pub struct Reel {
    samples: Samples,
    ready: Vec<Chunk>,
    frames: usize,
    rate: f64,
    stems: stems::Shelf,
    seam: AtomicU32,
}

impl Reel {
    fn new(frames: usize, rate: f64, float: bool) -> Self {
        let samples = if float { Samples::Float(Pages::new(frames)) } else { Samples::Short(Pages::new(frames)) };
        Reel {
            samples,
            ready: (0..frames.div_ceil(CHUNK)).map(|_| Chunk::default()).collect(),
            frames,
            rate,
            stems: Default::default(),
            seam: AtomicU32::new(0),
        }
    }

    unsafe fn fill(&self, chunk: usize, left: &[f32], right: &[f32]) {
        let count = left.len().min(right.len());
        if chunk >= self.ready.len() || count == 0 { return; }
        let size = (self.frames - chunk * CHUNK).min(CHUNK);
        if count > size { return; }
        self.ready[chunk].write(true, || {
            self.samples.advise(chunk, MADV_FREE_REUSE);
            let start = chunk * CHUNK * 2;
            let count = (self.frames - chunk * CHUNK).min(CHUNK);
            let from = left.iter().zip(right);
            let n = from.len();
            self.ready[chunk].prefix(if n < count { n } else { 0 });
            match &self.samples {
                Samples::Short(data) => {
                    let to = from_raw_parts_mut(data.add(start).cast::<[i16; 2]>(), count);
                    for (frame, (&l, &r)) in to.iter_mut().zip(from) {
                        *frame = [(l * 32768.).round() as i16, (r * 32768.).round() as i16];
                    }
                    to[n..].fill([0; 2]);
                }
                Samples::Float(data) => {
                    let to = from_raw_parts_mut(data.add(start).cast::<[f32; 2]>(), count);
                    let sane = |x: f32| if x.is_finite() { x.clamp(-1e3, 1e3) } else { 0. };
                    for (frame, (&l, &r)) in to.iter_mut().zip(from) {
                        *frame = [sane(l), sane(r)];
                    }
                    to[n..].fill([0.; 2]);
                }
            }
        });
    }

    unsafe fn evict(&self, chunk: usize) {
        self.ready[chunk].write(false, || self.samples.advise(chunk, MADV_FREE_REUSABLE));
    }

    fn has(&self, from: f64, to: f64) -> bool {
        let last = self.frames.saturating_sub(1) as f64;
        if to < 0. || from > last {
            return true;
        }
        let chunk = |at: f64| at.clamp(0., last) as usize / CHUNK;
        let end = chunk(to);
        self.ready[chunk(from.min(to))..end].iter().all(Chunk::ready)
            && self.ready[end].covers(to.clamp(0., last) as usize % CHUNK + 1)
    }

    #[inline]
    fn frame(&self, at: i64) -> [f32; 2] {
        if at < 0 || at >= self.frames as i64 {
            return [0.; 2];
        }
        let at = at as usize;
        let Some(_read) = self.ready[at / CHUNK].read() else { return [0.; 2] };
        unsafe {
            match &self.samples {
                Samples::Short(data) => [
                    *data.add(at * 2) as f32 / 32768.,
                    *data.add(at * 2 + 1) as f32 / 32768.,
                ],
                Samples::Float(data) => [*data.add(at * 2), *data.add(at * 2 + 1)],
            }
        }
    }
}

impl Reel {
    fn take(&self, head: &Head, start: i64, left: &mut [f32], right: &mut [f32]) {
        if head.back {
            return self.take_back(head, start, left, right);
        }
        let end = start + left.len() as i64;
        let plain = head.span.is_none_or(|(a, b)| end <= b.round() as i64 && !(head.wrapped && start < a.round() as i64 + self.sewn()));
        if !plain || start < 0 || end > self.frames as i64 {
            for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
                [*l, *r] = self.looped(head, start + i as i64);
            }
            return;
        }
        let start = start as usize;
        if left.is_empty() { return; }
        let chunks = &self.ready[start / CHUNK..=(end as usize - 1) / CHUNK];
        let Some(_read) = Chunk::pin(chunks) else {
            if chunks.len() == 1 {
                left.fill(0.);
                right.fill(0.);
            } else {
                for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
                    [*l, *r] = self.looped(head, (start + i) as i64);
                }
            }
            return;
        };
        let to = left.iter_mut().zip(right);
        unsafe {
            match &self.samples {
                Samples::Short(data) => {
                    let from = from_raw_parts(data.add(start * 2).cast::<[i16; 2]>(), to.len());
                    to.zip(from).for_each(|((l, r), x)| (*l, *r) = (x[0] as f32 / 32768., x[1] as f32 / 32768.));
                }
                Samples::Float(data) => {
                    let from = from_raw_parts(data.add(start * 2).cast::<[f32; 2]>(), to.len());
                    to.zip(from).for_each(|((l, r), x)| (*l, *r) = (x[0], x[1]));
                }
            }
        }
    }
}

struct Kernel(Vec<[f32; 2]>);

static KERNEL: OnceLock<Kernel> = OnceLock::new();

impl Kernel {
    const HALF: f64 = 16.;
    const FINE: f64 = 512.;
    const SIZE: usize = 1 << 14;
    const SHIFT: i32 = 17;

    fn new() -> Self {
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1., 1.);
            for k in 1..32 {
                term *= (x / 2. / k as f64).powi(2);
                sum += term;
            }
            sum
        };
        let count = (Self::HALF * Self::FINE) as usize;
        let value = |i: usize| {
            if i > count {
                return 0.;
            }
            let x = i as f64 / Self::FINE;
            let window = bessel(8.5 * (1. - (x / Self::HALF).powi(2)).sqrt());
            let sinc = if i == 0 { 1. } else { (PI * x).sin() / (PI * x) };
            sinc * window / bessel(8.5)
        };
        Kernel((0..Self::SIZE).map(|i| [value(i) as f32, (value(i + 1) - value(i)) as f32]).collect())
    }

    #[inline]
    fn value(&self, x: f64) -> f32 {
        let place = x.abs() * Self::FINE;
        let [value, step] = self.0[(place as usize).min(Self::SIZE - 1)];
        value + step * place.fract() as f32
    }

    #[inline]
    fn sample(&self, left: &[f32], right: &[f32], at: f64, cutoff: f64) -> [f32; 2] {
        let half = Self::HALF / cutoff;
        let low = (at - half).ceil();
        let count = (((at + half).floor() - low) as usize + 1).next_multiple_of(4);
        let (left, right) = (&left[low as usize..][..count], &right[low as usize..][..count]);
        let scale = cutoff * Self::FINE * (1 << Self::SHIFT) as f64;
        let (first, step) = (((low - at) * scale).round() as i32, scale.round() as i32);
        let last = count as i64 * step as i64 + first as i64;
        assert!(last.max(-first as i64) >> Self::SHIFT < Self::SIZE as i64);
        let [left, right, total] = unsafe {
            let table = self.0.as_ptr().cast::<f64>();
            let pair = |slots: u64| {
                let one = vld1q_dup_f64(table.add(slots as u32 as usize));
                vreinterpretq_f32_f64(vld1q_lane_f64::<1>(table.add((slots >> 32) as usize), one))
            };
            let mut place = vld1q_s32([first, first + step, first + 2 * step, first + 3 * step].as_ptr());
            let mut sums = [vdupq_n_f32(0.); 3];
            for (left, right) in left.as_chunks::<4>().0.iter().zip(right.as_chunks::<4>().0) {
                let near = vabsq_s32(place);
                place = vaddq_s32(place, vdupq_n_s32(4 * step));
                let slots = vreinterpretq_u64_s32(vshrq_n_s32::<{ Self::SHIFT }>(near));
                let rest = vcvtq_n_f32_s32::<{ Self::SHIFT }>(vandq_s32(near, vdupq_n_s32((1 << Self::SHIFT) - 1)));
                let (a, b) = (pair(vgetq_lane_u64::<0>(slots)), pair(vgetq_lane_u64::<1>(slots)));
                let weight = vfmaq_f32(vuzp1q_f32(a, b), vuzp2q_f32(a, b), rest);
                sums[0] = vfmaq_f32(sums[0], vld1q_f32(left.as_ptr()), weight);
                sums[1] = vfmaq_f32(sums[1], vld1q_f32(right.as_ptr()), weight);
                sums[2] = vaddq_f32(sums[2], weight);
            }
            [vaddvq_f32(sums[0]), vaddvq_f32(sums[1]), vaddvq_f32(sums[2])]
        };
        [left / total, right / total]
    }
}

struct Rows {
    data: Vec<f32>,
    half: usize,
    cutoff: f64,
    asked: f64,
}

impl Rows {
    const FINE: usize = 512;
    const MOST: usize = 40;

    fn new() -> Self {
        Rows { data: vec![0.; (Self::FINE + 1) * 2 * Self::MOST], half: 0, cutoff: 0., asked: 0. }
    }

    fn copy(&mut self, other: &Rows) {
        if self.cutoff != other.cutoff {
            let used = (Self::FINE + 1) * 2 * other.half;
            self.data[..used].copy_from_slice(&other.data[..used]);
        }
        (self.half, self.cutoff, self.asked) = (other.half, other.cutoff, other.asked);
    }

    fn fit(&mut self, kernel: &Kernel, cutoff: f64) -> bool {
        let steady = cutoff == self.asked;
        self.asked = cutoff;
        if cutoff == self.cutoff {
            return true;
        }
        let half = ((Kernel::HALF / cutoff).ceil() as usize).next_multiple_of(4);
        if !steady || half > Self::MOST {
            return false;
        }
        (self.half, self.cutoff) = (half, cutoff);
        for (phase, row) in self.data.chunks_exact_mut(2 * half).take(Self::FINE + 1).enumerate() {
            let first = 1. - half as f64 - phase as f64 / Self::FINE as f64;
            for (i, x) in row.iter_mut().enumerate() {
                *x = kernel.value((first + i as f64) * cutoff);
            }
            let total = 1. / row.iter().sum::<f32>();
            row.iter_mut().for_each(|x| *x *= total);
        }
        true
    }

    #[inline]
    fn sample(&self, left: &[f32], right: &[f32], at: f64) -> [f32; 2] {
        let whole = at as usize;
        let fine = (at - whole as f64) * Self::FINE as f64;
        let phase = fine as usize;
        let first = whole + 1 - self.half;
        let count = self.half * 2;
        let (left, right) = (&left[first..][..count], &right[first..][..count]);
        let rows = &self.data[phase * count..][..2 * count];
        unsafe {
            let part = fine as f32 - phase as f32;
            let rows = rows.as_ptr();
            let mut sums = [vdupq_n_f32(0.); 4];
            for k in (0..count).step_by(8) {
                let weight = |k: usize| {
                    let (one, two) = (vld1q_f32(rows.add(k)), vld1q_f32(rows.add(k + count)));
                    vfmaq_n_f32(one, vsubq_f32(two, one), part)
                };
                let (one, two) = (weight(k), weight(k + 4));
                sums[0] = vfmaq_f32(sums[0], vld1q_f32(left.as_ptr().add(k)), one);
                sums[1] = vfmaq_f32(sums[1], vld1q_f32(right.as_ptr().add(k)), one);
                sums[2] = vfmaq_f32(sums[2], vld1q_f32(left.as_ptr().add(k + 4)), two);
                sums[3] = vfmaq_f32(sums[3], vld1q_f32(right.as_ptr().add(k + 4)), two);
            }
            [vaddvq_f32(vaddq_f32(sums[0], sums[2])), vaddvq_f32(vaddq_f32(sums[1], sums[3]))]
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Head {
    at: f64,
    skew: f64,
    span: Option<(f64, f64)>,
    wrapped: bool,
    back: bool,
}

impl Head {
    fn advance(&mut self, by: f64) {
        self.at += by;
        if let Some((a, b)) = self.span {
            if self.at >= b {
                self.at = a + (self.at - a) % (b - a);
                self.wrapped = true;
            }
        }
    }

    fn map(&self, index: i64) -> i64 {
        self.real(self.within(index))
    }

    fn real(&self, at: i64) -> i64 {
        if self.back { -at } else { at }
    }

    fn within(&self, index: i64) -> i64 {
        let first = |a: f64| a.round() as i64;
        match self.span {
            Some((a, b)) if index >= b.round() as i64 || self.wrapped && index < first(a) => {
                first(a) + (index - first(a)).rem_euclid(((b - a).round() as i64).max(1))
            }
            _ => index,
        }
    }

    fn even(&mut self) {
        self.skew = self.at.round() - self.at;
    }
}

struct Tape {
    reel: *const Reel,
    kernel: &'static Kernel,
    rows: Rows,
    window: [Wave; 2],
    blend: stems::Blend,
}

impl Tape {
    const SLIDE: f64 = 1. / 16384.;

    fn new() -> Self {
        Tape {
            reel: null_mut(),
            kernel: KERNEL.get_or_init(Kernel::new),
            rows: Rows::new(),
            window: [Wave::new(2048), Wave::new(2048)],
            blend: Default::default(),
        }
    }

    unsafe fn read(&mut self, head: &mut Head, step: f64, bend: f64, left: &mut [f32], right: &mut [f32]) {
        let Some(reel) = self.reel.as_ref() else {
            left.fill(0.);
            right.fill(0.);
            return head.advance(left.len() as f64 * (step + bend * left.len() as f64));
        };
        let even = step == 1. && bend == 0.;
        let cutoff = 1f64.min(1. / step);
        let reach = Kernel::HALF / cutoff + 1.;
        let mut done = 0;
        while done < left.len() {
            let speed = step + 2. * bend * done as f64;
            let room = head.span.map_or(usize::MAX, |(_, b)| ((b - head.at) / speed).ceil().max(1.) as usize);
            let count = room.min(left.len() - done).min(TICK);
            let goal = if even { head.at.round() - head.at } else { 0. };
            let settled = even && (head.skew - goal).abs() < 1e-6;
            if settled {
                let start = head.at.round() as i64;
                reel.take(head, start, &mut left[done..done + count], &mut right[done..done + count]);
                if let Some(levels) = self.blend.turn(reel, head, head.at, head.at + (count + stems::RAMP) as f64, count) {
                    self.blend.mix(reel, head, start, &mut left[done..done + count], &mut right[done..done + count], levels);
                }
            } else {
                let most = count as f64 * Self::SLIDE;
                let slide = (goal - head.skew).clamp(-most, most) / count as f64;
                let from = head.at + head.skew;
                let place = |i: usize| i as f64 * (speed + slide + bend * i as f64);
                let start = (from - reach).floor();
                let steady = self.rows.fit(self.kernel, cutoff);
                let start = if steady { from.floor() - self.rows.half as f64 } else { start };
                let size = (from - start + place(count - 1) + reach).ceil() as usize + 2;
                let size = if steady { (from - start + place(count - 1)) as usize + self.rows.half + 2 } else { size };
                let [one, two] = &mut self.window;
                reel.take(head, start as i64, &mut one[..size], &mut two[..size]);
                let levels = self.blend.turn(reel, head, start, start + size as f64 + stems::RAMP as f64 * speed, count);
                if let Some([from, _]) = levels {
                    self.blend.mix(reel, head, start as i64, &mut one[..size], &mut two[..size], [from; 2]);
                }
                let to = left[done..done + count].iter_mut().zip(&mut right[done..done + count]);
                if steady {
                    for (i, (l, r)) in to.enumerate() {
                        [*l, *r] = self.rows.sample(one, two, from - start + place(i));
                    }
                } else {
                    for (i, (l, r)) in to.enumerate() {
                        [*l, *r] = self.kernel.sample(one, two, from - start + place(i), cutoff);
                    }
                }
                if let Some([_, goal]) = levels.filter(|[from, goal]| from != goal) {
                    reel.take(head, start as i64, &mut one[..size], &mut two[..size]);
                    self.blend.mix(reel, head, start as i64, &mut one[..size], &mut two[..size], [goal; 2]);
                    for (i, (l, r)) in left[done..done + count].iter_mut().zip(&mut right[done..done + count]).enumerate() {
                        let at = from - start + place(i);
                        let next = if steady { self.rows.sample(one, two, at) } else { self.kernel.sample(one, two, at, cutoff) };
                        [*l, *r] = stems::cross([*l, *r], next, i, count);
                    }
                }
                head.skew += slide * count as f64;
            }
            head.advance(count as f64 * (speed + bend * count as f64));
            if settled {
                head.even();
            }
            done += count;
        }
    }
}

struct Glide {
    target: f64,
    state: [f64; 2],
    speed: [f64; LANE],
    sum: [f64; LANE],
    extra: [f64; LANE],
    given: [f64; LANE],
    asked: f64,
    end: u64,
}

impl Glide {
    fn new() -> Self {
        let mut glide = Glide {
            target: 1.,
            state: [1.; 2],
            speed: [1.; LANE],
            sum: [0.; LANE],
            extra: [0.; LANE],
            given: [0.; LANE],
            asked: 0.,
            end: LANE as u64,
        };
        glide.snap(1.);
        glide
    }

    fn snap(&mut self, target: f64) {
        self.target = target;
        self.state = [target; 2];
        self.speed = [target; LANE];
        (self.extra, self.given, self.asked) = ([0.; LANE], [0.; LANE], 0.);
        for tick in self.end as usize + 1 - LANE..self.end as usize {
            self.sum[(tick + 1) % LANE] = self.sum[tick % LANE] + TICK as f64 * target;
        }
    }

    fn follow(&mut self, other: &Glide, ratio: f64) {
        self.target = other.target * ratio;
        if (self.target - 1.).abs() < 1e-9 {
            self.target = 1.;
        }
        self.state = other.state.map(|x| x * ratio);
        self.speed = other.speed.map(|x| x * ratio);
        self.sum = other.sum.map(|x| x * ratio);
        self.extra = other.extra.map(|x| x * ratio);
        self.given = other.given.map(|x| x * ratio);
        self.asked = other.asked * ratio;
        self.end = other.end;
    }

    fn rest(&self) -> f64 {
        self.asked - self.given[self.end as usize % LANE]
    }

    fn debt(&self, time: f64) -> f64 {
        let (slot, x) = self.slot(time);
        let mut given = self.given[slot] + self.extra[slot] * x;
        if slot != self.end as usize % LANE {
            given += (self.extra[(slot + 1) % LANE] - self.extra[slot]) * x * x / (2 * TICK) as f64;
        }
        self.asked - given
    }

    fn plain(&self, time: f64) -> f64 {
        let (slot, x) = self.slot(time);
        let mut extra = self.extra[slot];
        if slot != self.end as usize % LANE {
            extra += (self.extra[(slot + 1) % LANE] - extra) * x / TICK as f64;
        }
        self.speed(time) - extra
    }

    fn lean(&mut self, slot: usize, pace: f64) -> f64 {
        let (old, rest) = (self.extra[slot], self.rest());
        let most = self.target * 0.5;
        let mut new = old + ((rest * pace / TICK as f64 / 3.).clamp(-most, most) - old) * pace;
        if rest.abs() < 1e-3 && old.abs() < 1e-4 {
            (new, self.asked) = (0., self.given[slot] + TICK as f64 * old / 2.);
        }
        self.extra[(slot + 1) % LANE] = new;
        self.given[(slot + 1) % LANE] = self.given[slot] + TICK as f64 * (old + new) / 2.;
        new
    }

    fn extend(&mut self, until: u64, pace: f64) {
        while self.end * (TICK as u64) < until {
            let slot = self.end as usize % LANE;
            let extra = self.lean(slot, pace);
            self.state[0] += (self.target - self.state[0]) * pace;
            self.state[1] += (self.state[0] - self.state[1]) * pace;
            if self.state.iter().all(|x| (x - self.target).abs() < 1e-7) {
                self.state = [self.target; 2];
            }
            let (old, new) = (self.speed[slot], self.state[1] + extra);
            self.end += 1;
            self.speed[(slot + 1) % LANE] = new;
            self.sum[(slot + 1) % LANE] = self.sum[slot] + TICK as f64 * (old + new) / 2.;
        }
    }

    fn slot(&self, time: f64) -> (usize, f64) {
        let tick = ((time / TICK as f64) as u64).min(self.end);
        (tick as usize % LANE, time - (tick * TICK as u64) as f64)
    }

    fn speed(&self, time: f64) -> f64 {
        let (slot, x) = self.slot(time);
        if slot == self.end as usize % LANE {
            return self.speed[slot];
        }
        self.speed[slot] + (self.speed[(slot + 1) % LANE] - self.speed[slot]) * x / TICK as f64
    }

    fn sum(&self, time: f64) -> f64 {
        let (slot, x) = self.slot(time);
        let mut at = self.sum[slot] + self.speed[slot] * x;
        if slot != self.end as usize % LANE {
            at += (self.speed[(slot + 1) % LANE] - self.speed[slot]) * x * x / (2 * TICK) as f64;
        }
        at
    }

    fn flat(&self, time: f64) -> bool {
        let first = (time / TICK as f64) as u64;
        self.state == [self.target; 2] && (first..=self.end).all(|k| self.speed[k as usize % LANE] == self.target)
    }
}

extern "C" {
    fn mmap(address: *mut c_void, length: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(address: *mut c_void, length: usize) -> i32;
    fn madvise(address: *mut c_void, length: usize, advice: i32) -> i32;
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Line([f32; 16]);

pub struct Wave(Vec<Line>);

impl Wave {
    pub fn new(size: usize) -> Self {
        Wave(vec![Line([0.; 16]); size.div_ceil(16)])
    }
}

impl Deref for Wave {
    type Target = [f32];

    fn deref(&self) -> &[f32] {
        unsafe { std::slice::from_raw_parts(self.0.as_ptr().cast(), self.0.len() * 16) }
    }
}

impl DerefMut for Wave {
    fn deref_mut(&mut self) -> &mut [f32] {
        unsafe { std::slice::from_raw_parts_mut(self.0.as_mut_ptr().cast(), self.0.len() * 16) }
    }
}

struct Smooth {
    now: f32,
    target: f32,
}

impl Smooth {
    #[inline]
    fn next(&mut self, pace: f32) -> f32 {
        if self.now != self.target {
            self.now += (self.target - self.now) * pace;
            if (self.target - self.now).abs() < 1e-6 {
                self.now = self.target;
            }
        }
        self.now
    }

    fn rest(&mut self) {
        if (self.target - self.now).abs() < 1e-5 {
            self.now = self.target;
        }
    }

    fn aim(&mut self, target: f64, glide: bool) {
        self.target = target as f32;
        if !glide {
            self.now = self.target;
        }
    }
}

/// Brings memory back in before the audio thread needs it. Idle parts may be compressed or on disk.
pub(crate) trait Wake {
    unsafe fn wake(&self);
}

pub(crate) unsafe fn wake(from: *const u8, size: usize) {
    if size > 0 {
        for at in (0..size).step_by(PAGE) {
            from.add(at).read_volatile();
        }
        from.add(size - 1).read_volatile();
    }
}

impl<T> Wake for Vec<T> {
    unsafe fn wake(&self) {
        wake(self.as_ptr().cast(), std::mem::size_of_val(&self[..]));
    }
}

impl Wake for Wave {
    unsafe fn wake(&self) {
        self.0.wake();
    }
}

impl<T: Wake, const N: usize> Wake for [T; N] {
    unsafe fn wake(&self) {
        for part in self {
            part.wake();
        }
    }
}

macro_rules! wakes {
    ($name:ty: $($part:ident),+) => {
        impl crate::mix::Wake for $name {
            unsafe fn wake(&self) {
                crate::mix::wake((self as *const Self).cast(), std::mem::size_of::<Self>());
                $(self.$part.wake();)+
            }
        }
    };
}
pub(crate) use wakes;

wakes!(Rows: data);
wakes!(Tape: rows, window);

#[derive(Default)]
struct Mark {
    version: AtomicU64,
    host: AtomicU64,
    serial: AtomicU64,
    at: AtomicU64,
    speed: AtomicU64,
    from: AtomicU64,
    to: AtomicU64,
    under: AtomicU64,
    home: AtomicU64,
    pace: AtomicU64,
}

struct Pitch {
    engine: u8,
    one: Box<nu_pitch_1::NuPitch>,
    two: Box<NuPitch>,
}

macro_rules! chosen {
    ($pitch:expr, $engine:ident => $body:expr) => {
        match $pitch.engine {
            1 => { let $engine = &mut *$pitch.one; $body }
            _ => { let $engine = &mut *$pitch.two; $body }
        }
    };
}

impl Pitch {
    const USUAL: u8 = 1;

    fn new() -> Self {
        Pitch {
            engine: Self::USUAL,
            one: Box::new(nu_pitch_1::NuPitch::new()),
            two: Box::new(NuPitch::new()),
        }
    }

    fn named(value: f64) -> u8 {
        if value == 2. { 2 } else { Self::USUAL }
    }

    fn tune(&self) -> Tune {
        match self.engine {
            1 => self.one.tune,
            _ => self.two.tune,
        }
    }

    fn blend(&mut self) -> &mut stems::Blend {
        chosen!(self, engine => &mut engine.tape.blend)
    }

    unsafe fn copy(&mut self, other: &Pitch, reel: *const Reel) {
        macro_rules! take {
            ($name:ident) => {{
                self.$name.copy(&other.$name);
                self.$name.tape.reel = reel;
                self.$name.tape.rows.copy(&other.$name.tape.rows);
                self.$name.tape.blend = other.$name.tape.blend;
            }};
        }
        match self.engine {
            1 => take!(one),
            _ => take!(two),
        }
    }
}

impl Pitch {
    unsafe fn wake(&self, engine: u8) {
        match engine {
            1 => self.one.wake(),
            _ => self.two.wake(),
        }
    }

    /// Plays a moment of silence on a spare engine, so its code and tables are in memory too.
    unsafe fn rehearse(engine: u8) {
        let (mut glide, tune) = (Glide::new(), Tune { pitch: 1., key: 1.06, shape: 1. });
        let now = (LANE * TICK) as u64;
        glide.snap(1.03);
        glide.extend(now + (4096 + AHEAD) as u64, 1.);
        let mut out = [vec![0f32; 512], vec![0f32; 512]];
        let mut pitch = Pitch::new();
        pitch.engine = engine;
        chosen!(pitch, engine => engine.start(null_mut(), Head::default(), 1., tune, &glide, now));
        for step in 0..8 {
            let [left, right] = &mut out;
            chosen!(pitch, engine => engine.render(&glide, tune, now + step * 512, left, right));
        }
    }
}

struct Deck {
    tape: Tape,
    pitch: Pitch,
    glide: Glide,
    base: f64,
    playing: bool,
    waiting: bool,
    lock: bool,
    key: f64,
    formants: bool,
    now: u64,
    head: Head,
    stretching: bool,
    tail: [[f32; TAIL]; 2],
    tailed: usize,
    faded: usize,
    attack: usize,
    touched: bool,
    jumped: bool,
    cloned: bool,
    hop: Option<(f64, f64)>,
    auto: active::Auto,
    trim: Smooth,
    iso: Iso,
    sweep: Sweep,
    gain: Smooth,
    over: [u32; 2],
    hand: hand::Hand,
    slip: slip::Slip,
    rev: reverse::Reverse,
    chase: chase::Chase,
}

impl Deck {
    const REACH: f64 = 0.12;

    fn new() -> Self {
        Deck {
            tape: Tape::new(),
            pitch: Pitch::new(),
            glide: Glide::new(),
            base: 1.,
            playing: false,
            waiting: false,
            lock: true,
            key: 1.,
            formants: true,
            now: 0,
            head: Head::default(),
            stretching: false,
            tail: [[0.; TAIL]; 2],
            tailed: TAIL,
            faded: 0,
            attack: 0,
            touched: false,
            jumped: false,
            cloned: false,
            hop: None,
            auto: active::Auto::default(),
            trim: Smooth { now: 1., target: 1. },
            iso: Iso::default(),
            sweep: Sweep::default(),
            gain: Smooth { now: 1., target: 1. },
            over: [0; 2],
            hand: hand::Hand::new(),
            slip: slip::Slip::default(),
            rev: reverse::Reverse::default(),
            chase: chase::Chase::default(),
        }
    }

    fn source(&self) -> f64 {
        unsafe { self.tape.reel.as_ref() }.map_or(44100., |reel| reel.rate)
    }

    fn sounds(&self) -> bool {
        self.playing || self.hand.on || self.tailed < TAIL
    }

    fn goes(&self) -> f64 {
        let debt = if self.playing { self.base * self.glide.debt(self.now as f64) } else { 0. };
        let at = if self.rev.back { self.head.at - debt } else { self.head.at + debt };
        match self.head.span {
            Some((a, b)) if self.head.at >= a && !(self.rev.back && self.head.at >= b) && !(a..b).contains(&at) => a + (at - a).rem_euclid(b - a),
            _ => at,
        }
    }

    unsafe fn lean(&mut self, by: f64) {
        if !self.playing {
            return self.place(self.head.at + by);
        }
        self.hop = None;
        let by = if self.astray() { -by } else { by };
        self.glide.asked += by / self.base;
        let rest = self.base * self.glide.rest();
        if rest.abs() > Self::REACH * self.source() {
            self.glide.asked -= rest / self.base;
            self.slide(rest);
            self.place(self.head.at + self.heading() * rest);
        }
    }

    fn goal(&self) -> Tune {
        Tune { pitch: self.lock as u8 as f64, key: self.key, shape: self.formants as u8 as f64 }
    }

    fn bends(&self) -> bool {
        self.key != 1. || self.lock && !(self.glide.target == 1. && self.glide.flat(self.now as f64))
    }

    fn ready(&self, frames: usize) -> bool {
        let Some(reel) = (unsafe { self.tape.reel.as_ref() }) else { return true };
        let speed = self.base * self.glide.speed(self.now as f64).max(1.);
        let mut ahead = (frames + TAIL) as f64 * speed + 64.;
        if self.bends() || self.stretching {
            ahead += 7680. * speed + 4608. * self.base * (self.key - 1.).max(0.);
        }
        let at = self.head.at;
        if self.rev.back {
            let view = self.seen(self.head);
            return view.covers(view.at, view.at + ahead, |from, to| reel.has(from, to));
        }
        match self.head.span {
            Some((a, b)) if at + ahead > b => reel.has(at, b) && reel.has(a, (a + at + ahead - b).min(b)),
            _ => reel.has(at, at + ahead),
        }
    }

    unsafe fn output(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len();
        let mut head = self.seen(self.head);
        let from = self.glide.sum(self.now as f64);
        let by = self.base * (self.glide.sum((self.now + frames as u64) as f64) - from);
        head.advance(by);
        self.pass(by);
        if self.hand.on {
            self.scratch(left, right);
        } else if !self.playing || self.waiting {
            left.fill(0.);
            right.fill(0.);
        } else if self.stretching {
            let goal = self.goal();
            chosen!(self.pitch, engine => engine.render(&self.glide, goal, self.now, left, right));
        } else {
            let mut done = 0;
            head = self.seen(self.head);
            while done < frames {
                let now = self.now + done as u64;
                let count = (TICK - now as usize % TICK).min(frames - done);
                let speed = self.glide.speed(now as f64) * self.base;
                let bend = (self.glide.speed((now + count as u64) as f64) * self.base - speed) / (2 * count) as f64;
                let range = done..done + count;
                self.tape.read(&mut head, speed, bend, &mut left[range.clone()], &mut right[range]);
                done += count;
            }
        }
        if self.playing {
            self.head = self.kept(head, self.head.span);
        }
        self.now += frames as u64;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.faded < self.attack {
                self.faded += 1;
                let level = self.faded as f32 / (self.attack + 1) as f32;
                *l *= level;
                *r *= level;
            }
            if self.tailed < TAIL {
                let level = (TAIL - self.tailed) as f32 / (TAIL + 1) as f32;
                *l += self.tail[0][self.tailed] * level;
                *r += self.tail[1][self.tailed] * level;
                self.tailed += 1;
            }
        }
    }

    unsafe fn touch(&mut self, jump: bool) {
        self.jumped |= jump;
        if self.touched {
            return;
        }
        self.touched = true;
        if self.sounds() {
            let mut tail = [[0f32; TAIL]; 2];
            let [left, right] = &mut tail;
            let (head, now, hand, slip, rev) = (self.head, self.now, self.hand.keep(), self.slip, self.rev);
            self.output(left, right);
            (self.head, self.now, self.slip, self.rev) = (head, now, slip, rev);
            self.hand.back(hand);
            self.tail = tail;
            self.tailed = 0;
        }
    }

    fn due(&mut self, frames: usize) -> (usize, Option<f64>) {
        let Some((wait, to)) = self.hop.filter(|_| self.playing) else { return (frames, None) };
        let (count, far) = self.until(wait, frames);
        if far < wait {
            self.hop = Some((wait - far, to));
            return (frames, None);
        }
        (count, Some(if self.rev.back { to - (far - wait) } else { to + far - wait }))
    }

    fn until(&self, wait: f64, frames: usize) -> (usize, f64) {
        let from = self.glide.sum(self.now as f64);
        let far = |count: usize| self.base * (self.glide.sum((self.now + count as u64) as f64) - from);
        let whole = far(frames);
        if whole < wait {
            return (frames, whole);
        }
        let (mut low, mut high) = (0, frames);
        while low < high {
            let half = (low + high) / 2;
            if far(half) < wait {
                low = half + 1;
            } else {
                high = half;
            }
        }
        (low, far(low))
    }

    unsafe fn play(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mut done = 0;
        while done < left.len() {
            let rest = left.len() - done;
            let (count, landing) = self.due(rest);
            if count > 0 {
                self.output(&mut left[done..done + count], &mut right[done..done + count]);
            }
            done += count;
            if let Some(at) = landing {
                if self.head.span.is_some_and(|(a, b)| at < a - TAIL as f64 * self.base || at >= b) {
                    self.head.span = None;
                }
                self.land(at);
                self.landed(at);
                self.sharpen();
                self.settle(rest - count);
            }
        }
    }

    fn sharpen(&mut self) {
        for i in 0..TAIL {
            let fade = (ATTACK as f32 - i as f32).max(0.) / (ATTACK + 1) as f32;
            let level = fade * (TAIL + 1) as f32 / (TAIL - i) as f32;
            self.tail[0][i] *= level;
            self.tail[1][i] *= level;
        }
    }

    unsafe fn place(&mut self, at: f64) {
        self.hop = None;
        if self.playing {
            if (at - self.head.at).abs() < 0.5 {
                return;
            }
            self.touch(true);
        }
        self.put(at);
    }

    unsafe fn align(&mut self, at: f64, leader: &Glide, ratio: f64) {
        self.hop = None;
        if self.playing {
            let now = self.now as f64;
            let pairs = [
                (self.glide.target, leader.target),
                (self.glide.state[0], leader.state[0]),
                (self.glide.state[1], leader.state[1]),
                (self.glide.speed(now), leader.speed(now)),
                (self.glide.debt(now), leader.debt(now)),
            ];
            if (at - self.head.at).abs() < 0.5 && pairs.iter().all(|(own, led)| (own - led * ratio).abs() < 1e-9) {
                return;
            }
            self.touch(true);
        }
        self.glide.follow(leader, ratio);
        self.overshoot(at);
        let from = self.head.at;
        self.head.wrapped = false;
        self.head.at = match self.head.span {
            Some((a, b)) if (a..b).contains(&self.head.at) => a + (at - a).rem_euclid(b - a),
            _ => at,
        };
        self.fold();
        self.moved(from);
    }

    unsafe fn mirror(&mut self, other: &Deck) {
        self.touch(true);
        self.cloned = other.playing && !other.touched;
        if other.touched {
            self.jumped = other.jumped;
        }
        self.tape.rows.copy(&other.tape.rows);
        self.tape.blend = other.tape.blend;
        (self.hop, self.auto) = (other.hop, other.auto);
        if other.stretching {
            self.pitch.copy(&other.pitch, self.tape.reel);
        }
        self.glide.follow(&other.glide, 1.);
        (self.head, self.lock, self.stretching) = (other.head, other.lock, other.stretching);
        (self.key, self.formants, self.rev) = (other.key, other.formants, other.rev);
        self.doubled(other);
    }

    unsafe fn span(&mut self, span: Option<(f64, f64)>) {
        let mut next = self.head;
        next.span = span;
        next.wrapped &= span.is_some_and(|new| self.head.span.is_some_and(|old| old.0 == new.0));
        self.fit(&mut next);
        if self.playing {
            if next.at != self.head.at {
                self.touch(true);
            } else if self.stretching && !self.touched {
                let view = self.seen(next);
                let follows = chosen!(self.pitch, engine => engine.follows(view, &self.glide, self.now));
                if !follows { self.touch(false); }
            }
        }
        self.head = next;
    }

    unsafe fn select_pitch(&mut self, engine: u8) {
        if engine == self.pitch.engine { return; }
        if self.playing && self.stretching {
            // Capture the outgoing tail before changing engines. Reuse settle's
            // crossfade without disturbing the clock, loop or pending cue.
            self.touch(false);
            self.cloned = false;
        }
        let tune = self.pitch.tune();
        self.pitch.engine = engine;
        chosen!(self.pitch, engine => engine.tune = tune);
    }

    unsafe fn settle(&mut self, frames: usize) {
        if self.playing {
            let ready = self.ready(frames);
            if ready == self.waiting {
                self.touch(true);
                self.waiting = !ready;
            }
            if self.stretching && !self.touched {
                let goal = self.goal();
                let skew = chosen!(self.pitch, engine => engine.clear(&self.glide, goal, self.now));
                if let Some(skew) = skew {
                    self.touch(false);
                    self.head.skew = if self.rev.back { -skew } else { skew };
                }
            } else if self.bends() {
                self.touch(false);
            }
        }
        if !self.touched {
            return;
        }
        self.touched = false;
        self.attack = if self.jumped && !std::mem::take(&mut self.rev.soft) { ATTACK } else { TAIL };
        self.faded = 0;
        if !self.cloned {
            self.anew();
        }
        if self.playing && !self.cloned {
            let tune = if self.jumped {
                self.goal()
            } else if self.stretching {
                self.pitch.tune()
            } else {
                Tune { pitch: (self.glide.speed(self.now as f64) == 1.) as u8 as f64, key: 1., ..self.goal() }
            };
            if self.jumped {
                self.head.skew = 0.;
                if self.base * tune.key * (tune.pitch + (1. - tune.pitch) * self.glide.target) == 1. {
                    self.head.even();
                }
            }
            self.stretching = self.bends();
            if self.stretching {
                let view = self.seen(self.head);
                chosen!(self.pitch, engine => engine.start(self.tape.reel, view, self.base, tune, &self.glide, self.now));
            }
        }
        self.jumped = false;
        self.cloned = false;
    }
}

#[derive(Clone, Copy)]
struct Order {
    deck: u32,
    code: u32,
    other: u32,
    value: [f64; 3],
    reel: *const Reel,
}

struct Floor {
    decks: [Deck; DECKS],
    engine: u8,
    done: u32,
    clock: u64,
    frames: usize,
    rate: f64,
    pace: f32,
    sum: [Vec<f32>; 2],
    summed: usize,
    marks: usize,
    bus: bus::Bus,
    sides: [stems::Shade; DECKS],
    glue: glue::Glue,
}

pub struct Rack {
    ring: Vec<UnsafeCell<Order>>,
    draft: UnsafeCell<u64>,
    posted: AtomicU64,
    applied: AtomicU64,
    hops: [AtomicU32; DECKS],
    hands: [AtomicU32; DECKS],
    turned: [AtomicU32; DECKS],
    glued: [AtomicU32; DECKS],
    paces: [AtomicU64; DECKS],
    trace: [[Mark; TRACE]; DECKS],
    clip: [[AtomicU32; 2]; DECKS],
    ticks: f64,
    floor: UnsafeCell<Floor>,
    side: bus::Side,
}

impl Rack {
    unsafe fn open(&self, rate: f64) {
        let floor = &mut *self.floor.get();
        floor.rate = rate;
        floor.pace = 1. - (-1. / (0.003 * rate) as f32).exp();
        floor.done = 0;
        floor.bus.open(rate);
        floor.glue.open(rate);
        if let Some(tape) = self.tape() {
            tape.turn(rate);
        }
        for deck in floor.decks.iter_mut().chain(floor.sides.iter_mut().filter_map(stems::Shade::live)) {
            deck.base = deck.source() / rate;
            deck.glide.snap(deck.glide.target);
            deck.iso = Iso::new(rate, &deck.iso);
            let resonance = deck.sweep.resonance();
            deck.sweep = Sweep::new(rate, deck.sweep.target());
            deck.sweep.sharpen(resonance, false);
            deck.tailed = TAIL;
            deck.reopen(rate);
            if deck.playing {
                (deck.touched, deck.jumped) = (true, true);
            }
        }
    }

    unsafe fn begin(&self, host: u64, frames: usize) {
        let floor = &mut *self.floor.get();
        floor.clock += floor.frames as u64;
        for deck in floor.decks.iter_mut().chain(floor.sides.iter_mut().filter_map(stems::Shade::live)) {
            deck.now = floor.clock;
            deck.hand.block(host, self.ticks, floor.clock, frames, floor.rate);
        }
        let phases = floor.phases();
        let mut next = self.applied.load(Relaxed);
        let posted = self.posted.load(Acquire);
        while next < posted {
            let order = *self.ring[next as usize % RING].get();
            next += 1;
            self.obey(floor, order);
            self.twice(floor, order);
        }
        floor.chase(phases, frames);
        let until = floor.clock + (frames + AHEAD) as u64;
        let pace = 1. - (-(TICK as f64) / (0.012 * floor.rate)).exp();
        for ((deck, hop), told) in floor.decks.iter_mut().zip(&self.hops).zip(&self.paces) {
            deck.glide.extend(until, pace);
            told.store(deck.glide.target.to_bits(), Relaxed);
            // Resolve once after all orders, including any instant doubles.
            deck.select_pitch(floor.engine);
            hop.store(deck.hop.is_some() as u32, Relaxed);
        }
        for deck in floor.sides.iter_mut().filter_map(stems::Shade::live) {
            deck.glide.extend(until, pace);
            deck.select_pitch(floor.engine);
        }
        self.applied.store(next, Release);
        self.clip(floor);
        floor.frames = frames;
        floor.bus.begin(host, &self.side);
        let heard = host + if frames > 0 { (floor.bus.limit.late(floor.rate) / self.ticks) as u64 } else { 0 };
        for (((deck, trace), hand), turn) in floor.decks.iter_mut().zip(&self.trace).zip(&self.hands).zip(&self.turned) {
            deck.swing(frames);
            deck.flips();
            deck.rejoin();
            deck.settle(frames);
            hand.store(deck.hand.state(), Relaxed);
            turn.store(deck.rev.back as u32, Relaxed);
            let mark = &trace[floor.marks % TRACE];
            let rate = deck.source();
            let (from, to) = deck.head.span.map_or((0., 0.), |(a, b)| (a / rate, b / rate));
            let version = mark.version.load(Relaxed);
            mark.version.store(version + 1, Relaxed);
            fence(Release);
            mark.host.store(heard, Relaxed);
            mark.serial.store(next, Relaxed);
            mark.at.store((deck.goes() / rate).to_bits(), Relaxed);
            mark.speed.store(if deck.playing { deck.heading() * deck.glide.plain(deck.now as f64) } else { deck.pace(frames) }.to_bits(), Relaxed);
            mark.from.store(from.to_bits(), Relaxed);
            mark.to.store(to.to_bits(), Relaxed);
            mark.under.store(deck.beneath().map_or(f64::NAN, |at| at / rate).to_bits(), Relaxed);
            mark.home.store(deck.home().map_or(f64::NAN, |at| at / rate).to_bits(), Relaxed);
            mark.pace.store(if deck.runs() { deck.glide.plain(deck.now as f64) } else { 0. }.to_bits(), Relaxed);
            mark.version.store(version + 2, Release);
        }
        for deck in floor.sides.iter_mut().filter_map(stems::Shade::live) {
            deck.swing(frames);
            deck.flips();
            deck.rejoin();
            deck.settle(frames);
        }
        let beats = floor.bus.beats();
        floor.glue.follow(&floor.decks, &floor.sides, beats, floor.clock, frames);
        for (index, glued) in self.glued.iter().enumerate() {
            glued.store(floor.glue.source(index), Relaxed);
        }
        floor.marks += 1;
    }

    fn clip(&self, floor: &mut Floor) {
        let frames = floor.frames as u32;
        let hold = (1.5 * floor.rate) as u32;
        let sums = [0, 1].map(|side| {
            let sum = &mut floor.sum[side][..floor.summed];
            let over = std::mem::take(&mut floor.bus.hot[side]) || sum.iter().any(|x| x.abs() > 1.);
            sum.fill(0.);
            over
        });
        floor.summed = 0;
        for (deck, clip) in floor.decks.iter_mut().zip(&self.clip) {
            for side in 0..2 {
                deck.over[side] = if sums[side] && (deck.playing || deck.hand.on) && deck.gain.now > 0. {
                    hold
                } else {
                    deck.over[side].saturating_sub(frames)
                };
                clip[side].store(deck.over[side], Relaxed);
            }
        }
    }

    unsafe fn obey(&self, floor: &mut Floor, order: Order) {
        let [a, b, c] = order.value;
        let (own, other) = (order.deck as usize % DECKS, order.other as usize % DECKS);
        if own == other && matches!(order.code, 7 | 8 | 82 | 83) {
            return;
        }
        let [deck, leader] = floor.decks.get_disjoint_mut([own, if own == other { (own + 1) % DECKS } else { other }]).unwrap();
        let rate = deck.source();
        let code = match order.code {
            83 => 7,
            84 => 14,
            code => code,
        };
        if deck.steer(code, order.value) {
            return;
        }
        if order.code == 79 {
            return floor.glue.aim(a != 0., b);
        }
        if order.code == 65 {
            return floor.decks.iter_mut().for_each(|deck| deck.sweep.sharpen(a, deck.sounds()));
        }
        if matches!(order.code, 19..=24 | 64 | 72..=78 | 80) {
            return floor.bus.obey(order, deck.sounds(), floor.rate);
        }
        match order.code {
            0 => {
                if !deck.playing {
                    deck.touch(true);
                    deck.playing = true;
                }
            }
            1 => {
                if deck.playing {
                    deck.touch(true);
                    deck.playing = false;
                    deck.hop = None;
                }
            }
            2 => deck.place(a * rate),
            3 => deck.place(deck.head.at + a * rate),
            4 if deck.playing || deck.slips() => deck.glide.target = a,
            4 => deck.glide.snap(a),
            5 => deck.lock = a != 0.,
            6 => {
                deck.sew(c != 0.);
                deck.repeat((b > a).then_some((a * rate, b * rate)));
            }
            25 => deck.activate((b > a).then_some((a * rate, b * rate))),
            26 => deck.plan((b > a).then_some((a * rate, b * rate))),
            7 if leader.astray() => deck.align(deck.head.at, &leader.glide, a),
            7 => {
                let target = b + a * leader.song() / leader.source();
                let at = deck.head.at + wrap(target - deck.head.at / rate, c) * rate;
                deck.slide(wrap(target - deck.song() / rate, c) * rate);
                deck.align(if deck.rev.back { deck.head.at } else { at }, &leader.glide, a);
            }
            8 => {
                deck.mirror(leader);
                deck.depart(leader);
                let levels = floor.sides[other].levels();
                floor.sides[own].close(levels);
            }
            9 => deck.trim.aim(a, deck.sounds()),
            10 => deck.gain.aim(a, deck.sounds()),
            11 => {
                if deck.playing {
                    deck.touch(true);
                }
                deck.hop = None;
                deck.unload();
                deck.slip = slip::Slip::default();
                deck.tape.blend = Default::default();
                floor.sides[own].close([1.; stems::PARTS]);
                floor.glue.forget(own);
                deck.rev = reverse::Reverse::default();
                deck.chase = chase::Chase::default();
                deck.tape.reel = order.reel;
                deck.base = deck.source() / floor.rate;
            }
            13 => (deck.key, deck.formants) = ((a.clamp(-12., 12.) / 12.).exp2(), b != 0.),
            14 => {
                let now = deck.head.at / rate;
                let end = deck.tape.reel.as_ref().map_or(0., |reel| reel.frames as f64 / rate);
                let wait = if deck.playing { deck.waits(now, a, b, c, end) } else { 0. };
                if wait > 0. {
                    let lead = (ATTACK as f64 * deck.base * deck.glide.speed(deck.now as f64)).min(wait * rate).min(a * rate);
                    deck.hop = Some((wait * rate - lead, if deck.rev.back { a * rate + lead } else { a * rate - lead }));
                } else {
                    let by = landing(now, a, b);
                    deck.place(deck.head.at + if now + by < 0. { by + b } else { by } * rate);
                }
                deck.planned(wait > 0.);
            }
            15 => deck.lean(a * rate),
            16 => floor.engine = Pitch::named(a),
            17 => deck.iso.aim([a, b, c], deck.sounds()),
            18 => deck.iso.turn(a != 0., deck.sounds()),
            27..=30 => deck.arrange(order.code, a),
            48 => floor.sides[own].level(deck, b as usize, a, c != 0.),
            49 => floor.sides[own].pick(deck, a as u8, order.reel.cast_mut().cast()),
            35..=37 => deck.reverse(order.code, order.value),
            81 => deck.chase.plan(order.reel.cast()),
            82 => {}
            83 => deck.meet(leader, order.value),
            84 => deck.hop_by_map(order.value),
            _ if deck.sounds() => deck.sweep.aim(a),
            _ => deck.sweep.settle(a),
        }
        deck.steered(code);
        deck.sing(order.code, order.value);
        floor.chased(&order, own, other);
    }

    unsafe fn render(&self, index: usize, host: u64, left: &mut [f32], right: &mut [f32]) -> bool {
        let floor = &mut *self.floor.get();
        let bit = 1 << index;
        if floor.done & bit != 0 {
            floor.done = 0;
        }
        if floor.done == 0 {
            self.begin(host, left.len());
        }
        floor.done |= bit;
        let pace = floor.pace;
        let deck = &mut floor.decks[index];
        let sounding = deck.sounds();
        for (left, right) in left.chunks_mut(SLICE).zip(right.chunks_mut(SLICE)) {
            deck.run(left, right);
            floor.sides[index].play(&mut floor.bus, index, floor.rate, left, right);
            if deck.trim.now != deck.trim.target || deck.trim.now != 1. {
                for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                    let level = deck.trim.next(pace);
                    *l *= level;
                    *r *= level;
                }
            }
        }
        floor.listen(index, left, right, true);
        sounding || floor.bus.rings(index)
    }

    unsafe fn filter(&self, index: usize, left: &mut [f32], right: &mut [f32]) {
        let floor = &mut *self.floor.get();
        let deck = &mut floor.decks[index];
        deck.iso.render(left, right);
        deck.sweep.render(&[left.as_mut_ptr(), right.as_mut_ptr()], left.len());
    }

    unsafe fn strip(&self, index: usize, left: &mut [f32], right: &mut [f32]) {
        let floor = &mut *self.floor.get();
        let hold = (1.5 * floor.rate) as u32;
        let deck = &mut floor.decks[index];
        for (side, data) in [&*left, &*right].into_iter().enumerate() {
            if data.iter().any(|x| x.abs() > 1.) {
                deck.over[side] = hold;
            }
        }
        floor.listen(index, left, right, false);
        let deck = &mut floor.decks[index];
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let level = deck.gain.next(floor.pace);
            *l *= level;
            *r *= level;
        }
        floor.touch_up(index, left, right, self.tape().is_some());
        floor.glue.shape(index, floor.clock, left, right);
        let count = left.len().min(floor.sum[0].len());
        floor.summed = floor.summed.max(count);
        for (sum, side) in floor.sum.iter_mut().zip([&*left, &*right]) {
            for (sum, x) in sum.iter_mut().zip(side) {
                *sum += x;
            }
        }
        if floor.taken() {
            left.fill(0.);
            right.fill(0.);
        }
    }

    fn mark(&self, index: usize, host: u64, after: u64) -> Option<(u64, f64, f64, f64, f64)> {
        self.newest(index, host, after, |mark| [&mark.at, &mark.speed, &mark.from, &mark.to]).map(|(time, [at, speed, from, to])| (time, at, speed, from, to))
    }

    fn newest<const N: usize>(&self, index: usize, host: u64, after: u64, pick: impl Fn(&Mark) -> [&AtomicU64; N]) -> Option<(u64, [f64; N])> {
        let mut best: Option<(u64, [f64; N])> = None;
        for mark in &self.trace[index] {
            let version = mark.version.load(Acquire);
            let time = mark.host.load(Relaxed);
            let serial = mark.serial.load(Relaxed);
            let values = (time, pick(mark).map(|value| f64::from_bits(value.load(Relaxed))));
            fence(Acquire);
            if version == 0 || version % 2 == 1 || mark.version.load(Relaxed) != version {
                continue;
            }
            if serial >= after && time <= host && best.is_none_or(|held| time >= held.0) {
                best = Some(values);
            }
        }
        best
    }

    fn under(&self, index: usize, host: u64, after: u64) -> Option<f64> {
        let (time, [at, pace]) = self.newest(index, host, after, |mark| [&mark.under, &mark.pace])?;
        (!at.is_nan()).then_some(at + ((host - time) as f64 * self.ticks).min(0.1) * pace)
    }

    fn head(&self, index: usize, host: u64, after: u64) -> Option<f64> {
        let (time, at, speed, from, to) = self.mark(index, host, after)?;
        let elapsed = ((host - time) as f64 * self.ticks).min(0.1);
        let mut at = at + elapsed * speed;
        if to > from && at >= to && speed >= 0. {
            at = from + (at - from) % (to - from);
        } else if speed < 0. && to > from && at < from && at - elapsed * speed >= from {
            at = to - (from - at) % (to - from);
        }
        Some(at)
    }
}

#[no_mangle]
extern "C" fn nu_rack_warm() {
    KERNEL.get_or_init(Kernel::new);
    nu_pitch::warm();
    nu_pitch_1::warm();
}

#[no_mangle]
extern "C" fn nu_rack_new() -> *mut Rack {
    let blank = Order { deck: 0, code: 0, other: 0, value: [0.; 3], reel: null_mut() };
    let mut base = [1u32; 2];
    unsafe { mach_timebase_info(&mut base) };
    Box::into_raw(Box::new(Rack {
        ring: (0..RING).map(|_| UnsafeCell::new(blank)).collect(),
        draft: UnsafeCell::new(0),
        posted: AtomicU64::new(0),
        applied: AtomicU64::new(0),
        hops: Default::default(),
        hands: Default::default(),
        turned: Default::default(),
        glued: Default::default(),
        paces: std::array::from_fn(|_| AtomicU64::new(1f64.to_bits())),
        trace: std::array::from_fn(|_| std::array::from_fn(|_| Mark::default())),
        clip: Default::default(),
        ticks: base[0] as f64 / base[1] as f64 / 1e9,
        floor: UnsafeCell::new(Floor {
            decks: std::array::from_fn(|_| Deck::new()),
            engine: Pitch::USUAL,
            done: 0,
            clock: (LANE * TICK) as u64,
            frames: 0,
            rate: 44100.,
            pace: 1.,
            sum: [vec![0.; bus::WIDE], vec![0.; bus::WIDE]],
            summed: 0,
            marks: 0,
            bus: bus::Bus::new(),
            sides: Default::default(),
            glue: glue::Glue::new(),
        }),
        side: bus::Side::default(),
    }))
}

#[no_mangle]
unsafe extern "C" fn nu_rack_open(rack: *const Rack, rate: f64) {
    (*rack).open(rate);
}

#[no_mangle]
unsafe extern "C" fn nu_rack_send(
    rack: *const Rack, deck: u32, code: u32, other: u32, a: f64, b: f64, c: f64, reel: *const Reel,
) -> u64 {
    let rack = &*rack;
    let draft = rack.draft.get();
    if *draft - rack.applied.load(Acquire) >= RING as u64 {
        return 0;
    }
    *rack.ring[*draft as usize % RING].get() = Order { deck, code, other, value: [a, b, c], reel };
    *draft += 1;
    *draft
}

#[no_mangle]
unsafe extern "C" fn nu_rack_commit(rack: *const Rack) {
    (*rack).posted.store(*(*rack).draft.get(), Release);
}

/// # Safety
/// Call before the engine is needed and never on the audio thread. Only reads.
#[no_mangle]
unsafe extern "C" fn nu_rack_wake(rack: *const Rack, engine: f64, rehearse: bool) {
    let engine = Pitch::named(engine);
    if rehearse {
        Pitch::rehearse(engine);
    }
    let floor = (*rack).floor.get() as *const Floor;
    wake(floor.cast(), std::mem::size_of::<Floor>());
    KERNEL.get_or_init(Kernel::new).0.wake();
    for deck in &(*floor).decks {
        deck.tape.wake();
        deck.hand.wake();
        deck.pitch.wake(engine);
    }
    (*floor).bus.wake();
    (*floor).glue.wake();
}

/// # Safety
/// The reel is alive. Only reads.
#[no_mangle]
unsafe extern "C" fn nu_reel_wake(reel: *const Reel, chunk: usize) {
    let reel = &*reel;
    let from = chunk * CHUNK;
    if from < reel.frames {
        let Some(_read) = reel.ready[chunk].read() else { return };
        let count = (reel.frames - from).min(CHUNK) * 2;
        match &reel.samples {
            Samples::Short(data) => wake(data.add(from * 2).cast(), count * 2),
            Samples::Float(data) => wake(data.add(from * 2).cast(), count * 4),
        }
    }
}

#[no_mangle]
unsafe extern "C" fn nu_rack_applied(rack: *const Rack) -> u64 {
    (*rack).applied.load(Acquire)
}

#[no_mangle]
unsafe extern "C" fn nu_rack_settle(rack: *const Rack, host: u64) {
    (*rack).begin(host, 0);
}

#[no_mangle]
unsafe extern "C" fn nu_rack_render(
    rack: *const Rack, deck: u32, host: u64, frames: u32, left: *mut f32, right: *mut f32,
) -> bool {
    let host = if host == 0 { mach_absolute_time() } else { host };
    let count = frames as usize;
    (*rack).render(deck as usize, host, from_raw_parts_mut(left, count), from_raw_parts_mut(right, count))
}

#[no_mangle]
unsafe extern "C" fn nu_rack_filter(rack: *const Rack, deck: u32, frames: u32, left: *mut f32, right: *mut f32) {
    let count = frames as usize;
    (*rack).filter(deck as usize, from_raw_parts_mut(left, count), from_raw_parts_mut(right, count));
}

#[no_mangle]
unsafe extern "C" fn nu_rack_strip(rack: *const Rack, deck: u32, frames: u32, left: *mut f32, right: *mut f32) {
    let count = frames as usize;
    (*rack).strip(deck as usize, from_raw_parts_mut(left, count), from_raw_parts_mut(right, count));
}

#[no_mangle]
unsafe extern "C" fn nu_rack_clipped(rack: *const Rack, deck: u32, right: bool) -> bool {
    (*rack).clip[deck as usize][right as usize].load(Relaxed) > 0
}

#[no_mangle]
unsafe extern "C" fn nu_rack_hopping(rack: *const Rack, deck: u32) -> bool {
    (*rack).hops[deck as usize].load(Relaxed) > 0
}

#[no_mangle]
unsafe extern "C" fn nu_rack_hand(rack: *const Rack, deck: u32) -> u32 {
    (*rack).hands[deck as usize].load(Relaxed)
}

#[no_mangle]
unsafe extern "C" fn nu_rack_head(rack: *const Rack, deck: u32, host: u64, after: u64, at: *mut f64) -> bool {
    match (*rack).head(deck as usize, host, after) {
        Some(value) => {
            at.write(value);
            true
        }
        None => false,
    }
}

#[no_mangle]
extern "C" fn nu_reel_new(frames: usize, rate: f64, float: bool) -> *mut Reel {
    Box::into_raw(Box::new(Reel::new(frames, rate, float)))
}

#[no_mangle]
unsafe extern "C" fn nu_reel_release(reel: *mut Reel) {
    drop(Box::from_raw(reel));
}

#[no_mangle]
unsafe extern "C" fn nu_reel_ready(reel: *const Reel, chunk: usize) -> bool {
    (&(*reel).ready)[chunk].ready()
}

#[no_mangle]
unsafe extern "C" fn nu_reel_fill(
    reel: *const Reel, chunk: usize, left: *const f32, right: *const f32, frames: usize,
) {
    (*reel).fill(chunk, from_raw_parts(left, frames), from_raw_parts(right, frames));
}

#[no_mangle]
unsafe extern "C" fn nu_reel_evict(reel: *const Reel, chunk: usize) {
    (*reel).evict(chunk);
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 44100.;

    struct Desk {
        rack: *mut Rack,
        reels: Vec<*mut Reel>,
        host: u64,
        block: usize,
    }

    impl Desk {
        fn new(rate: f64) -> Self {
            let rack = nu_rack_new();
            unsafe { nu_rack_open(rack, rate) };
            let desk = Desk { rack, reels: vec![], host: 1, block: 512 };
            if let Ok(engine) = std::env::var("NU_PITCH") {
                desk.send(0, 16, engine.parse().unwrap(), 0.);
            }
            desk
        }

        fn load(&mut self, deck: u32, rate: f64, seconds: f64, wave: impl Fn(f64) -> f32) {
            let frames = (rate * seconds) as usize;
            let reel = nu_reel_new(frames, rate, true);
            let data: Vec<f32> = (0..frames).map(|i| wave(i as f64 / rate)).collect();
            for (chunk, part) in data.chunks(CHUNK).enumerate() {
                unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
            }
            self.reels.push(reel);
            unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
        }

        fn send(&self, deck: u32, code: u32, a: f64, b: f64) {
            unsafe { nu_rack_send(self.rack, deck, code, 0, a, b, 0., null_mut()) };
        }

        fn align(&self, deck: u32, leader: u32, grid: (f64, f64), other: (f64, f64), ratio: f64, beats: f64) {
            let slope = grid.1 * ratio / other.1;
            let offset = grid.0 - slope * other.0;
            unsafe { nu_rack_send(self.rack, deck, 7, leader, slope, offset, beats * grid.1, null_mut()) };
        }

        fn run(&mut self, frames: usize) -> Vec<Vec<f32>> {
            unsafe { nu_rack_commit(self.rack) };
            let mut out = vec![vec![]; DECKS];
            let mut done = 0;
            while done < frames {
                let count = self.block.min(frames - done);
                self.host += 1;
                for (deck, out) in out.iter_mut().enumerate() {
                    let (mut left, mut right) = (vec![0.; count], vec![0.; count]);
                    unsafe {
                        nu_rack_render(self.rack, deck as u32, self.host, count as u32, left.as_mut_ptr(), right.as_mut_ptr());
                        nu_rack_filter(self.rack, deck as u32, count as u32, left.as_mut_ptr(), right.as_mut_ptr());
                        nu_rack_strip(self.rack, deck as u32, count as u32, left.as_mut_ptr(), right.as_mut_ptr());
                    }
                    out.extend(left);
                }
                done += count;
            }
            out
        }

        fn at(&self, deck: u32) -> f64 {
            let mut at = 0.;
            assert!(unsafe { nu_rack_head(self.rack, deck, self.host, 0, &mut at) });
            at
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            unsafe {
                drop(Box::from_raw(self.rack));
                self.reels.iter().for_each(|&reel| nu_reel_release(reel));
            }
        }
    }

    fn ticks(bpm: f64, first: f64) -> impl Fn(f64) -> f32 {
        move |t| {
            let beat = 60. / bpm;
            let at = (t - first).rem_euclid(beat);
            if t < first || at > 0.02 { 0. } else { ((-at * 700.).exp() * (at * 2500. * 2. * PI).sin()) as f32 }
        }
    }

    fn hiss(seed: u64) -> impl Fn(f64) -> f32 {
        move |t| {
            let mut x = (t * RATE).round() as u64 ^ (seed << 40);
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
            ((x ^ (x >> 31)) >> 40) as f32 / (1 << 23) as f32 * 0.5 - 0.5
        }
    }

    fn lag(a: &[f32], b: &[f32], reach: i64) -> f64 {
        let score = |shift: i64| -> f64 {
            (reach..a.len() as i64 - reach).map(|i| a[i as usize] as f64 * b[(i + shift) as usize] as f64).sum()
        };
        let best = (-reach..=reach).max_by(|&x, &y| score(x).total_cmp(&score(y))).unwrap();
        let (l, c, r) = (score(best - 1), score(best), score(best + 1));
        best as f64 + 0.5 * (l - r) / (l - 2. * c + r)
    }

    #[test]
    fn faders_and_crossfader() {
        assert_eq!(fader_db(1.), 0.);
        assert!((fader_db(0.5) + 12.).abs() < 1e-9 && (fader_db(0.75) + 6.).abs() < 1e-9);
        assert!(fader_db(1e-9) < -47.9 && gain(fader_db(0.)) == 0. && gain(fader_db(1.)) == 1.);
        for x in [-1., -0.5, 0.] {
            assert_eq!((cross_gain(x, false), cross_gain(-x, true)), (1., 1.));
        }
        assert_eq!((cross_gain(1., false), cross_gain(-1., true)), (0., 0.));
        let mut last = 1.;
        for i in 1..=100 {
            let next = cross_gain(i as f64 / 100., false);
            assert!(next < last && last - next < 0.017);
            last = next;
        }
    }

    #[test]
    fn crossfader_curves_from_soft_to_sharp() {
        for curve in [0.5, f64::NAN] {
            for i in -1000..=1000 {
                let x = i as f64 / 1000.;
                for right in [false, true] {
                    assert_eq!(curve_gain(x, right, curve).to_bits(), cross_gain(x, right).to_bits());
                }
            }
        }
        for step in 0..=40 {
            let curve = step as f64 / 40.;
            let mut last = 1.;
            for i in -1000..=1000 {
                let x = i as f64 / 1000.;
                let next = curve_gain(x, false, curve);
                assert!(next <= last && (0. ..=1.).contains(&next), "{curve} {x}");
                assert_eq!(next, curve_gain(-x, true, curve));
                let (soft, own) = (curve_gain(x, false, 0.), curve_gain(x, false, 0.5));
                if curve < 0.5 {
                    assert!(next >= soft.min(own) - 1e-12 && next <= soft.max(own) + 1e-12, "{curve} {x}");
                } else if step > 20 {
                    assert!(next >= curve_gain(x, false, (step - 1) as f64 / 40.) - 0.01, "{curve} {x}");
                }
                assert!((next - curve_gain(x, false, curve + 1e-6)).abs() < 1e-3);
                last = next;
            }
            assert_eq!((curve_gain(-1., false, curve), curve_gain(1., false, curve)), (1., 0.));
        }
        let middle = curve_gain(0., false, 0.);
        assert!((middle - 0.5f64.sqrt()).abs() < 1e-12);
        for i in -100..=100 {
            let x = i as f64 / 100.;
            assert!((curve_gain(x, false, 0.).powi(2) + curve_gain(x, true, 0.).powi(2) - 1.).abs() < 1e-12);
        }
        assert_eq!((curve_gain(0.94, false, 1.), curve_gain(0.99, false, 1.)), (1., 0.));
    }

    #[test]
    fn half_and_double_are_the_same_music() {
        for (old, new, rest) in [(176., 88., 1.), (88., 176., 1.), (174.02, 87., 174.02 / 174.), (174., 173.99, 0.), (174., 130.5, 0.), (174., 43.5, 0.), (174., 174., 0.), (176., 90., 0.)] {
            assert!((doubled(old, new) - rest).abs() < 1e-12, "{old} {new}");
        }
        for bpm in 40..420 {
            let (one, two) = (bpm as f64, bpm as f64 * 2.);
            let wide = |b: f64| density(b) / b;
            if two < 420. {
                assert!((wide(one) - wide(two)).abs() < 1e-12, "{bpm}");
            }
        }
    }

    #[test]
    fn near_tempos_and_waiting_cues() {
        for (leader, follower, near_by) in [
            (174., 145., true), (174., 144., false), (145., 174., true), (144., 174., false), (174., 87., true),
            (87., 174., true), (174., 128., false), (128., 174., false), (174., 72.5, true), (174., 72., false), (120., 100., true),
        ] {
            assert_eq!(near(leader, follower), near_by, "{leader} {follower}");
        }
        assert_eq!(hold(10., 20., 0.5, 0.06, 60.), 0.);
        assert_eq!(hold(10.05, 20., 0.5, 0.06, 60.), 0.);
        assert!((hold(10.05, 20., 0.5, 0., 60.) - 0.45).abs() < 1e-9);
        assert!((hold(10.4, 20., 0.5, 0.06, 60.) - 0.1).abs() < 1e-9);
        assert!((hold(30.3, 20.2, 0.5, 0.06, 60.) - 0.4).abs() < 1e-9);
        assert_eq!(hold(59.8, 20., 0.5, 0.06, 60.), 0.);
        assert_eq!(hold(10.2, 20., 0.5, 9., 60.), 0.);
    }

    #[test]
    fn a_waiting_cue_lands_on_the_sample() {
        for (rate, block) in [(1., 512), (1., 471), (1.06, 512), (0.94, 333)] {
            for lock in [0., 1.] {
                let mut desk = Desk::new(RATE);
                desk.block = block;
                desk.load(0, RATE, 30., |t| if t < 15. { 0. } else { 0.5 * (t * 440. * 2. * PI).sin() as f32 });
                desk.send(0, 5, lock, 0.);
                desk.send(0, 4, rate, 0.);
                desk.send(0, 2, 5.2, 0.);
                desk.send(0, 0, 0., 0.);
                desk.run(block);
                let from = desk.at(0) + block as f64 / RATE * rate;
                unsafe { nu_rack_send(desk.rack, 0, 14, 0, 20., 0.5, 0.06, null_mut()) };
                let wait = hold(from, 20., 0.5, 0.06, 30.) / rate * RATE;
                let out = desk.run(block * 70).swap_remove(0);
                let first = out.iter().position(|x| x.abs() > 1e-4).unwrap() as f64;
                assert!(wait > 0. && (first - wait).abs() < if lock == 1. && rate != 1. { 2600. } else { 70. }, "{rate} {lock} {first} {wait}");
                desk.run(block);
                let there = 20. + (out.len() as f64 - wait) / RATE * rate;
                assert!((desk.at(0) - there).abs() < 1e-6, "{} {there}", desk.at(0));
                assert!(!unsafe { nu_rack_hopping(desk.rack, 0) });
            }
        }
    }

    #[test]
    fn tempo_octaves_and_grid_maths() {
        for (leader, follower, ratio) in
            [(174., 174., 1.), (174., 87., 0.5), (87., 174., 2.), (174., 128., 1.), (140., 70., 0.5), (70., 140., 2.)]
        {
            assert_eq!(octave(leader, follower), ratio);
            assert!((0.7..1.42).contains(&(leader * ratio / follower)));
        }
        assert!((snap(10.3, 0.1, 0.5, 100.) - 10.1).abs() < 1e-9);
        assert!((snap(0.05, 0.4, 0.5, 100.) - 0.4).abs() < 1e-9);
        assert!((snap(99.99, 0., 0.5, 100.) - 99.5).abs() < 1e-9);
        for (now, target) in [(10.13, 40.), (10.4, 3.02), (10.13, 10.2)] {
            let moved = now + landing(now, target, 0.5);
            assert!((moved - target).abs() <= 0.25 + 1e-9);
            assert!(wrap(moved - now, 0.5).abs() < 1e-9);
        }
    }

    #[test]
    fn unity_is_exact_and_tempo_never_gaps() {
        let mut desk = Desk::new(RATE);
        let wave = hiss(1);
        desk.load(0, RATE, 60., hiss(1));
        desk.send(0, 2, 10., 0.);
        desk.send(0, 0, 0., 0.);
        let out = desk.run(44100);
        for i in ATTACK..44100 {
            assert_eq!(out[0][i], wave(10. + i as f64 / RATE));
        }
        for lock in [0., 1.] {
            desk.send(0, 5, lock, 0.);
            for tempo in [1.02, 1.08, 0.97, 1.0005, 1.] {
                desk.send(0, 4, tempo, 0.);
                let out = desk.run(16384);
                let quiet = out[0].windows(48).map(|w| w.iter().map(|x| x * x).sum::<f32>() / 48.).fold(1., f32::min);
                assert!(quiet > 0.01, "{lock} {tempo} {quiet}");
            }
        }
    }

    #[test]
    fn varispeed_is_clean() {
        for (step, tone) in [(1.03, 997.), (0.92, 9000.), (1.5, 5000.)] {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 20., move |t| (0.5 * (t * tone * 2. * PI).sin()) as f32);
            desk.send(0, 5, 0., 0.);
            desk.send(0, 4, step, 0.);
            desk.send(0, 0, 0., 0.);
            let out = desk.run(40000);
            let w = tone * step * 2. * PI / RATE;
            let part = &out[0][8000..40000];
            let noise = fit(part, |i| w * i as f64).2 / part.len() as f64;
            let snr = 10. * (0.125 / noise).log10();
            println!("varispeed {step} {tone} Hz {snr:.1} dB");
            assert!(snr > 80.);
        }
    }

    #[test]
    fn synced_decks_align_at_the_output() {
        for (rate, file, a, b, lock) in [
            (44100., 44100., 174., 174., 1.),
            (44100., 44100., 174., 174. / 1.03, 1.),
            (44100., 44100., 174., 174. / 1.03, 0.),
            (44100., 44100., 174., 87., 1.),
            (44100., 44100., 174., 85., 1.),
            (44100., 44100., 87., 172., 1.),
            (44100., 48000., 174., 174., 1.),
            (44100., 48000., 174., 168., 1.),
            (44100., 48000., 174., 168., 0.),
            (48000., 44100., 174., 174., 1.),
            (48000., 44100., 174., 168., 1.),
            (48000., 44100., 174., 168., 0.),
        ] {
            let ratio = octave(a, b);
            let mut desk = Desk::new(rate);
            desk.load(0, RATE, 90., ticks(a.max(a * ratio), 0.1));
            desk.load(1, file, 90., ticks(b.max(b / ratio), 0.237));
            desk.send(0, 2, 5., 0.);
            desk.send(0, 0, 0., 0.);
            desk.run(33333);
            desk.send(1, 5, lock, 0.);
            desk.send(1, 4, a * ratio / b, 0.);
            desk.send(1, 2, 20., 0.);
            desk.align(1, 0, (0.237, 60. / b), (0.1, 60. / a), ratio, 4.);
            desk.send(1, 0, 0., 0.);
            let first = desk.run(rate as usize * 4);
            desk.run(rate as usize * 40);
            let last = desk.run(rate as usize * 4);
            let early = lag(&first[0][8192..], &first[1][8192..], 400);
            let late = lag(&last[0], &last[1], 400);
            println!("graph {rate}, file {file}: {a} vs {b:.2} lock {lock}: {early:.2} then {late:.2} samples");
            assert!(early.abs() < 2. && late.abs() < 2.);
        }
    }

    #[test]
    fn tempo_moves_keep_the_followers_locked() {
        for lock in [0., 1.] {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 120., ticks(174., 0.));
            desk.load(1, RATE, 120., ticks(170., 0.));
            desk.send(1, 4, 174. / 170., 0.);
            for deck in [0, 1] {
                desk.send(deck, 5, lock, 0.);
                desk.send(deck, 0, 0., 0.);
            }
            for i in 0..600 {
                let tempo = 1. + 0.06 * (i as f64 / 40.).sin();
                desk.send(0, 4, tempo, 0.);
                desk.send(1, 4, tempo * 174. / 170., 0.);
                desk.run(735);
            }
            let out = desk.run(88200);
            let error = lag(&out[0][20000..], &out[1][20000..], 400);
            let (a, b) = (desk.at(0) * 174. / 60., desk.at(1) * 170. / 60.);
            println!("sweep lock {lock}: {error:.2} samples, clocks {:.9} beats", a - b);
            assert!(error.abs() < 2. && (a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn loops_are_seamless() {
        let beat = 60. / 174.;
        let wave = hiss(3);
        let near = |x: f32, t: f64| (-1..=1).any(|d| x == wave((t * RATE).round() / RATE + d as f64 / RATE));
        let begin = 20.;
        for beats in [1., 16., 128.] {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 100., hiss(3));
            desk.send(0, 2, 20.2, 0.);
            desk.send(0, 0, 0., 0.);
            desk.run(4000);
            desk.send(0, 6, begin, begin + beats * beat);
            let start = 20.2 + 4000. / RATE;
            let count = ((beats * beat * 2.3) * RATE) as usize;
            let out = desk.run(count);
            for (i, &x) in out[0].iter().enumerate() {
                let t = begin + (start + i as f64 / RATE - begin) % (beats * beat);
                assert!(near(x, t) || t - begin < 2. / RATE || near(x, t - beats * beat), "{beats} {i}");
            }
            let at = desk.at(0) + 512f64.min((count % 512) as f64) / RATE;
            desk.send(0, 6, 0., 0.);
            let out = desk.run(9000);
            for (i, &x) in out[0].iter().enumerate() {
                assert!(near(x, at + i as f64 / RATE), "exit {beats} {i}");
            }
        }
    }

    #[test]
    fn halving_a_loop_keeps_its_phase() {
        let beat = 0.5;
        let mut desk = Desk::new(RATE);
        desk.load(0, RATE, 60., hiss(4));
        desk.send(0, 2, 10., 0.);
        desk.send(0, 6, 10., 10. + 8. * beat);
        desk.send(0, 0, 0., 0.);
        desk.run((RATE * 6.3 * beat) as usize);
        desk.send(0, 6, 10., 10. + 4. * beat);
        desk.run(1);
        assert!((desk.at(0) - 10. - 2.3 * beat).abs() < 1. / RATE);
        desk.send(0, 6, 10., 10. + 8. * beat);
        desk.run((RATE * 2. * beat) as usize);
        assert!(desk.at(0) > 10. + 4. * beat);
    }

    #[test]
    fn stretched_loops_stay_on_the_beat() {
        let mut desk = Desk::new(RATE);
        desk.load(0, RATE, 100., ticks(174., 0.));
        desk.load(1, RATE, 100., ticks(169., 0.));
        let beat = 60. / 169.;
        desk.send(1, 4, 174. / 169., 0.);
        for deck in [0, 1] {
            desk.send(deck, 0, 0., 0.);
        }
        desk.run(100_000);
        desk.send(1, 6, 4. * beat, 8. * beat);
        desk.run(300_000);
        desk.send(1, 6, 4. * beat, 5. * beat);
        let short = desk.run(200_000);
        desk.send(1, 6, 0., 0.);
        let free = desk.run(200_000);
        let errors = [lag(&short[0], &short[1], 400), lag(&free[0], &free[1], 400)];
        println!("stretched loop {:.2} and exit {:.2} samples", errors[0], errors[1]);
        assert!(errors.iter().all(|x| x.abs() < 2.));
    }

    #[test]
    fn the_leader_is_untouched_by_a_follower() {
        let play = |sync: bool| {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 60., hiss(5));
            desk.load(1, RATE, 60., hiss(6));
            desk.send(0, 4, 1.02, 0.);
            for deck in [0, 1] {
                desk.send(deck, 0, 0., 0.);
            }
            let mut out = desk.run(20000)[0].clone();
            if sync {
                desk.send(1, 4, 1.05, 0.);
                desk.align(1, 0, (0.1, 0.35), (0., 0.34), 1., 4.);
            }
            out.extend(&desk.run(40000)[0]);
            out
        };
        assert_eq!(play(false), play(true));
    }

    #[test]
    fn pitch_selection_changes_the_engine_on_all_decks_without_moving_the_clock() {
        let mut desk = Desk::new(RATE);
        for deck in 0..4 {
            desk.load(deck, RATE, 5., hiss(11));
            desk.send(deck, 4, 1.06, 0.);
            desk.send(deck, 13, 3., 1.);
            desk.send(deck, 0, 0., 0.);
        }
        let mut control = Desk::new(RATE);
        control.load(0, RATE, 5., hiss(11));
        control.send(0, 16, 2., 0.);
        desk.send(0, 16, 2., 0.);
        control.send(0, 4, 1.06, 0.);
        control.send(0, 13, 3., 1.);
        control.send(0, 0, 0., 0.);
        assert_eq!(desk.run(16_384)[0], control.run(16_384)[0]);
        for version in [1., 2., 1., 2., 1.] {
            desk.send(0, 16, version, 0.);
            let switched = desk.run(8192);
            control.run(8192);
            let floor = unsafe { &*(*desk.rack).floor.get() };
            for (deck, signal) in floor.decks.iter().zip(&switched) {
                assert_eq!(deck.pitch.engine as f64, version);
                assert!(deck.playing && deck.stretching);
                assert_eq!(signal, &switched[0]);
                assert!(signal.iter().all(|x| x.is_finite()));
                assert!(signal[..TAIL].iter().any(|x| x.abs() > 0.01));
            }
        }
        assert!((desk.at(0) - (16_384. + 5. * 8192. - 512.) * 1.06 / RATE).abs() < 1e-8);
        for version in [1., 2., 0.] {
            desk.send(0, 16, version, 0.);
            for deck in 0..4 { desk.send(deck, 2, 0., 0.); }
            control.send(0, 2, 0., 0.);
            let reference = control.run(16_384);
            let replay = desk.run(16_384);
            let delta = reference[0][TAIL..].iter().zip(&replay[0][TAIL..])
                .map(|(a, b)| (a - b).abs()).fold(0., f32::max);
            if version != 2. { assert!(delta > 0.1); } else { assert_eq!(delta, 0.); }
        }
    }

    #[test]
    fn every_switch_keeps_the_sound() {
        let music: Vec<f32> = std::env::var("NU_MUSIC").map_or(vec![], |path| {
            std::fs::read(path).unwrap().chunks(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
        });
        let noise = hiss(5);
        let wave = |t: f64| if music.is_empty() {
            if t % 3. < 0.8 { 0. } else { noise(t) + 0.5 }
        } else { music[((t * RATE).round() as usize).min(music.len() - 1)] };
        for (block, (tempo, key)) in [512, 471, 1024, 4096].into_iter().zip([(1.06, 0.), (0.97, 3.), (1.02, -2.), (1.3, 0.)]) {
            let desks: Vec<Desk> = [1., 0.].iter().map(|_| {
                let mut desk = Desk::new(RATE);
                desk.block = block;
                desk.load(0, RATE, 89., &wave);
                desk.send(0, 4, tempo, 0.);
                desk.send(0, 13, key, 1.);
                desk.send(0, 0, 0., 0.);
                desk
            }).collect();
            let [mut desk, mut plain]: [Desk; 2] = desks.try_into().ok().unwrap();
            for n in 0..120 {
                let version = [1., 3., 2., 1., 2., 3.][n % 6];
                desk.send(0, 16, version, 0.);
                let frames = if n % 10 == 9 { block } else { 12_000 + 977 * (n % 7) };
                let (out, base) = (desk.run(frames).swap_remove(0), plain.run(frames).swap_remove(0));
                assert!(out.iter().all(|x| x.is_finite()), "engine {version}, tempo {tempo}, key {key}, switch {n} is broken");
                let power = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
                for (i, (a, b)) in out.chunks_exact(4096).zip(base.chunks_exact(4096)).enumerate() {
                    let (a, b) = (power(a), power(b));
                    let (low, high) = (i.saturating_sub(1), (i + 2) * 4096);
                    let near = base[low * 4096..high.min(base.len())].chunks(4096).map(power).fold((b, b), |(low, high), x| (low.min(x), high.max(x)));
                    assert!(frames < 4096 || a > near.0 * 0.4 - 0.01 && a < near.1 * 1.8 + 0.01, "engine {version}, tempo {tempo}, key {key}, switch {n}, part {i}: {a} for {near:?}");
                }
            }
            assert!((desk.at(0) - plain.at(0)).abs() < 1e-9);
        }
    }

    #[test]
    fn switching_during_anything_stays_clean() {
        let music: Vec<f32> = std::env::var("NU_MUSIC").map_or(vec![], |path| {
            std::fs::read(path).unwrap().chunks(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
        });
        let noise = hiss(5);
        let mut state = std::env::var("NU_SEED").map_or(7u64, |seed| seed.parse().unwrap());
        let mut pick = move |n: u64| { state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (state >> 33) % n };
        let rounds = std::env::var("NU_ROUNDS").map_or(24, |n| n.parse().unwrap());
        for round in 0..rounds {
            let out_rate = [44100., 48000.][pick(2) as usize];
            let mut desk = Desk::new(out_rate);
            desk.block = [512, 471, 1024, 256][pick(4) as usize];
            let kind = pick(4);
            for deck in 0..2 {
                let rate = [44100., 48000.][pick(2) as usize];
                let frames = (rate * 30.) as usize;
                let float = pick(2) == 0;
                let reel = nu_reel_new(frames, rate, float);
                let start = pick(50) as usize * 44100;
                let sound = |i: usize| match kind {
                    0 => if (i / 40000) % 3 == 0 { 0. } else { noise(i as f64 / RATE) + 0.5 },
                    1 if !music.is_empty() => music[(start + i).min(music.len() - 1)] * 1.4,
                    2 => if i % 22050 < 90 { 1. } else { 0. },
                    _ => 0.9 * (i as f64 * 0.01).sin() as f32,
                };
                let left: Vec<f32> = (0..frames).map(sound).collect();
                let right: Vec<f32> = if pick(3) == 0 { vec![0.; frames] } else { left.iter().map(|x| -x * 0.7).collect() };
                for (chunk, (l, r)) in left.chunks(CHUNK).zip(right.chunks(CHUNK)).enumerate() {
                    if pick(12) > 0 { unsafe { nu_reel_fill(reel, chunk, l.as_ptr(), r.as_ptr(), l.len()) } }
                }
                desk.reels.push(reel);
                unsafe { nu_rack_send(desk.rack, deck, 11, 0, 0., 0., 0., reel) };
                desk.send(deck, 2, pick(20) as f64, 0.);
                desk.send(deck, 0, 0., 0.);
            }
            for step in 0..160 {
                let deck = pick(2) as u32;
                match pick(9) {
                    0 => { desk.send(deck, 4, 0.5 + pick(1500) as f64 / 1000., 0.); }
                    1 => { desk.send(deck, 4, 1., 0.); }
                    2 => { desk.send(deck, 13, pick(25) as f64 - 12., pick(2) as f64); }
                    3 => { desk.send(deck, 5, pick(2) as f64, 0.); }
                    4 => { let a = pick(25) as f64; desk.send(deck, 6, a, a + pick(5) as f64 * 0.37); }
                    5 => { desk.send(deck, 2, pick(29) as f64 + 0.123, 0.); }
                    6 => { desk.align(deck, 1 - deck, (0.1, 0.35), (0., 0.34), 1., 4.); }
                    7 => { unsafe { nu_rack_send(desk.rack, deck, 14, 0, pick(29) as f64, 0.35, 0.06, null_mut()) }; }
                    _ => { desk.send(deck, 1, 0., 0.); desk.run(700); desk.send(deck, 0, 0., 0.); }
                }
                desk.send(0, 16, 1. + pick(3) as f64, 0.);
                let frames = [64, 512, 1500, 9000][pick(4) as usize];
                for (deck, out) in desk.run(frames).iter().enumerate() {
                    let worst = out.iter().fold(0f32, |a, x| if x.is_finite() { a.max(x.abs()) } else { f32::INFINITY });
                    assert!(worst < 12., "round {round}, step {step}, deck {deck}, sound {kind}: {worst}");
                }
            }
        }
    }

    #[test]
    fn switching_never_leaves_a_deck_silent() {
        let mut state = std::env::var("NU_SEED").map_or(3u64, |seed| seed.parse().unwrap());
        let mut pick = move |n: u64| { state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (state >> 33) % n };
        let rounds = std::env::var("NU_ROUNDS").map_or(12, |n| n.parse().unwrap());
        let mut worst = 0;
        for round in 0..rounds {
            let rates = ([44100., 48000.][pick(2) as usize], [44100., 48000.][pick(2) as usize]);
            let block = [512, 471, 1024, 256][pick(4) as usize];
            let mut desks: Vec<Desk> = (0..2).map(|_| {
                let mut desk = Desk::new(rates.0);
                desk.block = block;
                for deck in 0..2 {
                    desk.load(deck, rates.1, 60., |t| hiss(9 + deck as u64)(t) + 0.5);
                    desk.send(deck, 2, 10., 0.);
                    desk.send(deck, 0, 0., 0.);
                }
                desk
            }).collect();
            let mut said = vec![];
            for step in 0..120 {
                let deck = pick(2) as u32;
                let order = match pick(10) {
                    0 | 1 => (4, 0.9 + pick(200) as f64 / 1000., 0.),
                    2 | 3 => (4, 1., 0.),
                    4 => (13, pick(25) as f64 - 12., pick(2) as f64),
                    5 => (13, 0., 0.),
                    6 => (5, pick(2) as f64, 0.),
                    7 => { let a = 5. + pick(30) as f64; (6, a, a + pick(4) as f64 * 1.37) }
                    8 => (2, 3. + pick(35) as f64, 0.),
                    _ => (15, (pick(9) as f64 - 4.) / 100., 0.),
                };
                let engine = 1. + pick(3) as f64;
                let frames = [512, 1500, 9000, 30000][pick(4) as usize];
                said.push((step, deck, order, engine, frames));
                for desk in &desks { desk.send(deck, order.0, order.1, order.2); }
                desks[0].send(0, 16, engine, 0.);
                let [one, two] = [0, 1].map(|i| desks[i].run(frames));
                for deck in 0..2 {
                    assert!((desks[0].at(deck) - desks[1].at(deck)).abs() < 1e-6, "place");
                    let power = |x: &[f32]| (x.iter().map(|x| x * x).sum::<f32>() / x.len() as f32).sqrt();
                    let (a, b) = (power(&one[deck as usize][frames / 2..]), power(&two[deck as usize][frames / 2..]));
                    if b > 0.05 && a < b * 0.4 {
                        worst += 1;
                        println!("round {round} rates {rates:?} deck {deck}: {a:.4} for {b:.4} after {:?}", &said[said.len().saturating_sub(4)..]);
                    }
                }
                if desks[0].at(0) > 45. || desks[0].at(1) > 45. { for desk in &desks { for deck in 0..2 { desk.send(deck, 6, 0., 0.); desk.send(deck, 2, 10., 0.); } } }
            }
        }
        assert!(worst <= 2, "{worst}");
    }

    #[test]
    fn waking_the_memory_changes_nothing() {
        let play = |woken: bool| {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 20., hiss(3));
            desk.send(0, 4, 1.04, 0.);
            desk.send(0, 13, 2., 1.);
            desk.send(0, 0, 0., 0.);
            let mut out = vec![];
            for engine in [2., 1., 3., 2.] {
                if woken {
                    unsafe {
                        nu_rack_wake(desk.rack, engine, true);
                        for chunk in 0..40 { nu_reel_wake(desk.reels[0], chunk); }
                    }
                }
                desk.send(0, 16, engine, 0.);
                out.extend(desk.run(9000).swap_remove(0));
            }
            out
        };
        assert_eq!(play(false), play(true));
    }

    #[test]
    #[ignore]
    fn cost_of_waking() {
        let mut desk = Desk::new(RATE);
        desk.load(0, RATE, 60., hiss(3));
        let time = |body: &dyn Fn()| { let t = std::time::Instant::now(); body(); t.elapsed().as_secs_f64() * 1e3 };
        for engine in [1., 2.] {
            for rehearse in [true, false, false] {
                println!("engine {engine}, rehearse {rehearse}: {:.3} ms", time(&|| unsafe { nu_rack_wake(desk.rack, engine, rehearse) }));
            }
        }
        println!("one chunk: {:.4} ms", time(&|| unsafe { nu_reel_wake(desk.reels[0], 3) }));
    }

    #[test]
    fn a_double_is_the_same_signal() {
        let cases = [(1., 1., 0.), (0., 1.03, 0.), (1., 1.03, 0.), (1., 1., 3.), (0., 0.97, -4.5)];
        for (version, (lock, tempo, key)) in [1., 2.].into_iter().flat_map(|v| cases.map(|case| (v, case))) {
            let mut desk = Desk::new(RATE);
            desk.send(0, 16, version, 0.);
            for deck in [0, 1] {
                desk.load(deck, RATE, 60., hiss(7));
            }
            desk.send(0, 13, key, 1.);
            desk.send(0, 5, lock, 0.);
            desk.send(0, 4, tempo, 0.);
            desk.send(0, 0, 0., 0.);
            desk.run(12345);
            desk.send(1, 8, 0., 0.);
            desk.send(1, 0, 0., 0.);
            desk.run(20000);
            for deck in [0, 1] {
                desk.send(deck, 4, tempo * 1.01, 0.);
            }
            let out = desk.run(40000);
            assert_eq!(out[0], out[1]);
        }
    }

    #[test]
    fn a_double_of_a_deck_that_just_jumped_is_the_same_signal() {
        for jump in [true, false] {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 20., hiss(4));
            desk.load(1, RATE, 20., hiss(4));
            desk.send(0, 4, 1.04, 0.);
            desk.send(0, 2, 6., 0.);
            desk.send(0, 0, 0., 0.);
            desk.run(30_000);
            if jump {
                desk.send(0, 2, 1., 0.);
            } else {
                desk.send(0, 6, 6., 6.5);
            }
            unsafe { nu_rack_send(desk.rack, 1, 8, 0, 0., 0., 0., null_mut()) };
            desk.send(1, 0, 0., 0.);
            let out = desk.run(60_000);
            let off = (2 * TAIL..60_000).map(|i| (out[0][i] - out[1][i]).abs()).fold(0., f32::max);
            assert_eq!(off, 0., "after a jump {jump}");
        }
    }

    #[test]
    fn hits_survive_a_fast_deck_in_a_low_key() {
        let cases = [(1.5, -12.), (2., -12.), (1.3, -9.), (0.5, 12.)];
        for (version, (tempo, key)) in [1., 2.].into_iter().flat_map(|v| cases.map(|case| (v, case))) {
            let mut desk = Desk::new(RATE);
            desk.send(0, 16, version, 0.);
            desk.load(0, RATE, 12., |t| if t > 0. && (t * RATE).round() as u64 % 22050 == 4096 { 0.8 } else { 0. });
            desk.send(0, 4, tempo, 0.);
            desk.send(0, 13, key, 0.);
            desk.send(0, 0, 0., 0.);
            let out = desk.run(150_000);
            let hits = (0..(150_000. * tempo / 22050.) as usize - 1).map(|i| ((i * 22050 + 4096) as f64 / tempo) as usize);
            for hit in hits {
                let part = &out[0][hit.saturating_sub(400)..hit + 400];
                let peak = part.iter().fold(0f32, |a, x| a.max(x.abs()));
                assert!(peak > 0.05, "engine {version}, tempo {tempo}, key {key}: {peak} at {hit}");
            }
        }
    }

    #[test]
    fn the_block_size_does_not_change_the_stretch() {
        for (tempo, key, natural) in [(1.06, 0., 0.), (1.5, -5., 0.), (0.7, 7., 1.)] {
            let outs = [512, 64, 441, 4096].map(|block| {
                let mut desk = Desk::new(RATE);
                desk.block = block;
                desk.load(0, RATE, 20., hiss(6));
                desk.send(0, 16, 2., 0.);
                desk.send(0, 2, 5., 0.);
                desk.send(0, 4, tempo, 0.);
                desk.send(0, 13, key, natural);
                desk.send(0, 0, 0., 0.);
                desk.run(40_000).swap_remove(0)
            });
            let power = outs[0].iter().map(|x| x * x).sum::<f32>();
            assert!(power > 1.);
            for (i, out) in outs.iter().enumerate() {
                let off = out.iter().zip(&outs[0]).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
                assert_eq!(off, 0., "tempo {tempo}, key {key}, block {i}");
            }
        }
    }

    #[test]
    fn audio_that_arrives_late_fades_in_on_the_beat() {
        let tone = |t: f64| (0.5 * (t * 440. * 2. * PI).sin()) as f32;
        let beat = ticks(174., 0.);
        for (tempo, pure) in [(1., true), (1.03, true), (1., false), (1.03, false)] {
            let wave = |t: f64| if pure { tone(t) } else { beat(t) };
            let mut desk = Desk::new(RATE);
            for deck in [0, 1] {
                desk.load(deck, RATE, 60., wave);
                desk.send(deck, 4, tempo, 0.);
                desk.send(deck, 0, 0., 0.);
            }
            let chunks = 4..60 * 44100 / CHUNK;
            for chunk in chunks.clone() {
                unsafe { nu_reel_evict(desk.reels[1], chunk) };
            }
            let first = desk.run(4 * CHUNK).swap_remove(1);
            for deck in [0, 1] {
                desk.send(deck, 2, 30., 0.);
            }
            let silent = desk.run(20000).swap_remove(1);
            for chunk in chunks {
                let data: Vec<f32> = (0..CHUNK).map(|i| wave((chunk * CHUNK + i) as f64 / RATE)).collect();
                unsafe { nu_reel_fill(desk.reels[1], chunk, data.as_ptr(), data.as_ptr(), CHUNK) };
            }
            let out = desk.run(60000);
            assert!(silent[300..].iter().all(|&x| x == 0.));
            if pure {
                let most = |x: &[f32]| x.windows(2).map(|x| (x[1] - x[0]).abs()).fold(0., f32::max);
                assert!([&first, &silent, &out[1]].iter().all(|x| most(x) < 0.04));
            } else {
                assert!(lag(&out[0][9000..], &out[1][9000..], 30).abs() < 0.5);
            }
        }
    }

    #[test]
    fn the_filter_leaves_the_center_alone_and_never_clicks() {
        let play = |knobs: &[f64]| {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 60., |t| (0.4 * (t * 100. * 2. * PI).sin()) as f32);
            desk.send(0, 4, 1.02, 0.);
            desk.send(0, 0, 0., 0.);
            let mut out = vec![];
            for (i, &knob) in knobs.iter().enumerate() {
                desk.send(0, 12, knob, 0.);
                desk.send(0, 4, 1.02 + (i % 3) as f64 * 0.01, 0.);
                desk.send(0, 6, 0., [0., 2.][i / 4 % 2]);
                out.extend(desk.run(9000).swap_remove(0));
            }
            out
        };
        let plain = play(&[0.; 12]);
        let turned = play(&[-0.9, 0.9, 0., -0.3, 1., -1., 0.4, 0., 0.2, 0., 0., 0.]);
        assert_eq!(plain[99000..], turned[99000..]);
        assert_ne!(plain[..9000], turned[..9000]);
        let bend = |x: &[f32]| x.windows(3).map(|x| (x[0] - 2. * x[1] + x[2]).abs()).fold(0., f32::max);
        assert!(bend(&turned[300..]) < 1.5e-3, "{}", bend(&turned[300..]));
    }

    #[test]
    fn overs_show_and_gain_moves_smoothly() {
        let mut desk = Desk::new(RATE);
        for deck in [0, 1] {
            desk.load(deck, RATE, 60., |t| (0.8 * (t * 200. * 2. * PI).sin()) as f32);
            desk.send(deck, 0, 0., 0.);
        }
        let clipped = |desk: &Desk| [0, 1].map(|deck| unsafe { nu_rack_clipped(desk.rack, deck, false) });
        for gain in [0.3, 0.3] {
            desk.send(0, 10, gain, 0.);
            desk.send(1, 10, gain, 0.);
            desk.run(90000);
        }
        assert_eq!(clipped(&desk), [false, false]);
        desk.send(0, 9, 1.5, 0.);
        desk.run(2000);
        assert_eq!(clipped(&desk), [true, false]);
        desk.send(0, 9, 1., 0.);
        desk.run(90000);
        assert_eq!(clipped(&desk), [false, false]);
        desk.send(0, 10, 1.1, 0.);
        let out = desk.run(2000);
        assert!(out[0].windows(2).all(|w| (w[1] - w[0]).abs() < 0.03));
        desk.run(2000);
        assert_eq!(clipped(&desk), [true, true]);
    }

    #[test]
    fn a_new_output_rate_keeps_every_position() {
        let mut desk = Desk::new(RATE);
        desk.load(0, RATE, 90., ticks(174., 0.));
        desk.load(1, RATE, 90., ticks(168., 0.));
        desk.send(1, 4, 174. / 168., 0.);
        for deck in [0, 1] {
            desk.send(deck, 0, 0., 0.);
        }
        desk.run(100_000);
        unsafe { nu_rack_open(desk.rack, 48000.) };
        let out = desk.run(300_000);
        let error = lag(&out[0][9000..], &out[1][9000..], 400);
        println!("after a device change {error:.2} samples");
        assert!(error.abs() < 2.);
        assert!((desk.at(0) - (100_000. / RATE + (300_000. - 480.) / 48000.)).abs() < 0.001);
    }

    type Shape = (&'static str, fn(f64) -> f64);

    const SHAPES: [Shape; 8] = [
        ("fixed 0 %", |_| 1.),
        ("fixed +3 %", |_| 1.03),
        ("fixed +8 %", |_| 1.08),
        ("slow sweep", |t| 1. + 0.08 * (t * 2. * PI / 8.).sin()),
        ("flick 0 to 8 %", |t| 1. + 0.08 * ((t % 1. - 0.4) * 10.).clamp(0., 1.) * ((1. - t % 1.) * 10.).clamp(0., 1.)),
        ("jog", |t| 1. + 0.16 * hiss(9)((t * 20.).floor() / RATE) as f64),
        ("through 0 %", |t| 1. + 0.001 * ((t * 20.).floor() % 21. - 10.)),
        ("jumps", |t| if t % 1. < 0.5 { 1.06 } else { 0.97 }),
    ];

    fn slide(desk: &mut Desk, shape: fn(f64) -> f64, ratio: f64, seconds: f64) -> (Vec<Vec<f32>>, Vec<f64>) {
        let (mut out, mut path) = (vec![vec![]; DECKS], vec![]);
        let mut at = 0.;
        for i in 0..(seconds * 60.) as usize {
            for deck in [0, 1] {
                desk.send(deck, 4, shape(i as f64 / 60.) * [1., ratio][deck as usize], 0.);
            }
            for (all, part) in out.iter_mut().zip(desk.run(735)) {
                all.extend(part);
            }
            let floor = unsafe { &*(*desk.rack).floor.get() };
            let deck = &floor.decks[0];
            for time in deck.now - 735..deck.now {
                path.push(at);
                at += deck.glide.sum((time + 1) as f64) - deck.glide.sum(time as f64);
            }
        }
        (out, path)
    }

    fn fit(part: &[f32], phase: impl Fn(usize) -> f64) -> (f64, f64, f64) {
        let mut m = [0f64; 5];
        for (i, &x) in part.iter().enumerate() {
            let (s, c) = phase(i).sin_cos();
            for (m, add) in m.iter_mut().zip([s * s, c * c, s * c, x as f64 * s, x as f64 * c]) {
                *m += add;
            }
        }
        let [ss, cc, sc, xs, xc] = m;
        let scale = ss * cc - sc * sc;
        let (s, c) = ((xs * cc - xc * sc) / scale, (xc * ss - xs * sc) / scale);
        let rest = part.iter().enumerate().map(|(i, &x)| (x as f64 - s * phase(i).sin() - c * phase(i).cos()).powi(2)).sum();
        (s, c, rest)
    }

    fn click(t: f64) -> f32 {
        let at = (t * RATE).round() % 5512.5;
        if at < 300. { ((-at / 20.).exp() * (at * 0.35).sin() * 0.9) as f32 } else { 0. }
    }

    fn decibels(x: f64) -> f64 {
        10. * x.max(1e-20).log10()
    }

    #[test]
    fn live_tempo_is_clean() {
        let mut state = [0f64; 3];
        let pink: Vec<f32> = (0..(RATE * 40.) as usize)
            .map(|i| {
                let white = hiss(21)(i as f64 / RATE) as f64;
                for (part, (keep, add)) in state.iter_mut().zip([(0.99765, 0.099), (0.963, 0.2965), (0.57, 1.0526)]) {
                    *part = *part * keep + white * add;
                }
                ((state.iter().sum::<f64>() + white * 0.1848) * 0.15) as f32
            })
            .collect();
        let mean = |x: &[f32]| x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / x.len() as f64;
        for lock in [1., 0.] {
            for looped in [false, true] {
                let mut steady = 0.;
                for (name, shape) in SHAPES {
                    let play = |wave: &dyn Fn(f64) -> f32| {
                        let mut desk = Desk::new(RATE);
                        desk.load(0, RATE, 24., wave);
                        desk.send(0, 5, lock, 0.);
                        desk.send(0, 4, shape(0.), 0.);
                        if looped {
                            desk.send(0, 6, 0., 2.);
                        }
                        desk.send(0, 0, 0., 0.);
                        slide(&mut desk, shape, 1., 10.)
                    };
                    let w = 2000. * PI;
                    let (out, path) = play(&|t| (0.5 * (t * w).sin()) as f32);
                    let tone = &out[0][8192..];
                    let (mut worst, mut total, mut low, mut high) = (0f64, 0., f64::MAX, 0f64);
                    for (n, part) in tone.chunks_exact(441).enumerate() {
                        let phase = |i: usize| w / RATE * if lock == 1. { i as f64 } else { path[8192 + n * 441 + i] };
                        let (s, c, rest) = fit(part, phase);
                        let level = (s * s + c * c) / 0.25;
                        (low, high) = (low.min(level), high.max(level));
                        worst = worst.max(rest / 441. / 0.125);
                        total += rest / 441. / 0.125 / (tone.len() / 441) as f64;
                    }
                    let step = tone.windows(2).map(|x| (x[1] - x[0]).abs() as f64).fold(0., f64::max);
                    let most = path[8192..].windows(2).map(|x| x[1] - x[0]).fold(0., f64::max);
                    let step = step / (w / RATE * if lock == 1. { 1. } else { most } / 2.).sin();
                    let (out, path) = play(&click);
                    let mut energies = vec![];
                    let mut lost = 0;
                    for i in 9000..out[0].len() - 2000 {
                        let beat = |at: f64| (at % (2. * RATE) / 5512.5).floor();
                        if beat(path[i]) != beat(path[i - 1]) {
                            let near = mean(&out[0][i - 20..i + 400]) * 420.;
                            lost += (near / (mean(&out[0][i - 1500..i + 2000]) * 3500.) < 0.98) as usize;
                            energies.push(decibels(near * if lock == 1. { 1. } else { path[i] - path[i - 1] }));
                        }
                    }
                    energies.sort_by(f64::total_cmp);
                    let spread = energies[energies.len() - 1] - energies[0];
                    let noise = decibels(mean(&play(&|t| pink[(t * RATE).round() as usize]).0[0][8192..]));
                    if name == "fixed 0 %" {
                        steady = noise;
                    }
                    println!(
                        "lock {lock} loop {looped:5} {name:15} tone {:6.1} dB (worst 10 ms {:6.1}), level {:+.3}..{:+.3}, step x{step:.3} | clicks {} blurred {lost} spread {spread:.2} dB | pink {:+.2} dB",
                        decibels(total), decibels(worst), decibels(low), decibels(high), energies.len(), noise - steady
                    );
                    assert!(decibels(worst) < -55. && decibels(low) > -0.1 && decibels(high) < 0.1 && step < 1.01, "{name}");
                    assert!(lost == 0 && spread < 1., "{name}");
                    assert!((noise - steady).abs() < 2., "{name}");
                }
            }
        }
    }

    #[test]
    fn followers_hold_the_beat_while_the_leader_slides() {
        for lock in [1., 0.] {
            for looped in [false, true] {
                for (name, shape) in SHAPES {
                    let ratio = 174. / 168.;
                    let mut desk = Desk::new(RATE);
                    desk.load(0, RATE, 60., ticks(174., 0.));
                    desk.load(1, RATE, 60., ticks(168., 0.));
                    for (deck, tempo) in [(0, 1.), (1, ratio)] {
                        desk.send(deck, 5, lock, 0.);
                        desk.send(deck, 4, shape(0.) * tempo, 0.);
                        desk.send(deck, 0, 0., 0.);
                    }
                    if looped {
                        desk.send(1, 6, 0., 4. * 60. / 168.);
                    }
                    let (out, _) = slide(&mut desk, shape, ratio, 9.);
                    let errors: Vec<f64> =
                        out[0].chunks_exact(44100).zip(out[1].chunks_exact(44100)).skip(1).map(|(a, b)| lag(a, b, 60)).collect();
                    let worst = errors.iter().fold(0f64, |most, x| most.max(x.abs()));
                    println!("lock {lock} loop {looped:5} {name:15} follower within {worst:.2} samples");
                    assert!(worst < 4., "{name}");
                }
            }
        }
    }

    #[test]
    fn switching_master_tempo_is_smooth() {
        for tempo in [1.03, 0.94, 1.] {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 60., |t| (0.5 * (t * 2000. * PI).sin()) as f32);
            desk.send(0, 4, tempo, 0.);
            desk.send(0, 0, 0., 0.);
            desk.run(20000);
            let mut out = vec![];
            for i in 0..8 {
                desk.send(0, 5, (i % 2) as f64, 0.);
                out.extend(desk.run(if i < 4 { 70000 } else { 3000 }).swap_remove(0));
            }
            let level: Vec<f64> = out
                .chunks_exact(441)
                .map(|part| (0..60).map(|i| 0.93 + i as f64 * 0.0025).map(|f| {
                    let (s, c, _) = fit(part, |i| 2000. * PI * f / RATE * i as f64);
                    (s * s + c * c) / 0.25
                }).fold(0., f64::max))
                .collect();
            let low = decibels(level.iter().copied().fold(f64::MAX, f64::min));
            let high = decibels(level.iter().copied().fold(0., f64::max));
            let bend = |x: &[f32]| x.windows(3).map(|x| (x[0] - 2. * x[1] + x[2]).abs() as f64).fold(0., f64::max);
            let pure = 0.5 * (2000. * PI * tempo.max(1.) / RATE).powi(2);
            println!("master tempo on and off at {tempo}: level {low:+.2}..{high:+.2} dB, sharpest bend x{:.3}", bend(&out) / pure);
            assert!(low > -0.3 && high < 0.3 && bend(&out) < pure * 1.02);
            desk.run(512);
            let at = desk.at(0);
            desk.run(512 * 86);
            assert!((desk.at(0) - at - tempo * 512. * 86. / RATE).abs() < 1e-6);
        }
    }

    #[test]
    fn key_shift_moves_only_the_pitch() {
        for lock in [1., 0.] {
            for tempo in [1., 1.06, 0.9] {
                for key in [-12., -6., -3.37, -1., 0.05, 1., 2.5, 7., 12.] {
                    let mut desk = Desk::new(RATE);
                    desk.load(0, RATE, 30., |t| (0.5 * (t * 2000. * PI).sin()) as f32);
                    desk.send(0, 5, lock, 0.);
                    desk.send(0, 4, tempo, 0.);
                    desk.send(0, 13, key, 0.);
                    desk.send(0, 0, 0., 0.);
                    let out = desk.run(66150);
                    let w = 2000. * PI / RATE * (key / 12f64).exp2() * if lock == 1. { 1. } else { tempo };
                    let part = &out[0][22050..];
                    let (s, c, rest) = fit(part, |i| w * i as f64);
                    let (level, noise) = (decibels((s * s + c * c) / 0.25), decibels(rest / part.len() as f64 / 0.125));
                    assert!(level.abs() < 0.02 && noise < -60., "lock {lock} tempo {tempo} key {key}: {level:.3} dB, rest {noise:.1} dB");
                    assert!((desk.at(0) - tempo * (66150. - 102.) / RATE).abs() < 1e-3);
                }
            }
        }
    }

    #[test]
    fn key_shift_returns_to_the_exact_file() {
        for engine in [1., 2.] {
            let mut desk = Desk::new(RATE);
            desk.send(0, 16, engine, 0.);
            let wave = hiss(1);
            desk.load(0, RATE, 60., hiss(1));
            desk.send(0, 13, 0., 1.);
            desk.send(0, 2, 10., 0.);
            desk.send(0, 0, 0., 0.);
            let out = desk.run(44100);
            assert!((ATTACK..44100).all(|i| out[0][i] == wave(10. + i as f64 / RATE)));
            desk.send(0, 13, 4.2, 1.);
            let out = desk.run(44100);
            assert!((22050..44100).any(|i| (out[0][i] - wave(11. + i as f64 / RATE)).abs() > 0.1));
            desk.send(0, 13, 0., 1.);
            let exact = (12..58).find(|&second| {
                let out = desk.run(44100);
                (0..44100).all(|i| out[0][i] == wave(second as f64 + i as f64 / RATE))
            });
            println!("engine {engine}: exact again {:?} s after the key is back at 0", exact.map(|second| second - 12));
            assert!(exact.is_some());
        }
    }

    #[test]
    fn a_shifted_deck_waits_before_unread_sound() {
        let edge = 4. * CHUNK as f64 / RATE;
        let mut furthest = 0f64;
        for (lock, tempo) in [(1., 1.), (1., 1.5), (0., 1.5)] {
            for (key, then) in [(-12., -12.), (5., 5.), (12., 12.), (12., 0.), (0., 12.), (12., -12.)] {
                for away in if key == then { 40000..40001 } else { 6000..30000 }.step_by(6000) {
                    let mut desks = [Desk::new(RATE), Desk::new(RATE)];
                    for desk in &mut desks {
                        desk.load(0, RATE, 9., hiss(1));
                        desk.send(0, 5, lock, 0.);
                        desk.send(0, 4, tempo, 0.);
                        desk.send(0, 13, key, 1.);
                        desk.send(0, 2, edge - 1.4, 0.);
                        desk.send(0, 0, 0., 0.);
                    }
                    unsafe { nu_reel_evict(desks[1].reels[0], 4) };
                    let waited = (0..400).find_map(|_| {
                        let left = edge - if desks[1].host == 1 { edge - 1.4 } else { desks[1].at(0) };
                        if left * RATE < away as f64 {
                            desks.iter().for_each(|desk| desk.send(0, 13, then, 1.));
                        }
                        let [full, short] = [0, 1].map(|i| desks[i].run(512).swap_remove(0));
                        if unsafe { (*(*desks[1].rack).floor.get()).decks[0].waiting } {
                            return Some(left);
                        }
                        assert!(full == short, "lock {lock} tempo {tempo} key {key} to {then}: unread sound {left} s before the edge");
                        None
                    });
                    furthest = furthest.max(waited.unwrap());
                }
            }
        }
        println!("a deck waits at most {furthest:.3} s before unread sound");
        assert!(furthest < 0.5);
    }

    #[test]
    fn live_key_changes_are_clean() {
        for (lock, tempo) in [(1., 1.), (1., 1.05), (0., 1.05)] {
            for formants in [0., 1.] {
                let mut desk = Desk::new(RATE);
                desk.load(0, RATE, 60., |t| (0.4 * (t * 2000. * PI).sin()) as f32);
                desk.send(0, 5, lock, 0.);
                desk.send(0, 4, tempo, 0.);
                desk.send(0, 0, 0., 0.);
                desk.run(20000);
                let mut out = vec![];
                for i in 0..400 {
                    let key = if i < 200 { (i as f64 / 60.).sin() * 5. } else { [0., 3., -2., 5., 0., -5.][i / 9 % 6] };
                    desk.send(0, 13, key, formants);
                    out.extend(desk.run(735).swap_remove(0));
                }
                let level = |x: &[f32]| {
                    let level = x.chunks_exact(882).map(|x| decibels(x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / 882. / 0.08));
                    level.fold([0f64; 2], |[low, high], x| [low.min(x), high.max(x)])
                };
                let (sweep, steps) = (level(&out[..200 * 735]), level(&out[200 * 735..]));
                let bend = |x: &[f32]| x.windows(3).map(|x| (x[0] - 2. * x[1] + x[2]).abs() as f64).fold(0., f64::max);
                let pure = 0.4 * (2000. * PI * (5. / 12f64).exp2() * tempo / RATE).powi(2);
                println!("live key, lock {lock} tempo {tempo} formants {formants}: level {sweep:+.2?} dB turning, {steps:+.2?} dB in steps, sharpest bend x{:.2}", bend(&out) / pure);
                let room = 1. + 3. * formants;
                assert!(sweep[0] > -0.8 * room && sweep[1] < 0.8 && steps[0] > -2. * room && steps[1] < 0.6 * room && bend(&out) < pure * 1.05);
            }
        }
    }

    #[test]
    fn different_keys_stay_on_the_same_beat() {
        let shape = |x: &[f32]| -> Vec<f32> { x.windows(65).map(|x| x.iter().map(|x| x * x).sum::<f32>()).collect() };
        for lock in [1., 0.] {
            for (a, b) in [(3., 0.), (-5., 4.), (0., 1.), (6., -6.)] {
                let mut desk = Desk::new(RATE);
                desk.load(0, RATE, 90., ticks(174., 0.));
                desk.load(1, RATE, 90., ticks(170., 0.));
                desk.send(1, 4, 174. / 170., 0.);
                for (deck, key) in [(0, a), (1, b)] {
                    desk.send(deck, 5, lock, 0.);
                    desk.send(deck, 13, key, 1.);
                    desk.send(deck, 0, 0., 0.);
                }
                let mut errors = vec![];
                desk.run(100_000);
                desk.send(1, 6, 60. / 170. * 8., 60. / 170. * 12.);
                for step in 0..4 {
                    if step == 2 {
                        desk.send(0, 3, 60. / 174. * 16., 0.);
                        desk.send(1, 6, 0., 0.);
                    }
                    let out = desk.run(120_000);
                    errors.push(lag(&shape(&out[0][9000..]), &shape(&out[1][9000..]), 200));
                }
                println!("keys {a} and {b}, lock {lock}: beats {errors:.1?} samples apart");
                assert!(errors.iter().all(|x| x.abs() < 40.));
            }
        }
    }

    #[test]
    fn formants_stay_in_place() {
        let throat = |f: f64| {
            [(600., 130.), (1500., 180.), (2700., 220.)].iter().map(|&(c, w)| c * c / ((c * c - f * f).powi(2) + (w * f) * (w * f)).sqrt()).product::<f64>()
                / (1. + (f / 300.).powi(2)).sqrt()
        };
        for base in [130., 240.] {
            for key in [-5f64, -3., 3., 5.] {
                let errors = [0., 1.].map(|formants| {
                    let mut desk = Desk::new(RATE);
                    desk.load(0, RATE, 8., |t| {
                        (1..=(8000. / base) as usize).map(|k| 0.02 * throat(base * k as f64) * (2. * PI * base * k as f64 * t).sin()).sum::<f64>() as f32
                    });
                    desk.send(0, 13, key, formants);
                    desk.send(0, 0, 0., 0.);
                    let out = desk.run(88200);
                    let errors: Vec<f64> = (1..=(4000. / base) as usize)
                        .map(|k| {
                            let f = base * k as f64 * (key / 12.).exp2();
                            let part = &out[0][40000..80000];
                            let (mut x, mut y) = (0., 0.);
                            for (i, &v) in part.iter().enumerate() {
                                let window = 1. - (2. * PI * i as f64 / part.len() as f64).cos();
                                let (s, c) = (2. * PI * f / RATE * i as f64).sin_cos();
                                (x, y) = (x + v as f64 * window * s, y + v as f64 * window * c);
                            }
                            let level = 2. * (x * x + y * y).sqrt() / part.len() as f64;
                            20. * (level / (0.02 * throat(f))).log10()
                        })
                        .collect();
                    let mean = errors.iter().sum::<f64>() / errors.len() as f64;
                    (errors.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / errors.len() as f64).sqrt()
                });
                println!("voice {base} Hz, key {key}: {:.1} dB from its own formants, {:.1} dB without the correction", errors[1], errors[0]);
                assert!(errors[1] < 0.6 * errors[0]);
            }
        }
    }

    #[test]
    fn a_nudge_is_exact_and_smooth() {
        for (lock, by) in [(1., 0.05), (0., 0.05), (1., -0.08), (0., -0.08), (0., 0.0137), (1., 0.4)] {
            let mut desk = Desk::new(RATE);
            desk.load(0, RATE, 20., |t| (t * 220. * 2. * PI).sin() as f32 * 0.5);
            desk.send(0, 5, lock, 0.);
            desk.send(0, 2, 5., 0.);
            desk.send(0, 0, 0., 0.);
            desk.run(22016);
            let before = desk.at(0);
            desk.send(0, 15, by, 0.);
            let mut out = desk.run(512)[0].clone();
            assert!((desk.at(0) - before - by - 512. / RATE).abs() < 1e-9, "{lock} {by} {}", desk.at(0) - before);
            out.extend(&desk.run(44032)[0]);
            assert!((desk.at(0) - before - by - 44544. / RATE).abs() < 1e-7, "{lock} {by} {}", desk.at(0) - before);
            let rough = out.windows(3).map(|w| (w[0] - 2. * w[1] + w[2]).abs()).fold(0., f32::max);
            let clean = 0.5 * (2. * PI * 220. / RATE).powi(2) as f32;
            assert!(by.abs() > 0.12 || rough < clean * 4., "{lock} {by} {rough} {clean}");
            let tail = &out[out.len() - 4096..];
            let loud = tail.iter().map(|x| x * x).sum::<f32>() / 4096.;
            assert!((loud - 0.125).abs() < 0.004, "{lock} {by} {loud}");
        }
    }

    #[test]
    fn many_small_nudges_add_up() {
        let mut desk = Desk::new(RATE);
        desk.load(0, RATE, 30., hiss(3));
        desk.send(0, 5, 0., 0.);
        desk.send(0, 2, 5., 0.);
        desk.send(0, 0, 0., 0.);
        desk.run(8192);
        let before = desk.at(0);
        let mut last = before;
        for i in 0..200 {
            let by = if i % 7 == 0 { -0.004 } else { 0.003 };
            desk.send(0, 15, by, 0.);
            desk.run(512);
            assert!((desk.at(0) - last - by - 512. / RATE).abs() < 1e-9);
            last = desk.at(0);
        }
        let asked = 29. * -0.004 + 171. * 0.003;
        let out = desk.run(66048)[0].clone();
        let end = desk.at(0);
        assert!((end - before - asked - (102400. + 66048.) / RATE).abs() < 1e-7, "{}", end - before - asked);
        let from = (end * RATE).round() as usize;
        let wave = hiss(3);
        let own: Vec<f32> = (0..512).map(|i| wave((from + i) as f64 / RATE)).collect();
        let tail = &out[out.len() - 512..];
        let off = (-3000..3000).find(|d| (0..512).all(|i| wave((from as i64 + d + i) as f64 / RATE) == tail[i as usize]));
        assert_eq!((off, own == tail), (Some(0), true));
    }

    #[test]
    fn a_nudged_leader_keeps_a_new_follower() {
        let mut desk = Desk::new(RATE);
        for deck in 0..2 {
            desk.load(deck, RATE, 30., ticks(174., 0.));
            desk.send(deck, 2, 5., 0.);
            desk.send(deck, 0, 0., 0.);
        }
        desk.run(8192);
        desk.send(0, 15, 0.06, 0.);
        desk.run(1024);
        desk.align(1, 0, (0., 60. / 174.), (0., 60. / 174.), 1., 1.);
        desk.run(66048);
        let beat = 60. / 174.;
        assert!(wrap(desk.at(0) - desk.at(1), beat).abs() < 1e-7);
        let out = desk.run(44032);
        assert!(lag(&out[0], &out[1], 64).abs() < 0.05);
    }

    #[test]
    fn random_orders_never_break_the_sound() {
        let mut desk = Desk::new(RATE);
        for deck in 0..4 {
            desk.load(deck, RATE, 60., hiss(deck as u64));
            desk.send(deck, 0, 0., 0.);
        }
        let mut seed = 77u64;
        let mut pick = |count: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) % count
        };
        for _ in 0..8000 {
            let deck = pick(4) as u32;
            let at = pick(6200) as f64 / 100. - 1.;
            match pick(40) {
                0 => desk.send(deck, 0, 0., 0.),
                1 => desk.send(deck, 1, 0., 0.),
                2 => desk.send(deck, 2, at, 0.),
                3 => desk.send(deck, 3, at / 10. - 3., 0.),
                4 => desk.send(deck, 4, 0.5 + pick(1500) as f64 / 1000., 0.),
                5 => desk.send(deck, 5, pick(2) as f64, 0.),
                6 => desk.send(deck, 6, at, at + [0.01, 0.043, 0.17, 0.3448, 2.7, 40.][pick(6) as usize]),
                7 => desk.send(deck, 6, 0., 0.),
                8 => desk.align(deck, (deck + 1) % 4, (0.03, 0.35), (0.1, 0.5), 1., 4.),
                9 => desk.send(deck, 8, 0., 0.),
                10 => desk.send(deck, 12, pick(200) as f64 / 100. - 1., 0.),
                11 | 12 => desk.send(deck, 13, pick(2400) as f64 / 100. - 12., pick(2) as f64),
                13 => desk.send(deck, 13, 0., 1.),
                14 | 15 => desk.send(deck, 15, pick(300) as f64 / 1000. - 0.15, 0.),
                16 => desk.send(0, 16, 1. + pick(3) as f64, 0.),
                _ => {}
            }
            let out = desk.run([64, 128, 441, 512][pick(4) as usize]);
            assert!(out.iter().flatten().all(|x| x.abs() < 4.));
        }
    }

    #[test]
    fn the_worst_block_stays_cheap() {
        let mut desk = Desk::new(RATE);
        for deck in 0..4 {
            desk.load(deck, RATE, 60., hiss(deck as u64));
            desk.send(deck, 4, 1.03 + deck as f64 * 0.01, 0.);
            desk.send(deck, 0, 0., 0.);
        }
        desk.run(44100);
        let time = |desk: &mut Desk, jump: bool| {
            let mut times: Vec<f64> = (0..400)
                .map(|i| {
                    for deck in 0..4 {
                        desk.send(deck, 4, 1.05 + (i as f64 * 0.3 + deck as f64).sin() * 0.03, 0.);
                        if jump {
                            desk.send(deck, 2, (i * 7 + deck as usize * 11) as f64 % 50., 0.);
                        }
                    }
                    let start = std::time::Instant::now();
                    desk.run(512);
                    start.elapsed().as_secs_f64() * RATE / 512. * 100.
                })
                .collect();
            times.sort_by(f64::total_cmp);
            [times[200], times[396], times[399]]
        };
        println!("four decks, % of a 512 block (median, 99 %, worst): moving {:.1?}, all jumping {:.1?}", time(&mut desk, false), time(&mut desk, true));
        for deck in 0..4 {
            desk.send(deck, 13, [3., -6., 6., -3.][deck as usize], 1.);
        }
        desk.run(44100);
        println!("the same with key shift and formants: moving {:.1?}, all jumping {:.1?}", time(&mut desk, false), time(&mut desk, true));
    }

    #[test]
    fn unread_and_outside_audio_is_silent() {
        let mut desk = Desk::new(RATE);
        desk.load(0, RATE, 2., hiss(8));
        desk.send(0, 2, -0.1, 0.);
        desk.send(0, 0, 0., 0.);
        let out = desk.run(100_000);
        assert!(out[0][..4400].iter().all(|&x| x == 0.));
        assert!(out[0][5000..90000].iter().any(|&x| x != 0.));
        assert!(out[0][93000..].iter().all(|&x| x == 0.));
        unsafe { nu_reel_evict(desk.reels[0], 0) };
        desk.send(0, 2, 0.5, 0.);
        assert!(desk.run(4000)[0][300..].iter().all(|&x| x == 0.));
    }
}

#[cfg(test)]
mod swaps;
