pub const OUT: usize = 14;
pub const DELAY: usize = 3;
const LANES: usize = 28;
const THIRD: usize = 5;

#[derive(Clone, Copy)]
pub struct Curve {
    b: [f64; 3],
    a: [f64; 2],
}

impl Curve {
    const REST: Self = Self { b: [0.; 3], a: [0.; 2] };

    pub fn low(hz: f64, rate: f64) -> Self {
        let (cos, alpha) = Self::turn(hz, rate);
        let top = 1. + alpha;
        Self { b: [(1. - cos) / 2. / top, (1. - cos) / top, (1. - cos) / 2. / top], a: [-2. * cos / top, (1. - alpha) / top] }
    }

    pub fn high(hz: f64, rate: f64) -> Self {
        let (cos, alpha) = Self::turn(hz, rate);
        let top = 1. + alpha;
        Self { b: [(1. + cos) / 2. / top, -(1. + cos) / top, (1. + cos) / 2. / top], a: [-2. * cos / top, (1. - alpha) / top] }
    }

    fn turn(hz: f64, rate: f64) -> (f64, f64) {
        let angle = 2. * std::f64::consts::PI * hz / rate;
        (angle.cos(), angle.sin() / (2. * (1. / 2_f64.sqrt())))
    }

    pub fn bass(hz: f64, rate: f64) -> Self {
        let root = 2_f64.sqrt();
        let k = (std::f64::consts::PI * hz / rate).tan();
        let n = 1. / (1. + root * k + k * k);
        Self { b: [k * k * n, 2. * k * k * n, k * k * n], a: [2. * (k * k - 1.) * n, (1. - root * k + k * k) * n] }
    }

    fn round(hz: f64, rate: f64, width: f32) -> (f64, f64, f64) {
        let angle = hz * 6.28318530717958 / rate;
        let width = f64::from(width);
        let alpha = angle.sin() / (width + width);
        (angle.cos(), alpha, 1. / (alpha + 1.))
    }

    pub fn blue_low(hz: f64, rate: f64) -> Self {
        let (cos, alpha, n) = Self::round(hz, rate, std::f32::consts::FRAC_1_SQRT_2);
        let side = (0.5 - cos * 0.5) * n;
        Self { b: [side, (1. - cos) * n, side], a: [-2. * cos * n, n - n * alpha] }
    }

    pub fn blue_high(hz: f64, rate: f64) -> Self {
        let (cos, alpha, n) = Self::round(hz, rate, std::f32::consts::FRAC_1_SQRT_2);
        let side = (cos * 0.5 + 0.5) * n;
        Self { b: [side, -(cos + 1.) * n, side], a: [-2. * cos * n, n - n * alpha] }
    }

    pub fn blue_band(hz: f64, rate: f64) -> Self {
        let (cos, alpha, n) = Self::round(hz, rate, 0.9);
        Self { b: [alpha * n, 0., -alpha * n], a: [-2. * cos * n, n - n * alpha] }
    }
}

type Row = [f64; LANES];

#[derive(Clone)]
pub struct Bank {
    b: [Row; 3],
    a: [Row; 2],
    x: [Row; 2],
    y: [Row; 2],
    wait: [[f64; 2]; DELAY],
}

pub struct Chains {
    pub short: [Curve; THIRD],
    pub pairs: [[Curve; 2]; 7],
    pub long: [[Curve; 4]; 2],
}

impl Bank {
    pub fn new(chains: &Chains) -> Self {
        let mut curves = [Curve::REST; LANES];
        curves[..THIRD].copy_from_slice(&chains.short);
        for (n, [first, last]) in chains.pairs.iter().enumerate() {
            (curves[THIRD + n], curves[OUT + n]) = (*last, *first);
        }
        for (n, [first, second, third, last]) in chains.long.iter().enumerate() {
            (curves[12 + n], curves[21 + n], curves[23 + n], curves[25 + n]) = (*last, *third, *second, *first);
        }
        let b = [0, 1, 2].map(|k| curves.map(|curve| curve.b[k]));
        let a = [0, 1].map(|k| curves.map(|curve| curve.a[k]));
        Self { b, a, x: [[0.; LANES]; 2], y: [[0.; LANES]; 2], wait: [[0.; 2]; DELAY] }
    }

    #[inline(always)]
    pub fn step(&mut self, [wide, plain]: [f64; 2]) -> &[f64; LANES] {
        let [now, late, later] = [0, 1, 2].map(|k| if k == 0 { [wide, plain] } else { self.wait[k - 1] });
        let old = self.wait[2];
        self.wait = [now, late, later];
        let last = self.y[0];
        let mut x = [0.; LANES];
        x[0] = old[1];
        for lane in &mut x[1..THIRD] {
            *lane = old[0];
        }
        x[THIRD..OUT].copy_from_slice(&last[OUT..23]);
        for lane in &mut x[OUT..19] {
            *lane = later[0];
        }
        (x[19], x[20]) = (later[1], later[1]);
        x[21..25].copy_from_slice(&last[23..27]);
        (x[25], x[26]) = (now[0], now[1]);
        let mut y = [0.; LANES];
        for n in 0..LANES {
            y[n] = self.b[0][n] * x[n] + self.b[1][n] * self.x[0][n] + self.b[2][n] * self.x[1][n] - self.a[0][n] * self.y[0][n] - self.a[1][n] * self.y[1][n];
        }
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        &self.y[0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alone(curves: &[Curve], sound: &[f64]) -> Vec<f64> {
        let mut out = sound.to_vec();
        for curve in curves {
            let (mut x, mut y) = ([0.; 2], [0.; 2]);
            for v in &mut out {
                let now = curve.b[0] * *v + curve.b[1] * x[0] + curve.b[2] * x[1] - curve.a[0] * y[0] - curve.a[1] * y[1];
                (x, y) = ([*v, x[0]], [now, y[0]]);
                *v = now;
            }
        }
        out
    }

    #[test]
    fn side_by_side_gives_the_same_bits_as_one_after_another() {
        let rate = 44_100.;
        let chains = Chains {
            short: [30., 100., 400., 900., 1500.].map(|hz| Curve::low(hz, rate)),
            pairs: [100., 200., 300., 500., 700., 900., 1100.].map(|hz| [Curve::high(hz, rate), Curve::low(hz * 7., rate)]),
            long: [283., 200.].map(|hz| [Curve::blue_high(hz, rate), Curve::blue_low(hz * 9., rate), Curve::blue_band(hz, rate), Curve::bass(hz * 3., rate)]),
        };
        let mut seed = 7_u64;
        let mut noise = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as f64 / (1_u64 << 30) as f64 - 1.
        };
        let sound = (0..5000).map(|_| [noise(), noise()]).collect::<Vec<_>>();
        let (wide, plain) = (sound.iter().map(|v| v[0]).collect::<Vec<_>>(), sound.iter().map(|v| v[1]).collect::<Vec<_>>());
        let mut bank = Bank::new(&chains);
        let mut out = vec![];
        for pair in sound.iter().copied().chain([[0.; 2]; DELAY]) {
            out.push(bank.step(pair)[..OUT].to_vec());
        }
        let mut wanted = vec![alone(&chains.short[..1], &plain)];
        wanted.extend(chains.short[1..].iter().map(|curve| alone(&[*curve], &wide)));
        wanted.extend(chains.pairs.iter().enumerate().map(|(n, pair)| alone(pair, if n < 5 { &wide } else { &plain })));
        wanted.extend([alone(&chains.long[0], &wide), alone(&chains.long[1], &plain)]);
        for (lane, wanted) in wanted.iter().enumerate() {
            for (at, value) in wanted.iter().enumerate() {
                assert_eq!(out[at + DELAY][lane].to_bits(), value.to_bits(), "{lane} {at}");
            }
        }
    }
}
