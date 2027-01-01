use super::hear::{beat, db, mean, parts, spread, Parts, BANDS, STEPS};

const BAR: usize = 4;
const CELLS: usize = 16;
const GROUPS: [std::ops::Range<usize>; 3] = [0..2, 4..7, 8..11];
const LAGS: [usize; 14] = [2, 3, 4, 5, 6, 8, 10, 12, 14, 16, 20, 24, 28, 32];
const FLOOR: f32 = -15.;
const SUNG: usize = 5;
const HITS: usize = GROUPS.len() * (CELLS + STEPS + LAGS.len());
pub const PULSE: usize = GROUPS.len() * (2 * CELLS + STEPS + LAGS.len()) + 2 * BANDS + SUNG;

fn level(power: f32, usual: f32) -> f32 {
    db(power / usual.max(1e-12)).max(FLOOR)
}

fn hits(bands: &[f32], main: &[usize], of: &std::ops::Range<usize>, out: &mut Vec<f32>) {
    const WIDE: usize = BAR * STEPS / CELLS;
    let each = STEPS / WIDE;
    let cell = |n: usize, c: usize| (c * WIDE..(c + 1) * WIDE).map(|s| beat(bands, n, s)[of.clone()].iter().sum::<f32>()).sum::<f32>();
    let usual = mean(main.iter().flat_map(|&n| (0..each).map(move |c| (n, c))).map(|(n, c)| cell(n, c)));
    let mut cells = [(0u32, 0u32); CELLS];
    for &n in main.iter().filter(|n| **n > 0) {
        for c in 0..each {
            let last = if c == 0 { cell(n - 1, each - 1) } else { cell(n, c - 1) };
            let own = cell(n, c);
            let cell = &mut cells[n % BAR * each + c];
            cell.0 += u32::from(own > last * 1.6 && own > usual * 0.5);
            cell.1 += 1;
        }
    }
    out.extend(cells.map(|(hit, count)| hit as f32 / count.max(1) as f32));
}

fn groove(bands: &[f32], main: &[usize], of: &std::ops::Range<usize>, out: &mut Vec<f32>) {
    let power = |n: usize, s: usize| beat(bands, n, s)[of.clone()].iter().sum::<f32>();
    let mut cells = [(0f64, 0u32); BAR * STEPS];
    for &n in main {
        for s in 0..STEPS {
            let cell = &mut cells[n % BAR * STEPS + s];
            cell.0 += f64::from(power(n, s));
            cell.1 += 1;
        }
    }
    let cells = cells.map(|(sum, count)| (sum / f64::from(count.max(1))) as f32);
    let usual = mean(cells.iter().copied());
    out.extend(cells.chunks_exact(BAR * STEPS / CELLS).map(|c| level(mean(c.iter().copied()), usual)));
    out.extend((0..STEPS).map(|s| level(mean((0..BAR).map(|n| cells[n * STEPS + s])), usual)));
    let mut line = vec![f32::NAN; (main.last().map_or(0, |n| n + 1)) * STEPS];
    let mut all = vec![];
    for &n in main {
        for s in 0..STEPS {
            let value = (power(n, s) + usual * 0.01).ln();
            line[n * STEPS + s] = value;
            all.push(value);
        }
    }
    let middle = mean(all.iter().copied());
    let whole = mean(all.iter().map(|v| (v - middle).powi(2))) + 1e-9;
    out.extend(LAGS.map(|lag| {
        mean(line[lag..].iter().zip(&line).filter(|(a, b)| !a.is_nan() && !b.is_nan()).map(|(a, b)| (a - middle) * (b - middle))) / whole
    }));
}

fn sung(frames: &[f32], wide: usize) -> [f32; SUNG] {
    let whole = mean(frames.chunks_exact(wide).map(|f| f[0]));
    std::array::from_fn(|c| if c + 1 < wide { db(mean(frames.chunks_exact(wide).map(|f| f[c + 1])) / whole.max(1e-9)).max(-60.) } else { -60. })
}

pub fn straight(pulse: &[f32; PULSE]) -> f32 {
    let low = &pulse[HITS..HITS + CELLS];
    let each = CELLS / BAR;
    let share = |on: bool| mean(low.iter().enumerate().filter(|(c, _)| (c % each == 0) == on).map(|(_, v)| *v));
    (share(true) - share(false)).clamp(0., 1.)
}

pub fn measure(bands: &[f32], frames: &[f32], wide: usize) -> Option<[f32; PULSE]> {
    let Parts { main, .. } = parts(bands, frames, wide)?;
    let mut out = Vec::with_capacity(PULSE);
    GROUPS.iter().for_each(|of| groove(bands, &main, of, &mut out));
    GROUPS.iter().for_each(|of| hits(bands, &main, of, &mut out));
    for b in 0..BANDS {
        let steps = |n: &usize| { let n = *n; (0..STEPS).map(move |s| db(beat(bands, n, s)[b] + 1e-6)) };
        let line: Vec<f32> = main.iter().flat_map(steps).collect();
        out.push(spread(&line));
        out.push(mean(line.windows(2).map(|w| (w[1] - w[0]).abs())));
    }
    out.extend(sung(frames, wide));
    let out: [f32; PULSE] = out.try_into().ok()?;
    out.iter().all(|v| v.is_finite()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn beat(cells: &[usize]) -> [f32; PULSE] {
        let mut pulse = [0.; PULSE];
        cells.iter().for_each(|c| pulse[HITS + c] = 0.9);
        pulse
    }

    #[test]
    fn a_kick_on_every_beat_is_straight_and_a_broken_one_is_not() {
        let every: Vec<usize> = (0..CELLS).step_by(CELLS / BAR).collect();
        assert!(straight(&beat(&every)) > 0.85);
        assert!(straight(&beat(&[0, 7, 10])) < 0.2);
        assert_eq!(straight(&[0.; PULSE]), 0.);
    }
}
