//! What a song sounds like, and which songs are closest to it.
mod ffi;
pub mod hear;
pub mod kind;
pub mod people;
pub mod pulse;
pub mod rank;
pub mod shelf;
pub mod style;
pub mod weights;

pub use kind::Kind;
pub use style::{Mixture, STYLES};
pub use weights::AXES;
use weights::{DRIVE, MIDDLE, PACE, SHAPE, WIDTH};

const UNIT: f32 = 32.;
const POINT: f32 = 20.;

pub struct Axis {
    raw: usize,
    middle: f32,
    scale: f32,
}

const fn axis(raw: usize, middle: f32, scale: f32) -> Axis {
    Axis { raw, middle, scale }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    pub energy: u8,
    pub axes: [i8; AXES],
}

impl Default for Sound {
    fn default() -> Self {
        Self { energy: 0, axes: [0; AXES] }
    }
}

impl Axis {
    fn place(&self, raw: &[f32; hear::RAW]) -> f32 {
        ((raw[self.raw] - self.middle) / self.scale).clamp(-3., 3.)
    }
}

pub fn energy(raw: &[f32; hear::RAW], bpm: f64) -> f32 {
    let bpm = if bpm.is_finite() && bpm > 0. { bpm as f32 } else { 128. };
    let pace = ((if bpm < 100. { bpm * 2. } else { bpm }).min(180.) - 140.) / 20.;
    let drive: f32 = DRIVE.iter().map(|(axis, weight)| axis.place(raw) * weight).sum();
    (5.5 + 2. * (drive + PACE * pace.clamp(-2., 2.) - MIDDLE) / WIDTH).clamp(0., 10.)
}

impl Sound {
    pub fn new(raw: &[f32; hear::RAW], bpm: f64) -> Self {
        Self {
            energy: (energy(raw, bpm) * POINT).round() as u8,
            axes: std::array::from_fn(|i| (SHAPE[i].place(raw) * UNIT).round() as i8),
        }
    }
}
