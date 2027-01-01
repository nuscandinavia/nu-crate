use crate::upkeep::pair::{Fourier, BLOCK};
use crate::upkeep::sound::{Sound, RATE};

const WIDE: f64 = 250.0;
const FROM: f64 = 10_000.0;
const BANDS: usize = 46;
const MOST: usize = 1600;
const LOUD: f64 = -84.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wall {
    pub hz: f64,
    pub near: f64,
    pub drop: f64,
    pub share: f64,
    pub blocks: usize,
}

fn band(n: usize) -> std::ops::Range<usize> {
    let bin = |hz: f64| (hz * BLOCK as f64 / RATE as f64).round() as usize;
    bin(FROM + n as f64 * WIDE)..bin(FROM + (n + 1) as f64 * WIDE)
}

fn level(power: f64) -> f64 {
    10.0 * power.max(1e-20).log10()
}

pub fn rows(sound: &Sound) -> Vec<[f32; BANDS]> {
    let fourier = Fourier::new();
    let count = sound.mid.len() / BLOCK;
    let step = count.div_ceil(MOST).max(1);
    let picks: Vec<usize> = (0..count).step_by(step).collect();
    let (mut re, mut im) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let scale = 1.0 / (BLOCK as f64 * BLOCK as f64);
    let mut out = Vec::with_capacity(picks.len());
    for &n in &picks {
        let at = n * BLOCK..(n + 1) * BLOCK;
        fourier.run(&sound.mid[at.clone()], &sound.side[at], &mut re, &mut im);
        let mut row = [0f32; BANDS];
        for (b, cell) in row.iter_mut().enumerate() {
            let mut sum = 0f64;
            for k in band(b) {
                let m = BLOCK - k;
                sum += f64::from(re[k]).powi(2) + f64::from(im[k]).powi(2) + f64::from(re[m]).powi(2) + f64::from(im[m]).powi(2);
            }
            *cell = level(sum * scale) as f32;
        }
        out.push(row);
    }
    out
}

pub fn wall(rows: &[[f32; BANDS]]) -> Option<Wall> {
    let mean = |row: &[f32; BANDS], from: usize, to: usize| f64::from(row[from..to].iter().sum::<f32>()) / (to - from) as f64;
    let mut best: Option<Wall> = None;
    for edge in 14..=40 {
        let loud: Vec<&[f32; BANDS]> = rows.iter().filter(|r| mean(r, edge - 5, edge - 1) > LOUD).collect();
        if loud.len() < 60 || loud.len() * 12 < rows.len() {
            continue;
        }
        let top = (edge + 8).min(BANDS - 1);
        let mut drops: Vec<f64> = loud.iter().map(|r| mean(r, edge - 4, edge - 1) - mean(r, edge + 2, top)).collect();
        let near: f64 = loud.iter().map(|r| mean(r, edge - 3, edge - 1) - mean(r, edge + 1, edge + 3)).sum::<f64>() / loud.len() as f64;
        let sharp = loud.iter().filter(|r| f64::from(r[edge - 2]) - f64::from(r[edge + 2]) > 14.0).count() as f64 / loud.len() as f64;
        drops.sort_by(f64::total_cmp);
        let low = drops[drops.len() / 20];
        let drop = drops[drops.len() / 2];
        if near > 20.0 && drop > 16.0 && low > 4.0 && sharp > 0.6 && best.is_none_or(|b| near > b.near) {
            best = Some(Wall { hz: FROM + edge as f64 * WIDE, near, drop, share: sharp, blocks: loud.len() });
        }
    }
    best
}

pub fn upscaled(kind: u32, kbps: u32, wall: Option<Wall>) -> Option<Wall> {
    let whole = matches!(kind, 5 | 11 | 12);
    let claims = whole || kbps >= if kind == 4 { 224 } else { 250 };
    wall.filter(|w| claims && w.hz <= 17_400.0 && (whole || w.near >= 28.0 && w.drop >= 24.0 && w.share >= 0.75))
}

pub fn measure(sound: &Sound) -> Option<Wall> {
    wall(&rows(sound))
}
