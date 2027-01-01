use super::{vDSP_fft_zip, Fft, Split, Wave};

pub const FRAME: usize = 2048;
const LOG: usize = 9;
const CIRCLE: usize = 1 << LOG;
const HALF: usize = CIRCLE / 2;
const STEP: usize = FRAME / CIRCLE;
const ROWS: usize = 8;
const WIDEST: f32 = 110.;
const TIGHTEST: f32 = 30.;
const PERIODS: std::ops::Range<usize> = 40..170;
const VOICED: f32 = 0.08;
const ROUNDS: usize = 5;
const PUSH: f32 = 1.7;
const MOST: f32 = 2.3;
const FULL: f32 = 10_000.;
const END: f32 = 14_000.;

pub struct Formants {
    setup: Fft,
    lifter: Vec<f32>,
    slope: Vec<f32>,
    fade: Vec<f32>,
    power: Vec<f32>,
    level: Vec<f32>,
    curve: Vec<f32>,
    work: [Wave; 2],
    rows: Vec<[f32; HALF + 2]>,
    shaped: [bool; ROWS],
}

crate::mix::wakes!(Formants: lifter, slope, fade, power, level, curve, work, rows);

impl Formants {
    pub fn new() -> Self {
        let fade = |k: usize| {
            let f = k as f32 * 44100. / CIRCLE as f32;
            0.5 + 0.5 * (std::f32::consts::PI * ((f - FULL) / (END - FULL)).clamp(0., 1.)).cos()
        };
        Formants {
            setup: Fft::new(LOG),
            lifter: vec![0.; CIRCLE],
            slope: (0..=CIRCLE).map(|i| 0.5 + 0.5 * (std::f32::consts::PI * i as f32 / CIRCLE as f32).cos()).collect(),
            fade: (0..=HALF).map(fade).collect(),
            power: vec![0.; FRAME / 2 + 1],
            level: vec![0.; HALF + 1],
            curve: vec![0.; HALF + 2],
            work: [Wave::new(CIRCLE), Wave::new(CIRCLE)],
            rows: vec![[1.; HALF + 2]; ROWS],
            shaped: [false; ROWS],
        }
    }

    pub fn copy(&mut self, other: &Formants) {
        self.rows.copy_from_slice(&other.rows);
        self.shaped = other.shaped;
    }

    pub fn skip(&mut self, row: usize) {
        self.shaped[row % ROWS] = false;
    }

    unsafe fn turn(&mut self, direction: i32) {
        let split = Split { real: self.work[0].as_mut_ptr(), imag: self.work[1].as_mut_ptr() };
        self.work[1].fill(0.);
        vDSP_fft_zip(self.setup.0, &split, 1, LOG, direction);
    }

    fn aim(&mut self) {
        let (period, most) = PERIODS.map(|i| (i, self.work[0][i])).fold((0, 0.), |a, b| if b.1 > a.1 { b } else { a });
        let voiced = (most / CIRCLE as f32 / VOICED - 1.).clamp(0., 1.);
        let order = WIDEST + ((0.7 * period as f32).clamp(TIGHTEST, WIDEST) - WIDEST) * voiced;
        for (i, x) in self.lifter.iter_mut().enumerate() {
            let near = i.min(CIRCLE - i) as f32 / order;
            *x = self.slope[(near.min(1.) * CIRCLE as f32) as usize] / CIRCLE as f32;
        }
    }

    unsafe fn trace(&mut self) {
        self.curve.fill(0.);
        for round in 0..=ROUNDS {
            for k in 0..=HALF {
                let above = self.level[k] - self.curve[k];
                let above = if round == 0 { above } else { above.max(0.) * PUSH };
                self.work[0][k] = above;
                self.work[0][(CIRCLE - k) % CIRCLE] = above;
            }
            self.turn(1);
            if round == 0 {
                self.aim();
            }
            for (x, w) in self.work[0].iter_mut().zip(&self.lifter) {
                *x *= w;
            }
            self.turn(-1);
            for (curve, x) in self.curve.iter_mut().zip(&self.work[0][..=HALF]) {
                *curve += x;
            }
        }
        self.curve[HALF + 1] = self.curve[HALF];
    }

    pub unsafe fn learn(&mut self, row: usize, spectrum: &[Wave; 2], key: f64, amount: f64) {
        let [re, im] = spectrum;
        for (k, x) in self.power.iter_mut().enumerate() {
            let j = (FRAME - k) % FRAME;
            *x = re[k] * re[k] + im[k] * im[k] + re[j] * re[j] + im[j] * im[j];
        }
        let floor = self.power.iter().fold(0f32, |a, &b| a.max(b)) * 1e-8 + 1e-12;
        for (k, level) in self.level.iter_mut().enumerate() {
            let (low, high) = ((k * STEP).saturating_sub(STEP / 2), (k * STEP + STEP / 2).min(FRAME / 2));
            let most = self.power[low..=high].iter().fold(floor, |a, &b| a.max(b));
            *level = 0.5 * most.ln();
        }
        self.trace();
        let row = row % ROWS;
        self.shaped[row] = true;
        for (k, x) in self.rows[row][..=HALF].iter_mut().enumerate() {
            let from = (k as f32 * key as f32).min(HALF as f32);
            let slot = from as usize;
            let moved = self.curve[slot] + (self.curve[slot + 1] - self.curve[slot]) * (from - slot as f32);
            *x = ((moved - self.curve[k]) * self.fade[k] * amount as f32).clamp(-MOST, MOST).exp();
        }
        self.rows[row][HALF + 1] = self.rows[row][HALF];
        let (mut before, mut after) = (1e-12, 1e-12);
        for (k, power) in self.power.iter().enumerate() {
            let (slot, part) = (k / STEP, (k % STEP) as f32 / STEP as f32);
            let level = self.rows[row][slot] + (self.rows[row][slot + 1] - self.rows[row][slot]) * part;
            before += power;
            after += power * level * level;
        }
        let level = (before / after).sqrt();
        self.rows[row].iter_mut().for_each(|x| *x *= level);
    }

    pub fn apply(&self, row: usize, spectrum: &mut [Wave; 2], size: usize, bins: std::ops::RangeInclusive<usize>) {
        if !self.shaped[row % ROWS] {
            return;
        }
        let row = &self.rows[row % ROWS];
        let scale = CIRCLE as f32 / size as f32;
        for k in bins {
            let at = k as f32 * scale;
            let slot = at as usize;
            let level = row[slot] + (row[slot + 1] - row[slot]) * (at - slot as f32);
            for part in spectrum.iter_mut() {
                part[k] *= level;
                part[size - k] *= level;
            }
        }
    }
}
