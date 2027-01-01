use super::curves::{between, Curves, HOP};
use std::f64::consts::TAU;

const SLOW: f64 = 70.;
const FAST: f64 = 180.;
const RANGE: std::ops::RangeInclusive<f64> = 64.0..=181.0;
const SHARES: [f64; 9] = [1., 2., 0.5, 1.5, 2. / 3., 3., 1. / 3., 4. / 3., 0.75];

#[derive(Clone, Copy, Debug)]
pub struct Pulse {
    pub bpm: f64,
    pub echo: f64,
    pub swing: f64,
}

fn echoes(curve: &[f32], lags: std::ops::RangeInclusive<usize>) -> Vec<f64> {
    let count = curve.len() as f64;
    let mean = curve.iter().map(|v| f64::from(*v)).sum::<f64>() / count.max(1.);
    let flat: Vec<f32> = curve.iter().map(|v| (f64::from(*v) - mean) as f32).collect();
    let spread = flat.iter().map(|v| f64::from(*v * *v)).sum::<f64>();
    lags.map(|lag| {
        let far = flat.get(lag..).unwrap_or_default();
        let mut sums = [0_f32; 8];
        let mut whole = 0.;
        for (a, b) in flat.chunks(4096).zip(far.chunks(4096)) {
            sums.fill(0.);
            for (a, b) in a.chunks(8).zip(b.chunks(8)) {
                a.iter().zip(b).zip(&mut sums).for_each(|((a, b), sum)| *sum += a * b);
            }
            whole += sums.iter().map(|sum| f64::from(*sum)).sum::<f64>();
        }
        if spread > 0. { whole / spread } else { 0. }
    }).collect()
}

fn swing(curve: &[f32], step: f64, bpm: f64) -> f64 {
    let size = ((20. / step) as usize).min(curve.len()).max(1);
    let turn = TAU * bpm / 60. * step;
    let (sin, cos) = turn.sin_cos();
    let (wide_sin, wide_cos) = (TAU / size as f64).sin_cos();
    let mut parts = vec![];
    let mut from = 0;
    while from + size <= curve.len() {
        let (mut re, mut im, mut c, mut s, mut wc, mut ws) = (0., 0., 1., 0., 1., 0.);
        for value in &curve[from..from + size] {
            let weight = (0.5 - 0.5 * wc) * f64::from(*value);
            re += weight * c;
            im += weight * s;
            (c, s) = (c * cos - s * sin, s * cos + c * sin);
            (wc, ws) = (wc * wide_cos - ws * wide_sin, ws * wide_cos + wc * wide_sin);
        }
        parts.push((re * re + im * im).sqrt());
        from += (size / 2).max(1);
    }
    parts.iter().sum::<f64>() / parts.len().max(1) as f64
}

pub fn pulses(curves: &Curves) -> Vec<Pulse> {
    let step = HOP as f64 / curves.rate;
    let lag = |bpm: f64| 60. / bpm / step;
    let (low, high) = (lag(*RANGE.end()).floor() as usize, lag(*RANGE.start()).ceil() as usize);
    let (first, last) = (low.saturating_sub(1).max(1), high + 1);
    if curves.rise.len() < 2 * last {
        return vec![];
    }
    let tight = (lag(FAST).floor() as usize, lag(SLOW).ceil() as usize);
    let echo = echoes(&curves.rise, first..=last);
    let mut found: Vec<Pulse> = vec![];
    for at in 1..echo.len() - 1 {
        let (a, b, c) = (echo[at - 1], echo[at], echo[at + 1]);
        if b <= 0. || b < a || b <= c || !(tight.0..=tight.1).contains(&(first + at)) {
            continue;
        }
        let bend = a - 2. * b + c;
        let off = if bend < 0. { 0.5 * (a - c) / bend } else { 0. };
        let bpm = 60. / ((first + at) as f64 + off) / step;
        for share in SHARES {
            let bpm = bpm * share;
            if RANGE.contains(&bpm) && found.iter().all(|old| (old.bpm / bpm - 1.).abs() > 0.01) {
                let place = lag(bpm) - first as f64;
                let low = place.clamp(0., (echo.len() - 2) as f64) as usize;
                let echo = echo[low] + (echo[low + 1] - echo[low]) * (place - low as f64);
                found.push(Pulse { bpm, echo: echo.max(0.), swing: 0. });
            }
        }
    }
    found.iter_mut().for_each(|pulse| pulse.swing = swing(&curves.rise, step, pulse.bpm));
    found
}

fn comb(curve: &[f32], period: f64, phase: f64) -> f64 {
    let count = ((curve.len() as f64 - 1. - phase) / period).floor().max(0.) as usize + 1;
    (0..count).map(|k| between(curve, phase + k as f64 * period)).sum::<f64>() / count as f64
}

fn best(curve: &[f32], periods: impl Iterator<Item = f64>) -> Option<f64> {
    let loudest = |period: f64| (0..32).map(|k| comb(curve, period, period * f64::from(k) / 32.)).fold(0., f64::max);
    periods.map(|period| (period, loudest(period))).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(period, _)| period)
}

pub fn sharpen(curves: &Curves, bpm: f64) -> Option<(f64, f64)> {
    let curve = &curves.rise;
    let step = HOP as f64 / curves.rate;
    let rough = 60. / bpm / step;
    let period = best(curve, (-50..=50).map(|k| rough + f64::from(k) * 0.02))?;
    let period = best(curve, (-15..=15).map(|k| period + f64::from(k) * 0.002))?;
    let values: Vec<f64> = (0..64).map(|k| comb(curve, period, period * f64::from(k) / 64.)).collect();
    let at = (0..64).max_by(|a, b| values[*a].total_cmp(&values[*b]))?;
    let (a, b, c) = (values[(at + 63) % 64], values[at], values[(at + 1) % 64]);
    let bend = a - 2. * b + c;
    let off = if bend < 0. { 0.5 * (a - c) / bend } else { 0. };
    let phase = (at as f64 + off) / 64. * period;
    Some((period * step, (phase * HOP as f64 + 512.) / curves.rate))
}
