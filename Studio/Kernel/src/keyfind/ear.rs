use crate::upkeep::sound;
use std::path::Path;

pub const RATE: usize = sound::RATE / 4;
const TAPS: usize = 64;
const LONGEST: usize = RATE * 60 * 30;

#[link(name = "Accelerate", kind = "framework")]
extern "C" {
    fn vDSP_desamp(from: *const f32, every: isize, taps: *const f32, to: *mut f32, count: usize, size: usize);
}

struct Thin {
    taps: Vec<f32>,
    hold: Vec<f32>,
    out: Vec<f32>,
}

impl Thin {
    fn new() -> Self {
        let middle = (TAPS - 1) as f64 / 2.;
        let mut taps: Vec<f64> = (0..TAPS)
            .map(|n| {
                let x = n as f64 - middle;
                let window = 0.5 - 0.5 * (std::f64::consts::TAU * (n as f64 + 0.5) / TAPS as f64).cos();
                (std::f64::consts::PI * x * 0.25).sin() / (std::f64::consts::PI * x) * window
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self { taps: taps.into_iter().map(|t| t as f32).collect(), hold: Vec::new(), out: Vec::new() }
    }

    fn push(&mut self, block: impl Iterator<Item = f32>) {
        self.hold.extend(block);
        if self.hold.len() < TAPS {
            return;
        }
        let count = (self.hold.len() - TAPS) / 4 + 1;
        let at = self.out.len();
        self.out.resize(at + count, 0.);
        unsafe { vDSP_desamp(self.hold.as_ptr(), 4, self.taps.as_ptr(), self.out[at..].as_mut_ptr(), count, TAPS) };
        self.hold.drain(..count * 4);
    }
}

pub fn thin(mono: &[f32]) -> Vec<f32> {
    let mut own = Thin::new();
    own.push(mono.iter().copied());
    own.out
}

pub fn hear(path: &Path) -> Option<Vec<f32>> {
    let (mut mid, mut left) = (Thin::new(), Thin::new());
    let (mut both, mut apart) = (0f64, 0f64);
    sound::blocks(path, &mut |l, r| {
        mid.push(l.iter().zip(r).map(|(l, r)| (l + r) * 0.5));
        left.push(l.iter().copied());
        for (l, r) in l.iter().zip(r).step_by(16) {
            both += f64::from(l + r).powi(2);
            apart += f64::from(l - r).powi(2);
        }
        mid.out.len() < LONGEST
    })?;
    Some(if both < apart * 0.02 { left.out } else { mid.out })
}
