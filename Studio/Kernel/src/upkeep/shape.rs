use super::pair::dot;
use super::sound::{Sound, RATE};
use crate::bands;

pub const COLUMNS: usize = 1200;
const CELL: usize = 10;

pub fn signature(bars: &[[u8; 3]]) -> Option<Vec<f32>> {
    if bars.len() != COLUMNS {
        return None;
    }
    let mut all = Vec::with_capacity(COLUMNS * 3);
    for band in 0..3 {
        let from = all.len();
        all.extend(bars.iter().map(|b| f32::from(b[band])));
        let own = &mut all[from..];
        let mean = own.iter().sum::<f32>() / COLUMNS as f32;
        own.iter_mut().for_each(|x| *x -= mean);
        let size = dot(own, own).sqrt();
        own.iter_mut().for_each(|x| *x /= size.max(1.));
    }
    let size = dot(&all, &all).sqrt();
    if size < 0.5 {
        return None;
    }
    all.iter_mut().for_each(|x| *x /= size);
    Some(all)
}

pub fn bars(sound: &Sound) -> Option<Vec<[u8; 3]>> {
    let mut out = vec![0; bands::size(sound.mid.len())];
    bands::envelope(sound.mid.as_slice(), RATE as f64, &mut out)?;
    let cells = sound.mid.len().div_ceil(CELL);
    let fine = &out[8..8 + cells * 3];
    let columns = (0..COLUMNS).map(|n| {
        let from = n * cells / COLUMNS;
        let part = &fine[from * 3..((n + 1) * cells / COLUMNS).clamp(from + 1, cells.max(from + 1)) * 3];
        let sum = part.chunks_exact(3).fold([0u32; 3], |s, c| [s[0] + u32::from(c[0]), s[1] + u32::from(c[1]), s[2] + u32::from(c[2])]);
        sum.map(|s| (s * 3 / part.len() as u32) as u8)
    });
    (cells >= COLUMNS).then(|| columns.collect())
}

pub fn drawn(sound: &Sound) -> Option<Vec<f32>> {
    signature(&bars(sound)?)
}

pub fn alike(a: &[f32], b: &[f32]) -> f32 {
    if a.len() == b.len() { dot(a, b) } else { 0. }
}
