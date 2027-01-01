use std::f64::consts::PI;

const CENTER: f64 = 0.01;
const DAMPING: f64 = 1.0 / 0.7;
const GLIDE: f64 = 0.1;
const FADE: f64 = 0.06;
const SHUT: f64 = 0.9;

const SHUTTER: f64 = 0.012;
const SHARPEST: f64 = 4.0;
const RISE: f64 = 0.25;

pub(crate) fn opening(knob: f64) -> f64 {
    ((1.0 - knob.abs()) / (1.0 - SHUT)).clamp(0.0, 1.0)
}

fn cutoff(travel: f64) -> f64 {
    60.0 * (8.312 * travel).exp2()
}

fn damping(knob: f64, resonance: f64) -> f64 {
    let near = ((knob.abs() - CENTER).min(1.0 - knob.abs()) / RISE).clamp(0.0, 1.0);
    let share = resonance * near * near * (3.0 - 2.0 * near);
    if share == 0.0 { DAMPING } else { DAMPING * (SHARPEST * DAMPING).powf(-share) }
}

#[no_mangle]
pub(crate) extern "C" fn nu_mix_filter_level(knob: f64, resonance: f64, hertz: f64) -> f64 {
    let (low, resonance) = (knob < 0.0, if resonance.is_finite() { resonance.clamp(0.0, 1.0) } else { 0.0 });
    let ratio = hertz / cutoff(if low { (1.0 + knob).min(1.0 - CENTER) } else { knob.clamp(CENTER, 0.984) });
    let square = ratio * ratio;
    let size = (1.0 - square).hypot(damping(knob, resonance) * ratio);
    20.0 * (if low { 1.0 } else { square } / size).log10()
}

fn audible(value: f64) -> f64 {
    if value.abs() > 1e-30 {
        value
    } else {
        0.0
    }
}

#[derive(Default)]
struct Side {
    gains: [f64; 3],
    damping: f64,
    band: [f64; 2],
    low: [f64; 2],
    wet: f64,
}

impl Side {
    fn tune(&mut self, travel: f64, rate: f64, damping: f64) {
        let g = (PI * (cutoff(travel) / rate).min(0.45)).tan();
        let a = 1.0 / (1.0 + g * (g + damping));
        self.damping = damping;
        self.gains = [a, g * a, g * g * a];
    }

    fn fade(&mut self, on: bool, step: f64) -> bool {
        self.wet += (f64::from(on) - self.wet).clamp(-step, step);
        if self.wet == 0.0 {
            self.band = [0.0; 2];
            self.low = [0.0; 2];
        }
        self.wet > 0.0
    }

    fn tick(&mut self, lane: usize, input: f64) -> (f64, f64) {
        let [a, b, c] = self.gains;
        let high = input - self.low[lane];
        let band = a * self.band[lane] + b * high;
        let low = self.low[lane] + b * self.band[lane] + c * high;
        self.band[lane] = audible(2.0 * band - self.band[lane]);
        self.low[lane] = audible(2.0 * low - self.low[lane]);
        (low, input - self.damping * band - low)
    }
}

#[derive(Default)]
pub(crate) struct State {
    rate: f64,
    knob: f64,
    target: f64,
    step: f64,
    left: u32,
    bend: [f64; 3],
    bends: u32,
    open: f64,
    low: Side,
    high: Side,
}

impl State {
    pub(crate) fn new(rate: f64, target: f64) -> Self {
        let mut state = State { rate, ..Default::default() };
        state.settle(target);
        state
    }

    pub(crate) fn target(&self) -> f64 {
        self.target
    }

    pub(crate) fn resonance(&self) -> f64 {
        self.bend[1]
    }

    pub(crate) fn sharpen(&mut self, target: f64, sounds: bool) {
        let target = if target.is_finite() { target.clamp(0.0, 1.0) } else { 0.0 };
        if !sounds || self.idle() {
            self.bend = [target, target, 0.0];
            self.bends = 0;
            self.tune();
        } else if target != self.bend[1] {
            self.bends = (GLIDE * self.rate) as u32;
            self.bend = [self.bend[0], target, (target - self.bend[0]) / self.bends as f64];
        }
    }

    fn tune(&mut self) {
        let damping = damping(self.knob, self.bend[0]);
        self.low.tune((1.0 + self.knob).min(1.0 - CENTER), self.rate, damping);
        self.high.tune(self.knob.clamp(CENTER, 0.984), self.rate, damping);
    }

    pub(crate) fn settle(&mut self, target: f64) {
        self.knob = target;
        self.target = target;
        self.left = 0;
        self.open = opening(target);
        self.low = Side::default();
        self.high = Side::default();
        self.low.wet = f64::from(target < -CENTER);
        self.high.wet = f64::from(target > CENTER);
        self.tune();
    }

    pub(crate) fn aim(&mut self, target: f64) {
        if target != self.target {
            self.target = target;
            self.left = (GLIDE * self.rate) as u32;
            self.step = (target - self.knob) / self.left as f64;
        }
    }

    fn idle(&self) -> bool {
        self.left == 0 && self.knob.abs() <= CENTER && self.low.wet + self.high.wet == 0.0 && self.open == 1.0
    }

    pub(crate) unsafe fn render(&mut self, lanes: &[*mut f32], frames: usize) {
        if self.idle() {
            return;
        }
        let step = 1.0 / (FADE * self.rate);
        let shutter = 1.0 / (SHUTTER * self.rate);
        for i in 0..frames {
            if self.left > 0 || self.bends > 0 {
                if self.left > 0 {
                    self.left -= 1;
                    self.knob = self.target - self.step * self.left as f64;
                }
                if self.bends > 0 {
                    self.bends -= 1;
                    self.bend[0] = self.bend[1] - self.bend[2] * self.bends as f64;
                }
                self.tune();
            }
            let low = self.low.fade(self.knob < -CENTER, step);
            let high = self.high.fade(self.knob > CENTER, step);
            self.open += (opening(self.knob) - self.open).clamp(-shutter, shutter);
            let level = self.open * self.open * (3.0 - 2.0 * self.open);
            for (lane, data) in lanes.iter().enumerate() {
                let sample = data.add(i);
                let input = *sample as f64;
                let mut output = input;
                if low {
                    output += self.low.wet * (self.low.tick(lane, input).0 - input);
                }
                if high {
                    output += self.high.wet * (self.high.tick(lane, input).1 - input);
                }
                *sample = (output * level) as f32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [f64; 4] = [44_100.0, 48_000.0, 88_200.0, 96_000.0];

    fn run(state: &mut State, samples: &mut [f32]) {
        unsafe { state.render(&[samples.as_mut_ptr()], samples.len()) }
    }

    fn noise(count: usize) -> Vec<f32> {
        let mut seed = 1u32;
        (0..count)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                seed as f32 / u32::MAX as f32 * 2.0 - 1.0
            })
            .collect()
    }

    fn impulse(rate: f64, knob: f64) -> Vec<f32> {
        let mut samples = vec![0.0; 32_768];
        samples[0] = 1.0;
        run(&mut State::new(rate, knob), &mut samples);
        samples
    }

    fn decibels(impulse: &[f32], rate: f64, frequency: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in impulse.iter().enumerate() {
            let (sin, cos) = (2.0 * PI * frequency * i as f64 / rate).sin_cos();
            re += v as f64 * cos;
            im += v as f64 * sin;
        }
        10.0 * (re * re + im * im).log10()
    }

    #[test]
    fn response_matches_engine_at_resonance_zero() {
        let measured = [
            (44_100.0, -1, 25, [-0.04, -3.72, -29.17, -53.69, -77.44]),
            (44_100.0, -1, 64, [0.0, -0.01, -2.38, -23.0, -46.72]),
            (44_100.0, -1, 102, [0.0, 0.0, -0.01, -0.68, -15.79]),
            (44_100.0, -1, 121, [0.0, 0.0, 0.0, -0.01, -0.92]),
            (44_100.0, 1, 6, [-8.66, -0.13, 0.0, 0.0, 0.0]),
            (44_100.0, 1, 25, [-22.95, -2.55, -0.01, 0.0, 0.0]),
            (44_100.0, 1, 64, [-53.64, -29.56, -3.95, -0.03, 0.0]),
            (44_100.0, 1, 102, [-84.71, -60.63, -32.64, -8.79, -0.15]),
            (48_000.0, -1, 64, [0.0, -0.01, -2.38, -22.93, -45.77]),
            (48_000.0, 1, 64, [-53.62, -29.56, -3.95, -0.03, 0.0]),
            (96_000.0, -1, 102, [0.0, 0.0, -0.01, -0.76, -12.63]),
            (96_000.0, 1, 102, [-83.79, -59.7, -31.75, -8.33, -0.29]),
        ];
        for (rate, side, index, levels) in measured {
            let travel = index as f64 / 127.0;
            let knob = if side < 0 { travel - 1.0 } else { travel };
            let impulse = impulse(rate, knob);
            for (frequency, level) in [50.0, 200.0, 1000.0, 4000.0, 12_000.0].into_iter().zip(levels) {
                let found = decibels(&impulse, rate, frequency);
                assert!((found - level).abs() < 0.1, "{rate} {knob} {frequency}: {found} {level}");
            }
        }
    }

    #[test]
    fn knob_follows_engine_cutoff_table() {
        let measured = [
            (-0.9, 108.0), (-0.8, 187.0), (-0.7, 336.0), (-0.6, 607.0), (-0.5, 1094.0),
            (-0.4, 1886.0), (-0.3, 3401.0), (-0.2, 6134.0), (-0.1, 10_572.0), (-0.05, 14_524.0),
            (0.05, 79.0), (0.1, 108.0), (0.2, 187.0), (0.3, 336.0), (0.4, 607.0), (0.5, 1094.0),
            (0.6, 1886.0), (0.7, 3401.0), (0.8, 6134.0), (0.9, 10_572.0),
        ];
        for (knob, hertz) in measured {
            let corner = cutoff(if knob < 0.0 { 1.0 + knob } else { knob });
            let level = decibels(&impulse(48_000.0, knob), 48_000.0, corner);
            assert!((corner / hertz).log2().abs() < 0.04, "{knob} {corner}");
            assert!((level + 3.098).abs() < 0.01, "{knob} {level}");
        }
    }

    #[test]
    fn the_ends_are_silent() {
        for rate in RATES {
            for end in [-1.0, 1.0] {
                let mut samples = noise(rate as usize);
                run(&mut State::new(rate, end), &mut samples);
                assert!(samples.iter().all(|x| *x == 0.0));
                let mut state = State::new(rate, end * 0.5);
                let mut samples = noise(rate as usize);
                run(&mut state, &mut samples);
                state.aim(end);
                let mut samples = noise(rate as usize);
                run(&mut state, &mut samples);
                assert!(samples[(rate * 0.11) as usize..].iter().all(|x| *x == 0.0));
                state.aim(0.0);
                let mut samples = noise(rate as usize);
                run(&mut state, &mut samples);
                let dry = noise(rate as usize);
                assert_eq!(samples[samples.len() / 2..], dry[dry.len() / 2..]);
            }
        }
        assert_eq!((opening(0.9), opening(-0.9), opening(1.0)), (1.0, 1.0, 0.0));
        assert!((1..100).all(|i| opening(0.9 + i as f64 / 1000.0) < opening(0.899 + i as f64 / 1000.0)));
    }

    #[test]
    fn no_resonant_peak() {
        for rate in RATES {
            for knob in [-1.0, -0.8, -0.5, -0.2, -0.02, 0.02, 0.2, 0.5, 0.8, 1.0] {
                let impulse = impulse(rate, knob);
                let peak = (0..60)
                    .map(|i| decibels(&impulse, rate, 20.0 * (rate * 0.0245).powf(i as f64 / 59.0)))
                    .fold(f64::MIN, f64::max);
                assert!(peak < 0.01, "{rate} {knob} {peak}");
            }
        }
    }

    fn peak(state: &mut State, rate: f64) -> f64 {
        let mut samples = vec![0.0; 32_768];
        samples[0] = 1.0;
        run(state, &mut samples);
        (0..240).map(|i| decibels(&samples, rate, 20.0 * (rate * 0.0245).powf(i as f64 / 239.0))).fold(f64::MIN, f64::max)
    }

    #[test]
    fn resonance_lifts_the_cutoff() {
        for rate in RATES {
            for side in [-1.0, 1.0] {
                let mut last = 0.0;
                for (resonance, wanted) in [(0.25, 1.7), (0.5, 4.8), (0.75, 8.3), (1.0, 12.1)] {
                    let mut state = State::new(rate, side * 0.5);
                    state.sharpen(resonance, false);
                    let found = peak(&mut state, rate);
                    assert!((found - wanted).abs() < 0.3 && found > last, "{rate} {side} {resonance} {found}");
                    last = found;
                }
            }
            let rest: Vec<f64> = [-0.99, -0.9, -0.1, -0.02, 0.02, 0.1, 0.9, 0.99]
                .into_iter()
                .map(|knob| {
                    let mut state = State::new(rate, knob);
                    state.sharpen(1.0, false);
                    peak(&mut state, rate)
                })
                .collect();
            assert!(rest.iter().all(|x| *x < 3.6), "{rate} {rest:?}");
        }
    }

    #[test]
    fn the_picture_is_the_sound() {
        for knob in [-0.9, -0.5, -0.25, 0.25, 0.5, 0.7] {
            for resonance in [0.0, 0.4, 1.0] {
                let mut state = State::new(96_000.0, knob);
                state.sharpen(resonance, false);
                let mut samples = vec![0.0; 65_536];
                samples[0] = 1.0;
                run(&mut state, &mut samples);
                for hertz in [60.0, 200.0, 700.0, 1500.0, 4000.0] {
                    let (found, drawn) = (decibels(&samples, 96_000.0, hertz), nu_mix_filter_level(knob, resonance, hertz));
                    assert!(drawn < -40.0 || (found - drawn).abs() < 0.25, "{knob} {resonance} {hertz}: {found} {drawn}");
                }
            }
        }
    }

    #[test]
    fn no_resonance_is_the_old_filter_to_the_bit() {
        for rate in RATES {
            let (mut plain, mut other) = (State::new(rate, 0.0), State::new(rate, 0.0));
            other.sharpen(0.8, true);
            other.sharpen(0.0, true);
            for target in [-0.4, 0.7, -1.0, 0.1] {
                let (mut a, mut b) = (noise(20_000), noise(20_000));
                plain.aim(target);
                other.aim(target);
                run(&mut plain, &mut a);
                run(&mut other, &mut b);
                assert!(a.iter().zip(&b).all(|(a, b)| a.to_bits() == b.to_bits()));
            }
        }
    }

    #[test]
    fn resonance_moves_without_clicks() {
        for rate in RATES {
            let mut state = State::new(rate, -0.6);
            let mut output = Vec::new();
            for (n, target) in [1.0, 0.0, 0.7, 0.2, 1.0, 0.0].into_iter().enumerate() {
                state.sharpen(target, true);
                state.aim([-0.6, -0.3, 0.5, 0.0, -0.8, -0.6][n]);
                for _ in 0..[6, 20][n % 2] {
                    let start = output.len();
                    let mut samples: Vec<f32> = (start..start + 512).map(|j| (2.0 * PI * 100.0 * j as f64 / rate).sin() as f32 * 0.25).collect();
                    run(&mut state, &mut samples);
                    output.extend(samples);
                }
            }
            let bend = output.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0, f32::max);
            assert!(bend < 1e-3, "{rate} {bend}");
        }
    }

    #[test]
    fn center_is_bit_exact() {
        for rate in RATES {
            let source = noise(4096);
            for knob in [0.0, 0.01, -0.01] {
                let mut state = State::new(rate, 0.7);
                for target in [-0.6, knob] {
                    state.aim(target);
                    run(&mut state, &mut vec![0.5; rate as usize / 4]);
                }
                let mut output = source.clone();
                run(&mut state, &mut output);
                assert!(output.iter().zip(&source).all(|(a, b)| a.to_bits() == b.to_bits()));
            }
        }
    }

    #[test]
    fn glide_takes_a_tenth_of_a_second() {
        for rate in RATES {
            let mut state = State::new(rate, -0.1);
            state.aim(-0.5);
            run(&mut state, &mut vec![0.0; rate as usize / 20]);
            assert!((state.knob + 0.3).abs() < 1e-3);
            run(&mut state, &mut vec![0.0; rate as usize / 20]);
            assert_eq!(state.knob, -0.5);
        }
    }

    #[test]
    fn moves_are_free_of_clicks() {
        for rate in RATES {
            let mut state = State::new(rate, 0.0);
            let block = 512;
            let mut output = Vec::new();
            for (n, target) in [-1.0, 1.0, 0.0, 0.5, -0.02, 0.0, -0.4, 0.02, 0.9, -0.9, 0.0].into_iter().enumerate() {
                state.aim(target);
                for _ in 0..[8, 3, 40][n % 3] {
                    let start = output.len();
                    let mut samples: Vec<f32> = (start..start + block)
                        .map(|j| (2.0 * PI * 100.0 * j as f64 / rate).sin() as f32)
                        .collect();
                    run(&mut state, &mut samples);
                    output.extend(samples);
                }
            }
            let bend = output.windows(3).map(|w| (w[0] - 2.0 * w[1] + w[2]).abs()).fold(0.0, f32::max);
            assert!(bend < 1e-3, "{rate} {bend}");
        }
    }

    #[test]
    fn abrupt_jumps_stay_stable_and_decay_to_zero() {
        for rate in RATES {
            let mut state = State::new(rate, 0.0);
            let mut samples = noise(400_000);
            let jumps = noise(400_000);
            for (n, block) in samples.chunks_mut(37).enumerate() {
                let jump = jumps[n] as f64;
                if n % 3 == 0 {
                    state.sharpen(jumps[n + 9].abs() as f64, true);
                }
                if n % 5 == 0 {
                    (state.knob, state.target, state.left) = (jump, jump, 0);
                    state.tune();
                } else {
                    state.aim(jump);
                }
                run(&mut state, block);
            }
            assert!(samples.iter().all(|v| v.abs() < 8.0));
            let mut silence = vec![0.0; rate as usize];
            run(&mut state, &mut silence);
            assert_eq!(state.low.band, [0.0; 2]);
            assert_eq!(state.high.low, [0.0; 2]);
            assert_eq!(silence.last(), Some(&0.0));
        }
    }
}
