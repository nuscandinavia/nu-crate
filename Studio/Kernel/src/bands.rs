// Preserve original sample rate to avoid
// resampling/rounding errors. Coarse buckets retain one real peak per band group.
use crate::pcm::Pcm;
use std::{arch::aarch64::*, f32::consts::PI, ops::{Add, Mul, Sub}, os::unix::ffi::OsStrExt};
#[cfg(test)]
const RATE: usize = 44100;
const BUCKET: usize = 10;
const LANES: usize = 4;
const THREADS: usize = 4;
const BLOCK: usize = 512 * BUCKET;
const WARM: usize = 12;
const GULP: usize = 32;
const LONG: usize = 160_000_000;
const DAY: f64 = 86_400.;
type Amps = [f32; 3];

pub trait Sound: Sync {
    fn frames(&self) -> usize;
    fn mono(&self, from: usize, out: &mut [f32], hold: &mut Vec<u8>) -> bool;
}
impl Sound for [f32] {
    fn frames(&self) -> usize {
        self.len()
    }
    fn mono(&self, from: usize, out: &mut [f32], _: &mut Vec<u8>) -> bool {
        out.copy_from_slice(&self[from..from + out.len()]);
        true
    }
}
impl Sound for Pcm {
    fn frames(&self) -> usize {
        self.frames
    }
    fn mono(&self, from: usize, out: &mut [f32], hold: &mut Vec<u8>) -> bool {
        Pcm::mono(self, from, out, hold).is_ok()
    }
}

pub(crate) trait Number: Copy + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> {
    fn all(value: f32) -> Self;
    fn root(self) -> Self;
    fn size(self) -> Self;
    fn over(self, count: Self) -> Self;
    fn top(self, other: Self) -> Self;
}
impl Number for f32 {
    #[inline(always)]
    fn all(value: f32) -> Self {
        value
    }
    #[inline(always)]
    fn root(self) -> Self {
        self.sqrt()
    }
    #[inline(always)]
    fn size(self) -> Self {
        self.abs()
    }
    #[inline(always)]
    fn over(self, count: Self) -> Self {
        self / count
    }
    #[inline(always)]
    fn top(self, other: Self) -> Self {
        self.max(other)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Four(float32x4_t);
impl Four {
    #[inline(always)]
    pub(crate) fn load(values: [f32; LANES]) -> Self {
        unsafe { Self(vld1q_f32(values.as_ptr())) }
    }
    #[inline(always)]
    pub(crate) fn values(self) -> [f32; LANES] {
        let mut out = [0.; LANES];
        unsafe { vst1q_f32(out.as_mut_ptr(), self.0) };
        out
    }
}
macro_rules! four {
    ($($shape:ident $name:ident $call:ident),*) => {
        $(impl $shape for Four {
            type Output = Self;
            #[inline(always)]
            fn $name(self, other: Self) -> Self {
                unsafe { Self($call(self.0, other.0)) }
            }
        })*
    };
}
four!(Add add vaddq_f32, Sub sub vsubq_f32, Mul mul vmulq_f32);
impl Number for Four {
    #[inline(always)]
    fn all(value: f32) -> Self {
        unsafe { Self(vdupq_n_f32(value)) }
    }
    #[inline(always)]
    fn root(self) -> Self {
        unsafe { Self(vsqrtq_f32(self.0)) }
    }
    #[inline(always)]
    fn size(self) -> Self {
        unsafe { Self(vabsq_f32(self.0)) }
    }
    #[inline(always)]
    fn over(self, count: Self) -> Self {
        unsafe { Self(vdivq_f32(self.0, count.0)) }
    }
    #[inline(always)]
    fn top(self, other: Self) -> Self {
        unsafe { Self(vmaxnmq_f32(self.0, other.0)) }
    }
}

pub(crate) type State<N> = [[N; 2]; 4];

pub(crate) struct Bank<N>([[N; 5]; 4]);
impl<N: Number> Bank<N> {
    pub(crate) fn new(rate: f32) -> Self {
        Self([(150., false), (150., true), (3000., false), (3000., true)].map(|(hz, high)| {
            let t = (PI * hz / rate).tan();
            let sq = t * t;
            let norm = 1. / (1. + 2f32.sqrt() * t + sq);
            let v = if high { norm } else { sq * norm };
            [v, if high { -2. * v } else { 2. * v }, v, 2. * (sq - 1.) * norm, (1. - 2f32.sqrt() * t + sq) * norm].map(N::all)
        }))
    }
    #[inline(always)]
    pub(crate) fn bucket(&self, state: &mut State<N>, count: usize, x: impl Fn(usize) -> N) -> [N; 3] {
        let mut energy = [N::all(0.); 3];
        let mut peak = [N::all(0.); 3];
        let step = |[b0, b1, b2, a1, a2]: &[N; 5], s: &mut [N; 2], x: N| {
            let y = *b0 * x + s[0];
            s[0] = *b1 * x - *a1 * y + s[1];
            s[1] = *b2 * x - *a2 * y;
            y
        };
        let [l, m, u, h] = &self.0;
        for j in 0..count {
            let x = x(j);
            let low = step(l, &mut state[0], x);
            let rest = step(m, &mut state[1], x);
            let freq = [low, step(u, &mut state[2], rest), step(h, &mut state[3], x)];
            for i in 0..3 {
                energy[i] = energy[i] + freq[i] * freq[i];
                peak[i] = peak[i].top(freq[i].size());
            }
        }
        let count = N::all(count as f32);
        std::array::from_fn(|i| {
            (N::all(0.77) * energy[i].over(count).root() + N::all(0.23) * peak[i]) * N::all([1., 1.15, 2.05][i])
        })
    }
}

fn lane(state: &State<Four>, k: usize) -> State<f32> {
    state.map(|filter| filter.map(|s| s.values()[k]))
}
fn same(a: &State<f32>, b: &State<f32>) -> bool {
    a.iter().flatten().zip(b.iter().flatten()).all(|(a, b)| a.to_bits() == b.to_bits())
}

struct Part<'a> {
    first: usize,
    out: &'a mut [Amps],
    marks: &'a mut [State<f32>],
    end: State<f32>,
}

#[inline(never)]
fn strides(bank: &Bank<Four>, state: &mut State<Four>, input: [&[f32; BLOCK]; LANES], out: &mut [[Amps; BLOCK / BUCKET]; LANES]) {
    let mut now = *state;
    for b in 0..BLOCK / BUCKET {
        let amps = bank.bucket(&mut now, BUCKET, |j| Four::load(std::array::from_fn(|k| input[k][b * BUCKET + j])));
        let amps = amps.map(Four::values);
        for k in 0..LANES {
            out[k][b] = std::array::from_fn(|i| amps[i][k]);
        }
    }
    *state = now;
}

fn check(pcm: &[f32]) -> (bool, f32) {
    let top = f32::from_bits(pcm.iter().map(|x| x.to_bits() << 1 >> 1).max().unwrap_or(0));
    (top <= 1e6, top)
}

extern "C" {
    fn qos_class_self() -> u32;
    fn pthread_set_qos_class_self_np(class: u32, below: i32) -> i32;
}
fn alike<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let class = unsafe { qos_class_self() };
    move || {
        unsafe { pthread_set_qos_class_self_np(class, 0) };
        work()
    }
}

fn sweep(sound: &(impl Sound + ?Sized), bank: &Bank<Four>, parts: &mut [Part]) -> Option<f32> {
    let longest = parts.iter().map(|p| p.marks.len()).max()?;
    let (mut state, mut loud) = ([[Four::all(0.); 2]; 4], 0f32);
    let mut pcm = vec![0f32; LANES * GULP * BLOCK];
    let (mut hold, mut amps) = (vec![], [[[0f32; 3]; BLOCK / BUCKET]; LANES]);
    for gulp in (0..WARM + longest).step_by(GULP) {
        for (part, pcm) in parts.iter().zip(pcm.chunks_exact_mut(GULP * BLOCK)) {
            let early = WARM.saturating_sub(part.first + gulp).min(GULP);
            let late = (WARM + part.marks.len()).saturating_sub(gulp).min(GULP);
            if late <= early {
                continue;
            }
            let pcm = &mut pcm[early * BLOCK..late * BLOCK];
            if !sound.mono((part.first + gulp + early - WARM) * BLOCK, pcm, &mut hold) {
                return None;
            }
            let (fine, top) = check(pcm);
            if !fine {
                return None;
            }
            loud = loud.max(top);
        }
        for step in 0..GULP.min(WARM + longest - gulp) {
            for (k, part) in parts.iter_mut().enumerate() {
                if gulp + step == WARM && part.first == 0 {
                    for s in state.iter_mut().flatten() {
                        let mut values = s.values();
                        values[k] = 0.;
                        *s = Four::load(values);
                    }
                }
                if let Some(mark) = (gulp + step).checked_sub(WARM).and_then(|at| part.marks.get_mut(at)) {
                    *mark = lane(&state, k);
                }
            }
            let input = std::array::from_fn(|k| pcm[(k * GULP + step) * BLOCK..][..BLOCK].try_into().unwrap());
            strides(bank, &mut state, input, &mut amps);
            for (k, part) in parts.iter_mut().enumerate() {
                let Some(at) = (gulp + step).checked_sub(WARM).filter(|&at| at < part.marks.len()) else { continue };
                part.out[at * BLOCK / BUCKET..][..BLOCK / BUCKET].copy_from_slice(&amps[k]);
                if at + 1 == part.marks.len() {
                    part.end = lane(&state, k);
                }
            }
        }
    }
    Some(loud)
}

fn serial(bank: &Bank<f32>, state: &mut State<f32>, pcm: &[f32], out: &mut [Amps]) {
    for (pcm, out) in pcm.chunks(BUCKET).zip(out) {
        *out = bank.bucket(state, pcm.len(), |j| pcm[j]);
    }
}

fn amps(sound: &(impl Sound + ?Sized), rate: f32) -> Option<(Vec<Amps>, f32)> {
    let (frames, bank) = (sound.frames(), Bank::<f32>::new(rate));
    let blocks = frames / BLOCK;
    let mut out = vec![[0f32; 3]; frames.div_ceil(BUCKET)];
    let (mut pcm, mut hold) = (vec![0f32; BLOCK], vec![]);
    let (mut state, mut loud) = (State::<f32>::default(), 0f32);
    let wide = blocks >= THREADS * LANES * WARM * 2;
    let spread = if wide { blocks } else { 0 };
    if wide {
        let count = THREADS * LANES;
        let mut marks = vec![State::<f32>::default(); blocks];
        let cuts: Vec<usize> = (0..=count).map(|k| blocks * k / count).collect();
        let mut parts = vec![];
        let (mut rest, mut ahead) = (&mut out[..blocks * BLOCK / BUCKET], &mut marks[..]);
        for pair in cuts.windows(2) {
            let (out, later) = rest.split_at_mut((pair[1] - pair[0]) * BLOCK / BUCKET);
            let (marks, next) = ahead.split_at_mut(pair[1] - pair[0]);
            (rest, ahead) = (later, next);
            parts.push(Part { first: pair[0], out, marks, end: State::default() });
        }
        let four = &Bank::<Four>::new(rate);
        let found: Vec<Option<f32>> = std::thread::scope(|scope| {
            let jobs: Vec<_> = parts.chunks_mut(LANES).map(|parts| scope.spawn(alike(move || sweep(sound, four, parts)))).collect();
            jobs.into_iter().map(|job| job.join().ok().flatten()).collect()
        });
        for top in found {
            loud = loud.max(top?);
        }
        for part in &mut parts {
            for block in 0..part.marks.len() {
                if same(&state, &part.marks[block]) {
                    state = part.end;
                    break;
                }
                if !sound.mono((part.first + block) * BLOCK, &mut pcm, &mut hold) {
                    return None;
                }
                serial(&bank, &mut state, &pcm, &mut part.out[block * BLOCK / BUCKET..][..BLOCK / BUCKET]);
            }
        }
    }
    for from in (spread * BLOCK..frames).step_by(BLOCK) {
        let pcm = &mut pcm[..BLOCK.min(frames - from)];
        if !sound.mono(from, pcm, &mut hold) {
            return None;
        }
        let (fine, top) = check(pcm);
        if !fine {
            return None;
        }
        loud = loud.max(top);
        serial(&bank, &mut state, pcm, &mut out[from / BUCKET..]);
    }
    Some((out, loud))
}

fn ranked(sums: &[f32], rank: usize) -> f32 {
    let key = |x: f32| (x.to_bits() >> 16) as usize;
    let mut counts = vec![0u32; 1 << 16];
    for &x in sums {
        counts[key(x)] += 1;
    }
    let (mut below, mut at) = (0, 0);
    while below + counts[at] as usize <= rank {
        below += counts[at] as usize;
        at += 1;
    }
    let mut near: Vec<f32> = sums.iter().copied().filter(|&x| key(x) == at).collect();
    *near.select_nth_unstable_by(rank - below, f32::total_cmp).1
}

pub fn step(frames: usize) -> usize {
    BUCKET * frames.div_ceil(LONG).max(1)
}

pub fn size(frames: usize) -> usize {
    let (mut count, mut size) = (frames.div_ceil(step(frames)), 8);
    loop {
        size += count * 3;
        if count == 1 {
            return size;
        }
        count = count.div_ceil(8);
    }
}

fn shrink(fine: &[u8], out: &mut [u8]) {
    for (group, out) in fine.chunks(24).zip(out.chunks_exact_mut(3)) {
        let mut high = 0;
        out.fill(0);
        for col in group.chunks_exact(3) {
            let h = col[0] as u16 + col[1] as u16 + col[2] as u16;
            if h > high {
                high = h;
                out.copy_from_slice(col);
            }
        }
    }
}

pub struct Fed {
    bank: Bank<f32>,
    state: State<f32>,
    group: usize,
    frames: usize,
    seen: usize,
    held: [f32; BUCKET],
    best: (f32, Amps),
    joined: usize,
    values: Vec<Amps>,
    loud: f32,
    broken: bool,
}
impl Fed {
    pub fn new(frames: usize, rate: f64) -> Self {
        let step = step(frames);
        Self {
            bank: Bank::new(rate as f32),
            state: State::default(),
            group: step / BUCKET,
            frames,
            seen: 0,
            held: [0.; BUCKET],
            best: (-1., [0.; 3]),
            joined: 0,
            values: Vec::with_capacity(frames.div_ceil(step)),
            loud: 0.,
            broken: false,
        }
    }

    fn add(&mut self, amps: Amps) {
        let sum = amps.iter().sum();
        if sum > self.best.0 {
            self.best = (sum, amps);
        }
        self.joined += 1;
        if self.joined == self.group {
            self.values.push(self.best.1);
            (self.best.0, self.joined) = (-1., 0);
        }
    }

    pub fn feed(&mut self, count: usize, x: impl Fn(usize) -> f32) -> bool {
        self.broken |= count > self.frames - self.seen;
        if self.broken {
            return false;
        }
        let mut top = 0u32;
        let x = |i: usize| {
            let x = x(i);
            (x, x.to_bits() << 1 >> 1)
        };
        let mut at = 0;
        while at < count {
            let filled = self.seen % BUCKET;
            let take = (BUCKET - filled).min(count - at);
            for i in 0..take {
                let (x, size) = x(at + i);
                self.held[filled + i] = x;
                top = top.max(size);
            }
            at += take;
            self.seen += take;
            if filled + take == BUCKET || self.seen == self.frames {
                let held = self.held;
                let amps = self.bank.bucket(&mut self.state, filled + take, |j| held[j]);
                self.add(amps);
            }
        }
        let top = f32::from_bits(top);
        self.broken = !(top <= 1e6);
        self.loud = self.loud.max(top);
        !self.broken
    }

    pub fn finish(mut self, out: &mut [u8]) -> Option<f32> {
        if self.broken || self.seen != self.frames {
            return None;
        }
        if self.joined > 0 {
            self.values.push(self.best.1);
        }
        paint(&self.values, self.frames, out);
        Some(self.loud)
    }
}

pub fn envelope(sound: &(impl Sound + ?Sized), rate: f64, out: &mut [u8]) -> Option<f32> {
    let frames = sound.frames();
    if frames > LONG {
        let (mut fed, mut pcm, mut hold) = (Fed::new(frames, rate), vec![0f32; GULP * BLOCK], vec![]);
        for from in (0..frames).step_by(GULP * BLOCK) {
            let pcm = &mut pcm[..(frames - from).min(GULP * BLOCK)];
            if !sound.mono(from, pcm, &mut hold) || !fed.feed(pcm.len(), |i| pcm[i]) {
                return None;
            }
        }
        return fed.finish(out);
    }
    let (values, loud) = amps(sound, rate as f32)?;
    paint(&values, frames, out);
    Some(loud)
}

fn paint(values: &[Amps], frames: usize, out: &mut [u8]) {
    assert_eq!(out.len(), size(frames));
    let sums: Vec<f32> = values.iter().map(|a| a.iter().sum()).collect();
    let norm = ranked(&sums, sums.len() * 995 / 1000).max(0.001);
    out[..8].copy_from_slice(&(frames as u64).to_le_bytes());
    let (fine, coarse) = out[8..].split_at_mut(values.len() * 3);
    let (first, mut above) = coarse.split_at_mut(if values.len() > 1 { values.len().div_ceil(8) * 3 } else { 0 });
    let step = values.len().div_ceil(THREADS).next_multiple_of(8).max(1 << 14);
    std::thread::scope(|scope| {
        let mut firsts = first.chunks_mut(step / 8 * 3);
        for ((values, sums), fine) in values.chunks(step).zip(sums.chunks(step)).zip(fine.chunks_mut(step * 3)) {
            let first = firsts.next().unwrap_or_default();
            let mut work = move || {
                for ((a, sum), out) in values.iter().zip(sums).zip(fine.chunks_exact_mut(3)) {
                    let sum = sum.max(1e-8);
                    let scale = (sum / norm).min(1.).powf(0.80) * 254. / sum;
                    for i in 0..3 {
                        out[i] = (a[i] * scale).round() as u8;
                    }
                }
                if !first.is_empty() {
                    shrink(fine, first);
                }
            };
            if values.len() < step { work() } else { drop(scope.spawn(alike(work))) }
        }
    });
    let mut below = &*first;
    while below.len() > 3 {
        let (next, rest) = above.split_at_mut(below.len().div_ceil(24) * 3);
        shrink(below, next);
        (below, above) = (next, rest);
    }
}

fn valid(frames: usize, rate: f64) -> bool {
    frames > 0 && (8000.0..=384000.0).contains(&rate) && frames as f64 <= DAY * rate
}

/// # Safety
/// input points to frames native mono floats. out points to capacity writable
/// bytes. These regions must not overlap. Returns 0 on invalid size or signal.
#[no_mangle]
pub unsafe extern "C" fn nu_deck_bands(
    input: *const f32,
    frames: usize,
    sample_rate: f64,
    out: *mut u8,
    capacity: usize,
) -> usize {
    if input.is_null() || out.is_null() || !valid(frames, sample_rate) || capacity < size(frames) {
        return 0;
    }
    std::panic::catch_unwind(|| {
        let sound = std::slice::from_raw_parts(input, frames);
        let out = std::slice::from_raw_parts_mut(out, size(frames));
        envelope(sound, sample_rate, out).map_or(0, |_| out.len())
    })
    .unwrap_or(0)
}

#[no_mangle]
extern "C" fn nu_bands_step(frames: usize) -> usize {
    step(frames)
}
#[no_mangle]
extern "C" fn nu_bands_size(frames: usize) -> usize {
    size(frames)
}
#[no_mangle]
extern "C" fn nu_bands_open(frames: usize, rate: f64) -> *mut Fed {
    if !valid(frames, rate) {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(Fed::new(frames, rate)))
}
#[no_mangle]
unsafe extern "C" fn nu_bands_feed(fed: *mut Fed, left: *const f32, right: *const f32, count: usize) -> bool {
    let (left, right) = (std::slice::from_raw_parts(left, count), std::slice::from_raw_parts(right, count));
    (*fed).feed(count, |i| (left[i] + right[i]) * 0.5)
}
#[no_mangle]
unsafe extern "C" fn nu_bands_done(fed: *mut Fed, out: *mut u8, capacity: usize, loud: *mut f32) -> usize {
    let fed = Box::from_raw(fed);
    let need = size(fed.frames);
    if out.is_null() || capacity < need {
        return 0;
    }
    std::panic::catch_unwind(|| {
        let Some(top) = fed.finish(std::slice::from_raw_parts_mut(out, need)) else { return 0 };
        loud.write(top);
        need
    })
    .unwrap_or(0)
}

#[no_mangle]
unsafe extern "C" fn nu_pcm_open(path: *const u8, length: usize, frames: *mut usize, rate: *mut f64) -> *mut Pcm {
    if path.is_null() {
        return std::ptr::null_mut();
    }
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(std::slice::from_raw_parts(path, length)));
    let Some(pcm) = Pcm::open(path).filter(|p| valid(p.frames, p.rate)) else { return std::ptr::null_mut() };
    frames.write(pcm.frames);
    rate.write(pcm.rate);
    Box::into_raw(Box::new(pcm))
}
#[no_mangle]
unsafe extern "C" fn nu_pcm_close(pcm: *mut Pcm) {
    if !pcm.is_null() {
        drop(Box::from_raw(pcm));
    }
}
#[no_mangle]
unsafe extern "C" fn nu_pcm_bands(pcm: *const Pcm, out: *mut u8, capacity: usize, loud: *mut f32) -> usize {
    std::panic::catch_unwind(|| {
        let pcm = &*pcm;
        if capacity < size(pcm.frames) {
            return 0;
        }
        let out = std::slice::from_raw_parts_mut(out, size(pcm.frames));
        let Some(top) = envelope(pcm, pcm.rate, out) else { return 0 };
        loud.write(top);
        out.len()
    })
    .unwrap_or(0)
}
#[no_mangle]
unsafe extern "C" fn nu_pcm_sides(pcm: *const Pcm, from: usize, count: usize, left: *mut f32, right: *mut f32) -> bool {
    let pcm = &*pcm;
    if from.checked_add(count).is_none_or(|end| end > pcm.frames) {
        return false;
    }
    let (left, right) = (std::slice::from_raw_parts_mut(left, count), std::slice::from_raw_parts_mut(right, count));
    pcm.sides(from, left, right, &mut vec![]).is_ok()
}

#[cfg(test)]
fn bands(pcm: &[f32], rate: f32) -> Vec<u8> {
    let mut out = vec![0; size(pcm.len())];
    envelope(pcm, rate as f64, &mut out).map_or(vec![], |_| out[8..8 + pcm.len().div_ceil(BUCKET) * 3].to_vec())
}
#[cfg(test)]
fn levels(samples: usize, fine: &[u8]) -> Vec<u8> {
    let mut out = [&(samples as u64).to_le_bytes(), fine].concat();
    let mut below = fine.to_vec();
    while below.len() > 3 {
        let mut next = vec![0; below.len().div_ceil(24) * 3];
        shrink(&below, &mut next);
        out.extend(&next);
        below = next;
    }
    out
}
#[cfg(test)]
mod plain {
    use super::{BUCKET, PI};
    struct Filter {
        b: [f32; 3],
        a: [f32; 2],
        s: [f32; 2],
    }
    impl Filter {
        fn new(hz: f32, high: bool, rate: f32) -> Self {
            let t = (PI * hz / rate).tan();
            let sq = t * t;
            let norm = 1. / (1. + 2f32.sqrt() * t + sq);
            let v = if high { norm } else { sq * norm };
            Self {
                b: [v, if high { -2. * v } else { 2. * v }, v],
                a: [2. * (sq - 1.) * norm, (1. - 2f32.sqrt() * t + sq) * norm],
                s: [0.; 2],
            }
        }
        fn step(&mut self, x: f32) -> f32 {
            let y = self.b[0] * x + self.s[0];
            self.s[0] = self.b[1] * x - self.a[0] * y + self.s[1];
            self.s[1] = self.b[2] * x - self.a[1] * y;
            y
        }
    }
    pub fn bands(input: &[f32], rate: f32) -> Vec<u8> {
        let mut l = Filter::new(150., false, rate);
        let mut m = Filter::new(150., true, rate);
        let mut u = Filter::new(3000., false, rate);
        let mut h = Filter::new(3000., true, rate);
        let mut energy = [0.; 3];
        let mut peak = [0f32; 3];
        let mut n = 0;
        let mut values = Vec::with_capacity(input.len().div_ceil(BUCKET));
        for (j, &x) in input.iter().enumerate() {
            if !x.is_finite() || x.abs() > 1e6 {
                return Vec::new();
            }
            let freq = [l.step(x), u.step(m.step(x)), h.step(x)];
            n += 1;
            for i in 0..3 {
                energy[i] += freq[i] * freq[i];
                peak[i] = peak[i].max(freq[i].abs());
            }
            if n == BUCKET || j + 1 == input.len() {
                let amp: [f32; 3] = std::array::from_fn(|i| {
                    (0.77 * (energy[i] / n as f32).sqrt() + 0.23 * peak[i]) * [1., 1.15, 2.05][i]
                });
                values.push(amp);
                energy = [0.; 3];
                peak = [0.; 3];
                n = 0;
            }
        }
        let mut sums: Vec<f32> = values.iter().map(|a| a.iter().sum()).collect();
        let p = sums.len() * 995 / 1000;
        let norm = sums.select_nth_unstable_by(p, f32::total_cmp).1.max(0.001);
        values
            .iter()
            .flat_map(|a| {
                let sum = a.iter().sum::<f32>().max(1e-8);
                let scale = (sum / norm).min(1.).powf(0.80) * 254. / sum;
                a.map(|v| (v * scale).round() as u8)
            })
            .collect()
    }
    pub fn levels(samples: usize, fine: &[u8]) -> Vec<u8> {
        assert_eq!(fine.len(), samples.div_ceil(BUCKET) * 3);
        let mut buf = Vec::with_capacity(8 + fine.len() * 8 / 7 + 32);
        buf.extend((samples as u64).to_le_bytes());
        buf.extend(fine);
        let mut start = 8;
        while buf.len() - start > 3 {
            let end = buf.len();
            for i in (start..end).step_by(24) {
                let mut peak = [0; 3];
                let mut high = 0;
                for col in buf[i..end.min(i + 24)].chunks_exact(3) {
                    let h = col[0] as u16 + col[1] as u16 + col[2] as u16;
                    if h > high {
                        high = h;
                        peak.copy_from_slice(col);
                    }
                }
                buf.extend(peak);
            }
            start = end;
        }
        buf
    }
}
#[test]
fn sample_rates_and_capacity() {
    for rate in [44100., 48000., 96000.] {
        let signal: Vec<_> = (0..997)
            .map(|i| (i as f32 * 2. * PI * 55. / rate as f32).sin())
            .collect();
        let mut out = [0u8; 1024];
        let encode = |out: &mut [u8]| unsafe {
            nu_deck_bands(
                signal.as_ptr(),
                signal.len(),
                rate,
                out.as_mut_ptr(),
                out.len(),
            )
        };
        let size = encode(&mut out);
        assert_eq!(size, 8 + (100 + 13 + 2 + 1) * 3);
        assert_eq!(encode(&mut out[..size - 1]), 0);
        assert_eq!(&out[..8], &997u64.to_le_bytes());
    }
}
#[test]
fn isolated_tones() {
    for (i, f) in [55., 650., 8000.].into_iter().enumerate() {
        let pcm: Vec<f32> = (0..RATE)
            .map(|j| (2. * PI * f * j as f32 / RATE as f32).sin())
            .collect();
        let v = bands(&pcm, RATE as f32);
        assert_eq!(v.len(), RATE / BUCKET * 3);
        let power: [usize; 3] =
            std::array::from_fn(|k| v[k..].iter().step_by(3).map(|&x| x as usize).sum());
        assert!(power[i] * 2 > power.iter().sum::<usize>(), "{power:?}");
    }
}
#[test]
fn preserves_peak_position_and_tail() {
    for pos in [0, 9, 10, 79, 80, 630, 640, 4499] {
        let mut pcm = vec![0f32; 4501];
        pcm[pos] = 1.;
        let rgb = bands(&pcm, RATE as f32);
        let file = levels(4501, &rgb);
        let (mut start, mut count, mut index) = (8, 451, pos / 10);
        loop {
            let end = start + count * 3;
            assert_eq!(
                file[start..end]
                    .chunks_exact(3)
                    .position(|x| x != [0, 0, 0]),
                Some(index)
            );
            if count == 1 {
                assert_eq!(end, file.len());
                break;
            }
            start = end;
            count = (count + 7) / 8;
            index /= 8;
        }
    }
}

#[cfg(test)]
fn noise(frames: usize, seed: u32, f: impl Fn(usize, f32) -> f32) -> Vec<f32> {
    let mut x = seed;
    (0..frames).map(|i| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        f(i, x as f32 / u32::MAX as f32 * 2. - 1.)
    }).collect()
}
#[test]
fn many_lanes_give_the_bytes_of_one() {
    let floor = BLOCK * THREADS * LANES * WARM * 2;
    let song = |i: usize, n: f32| {
        let t = i as f32 / 44100.;
        ((2. * PI * 52. * t).sin() * 0.7 * (-(t * 2.9).fract() * 6.).exp() + n * 0.2 * (-(t * 5.8).fract() * 20.).exp()).clamp(-1., 1.)
    };
    let quiet = |i: usize, n: f32| if (i / 700_000) % 2 == 1 { 0. } else { song(i, n) };
    let mut sounds = vec![];
    for frames in [1, 9, 10, 11, BLOCK - 1, BLOCK, BLOCK + 3, floor - 1, floor, floor + 1, floor + BLOCK - 7, floor * 2 + 12_345] {
        sounds.push(noise(frames, 7, song));
    }
    sounds.push(noise(floor + 99, 9, quiet));
    sounds.push(noise(floor + 99, 9, |_, n| n * 1e-20));
    sounds.push(vec![0.; floor + 4]);
    sounds.push(vec![0.25; floor + 4]);
    sounds.push(noise(floor + 5, 3, |i, n| if i < 3 { n } else { 0. }));
    for pcm in sounds {
        for rate in [44100., 96000.] {
            let mut out = vec![1; size(pcm.len())];
            let loud = envelope(&pcm[..], rate, &mut out).unwrap();
            let want = plain::levels(pcm.len(), &plain::bands(&pcm, rate as f32));
            let wrong: Vec<_> = (0..out.len()).filter(|&i| out[i] != want[i]).collect();
            assert!(wrong.is_empty(), "{} frames at {rate}: {} bytes differ from {}", pcm.len(), wrong.len(), wrong[0]);
            assert_eq!(loud, pcm.iter().fold(0f32, |a, x| a.max(x.abs())));
        }
    }
}
#[test]
fn a_file_fed_in_blocks_gives_the_same_bytes() {
    for (frames, blocks) in [(1, [1; 3]), (9, [4, 4, 7]), (50_003, [1, 7, 4096]), (400_010, [32_768; 3]), (400_011, [10, 23, 9_999])] {
        let pcm = noise(frames, 21, |i, n| n * (0.2 + (i % 9_000) as f32 / 12_000.));
        for rate in [44100., 48000.] {
            let mut want = vec![0; size(frames)];
            let loud = envelope(&pcm[..], rate, &mut want).unwrap();
            let (mut fed, mut at, mut sizes) = (Fed::new(frames, rate), 0, blocks.iter().cycle());
            while at < frames {
                let count = sizes.next().unwrap().min(&(frames - at)).to_owned();
                assert!(fed.feed(count, |i| pcm[at + i]));
                at += count;
            }
            let mut out = vec![0; size(frames)];
            assert_eq!(fed.finish(&mut out), Some(loud));
            assert!(out == want, "{frames} frames at {rate}");
        }
    }
    let mut short = Fed::new(100, 44100.);
    assert!(short.feed(99, |_| 0.1));
    assert_eq!(short.finish(&mut vec![0; size(100)]), None);
    let mut much = Fed::new(100, 44100.);
    assert!(!much.feed(101, |_| 0.1));
    assert_eq!(much.finish(&mut vec![0; size(100)]), None);
    for bad in [f32::NAN, f32::INFINITY, -2e6] {
        let mut fed = Fed::new(100, 44100.);
        assert!(!fed.feed(60, |i| if i == 31 { bad } else { 0. }));
        assert!(!fed.feed(40, |_| 0.));
        assert_eq!(fed.finish(&mut vec![0; size(100)]), None);
    }
}
#[test]
fn long_files_get_wider_columns_and_never_more_of_them() {
    for (frames, wide) in [(1, 10), (LONG, 10), (LONG + 1, 20), (LONG * 2, 20), (LONG * 2 + 1, 30), (44_100 * 6 * 3600, 60), (192_000 * 86_400, 1040)] {
        assert_eq!(step(frames), wide, "{frames}");
        assert!(frames.div_ceil(step(frames)) <= LONG / BUCKET);
        assert!(size(frames) < 56_000_000);
    }
    assert!(valid(44_100 * 86_400, 44100.) && !valid(44_100 * 86_400 + 1, 44100.) && !valid(0, 44100.) && !valid(9, 7999.));
}
#[test]
#[ignore = "feeds a set of an hour and more"]
fn an_hour_and_more_keeps_its_peaks_in_place() {
    let (frames, rate) = (LONG + 400_003, 44100.);
    let marks = [0, 123_456_789, LONG + 7, frames - 1];
    let mut fed = Fed::new(frames, rate);
    for from in (0..frames).step_by(1 << 20) {
        let count = (frames - from).min(1 << 20);
        assert!(fed.feed(count, |i| if marks.contains(&(from + i)) { 0.9 } else { 0. }));
    }
    let mut out = vec![0; size(frames)];
    assert_eq!(fed.finish(&mut out), Some(0.9));
    let fine = &out[8..8 + frames.div_ceil(20) * 3];
    let lit: Vec<usize> = fine.chunks_exact(3).enumerate().filter(|(_, c)| c.iter().any(|&v| v > 60)).map(|(i, _)| i).collect();
    for mark in marks {
        assert!(lit.contains(&(mark / 20)), "{mark}");
    }
    assert!(lit.iter().all(|&i| marks.iter().any(|&m| (m / 20..m / 20 + 40).contains(&i))));
}
#[test]
fn a_broken_sample_anywhere_refuses_the_file() {
    let floor = BLOCK * THREADS * LANES * WARM * 2;
    let clean = noise(floor + 77, 5, |_, n| n);
    for at in [0, 61_440, floor / 2 + 1, floor - 1, floor + 76] {
        for bad in [f32::NAN, f32::INFINITY, -2e6] {
            let mut pcm = clean.clone();
            pcm[at] = bad;
            assert!(envelope(&pcm[..], 44100., &mut vec![0; size(pcm.len())]).is_none());
            assert!(plain::bands(&pcm, 44100.).is_empty());
        }
    }
}
#[test]
fn files_give_the_samples_and_bands_of_floats() {
    let folder = std::env::temp_dir().join(format!("nu-pcm-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let frames = 50_003;
    let left = noise(frames, 11, |_, n| n);
    let right = noise(frames, 12, |_, n| n * 0.6);
    for wave in [false, true] {
        for (bits, channels) in [(16, 1), (16, 2), (24, 1), (24, 2)] {
            let (wide, top) = (bits / 8, (1i64 << (bits - 1)) as f32);
            let whole = |x: f32| ((x * top) as i64).clamp(-(top as i64), top as i64 - 1) as i32;
            let mut data = vec![];
            for (l, r) in left.iter().zip(&right) {
                for x in [l, r].into_iter().take(channels) {
                    let b = whole(*x).to_le_bytes();
                    let mut b = b[..wide].to_vec();
                    if !wave { b.reverse() }
                    data.extend(b);
                }
            }
            let big = |n: usize, w: usize| (n as u64).to_be_bytes()[8 - w..].to_vec();
            let little = |n: usize, w: usize| (n as u64).to_le_bytes()[..w].to_vec();
            let file = if wave {
                let form = [little(1, 2), little(channels, 2), little(44100, 4), little(44100 * channels * wide, 4), little(channels * wide, 2), little(bits, 2)].concat();
                [b"RIFF".to_vec(), little(36 + data.len(), 4), b"WAVEfmt ".to_vec(), little(16, 4), form, b"data".to_vec(), little(data.len(), 4), data.clone()].concat()
            } else {
                let form = [big(channels, 2), big(frames, 4), big(bits, 2), vec![0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]].concat();
                [b"FORM".to_vec(), big(100 + data.len(), 4), b"AIFFNAME".to_vec(), big(3, 4), b"abc\0COMM".to_vec(), big(18, 4), form,
                 b"SSND".to_vec(), big(data.len() + 8, 4), vec![0; 8], data.clone()].concat()
            };
            let path = folder.join("sound");
            std::fs::write(&path, &file).unwrap();
            let pcm = Pcm::open(&path).unwrap();
            assert_eq!((pcm.frames, pcm.rate), (frames, 44100.));
            let float = |x: f32| whole(x) as f32 / top;
            let want: Vec<f32> = left.iter().zip(&right).map(|(&l, &r)| if channels == 1 { float(l) } else { (float(l) + float(r)) * 0.5 }).collect();
            let mut mono = vec![0.; frames - 5];
            pcm.mono(5, &mut mono, &mut vec![]).unwrap();
            assert!(mono == want[5..]);
            let (mut l, mut r) = (vec![0.; 100], vec![0.; 100]);
            pcm.sides(41, &mut l, &mut r, &mut vec![]).unwrap();
            assert!((0..100).all(|i| l[i] == float(left[41 + i]) && r[i] == float(if channels == 1 { left[41 + i] } else { right[41 + i] })));
            let mut out = vec![0; size(frames)];
            envelope(&pcm, 44100., &mut out).unwrap();
            assert!(out == plain::levels(frames, &plain::bands(&want, 44100.)));
            for cut in [0, 11, 12, 40, 60, file.len() - 1] {
                std::fs::write(&path, &file[..cut]).unwrap();
                assert!(Pcm::open(&path).is_none(), "{cut}");
            }
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
