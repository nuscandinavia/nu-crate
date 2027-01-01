use std::f64::consts::PI;

pub(crate) const SPLITS: [f64; 2] = [250.0, 3500.0];
const FLOOR: f64 = -24.0;
const FADE: f64 = 0.02;
const GLIDE: f64 = 0.004;
const SPAN: f64 = SPLITS[0] / SPLITS[1];
const K: f64 = std::f64::consts::SQRT_2;

pub(crate) fn gain(knob: f64) -> f64 {
    let level = |db: f64| 10f64.powf(db / 20.0);
    if knob >= 0.0 {
        level(knob)
    } else {
        let floor = level(FLOOR);
        ((level(knob) - floor) / (1.0 - floor)).max(0.0)
    }
}

#[no_mangle]
extern "C" fn nu_iso_decibels(knob: f64) -> f64 {
    20.0 * gain(knob).log10()
}

type Pair = [f64; 2];

#[derive(Default, Clone, Copy)]
struct Cell {
    band: Pair,
    low: Pair,
}

impl Cell {
    #[inline(always)]
    fn tick(&mut self, [a, b, c]: [f64; 3], input: Pair) -> (Pair, Pair, Pair) {
        let mut out = ([0.0; 2], [0.0; 2], [0.0; 2]);
        for lane in 0..2 {
            let rest = input[lane] - self.low[lane];
            let band = a * self.band[lane] + b * rest;
            let low = self.low[lane] + b * self.band[lane] + c * rest;
            self.band[lane] = 2.0 * band - self.band[lane];
            self.low[lane] = 2.0 * low - self.low[lane];
            out.0[lane] = low;
            out.1[lane] = band;
            out.2[lane] = input[lane] - K * band - low;
        }
        out
    }

    fn rest(&mut self) {
        for value in self.band.iter_mut().chain(&mut self.low) {
            if value.abs() < 1e-30 {
                *value = 0.0;
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct State {
    rate: f64,
    pub(crate) on: bool,
    wet: f64,
    knobs: [f64; 3],
    now: [f64; 3],
    target: [f64; 3],
    tune: [[f64; 3]; 2],
    cells: [Cell; 4],
}

struct Shelf {
    low: f64,
    band: f64,
    high: f64,
}

impl Shelf {
    fn new(low: f64, high: f64) -> Self {
        Shelf { low: low * low, band: K * low * high, high: high * high }
    }

    #[inline(always)]
    fn tick(&self, cells: &mut [Cell], tune: [f64; 3], input: Pair) -> Pair {
        cells.iter_mut().fold(input, |input, cell| {
            let (low, band, high) = cell.tick(tune, input);
            [0, 1].map(|lane| self.low * low[lane] + self.band * band[lane] + self.high * high[lane])
        })
    }
}

fn curves([high, mid, low]: [f64; 3]) -> ([Shelf; 2], f64) {
    let mid = mid.max((low * high * SPAN).sqrt()).max(low.max(high) * 0.03);
    let part = |x: f64| if mid > 0.0 { x / mid } else { 1.0 };
    ([Shelf::new(part(low), 1.0), Shelf::new(1.0, part(high))], mid.powi(4))
}

impl State {
    pub(crate) fn new(rate: f64, old: &State) -> Self {
        let tune = SPLITS.map(|at| {
            let g = (PI * (at / rate).min(0.45)).tan();
            let a = 1.0 / (1.0 + g * (g + K));
            [a, g * a, g * g * a]
        });
        let mut state = State { rate, tune, on: old.on, ..Default::default() };
        state.aim(old.knobs, false);
        state.turn(old.on, false);
        state
    }

    pub(crate) fn aim(&mut self, knobs: [f64; 3], glide: bool) {
        self.knobs = knobs;
        self.target = knobs.map(|knob| gain(knob).sqrt().sqrt());
        if !glide {
            self.now = self.target;
        }
    }

    pub(crate) fn low(&self) -> f64 {
        gain(self.knobs[2])
    }

    pub(crate) fn turn(&mut self, on: bool, glide: bool) {
        self.on = on;
        if !glide {
            self.wet = f64::from(on);
        }
    }

    pub(crate) fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.on && self.wet == 0.0 || self.rate == 0.0 {
            return;
        }
        let step = 1.0 / (FADE * self.rate);
        let pace = 1.0 - (-1.0 / (GLIDE * self.rate)).exp();
        let [one, two] = self.tune;
        let (mut curve, mut gain) = curves(self.now);
        for (l, r) in left.iter_mut().zip(right) {
            self.wet += (f64::from(self.on) - self.wet).clamp(-step, step);
            if self.now != self.target {
                for (now, target) in self.now.iter_mut().zip(self.target) {
                    *now += (target - *now) * pace;
                    if (target - *now).abs() < 1e-6 {
                        *now = target;
                    }
                }
                (curve, gain) = curves(self.now);
            }
            let input = [*l as f64, *r as f64];
            let (first, second) = self.cells.split_at_mut(2);
            let lower = curve[0].tick(first, one, input);
            let shaped = curve[1].tick(second, two, lower);
            let flat = self.now[0] == self.now[1] && self.now[1] == self.now[2];
            let wet = self.wet * self.wet * (3.0 - 2.0 * self.wet);
            for (lane, sample) in [l, r].into_iter().enumerate() {
                let out = gain * if flat { input[lane] } else { shaped[lane] };
                *sample = (input[lane] + wet * (out - input[lane])) as f32;
            }
        }
        if self.wet == 0.0 {
            self.cells = Default::default();
        }
        self.cells.iter_mut().for_each(Cell::rest);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [f64; 3] = [44_100.0, 48_000.0, 96_000.0];

    fn make(rate: f64, knobs: [f64; 3]) -> State {
        State::new(rate, &State { on: true, knobs, ..Default::default() })
    }

    fn level(rate: f64, knobs: [f64; 3], hertz: f64) -> f64 {
        let mut state = make(rate, knobs);
        let count = rate as usize;
        let mut left: Vec<f32> = (0..count).map(|i| (0.5 * (i as f64 * hertz / rate * 2.0 * PI).sin()) as f32).collect();
        let mut right = left.clone();
        for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
            state.render(l, r);
        }
        assert_eq!(left, right);
        let part = &left[count / 2..];
        20.0 * (part.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / part.len() as f64 / 0.125).sqrt().max(1e-9).log10()
    }

    #[test]
    fn flat_knobs_keep_every_level() {
        for rate in RATES {
            for hertz in [30.0, 100.0, 250.0, 700.0, 1500.0, 3500.0, 9000.0, 16_000.0] {
                let level = level(rate, [0.0; 3], hertz);
                assert!(level.abs() < 0.02, "{rate} {hertz}: {level}");
            }
        }
    }

    #[test]
    fn a_closed_knob_removes_its_band_and_leaves_the_others() {
        for rate in RATES {
            let read = |knobs, hertz| level(rate, knobs, hertz);
            let (high, mid, low) = ([-24.0, 0.0, 0.0], [0.0, -24.0, 0.0], [0.0, 0.0, -24.0]);
            assert!(read(low, 50.0) < -50.0 && read(low, 1000.0).abs() < 0.3 && read(low, 10_000.0).abs() < 0.3);
            assert!(read(mid, 900.0) < -30.0 && read(mid, 50.0).abs() < 0.3 && read(mid, 14_000.0).abs() < 0.3);
            assert!(read(high, 14_000.0) < -45.0 && read(high, 900.0).abs() < 0.3 && read(high, 50.0).abs() < 0.3);
            assert!(read([-24.0; 3], 900.0) < -150.0);
            assert!((read([6.0; 3], 900.0) - 6.0).abs() < 0.02);
        }
    }

    fn rough(seed: &mut u64) -> f32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 40) as f32 / (1 << 23) as f32 - 1.0
    }

    #[test]
    fn flat_knobs_leave_every_sample_alone() {
        for rate in RATES {
            let mut seed = 3;
            let wave: Vec<f32> = (0..40_000).map(|_| rough(&mut seed)).collect();
            let mut state = make(rate, [0.0; 3]);
            let (mut left, mut right) = (wave.clone(), wave.clone());
            for (n, (l, r)) in left.chunks_mut(500).zip(right.chunks_mut(500)).enumerate() {
                match n {
                    20 => state.aim([0.0, -24.0, 0.0], true),
                    40 => state.aim([0.0; 3], true),
                    _ => {}
                }
                state.render(l, r);
            }
            assert!(left[..10_000] == wave[..10_000] && left[30_000..] == wave[30_000..] && left[10_000..20_000] != wave[10_000..20_000]);
        }
    }

    #[test]
    fn a_small_turn_changes_little() {
        let rate = 44_100.0;
        let mut seed = 8;
        let mut low = 0f32;
        let wave: Vec<f32> = (0..88_200).map(|_| {
            low += (rough(&mut seed) - low) * 0.05;
            (low * 8.0).clamp(-1.0, 1.0)
        }).collect();
        let highest = |knobs: [f64; 3]| {
            let (mut left, mut right) = (wave.clone(), wave.clone());
            make(rate, knobs).render(&mut left, &mut right);
            20.0 * left[2000..].iter().fold(0f32, |a, x| a.max(x.abs())).log10()
        };
        for (knobs, most) in [([0.0; 3], 0.0), ([0.5, 0.0, 0.0], 0.6), ([0.0, 0.5, 0.0], 1.0), ([0.0, 0.0, 0.5], 0.6), ([0.0, 0.0, -1.0], 0.8), ([-1.0, 0.0, 0.0], 0.6)] {
            let top = highest(knobs);
            println!("{knobs:?}: {top:+.2} dB");
            assert!(top <= most, "{knobs:?} {top}");
        }
    }

    #[test]
    fn every_band_keeps_the_shape_of_a_clean_crossover() {
        let rate = 192_000.0;
        for knobs in [[0.0, 0.0, -24.0], [-24.0, 0.0, 0.0], [0.0, -6.0, 0.0], [0.0, -15.0, 0.0], [6.0, 0.0, -9.0], [-24.0, -3.0, 6.0], [-24.0, 0.0, -24.0], [0.0, -24.0, -24.0], [-24.0, -24.0, 0.0]] {
            for hertz in [60.0, 120.0, 250.0, 500.0, 900.0, 2000.0, 3500.0, 6000.0, 12_000.0] {
                let [x, y] = SPLITS.map(|at| (hertz / at as f64).powi(4));
                let [high, mid, low] = knobs.map(gain);
                let wish = 20.0 * ((low * (1.0 + y) + mid * x + high * x * y) / (1.0 + x) / (1.0 + y)).log10();
                let is = level(rate, knobs, hertz);
                assert!((is - wish).abs() < if wish > -30.0 { 0.3 } else { 1.0 } || is < -70.0 && wish < -70.0, "{knobs:?} {hertz}: {is:.2} for {wish:.2}");
            }
        }
        assert!(level(rate, [0.0, -24.0, 0.0], 935.0) < -33.0);
    }

    #[test]
    fn the_knob_goes_evenly_to_nothing() {
        assert_eq!(gain(-24.0), 0.0);
        assert_eq!(gain(0.0), 1.0);
        assert!((gain(6.0) - 1.9953).abs() < 1e-3);
        assert!((-48..12).all(|i| gain(i as f64 / 2.0) < gain((i + 1) as f64 / 2.0)));
        assert_eq!(nu_iso_decibels(-24.0), f64::NEG_INFINITY);
    }

    #[test]
    fn turning_and_switching_never_click_and_off_is_exact() {
        let rate = 44_100.0;
        let wave: Vec<f32> = (0..88_200).map(|i| (0.5 * (i as f64 * 80.0 / rate * 2.0 * PI).sin()) as f32).collect();
        let (mut left, mut right) = (wave.clone(), wave.clone());
        let mut state = State::new(rate, &State::default());
        for (n, (l, r)) in left.chunks_mut(441).zip(right.chunks_mut(441)).enumerate() {
            match n {
                40 => state.turn(true, true),
                70 => state.aim([0.0, 0.0, -24.0], true),
                100 => state.aim([0.0; 3], true),
                130 => state.turn(false, true),
                _ => {}
            }
            state.render(l, r);
        }
        assert_eq!(left[..40 * 441], wave[..40 * 441]);
        assert_eq!(left[140 * 441..], wave[140 * 441..]);
        let bend = |x: &[f32]| x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max);
        assert!(bend(&left) < 0.01, "{} {}", bend(&left), bend(&wave));
    }

    #[test]
    #[ignore]
    fn cost() {
        let mut state = make(48_000.0, [-3.0, 0.0, -24.0]);
        let (mut l, mut r) = (vec![0.1f32; 512], vec![0.1f32; 512]);
        let t = std::time::Instant::now();
        for _ in 0..938 {
            state.render(&mut l, &mut r);
        }
        println!("ISO: {:.2} ms for 10 s", t.elapsed().as_secs_f64() * 1e3);
    }
}
