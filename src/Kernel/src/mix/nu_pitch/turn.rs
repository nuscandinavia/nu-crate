use std::arch::aarch64::*;
use std::f64::consts::PI;
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::ptr::null;

use super::Pair;

#[link(name = "Accelerate", kind = "framework")]
extern "C" {
    fn vDSP_DFT_zop_CreateSetup(previous: *const c_void, length: usize, direction: i32) -> *const c_void;
    fn vDSP_DFT_Execute(setup: *const c_void, re: *const f32, im: *const f32, to_re: *mut f32, to_im: *mut f32);
}

type Two = [float32x4_t; 2];

const MOST: usize = 1024;

#[repr(align(64))]
struct Lane([f32; MOST]);

pub struct Turn {
    pub points: usize,
    ways: Vec<[f32; 8]>,
    first: Vec<[[f32; 4]; 6]>,
    wide: Option<[*const c_void; 2]>,
}

#[inline(always)]
unsafe fn add(a: Two, b: Two) -> Two {
    [vaddq_f32(a[0], b[0]), vaddq_f32(a[1], b[1])]
}

#[inline(always)]
unsafe fn less(a: Two, b: Two) -> Two {
    [vsubq_f32(a[0], b[0]), vsubq_f32(a[1], b[1])]
}

#[inline(always)]
unsafe fn cross([a, b, c, d]: [Two; 4]) -> [Two; 4] {
    let (sum, far) = (add(a, c), less(a, c));
    let (other, side) = (add(b, d), less(b, d));
    let [x, y] = [
        [vaddq_f32(far[0], side[1]), vsubq_f32(far[1], side[0])],
        [vsubq_f32(far[0], side[1]), vaddq_f32(far[1], side[0])],
    ];
    [add(sum, other), x, less(sum, other), y]
}

#[inline(always)]
unsafe fn times([re, im]: Two, c: float32x4_t, s: float32x4_t) -> Two {
    [vfmsq_f32(vmulq_f32(re, c), im, s), vfmaq_f32(vmulq_f32(im, c), re, s)]
}

#[inline(always)]
unsafe fn read(from: [*const f32; 2], at: usize) -> Two {
    [vld1q_f32(from[0].add(at)), vld1q_f32(from[1].add(at))]
}

#[inline(always)]
unsafe fn four(from: [*const f32; 2], at: usize, step: usize) -> [Two; 4] {
    cross([read(from, at), read(from, at + step), read(from, at + 2 * step), read(from, at + 3 * step)])
}

#[inline(always)]
unsafe fn write(to: [*mut f32; 2], at: usize, x: Two) {
    vst1q_f32(to[0].add(at), x[0]);
    vst1q_f32(to[1].add(at), x[1]);
}

fn ends(data: &mut Pair) -> [*mut f32; 2] {
    data.each_mut().map(|part| part.as_mut_ptr())
}

unsafe impl Sync for Turn {}
unsafe impl Send for Turn {}

impl Turn {
    pub fn new(points: usize) -> Self {
        assert!(points.is_power_of_two() && points >= 64);
        let part = |k: usize, size: usize| {
            let (s, c) = (-2. * PI * (k % size) as f64 / size as f64).sin_cos();
            [c as f32, s as f32]
        };
        let first = (0..points / 16)
            .map(|i| {
                std::array::from_fn(|kind| std::array::from_fn(|lane| part((i * 4 + lane) * (kind / 2 + 1), points)[kind % 2]))
            })
            .collect();
        let mut ways = vec![];
        let mut size = points / 4;
        while size > 4 {
            for p in 0..size / 4 {
                let [a, b, c] = [1, 2, 3].map(|m| part(p * m, size));
                ways.push([a[0], a[1], b[0], b[1], c[0], c[1], 0., 0.]);
            }
            size /= 4;
        }
        let wide = (points > MOST).then(|| [1, -1].map(|way| unsafe { vDSP_DFT_zop_CreateSetup(null(), points, way) }));
        Turn { points, ways, first, wide }
    }

    unsafe fn open(&self, from: [*const f32; 2], window: Option<*const f32>, to: [*mut f32; 2]) {
        let step = self.points / 4;
        for (i, ways) in self.first.iter().enumerate() {
            let [a, b, c, d, e, f] = ways.each_ref().map(|way| vld1q_f32(way.as_ptr()));
            let parts = [i * 4, i * 4 + step, i * 4 + 2 * step, i * 4 + 3 * step];
            let mut data = [read(from, parts[0]), read(from, parts[1]), read(from, parts[2]), read(from, parts[3])];
            if let Some(window) = window {
                for (data, at) in data.iter_mut().zip(parts) {
                    let level = vld1q_f32(window.add(at));
                    *data = [vmulq_f32(data[0], level), vmulq_f32(data[1], level)];
                }
            }
            let [w, x, y, z] = cross(data);
            let (x, y, z) = (times(x, a, b), times(y, c, d), times(z, e, f));
            vst4q_f32(to[0].add(i * 16), float32x4x4_t(w[0], x[0], y[0], z[0]));
            vst4q_f32(to[1].add(i * 16), float32x4x4_t(w[1], x[1], y[1], z[1]));
        }
    }

    unsafe fn pass(&self, from: [*const f32; 2], to: [*mut f32; 2], size: usize, step: usize, ways: &[[f32; 8]]) {
        for (p, way) in ways.iter().enumerate() {
            let one = float32x4x2_t(vld1q_f32(way.as_ptr()), vld1q_f32(way.as_ptr().add(4)));
            let [a, b, c, d] = [
                vdupq_laneq_f32::<0>(one.0),
                vdupq_laneq_f32::<1>(one.0),
                vdupq_laneq_f32::<2>(one.0),
                vdupq_laneq_f32::<3>(one.0),
            ];
            let (e, f) = (vdupq_laneq_f32::<0>(one.1), vdupq_laneq_f32::<1>(one.1));
            let (source, target) = (p * step, 4 * p * step);
            for q in (0..step).step_by(4) {
                let [w, x, y, z] = four(from, source + q, size / 4 * step);
                write(to, target + q, w);
                write(to, target + q + step, times(x, a, b));
                write(to, target + q + 2 * step, times(y, c, d));
                write(to, target + q + 3 * step, times(z, e, f));
            }
        }
    }

    pub fn place(&self, back: bool, data: &mut Pair) {
        assert!(data.iter().all(|part| part.len() >= self.points));
        let from = ends(data);
        unsafe {
            if let Some(wide) = self.wide {
                return vDSP_DFT_Execute(wide[back as usize], from[0], from[1], from[0], from[1]);
            }
            let mut room = MaybeUninit::<[Lane; 2]>::uninit();
            let room = [0, 1].map(|side| &raw mut (*room.as_mut_ptr())[side].0 as *mut f32);
            if !self.go(back, from.map(|part| part.cast_const()), None, from, room) {
                room.iter().zip(from).for_each(|(room, data)| data.copy_from_nonoverlapping(*room, self.points));
            }
        }
    }

    pub fn load(&self, ring: &Pair, at: usize, window: &[f32], to: &mut Pair) {
        let at = at % ring[0].len();
        if self.wide.is_some() || at + self.points > ring[0].len() {
            for (ring, to) in ring.iter().zip(to.iter_mut()) {
                lift(ring, at, window, &mut to[..self.points]);
            }
            return self.place(false, to);
        }
        assert!(window.len() >= self.points && to.iter().all(|part| part.len() >= self.points));
        let source = ring.each_ref().map(|part| part[at..at + self.points].as_ptr());
        unsafe {
            let mut room = MaybeUninit::<[Lane; 2]>::uninit();
            let room = [0, 1].map(|side| &raw mut (*room.as_mut_ptr())[side].0 as *mut f32);
            let to = ends(to);
            if self.go(false, source, Some(window.as_ptr()), room, to) {
                room.iter().zip(to).for_each(|(room, to)| to.copy_from_nonoverlapping(*room, self.points));
            }
        }
    }

    unsafe fn go(&self, back: bool, source: [*const f32; 2], window: Option<*const f32>, spare: [*mut f32; 2], to: [*mut f32; 2]) -> bool {
        let order = |[re, im]: [*mut f32; 2]| if back { [im, re] } else { [re, im] };
        let read = |[re, im]: [*mut f32; 2]| [re.cast_const(), im.cast_const()];
        let mut here = order(spare);
        let mut there = order(to);
        self.open(if back { [source[1], source[0]] } else { source }, window, there);
        let mut odd = false;
        let (mut size, mut step, mut ways) = (self.points / 4, 4, &self.ways[..]);
        while size > 4 {
            (here, there, odd) = (there, here, !odd);
            self.pass(read(here), there, size, step, &ways[..size / 4]);
            ways = &ways[size / 4..];
            size /= 4;
            step *= 4;
        }
        (here, there, odd) = (there, here, !odd);
        self.close(read(here), there, size, step);
        odd
    }

    unsafe fn close(&self, from: [*const f32; 2], to: [*mut f32; 2], size: usize, step: usize) {
        for q in (0..step).step_by(4) {
            if size == 4 {
                let [w, x, y, z] = four(from, q, step);
                write(to, q, w);
                write(to, q + step, x);
                write(to, q + 2 * step, y);
                write(to, q + 3 * step, z);
            } else {
                let (a, b) = (read(from, q), read(from, q + step));
                write(to, q, add(a, b));
                write(to, q + step, less(a, b));
            }
        }
    }
}

pub fn lift(ring: &[f32], at: usize, window: &[f32], to: &mut [f32]) {
    let at = at % ring.len();
    let split = (ring.len() - at).min(to.len());
    let (one, two) = to.split_at_mut(split);
    one.iter_mut().zip(&ring[at..]).zip(window).for_each(|((to, x), w)| *to = x * w);
    two.iter_mut().zip(ring).zip(&window[split..]).for_each(|((to, x), w)| *to = x * w);
}

pub fn lay(x: &[f32], window: &[f32], ring: &mut [f32], at: usize) {
    let at = at % ring.len();
    let split = (ring.len() - at).min(x.len());
    let (two, one) = ring.split_at_mut(at);
    one.iter_mut().zip(&x[..split]).zip(window).for_each(|((ring, x), w)| *ring += x * w);
    two.iter_mut().zip(&x[split..]).zip(&window[split..]).for_each(|((ring, x), w)| *ring += x * w);
}
