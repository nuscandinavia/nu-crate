pub const RATE: f64 = 11025.;
const RISES: usize = 14;
const FALLS: usize = 6;
const HOLD: f32 = 0.5;
const LEAST: f32 = 0.8;
const APART: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub beat: usize,
    pub change: f32,
    pub low: [f32; 2],
    pub high: [f32; 2],
    pub voice: [f32; 2],
}

#[derive(Clone, Debug, Default)]
pub struct Shape {
    pub low: Vec<f32>,
    pub high: Vec<f32>,
    pub voice: Vec<f32>,
    pub turns: Vec<Turn>,
}

struct Pass {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Pass {
    fn new(at: f64, q: f64, high: bool) -> Self {
        let w = std::f64::consts::TAU * at / RATE;
        let (alpha, cos) = (w.sin() / (2. * q), w.cos());
        let side = if high { (1. + cos) / 2. } else { (1. - cos) / 2. };
        let a0 = 1. + alpha;
        let middle = if high { -2. * side } else { 2. * side };
        Self { b: [side / a0, middle / a0, side / a0], a: [-2. * cos / a0, (1. - alpha) / a0], x: [0.; 2], y: [0.; 2] }
    }

    fn step(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

fn levels(power: &[f64]) -> Vec<f32> {
    let mut sorted = power.to_vec();
    sorted.sort_by(f64::total_cmp);
    let top = sorted.get(sorted.len() * 95 / 100).copied().unwrap_or(0.).max(1e-12);
    power.iter().map(|p| (9. + 10. * (p / top).max(1e-9).log10() / 4.).clamp(0., 9.) as f32).collect()
}

fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}

fn round_a_beat(x: &[f32], beat: usize, wide: usize) -> [f32; 2] {
    [mean(&x[beat.saturating_sub(wide)..beat]), mean(&x[beat..(beat + wide).min(x.len())])]
}

impl Shape {
    pub fn new(sound: &[f32], bpm: f64, downbeat: f64, voice: &str, loose: bool) -> Option<Self> {
        let period = 60. / bpm;
        let start = downbeat.rem_euclid(4. * period);
        let count = ((sound.len() as f64 / RATE - start) / period).floor();
        if !(40. ..=400.).contains(&bpm) || !downbeat.is_finite() || !(32. ..20000.).contains(&count) {
            return None;
        }
        let count = count as usize;
        let mut lows = [Pass::new(130., 0.541, false), Pass::new(130., 1.307, false)];
        let mut highs = Pass::new(2500., 0.707, true);
        let (mut low, mut high) = (vec![0f64; count], vec![0f64; count]);
        for (n, x) in sound.iter().enumerate() {
            let x = f64::from(*x);
            let deep = lows.iter_mut().fold(x, |x, pass| pass.step(x));
            let air = highs.step(x);
            let beat = (n as f64 / RATE - start) / period;
            if beat >= 0. && (beat as usize) < count {
                low[beat as usize] += deep * deep;
                high[beat as usize] += air * air;
            }
        }
        let bins = voice.as_bytes();
        let sung = |beat: usize| {
            let at = |beat: usize| ((start + beat as f64 * period) * 44100. / 10240.) as usize;
            let part = bins.get(at(beat).min(bins.len())..at(beat + 1).max(at(beat) + 1).min(bins.len())).unwrap_or_default();
            9. * part.iter().filter(|b| *b & 1 != 0).count() as f32 / part.len().max(1) as f32
        };
        let mut shape = Self { low: levels(&low), high: levels(&high), voice: (0..count).map(sung).collect(), turns: vec![] };
        shape.turns = shape.find(loose, RISES, FALLS);
        Some(shape)
    }

    pub fn turn(&self, beat: usize) -> Turn {
        let part = |x: &[f32], wide: usize| {
            let [a, b] = round_a_beat(x, beat, wide);
            b - a
        };
        let change = |x: &[f32]| 0.6 * part(x, 16) + 0.4 * part(x, 4);
        let sides = |x: &[f32]| round_a_beat(x, beat, 16);
        Turn { beat, change: change(&self.low) + 0.5 * change(&self.high), low: sides(&self.low), high: sides(&self.high), voice: sides(&self.voice) }
    }

    fn snapped(&self, turn: &Turn, sign: f32) -> Turn {
        let near = [turn.beat / 4 * 4, turn.beat.div_ceil(4) * 4].into_iter().filter(|beat| beat.abs_diff(turn.beat) <= 2 && *beat + 4 < self.low.len()).map(|beat| self.turn(beat));
        near.max_by(|a, b| (a.change * sign).total_cmp(&(b.change * sign))).filter(|bar| bar.change * sign >= HOLD * turn.change * sign).unwrap_or_else(|| turn.clone())
    }

    pub fn find(&self, loose: bool, rises: usize, falls: usize) -> Vec<Turn> {
        let count = self.low.len();
        let all: Vec<Turn> = (4..count.saturating_sub(8)).map(|beat| self.turn(beat)).collect();
        let pick = |sign: f32, limit: usize| {
            let top = |at: usize| all[at.saturating_sub(APART - 1)..(at + APART).min(all.len())].iter().all(|other| other.change * sign <= all[at].change * sign);
            let mut ranked: Vec<&Turn> = (0..all.len()).filter(|at| all[*at].change * sign > LEAST && top(*at)).map(|at| &all[at]).collect();
            ranked.sort_by(|a, b| (b.change * sign).total_cmp(&(a.change * sign)).then(a.beat.cmp(&b.beat)));
            let mut kept: Vec<Turn> = vec![];
            for turn in ranked {
                let bar = self.snapped(turn, sign);
                for turn in if loose && bar.beat != turn.beat { vec![bar, turn.clone()] } else { vec![bar] } {
                    if kept.len() < limit && kept.iter().all(|other| other.beat != turn.beat) {
                        kept.push(turn);
                    }
                }
            }
            kept
        };
        let mut turns = pick(1., rises);
        for turn in pick(-1., falls) {
            if turns.iter().all(|other| other.beat != turn.beat) {
                turns.push(turn);
            }
        }
        turns.sort_by_key(|turn| turn.beat);
        turns
    }

    pub fn line(x: &[f32]) -> String {
        x.chunks(16).map(|part| char::from(b'0' + mean(part).round().clamp(0., 9.) as u8)).collect()
    }

    pub fn beats(&self) -> usize {
        self.low.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn made(parts: &[(usize, f32, f32)], bpm: f64, first: f64) -> Vec<f32> {
        let period = 60. / bpm;
        let beats: usize = parts.iter().map(|part| part.0).sum();
        let mut noise = 1u32;
        (0..((first + beats as f64 * period) * RATE) as usize)
            .map(|n| {
                let t = n as f64 / RATE;
                let mut beat = ((t - first) / period).max(0.) as usize;
                let part = parts.iter().find(|part| if beat < part.0 { true } else { beat -= part.0; false }).unwrap_or(&parts[parts.len() - 1]);
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                let hiss = (noise >> 16) as f32 / 32768. - 1.;
                (t * 55. * std::f64::consts::TAU).sin() as f32 * part.1 + hiss * part.2
            })
            .collect()
    }

    #[test]
    fn the_big_changes_are_found_on_the_beat() {
        let sound = made(&[(64, 0.02, 0.02), (64, 0.6, 0.1), (64, 0.03, 0.05), (64, 0.6, 0.1), (32, 0.02, 0.02)], 128., 0.2);
        let shape = Shape::new(&sound, 128., 0.2, &"0".repeat(900), true).unwrap();
        let of = |sign: f32| shape.turns.iter().filter(|turn| turn.change * sign > 2.).map(|turn| turn.beat).collect::<Vec<_>>();
        assert_eq!((of(1.), of(-1.)), (vec![64, 192], vec![128, 256]));
        assert_eq!(Shape::line(&shape.low).len(), 18);
        assert!(Shape::new(&sound, f64::NAN, 0., "", false).is_none() && Shape::new(&sound[..2000], 128., 0., "", false).is_none());
    }
}
