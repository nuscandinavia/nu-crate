mod curves;
mod feel;
mod line;
mod place;
mod pulse;
mod weights;

pub use curves::Curves;
use curves::Ear;

const LISTEN: u64 = 900;
const START: f64 = 0.004;
const SURE: f64 = 0.8;
const HITS: f64 = 0.2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub bpm: f64,
    pub first: f64,
    pub sure: bool,
}

pub struct Tempo {
    ear: Ear,
    most: u64,
    held: u64,
}

pub struct Study {
    pub tempos: Vec<(f64, Vec<f64>)>,
    pub half: f64,
    pub start: f64,
    pub places: Vec<Vec<f64>>,
}

fn neat(bpm: f64) -> f64 {
    let near = bpm.round();
    if (bpm - near).abs() < 0.02 { near } else { (bpm * 100.).round() / 100. }
}

fn sum(row: &[f64], weights: &[f64]) -> f64 {
    row.iter().zip(weights).map(|(value, weight)| value * weight).sum()
}

fn likely(scores: &[f64]) -> Option<(usize, f64)> {
    let at = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b]).then(b.cmp(a)))?;
    Some((at, 1. / scores.iter().map(|score| (score - scores[at]).exp()).sum::<f64>()))
}

fn opened(curves: &Curves, one: f64, beat: f64) -> f64 {
    let near = one.rem_euclid(beat);
    let off = near.min(beat - near);
    let loud = |to: usize| {
        let part = &curves.attack[..to.min(curves.attack.len())];
        (part.iter().map(|v| f64::from(*v * *v)).sum::<f64>() / part.len().max(1) as f64).sqrt()
    };
    let (start, whole) = (loud(1), loud(15));
    if off <= START && start >= 0.1 * whole && start > 1e-5 {
        one - if near <= START { near } else { near - beat }
    } else {
        one
    }
}

pub fn find(curves: &Curves, told: f64) -> Option<Found> {
    let (tempo, chance) = feel::choose(curves, &pulse::pulses(curves), told)?;
    let (beat, phase) = pulse::sharpen(curves, tempo)?;
    let lines = line::lines(curves, beat, phase);
    let line = if lines[1].height > lines[0].height { lines[1] } else { lines[0] };
    let bpm = neat(60. / line.beat);
    if !(20.0..=400.0).contains(&bpm) {
        return None;
    }
    let one = opened(curves, place::first(curves, &lines), line.beat);
    let long = 4. * line.beat;
    let middle = one + ((curves.seconds() / 2. - one) / long).round() * long;
    let bar = 240. / bpm;
    let first = middle.rem_euclid(bar);
    Some(Found { bpm, first: if bar - first < 0.002 { 0. } else { first }, sure: chance >= SURE && line.share >= HITS })
}

pub fn study(curves: &Curves, bpm: f64) -> Option<Study> {
    let pulses = pulse::pulses(curves);
    let tempos = feel::features(curves, &pulses).iter().zip(&pulses).map(|(row, pulse)| (pulse.bpm, row.to_vec())).collect();
    let near = pulses.iter().min_by(|a, b| (a.bpm / bpm - 1.).abs().total_cmp(&(b.bpm / bpm - 1.).abs()))?;
    let (beat, phase) = pulse::sharpen(curves, near.bpm)?;
    let lines = line::lines(curves, beat, phase);
    let line = if lines[1].height > lines[0].height { lines[1] } else { lines[0] };
    let places = place::features(curves, &line).iter().map(|row| row.to_vec()).collect();
    Some(Study { tempos, half: line.beat / 2., start: line.start, places })
}

impl Tempo {
    pub fn new(rate: u32) -> Self {
        Self { ear: Ear::new(rate), most: LISTEN * u64::from(rate), held: 0 }
    }

    pub fn push(&mut self, samples: &[f32]) {
        if self.held < self.most {
            self.held += samples.len() as u64;
            self.ear.push(samples);
        }
    }

    pub fn curves(self) -> Curves {
        self.ear.curves()
    }

    pub fn finish(self, told: f64) -> Option<Found> {
        find(&self.curves(), told)
    }
}

#[cfg(test)]
mod tests;
