use realfft::{num_complex::Complex, RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const HOP: usize = 256;
const RISE: usize = 1024;
const LOW: usize = 4096;
const COLOR: usize = 2048;
pub const COLOR_HOP: usize = COLOR / 4;
const EDGES: [f64; 13] = [40., 65., 100., 160., 250., 400., 630., 1000., 1600., 2500., 4000., 6300., 10_000.];

pub type Color = [f32; 12];

struct Filter {
    c: [f64; 5],
    z: [f64; 2],
}

impl Filter {
    fn new(cut: f64, rate: f64, high: bool) -> Self {
        let turn = std::f64::consts::TAU * (cut / rate).min(0.49);
        let (sin, cos) = turn.sin_cos();
        let width = sin * std::f64::consts::FRAC_1_SQRT_2;
        let side = if high { (1. + cos) / 2. } else { (1. - cos) / 2. };
        let middle = if high { -2. * side } else { 2. * side };
        let whole = 1. + width;
        Self { c: [side / whole, middle / whole, side / whole, -2. * cos / whole, (1. - width) / whole], z: [0.; 2] }
    }

    fn run(&mut self, x: f64) -> f64 {
        let [a, b, c, d, e] = self.c;
        let y = a * x + self.z[0];
        self.z = [b * x - d * y + self.z[1], c * x - e * y];
        y
    }
}

struct Frames {
    size: usize,
    hop: usize,
    held: Vec<f32>,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    out: Vec<Complex<f32>>,
    work: Vec<Complex<f32>>,
}

impl Frames {
    fn new(planner: &mut RealFftPlanner<f32>, size: usize, hop: usize) -> Self {
        let fft = planner.plan_fft_forward(size);
        let window = (0..size).map(|at| (0.5 - 0.5 * (std::f64::consts::TAU * at as f64 / size as f64).cos()) as f32).collect();
        Self { size, hop, held: vec![], window, input: fft.make_input_vec(), out: fft.make_output_vec(), work: fft.make_scratch_vec(), fft }
    }

    fn push(&mut self, samples: &[f32], told: &mut dyn FnMut(&[Complex<f32>])) {
        self.held.extend_from_slice(samples);
        let mut at = 0;
        while at + self.size <= self.held.len() {
            let frame = &self.held[at..at + self.size];
            self.input.iter_mut().zip(frame).zip(&self.window).for_each(|((to, from), shape)| *to = from * shape);
            if self.fft.process_with_scratch(&mut self.input, &mut self.out, &mut self.work).is_ok() {
                told(&self.out);
            }
            at += self.hop;
        }
        self.held.drain(..at.min(self.held.len()));
    }
}

#[derive(Default)]
struct Rise {
    last: Vec<f32>,
    out: Vec<f32>,
}

impl Rise {
    fn add(&mut self, bins: &[Complex<f32>]) {
        let fresh = self.last.len() != bins.len();
        self.last.resize(bins.len(), 0.);
        let mut sum = [0_f32; 8];
        for (last, bins) in self.last.chunks_mut(8).zip(bins.chunks(8)) {
            for ((last, bin), sum) in last.iter_mut().zip(bins).zip(&mut sum) {
                let now = (bin.re * bin.re + bin.im * bin.im).sqrt();
                *sum += (now - *last).max(0.);
                *last = now;
            }
        }
        self.out.push(if fresh { 0. } else { sum.iter().sum() });
    }

    fn curve(self) -> Vec<f32> {
        let mut sums = Vec::with_capacity(self.out.len() + 1);
        sums.push(0_f64);
        for value in &self.out {
            sums.push(sums[sums.len() - 1] + f64::from(*value));
        }
        let mean = |at: usize| {
            let (from, to) = (at.saturating_sub(16), (at + 16).min(self.out.len()));
            (sums[to] - sums[from]) / (to - from) as f64
        };
        let mut out: Vec<f32> = self.out.iter().enumerate().map(|(at, value)| (f64::from(*value) - mean(at)).max(0.) as f32).collect();
        let most = out.iter().copied().fold(0., f32::max);
        if most > 0. {
            out.iter_mut().for_each(|value| *value /= most);
        }
        out
    }
}

pub struct Ear {
    rate: u32,
    count: u64,
    rise: (Frames, Rise),
    low: (Frames, Rise, [Filter; 2], usize, usize),
    color: (Frames, Vec<Color>, Vec<(usize, usize)>),
    attack: ([Filter; 2], Vec<f32>, f64, usize),
    small: Vec<f32>,
}

pub struct Curves {
    pub rate: f64,
    pub count: u64,
    pub rise: Vec<f32>,
    pub kick: Vec<f32>,
    pub attack: Vec<f32>,
    pub colors: Vec<Color>,
}

impl Ear {
    pub fn new(rate: u32) -> Self {
        let hertz = f64::from(rate.max(1));
        let mut planner = RealFftPlanner::new();
        let step = (0..=6).map(|power| 1_usize << power).rfind(|step| hertz / *step as f64 >= 800.).unwrap_or(1);
        let bin = |edge: f64| ((edge * COLOR as f64 / hertz).ceil() as usize).min(COLOR / 2 + 1);
        Self {
            rate,
            count: 0,
            rise: (Frames::new(&mut planner, RISE, HOP), Rise::default()),
            low: (Frames::new(&mut planner, LOW / step, HOP / step), Rise::default(), [(); 2].map(|()| Filter::new(200., hertz, false)), step, 0),
            color: (Frames::new(&mut planner, COLOR, COLOR_HOP), vec![], EDGES.windows(2).map(|edges| (bin(edges[0]), bin(edges[1]))).collect()),
            attack: ([Filter::new(900., hertz, true), Filter::new(9000., hertz, false)], vec![], 0., 0),
            small: vec![],
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        self.count += samples.len() as u64;
        let (frames, rise) = &mut self.rise;
        frames.push(samples, &mut |bins| rise.add(bins));

        let (frames, rise, [one, two], step, phase) = &mut self.low;
        self.small.clear();
        for sample in samples {
            let value = two.run(one.run(f64::from(*sample)));
            if *phase == 0 {
                self.small.push(value as f32);
            }
            *phase = (*phase + 1) % *step;
        }
        let top = (200. * LOW as f64 / f64::from(self.rate)) as usize + 1;
        frames.push(&self.small, &mut |bins| rise.add(&bins[..top.min(bins.len())]));

        let (frames, colors, bands) = &mut self.color;
        frames.push(samples, &mut |bins| {
            let mut color = [0.; 12];
            for (value, (from, to)) in color.iter_mut().zip(bands.iter()) {
                let energy: f32 = bins[*from..(*to).max(*from)].iter().map(|bin| bin.re * bin.re + bin.im * bin.im).sum();
                *value = (energy + 1e-6).ln();
            }
            colors.push(color);
        });

        let ([high, low], out, sum, held) = &mut self.attack;
        let size = (self.rate / 1000).max(1) as usize;
        for sample in samples {
            let value = low.run(high.run(f64::from(*sample)));
            *sum += value * value;
            *held += 1;
            if *held == size {
                out.push((*sum / size as f64).sqrt() as f32);
                (*sum, *held) = (0., 0);
            }
        }
    }

    pub fn curves(self) -> Curves {
        let mut kick = self.low.1.curve();
        let mut tops: Vec<f32> = kick.windows(3).filter(|v| v[1] > v[0] && v[1] >= v[2]).map(|v| v[1]).collect();
        if tops.len() >= 16 {
            tops.sort_unstable_by(f32::total_cmp);
            let level = tops[(tops.len() * 98 / 100).min(tops.len() - 1)];
            if level > 0. {
                kick.iter_mut().for_each(|value| *value /= level);
            }
        }
        Curves { rate: self.rate.into(), count: self.count, rise: self.rise.1.curve(), kick, attack: self.attack.1, colors: self.color.1 }
    }
}

pub fn between(curve: &[f32], at: f64) -> f64 {
    if at < 0. {
        return 0.;
    }
    let low = at as usize;
    match (curve.get(low), curve.get(low + 1)) {
        (Some(a), Some(b)) => f64::from(*a) + (f64::from(*b) - f64::from(*a)) * (at - low as f64),
        _ => 0.,
    }
}

pub struct Hit {
    pub at: f64,
    pub height: f64,
}

impl Curves {
    pub fn seconds(&self) -> f64 {
        self.count as f64 / self.rate
    }

    pub fn rise_at(&self, seconds: f64) -> f64 {
        (seconds * self.rate - RISE as f64 / 2.) / HOP as f64
    }

    pub fn kick_at(&self, seconds: f64) -> f64 {
        (seconds * self.rate - LOW as f64 / 2.) / HOP as f64
    }

    pub fn color_at(&self, seconds: f64) -> f64 {
        (seconds * self.rate - COLOR as f64 / 2.) / COLOR_HOP as f64
    }

    pub fn grain(&self) -> f64 {
        (self.rate / 1000.).floor().max(1.) / self.rate
    }

    pub fn hit(&self, near: f64, wide: f64) -> Option<Hit> {
        let grain = self.grain();
        let from = ((near - wide) / grain - 0.5).ceil().max(0.) as usize;
        let to = (((near + wide) / grain - 0.5).floor().max(0.) as usize + 1).min(self.attack.len());
        let part = self.attack.get(from..to).filter(|part| part.len() >= 4)?;
        let mut rises = [0_f32; 64];
        let rises = &mut rises[..(part.len() - 1).min(64)];
        rises.iter_mut().zip(part.windows(2)).for_each(|(rise, pair)| *rise = pair[1] - pair[0]);
        let steep = rises.iter().copied().fold(0., f32::max);
        let mut sizes = [0_f32; 64];
        let sizes = &mut sizes[..rises.len()];
        sizes.iter_mut().zip(rises.iter()).for_each(|(size, rise)| *size = rise.abs());
        sizes.sort_unstable_by(f32::total_cmp);
        if steep <= 0. || steep < 4. * sizes[sizes.len() / 2] {
            return None;
        }
        let time = |at: usize| ((from + at) as f64 + 0.5) * grain;
        let mut first = (0..rises.len()).filter(|at| rises[*at] >= steep / 2.).min_by(|a, b| (time(*a) + grain / 2. - near).abs().total_cmp(&(time(*b) + grain / 2. - near).abs()))?;
        let peak = first;
        while first > 0 && rises[first - 1] > steep / 10. {
            first -= 1;
        }
        let top = part[peak + 1..].iter().copied().fold(0., f32::max);
        Some(Hit { at: time(first), height: f64::from(top - part[first]) })
    }
}
