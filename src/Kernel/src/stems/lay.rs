pub const RATE: u32 = 44_100;
pub const SEGMENT: usize = 343_980;
pub const STRIDE: usize = SEGMENT * 9 / 10;
const PAGE: usize = 1 << 14;

extern "C" {
    fn madvise(address: *mut std::ffi::c_void, length: usize, advice: i32) -> i32;
}

pub struct Lay {
    pub frames: usize,
    pub sums: Vec<Vec<f32>>,
    pub done: Vec<bool>,
    mean: f32,
    deviation: f32,
}

fn weight(at: usize) -> f32 {
    let half = SEGMENT / 2;
    (if at < half { at + 1 } else { SEGMENT - at }) as f32 / half as f32
}

pub fn free(data: &mut [f32]) {
    let range = data.as_mut_ptr_range();
    let from = (range.start as usize).next_multiple_of(PAGE);
    let to = range.end as usize / PAGE * PAGE;
    if to > from {
        unsafe { madvise(from as *mut _, to - from, 7) };
    }
}

impl Lay {
    pub fn new(mix: &[Vec<f32>; 2]) -> Self {
        let frames = mix[0].len();
        let mono = || mix[0].iter().zip(&mix[1]).map(|(l, r)| (*l as f64 + *r as f64) * 0.5);
        let mean = mono().sum::<f64>() / frames as f64;
        let spread = mono().map(|x| (x - mean).powi(2)).sum::<f64>() / (frames as f64 - 1.).max(1.);
        Lay {
            frames,
            sums: (0..6).map(|_| vec![0.; frames]).collect(),
            done: vec![false; frames.div_ceil(STRIDE)],
            mean: mean as f32,
            deviation: (spread.sqrt() as f32).max(1e-8),
        }
    }

    fn length(&self, step: usize) -> usize {
        SEGMENT.min(self.frames - step * STRIDE)
    }

    pub fn silent(&self, step: usize, mix: &[Vec<f32>; 2]) -> bool {
        let from = step * STRIDE;
        mix.iter().all(|side| side[from..from + self.length(step)].iter().all(|x| x.abs() < 1e-5))
    }

    pub fn input(&self, step: usize, mix: &[Vec<f32>; 2], out: &mut [f32]) {
        out.fill(0.);
        let trim = (SEGMENT - self.length(step)) / 2;
        let left = (step * STRIDE) as isize - trim as isize;
        let (from, to) = (left.max(0) as usize, ((left + SEGMENT as isize) as usize).min(self.frames));
        for (side, out) in mix.iter().zip(out.chunks_exact_mut(SEGMENT)) {
            let out = &mut out[(from as isize - left) as usize..];
            for (out, x) in out.iter_mut().zip(&side[from..to]) {
                *out = (x - self.mean) / self.deviation;
            }
        }
    }

    pub fn add(&mut self, step: usize, parts: Option<&[f32]>) {
        if std::mem::replace(&mut self.done[step], true) {
            return;
        }
        let Some(parts) = parts else { return };
        let (from, length, last) = (step * STRIDE, self.length(step), self.done.len() - 1);
        let trim = (SEGMENT - length) / 2;
        let before = if step > 0 { self.length(step - 1) } else { 0 };
        let share = |at: usize| {
            let own = weight(at);
            let mut all = own;
            if step > 0 && at + STRIDE < before {
                all += weight(at + STRIDE);
            }
            if step < last && at >= STRIDE {
                all += weight(at - STRIDE);
            }
            own / all
        };
        let edge = SEGMENT - STRIDE;
        for (sum, part) in self.sums.iter_mut().zip(parts.chunks_exact(SEGMENT)) {
            let to = &mut sum[from..from + length];
            for (at, (sum, x)) in to.iter_mut().zip(&part[trim..]).enumerate() {
                let level = if (edge..STRIDE).contains(&at) { 1. } else { share(at) };
                *sum += x * self.deviation * level;
            }
        }
    }

    pub fn covers(&self, from: usize, to: usize) -> bool {
        let to = to.min(self.frames);
        if from >= to {
            return true;
        }
        let first = (from / STRIDE).saturating_sub(usize::from(from % STRIDE < SEGMENT - STRIDE));
        self.done[first..=(to - 1) / STRIDE].iter().all(|done| *done)
    }

    pub fn needed(&self, from: usize, to: usize) -> std::ops::RangeInclusive<usize> {
        let to = to.min(self.frames).max(1);
        let from = from.min(to - 1);
        (from / STRIDE).saturating_sub(usize::from(from % STRIDE < SEGMENT - STRIDE))..=(to - 1) / STRIDE
    }

    pub fn forget(&mut self, from: usize, to: usize) {
        for sum in &mut self.sums {
            let to = to.min(sum.len());
            if from < to {
                free(&mut sum[from..to]);
            }
        }
    }
}
