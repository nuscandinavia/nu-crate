use super::{
    curves::{Curves, COLOR_HOP, HOP},
    pulse::Pulse,
    weights::TEMPO,
};
use realfft::RealFftPlanner;
use std::f64::consts::TAU;

const GROUPS: [std::ops::Range<usize>; 4] = [0..3, 3..7, 7..10, 10..12];
const LAGS: [f64; 6] = [0.5, 0.75, 1., 2., 3., 4.];
const SLOWEST: f64 = 60.;
const HILLS: usize = 14;
const FIRST: f64 = 65.;
const LAST: f64 = 200.;
const TURNS: [f64; 7] = [0.5, 0.75, 1., 1.5, 2., 3., 4.];
const PAD: usize = 8192;
const KNOWN: f64 = 1.5;
pub const SIZE: usize = 2 + (LAGS.len() + TURNS.len()) * (GROUPS.len() + 1) + HILLS;

struct Feel {
    echoes: Vec<(f64, Vec<f32>)>,
    turns: Vec<(f64, Vec<f32>)>,
}

fn turns(curve: &[f32], step: f64) -> Vec<f32> {
    let size = ((20. / step) as usize).min(curve.len()).min(PAD).max(1);
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(PAD);
    let (mut input, mut out, mut work) = (fft.make_input_vec(), fft.make_output_vec(), fft.make_scratch_vec());
    let window: Vec<f32> = (0..size).map(|at| (0.5 - 0.5 * (TAU * at as f64 / size as f64).cos()) as f32).collect();
    let mut sums = vec![0_f32; out.len()];
    let mut from = 0;
    while from + size <= curve.len() {
        let part = &curve[from..from + size];
        let mean = part.iter().sum::<f32>() / size as f32;
        input.fill(0.);
        input.iter_mut().zip(part).zip(&window).for_each(|((to, value), shape)| *to = (value - mean) * shape);
        if fft.process_with_scratch(&mut input, &mut out, &mut work).is_ok() {
            sums.iter_mut().zip(&out).for_each(|(sum, bin)| *sum += (bin.re * bin.re + bin.im * bin.im).sqrt());
        }
        from += (size / 2).max(1);
    }
    let bin = 1. / (step * PAD as f64);
    let (low, high) = ((0.5 / bin) as usize, ((12. / bin) as usize).min(sums.len()));
    let mean = sums[low..high].iter().sum::<f32>() / (high - low) as f32;
    if mean > 0. {
        sums.iter_mut().for_each(|sum| *sum /= mean);
    }
    sums
}

fn echo(curve: &[f32], most: usize) -> Vec<f32> {
    let mean = curve.iter().map(|value| f64::from(*value)).sum::<f64>() / curve.len().max(1) as f64;
    let flat: Vec<f32> = curve.iter().map(|value| (f64::from(*value) - mean) as f32).collect();
    let sum = |lag: usize| {
        let far = flat.get(lag..).unwrap_or_default();
        flat.chunks(1024).zip(far.chunks(1024)).map(|(a, b)| {
            let mut sums = [0_f32; 8];
            for (a, b) in a.chunks(8).zip(b.chunks(8)) {
                a.iter().zip(b).zip(&mut sums).for_each(|((a, b), sum)| *sum += a * b);
            }
            f64::from(sums.iter().sum::<f32>())
        }).sum::<f64>()
    };
    let whole = sum(0);
    (0..=most).map(|lag| if whole > 0. { (sum(lag) / whole) as f32 } else { 0. }).collect()
}

impl Feel {
    fn new(curves: &Curves) -> Self {
        let longest = 4. * 60. / SLOWEST;
        let color = COLOR_HOP as f64 / curves.rate;
        let step = 2. * HOP as f64 / curves.rate;
        let pairs: Vec<f32> = curves.rise.chunks(2).map(|pair| pair.iter().sum()).collect();
        let mut echoes = vec![(step, echo(&pairs, (longest / step) as usize + 2))];
        let mut spins = vec![(1. / (step * PAD as f64), turns(&pairs, step))];
        for group in GROUPS {
            let rises: Vec<f32> = curves.colors.windows(2).map(|pair| group.clone().map(|band| (pair[1][band] - pair[0][band]).clamp(0., 4.)).sum()).collect();
            echoes.push((color, echo(&rises, (longest / color) as usize + 2)));
            spins.push((1. / (color * PAD as f64), turns(&rises, color)));
        }
        Self { echoes, turns: spins }
    }

    fn of(&self, pulse: &Pulse, most: (f64, f64)) -> [f64; SIZE] {
        let mut out = [0.; SIZE];
        out[0] = (pulse.echo / most.0 + 0.01).ln();
        out[1] = (pulse.swing / most.1 + 0.01).ln();
        let beat = 60. / pulse.bpm;
        let mut at = 2;
        for (step, echo) in &self.echoes {
            for lag in LAGS {
                let place = (lag * beat / step).round() as usize;
                out[at] = echo.get(place.saturating_sub(1)..(place + 2).min(echo.len())).unwrap_or_default().iter().copied().fold(-1., f32::max).into();
                at += 1;
            }
        }
        for (bin, sums) in &self.turns {
            for turn in TURNS {
                let place = (turn / beat / bin).round() as usize;
                let most = sums.get(place.saturating_sub(2)..(place + 3).min(sums.len())).unwrap_or_default().iter().copied().fold(0., f32::max);
                out[at] = (f64::from(most) + 0.2).ln();
                at += 1;
            }
        }
        let wide = (LAST / FIRST).ln() / (HILLS - 1) as f64;
        for hill in 0..HILLS {
            let far = ((pulse.bpm / FIRST).ln() - hill as f64 * wide) / wide;
            out[at + hill] = (-0.5 * far * far).exp();
        }
        out
    }
}

pub fn features(curves: &Curves, pulses: &[Pulse]) -> Vec<[f64; SIZE]> {
    let most = |pick: fn(&Pulse) -> f64| pulses.iter().map(pick).fold(f64::MIN_POSITIVE, f64::max);
    let most = (most(|pulse| pulse.echo), most(|pulse| pulse.swing));
    let feel = Feel::new(curves);
    pulses.iter().map(|pulse| feel.of(pulse, most)).collect()
}

pub fn choose(curves: &Curves, pulses: &[Pulse], told: f64) -> Option<(f64, f64)> {
    let scores: Vec<f64> = features(curves, pulses).iter().zip(pulses).map(|(row, pulse)| {
        let known = told > 0. && (pulse.bpm / told - 1.).abs() < 0.015;
        super::sum(row, &TEMPO) + if known { KNOWN } else { 0. }
    }).collect();
    let (at, chance) = super::likely(&scores)?;
    Some((pulses[at].bpm, chance))
}
