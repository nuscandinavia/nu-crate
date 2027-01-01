use crate::bands::{Bank, Four, Number, State};
use crate::wave::Raster;

pub const HOP: usize = 128;
pub const PARTS: usize = 4;
pub const BANDS: usize = 3;
pub const CELL: usize = PARTS * BANDS;
const WARM: usize = 2048;

pub type Levels = [f32; PARTS];

pub fn shares(rate: u32, song: [&[f32]; 2], parts: [&[i16]; 3]) -> Vec<u8> {
    let frames = song[0].len();
    let bank = Bank::<Four>::new(rate as f32);
    let mut state: State<Four> = [[Four::all(0.); 2]; 4];
    let at = |i: usize| {
        let mono = |k: usize| (parts[k][i * 2] as f32 + parts[k][i * 2 + 1] as f32) / 65536.;
        let (vocals, bass, drums) = (mono(0), mono(1), mono(2));
        let whole = (song[0][i] + song[1][i]) * 0.5;
        Four::load([vocals, whole - vocals - bass - drums, bass, drums])
    };
    let warm = WARM.min(frames.saturating_sub(1));
    bank.bucket(&mut state, warm, |j| at(warm - j));
    let mut out = vec![0; frames.div_ceil(HOP) * CELL];
    for (n, cell) in out.chunks_exact_mut(CELL).enumerate() {
        let from = n * HOP;
        let amps = bank.bucket(&mut state, HOP.min(frames - from), |j| at(from + j)).map(Four::values);
        for (amps, cell) in amps.iter().zip(cell.chunks_exact_mut(PARTS)) {
            let whole = amps.iter().map(|x| x * x).sum::<f32>().sqrt();
            for (amp, out) in amps.iter().zip(cell) {
                *out = if whole > 1e-9 { (amp / whole * 255.).round() as u8 } else { 128 };
            }
        }
    }
    out
}

fn energy(cell: &[u8], weights: &Levels) -> [[f32; 2]; BANDS] {
    let mut out = [[0.; 2]; BANDS];
    for (cell, out) in cell.chunks_exact(PARTS).zip(&mut out) {
        for (share, weight) in cell.iter().zip(weights) {
            let power = (*share as f32).powi(2);
            out[0] += power * weight;
            out[1] += power;
        }
    }
    out
}

pub fn outline(shapes: &[u8], bins: &[u8], wide: f64, part: usize, from: f64, step: f64, out: &mut [f32]) {
    let (cells, count) = (shapes.len() / CELL, bins.len() / BANDS);
    let loud = |at: usize| {
        let cell = ((at as f64 + 0.5) * wide / HOP as f64) as usize;
        if cell >= cells {
            return 0.;
        }
        let shares = shapes[cell * CELL..][..CELL].chunks_exact(PARTS).map(|band| band[part] as f32 / 255.);
        bins[at * BANDS..][..BANDS].iter().zip(shares).map(|(bin, share)| (*bin as f32 / 255. * share).powi(2)).sum::<f32>().sqrt()
    };
    for (n, out) in out.iter_mut().enumerate() {
        let (low, high) = (from + n as f64 * step, from + (n + 1) as f64 * step);
        let first = low.round().max(0.) as usize;
        let last = (high.round().max(0.) as usize).max(first + 1).min(count);
        let (mut peak, mut sum) = (0f32, 0f32);
        for at in first..last {
            let loud = loud(at);
            peak = peak.max(loud);
            sum += loud;
        }
        *out = if high <= 0. || first >= last { 0. } else { (peak + sum / (last - first) as f32) / 2. };
    }
}

pub struct Shade<'a> {
    pub shapes: &'a [u8],
    pub levels: Levels,
    pub soft: bool,
}

impl Shade<'_> {
    fn ratios(&self, from: f64, to: f64) -> [f32; BANDS] {
        let count = self.shapes.len() / CELL;
        let weights = self.levels.map(|x| x * x);
        let cell = |at: usize| energy(&self.shapes[at * CELL..][..CELL], &weights);
        let mut sums = [[0f32; 2]; BANDS];
        let mut add = |cell: [[f32; 2]; BANDS], by: f32| {
            for (sum, cell) in sums.iter_mut().zip(cell) {
                sum[0] += cell[0] * by;
                sum[1] += cell[1] * by;
            }
        };
        if count == 0 {
            return [1.; BANDS];
        }
        let (low, high) = (from / HOP as f64, to / HOP as f64);
        if high - low < 1. {
            let middle = ((low + high) / 2. - 0.5).clamp(0., (count - 1) as f64);
            let (first, part) = (middle as usize, middle.fract() as f32);
            add(cell(first), 1. - part);
            add(cell((first + 1).min(count - 1)), part);
        } else {
            let first = (low.round() as usize).min(count - 1);
            for at in first..(high.round() as usize).clamp(first + 1, count) {
                add(cell(at), 1.);
            }
        }
        sums.map(|[part, whole]| if whole > 0. { (part / whole).sqrt() } else { 1. })
    }

    pub fn paint(&self, bins: &[u8], wide: f64, from: usize, out: &mut [u8]) {
        for (n, (bin, out)) in bins.chunks_exact(BANDS).zip(out.chunks_exact_mut(BANDS)).enumerate() {
            let at = (from + n) as f64 * wide;
            let ratios = self.ratios(at, at + wide);
            let sum = bin.iter().map(|x| *x as f32).sum::<f32>();
            let left = bin.iter().zip(ratios).map(|(x, ratio)| *x as f32 * ratio).sum::<f32>();
            let lift = if left > 0. { (left / sum).powf(-0.2) } else { 0. };
            for ((bin, ratio), out) in bin.iter().zip(ratios).zip(out) {
                let part = ratio * lift;
                *out = (*bin as f32 * if self.soft { part.sqrt() } else { part }).round().min(255.) as u8;
            }
        }
    }

    pub fn window(&self, bins: &[u8], raster: &Raster, wide: f64) -> (Vec<u8>, Raster) {
        let count = bins.len() / BANDS;
        let margin = raster.margin();
        let from = ((raster.base - margin).floor().max(0.) as usize).min(count);
        let to = ((raster.base + raster.step * raster.width as f64 + margin).ceil().max(0.) as usize).clamp(from, count);
        let mut out = vec![0; (to - from) * BANDS];
        self.paint(&bins[from * BANDS..to * BANDS], wide, from, &mut out);
        (out, Raster { base: raster.base - from as f64, ..*raster })
    }
}
