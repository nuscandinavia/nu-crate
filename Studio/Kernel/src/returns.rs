use crate::second::shape::Shape;

#[derive(Default, Debug, PartialEq)]
pub struct Returns {
    pub last: Option<usize>,
    pub flat: bool,
}

fn amplitude(level: f32) -> f32 {
    10f32.powf((level - 9.) / 5.)
}

fn median<const N: usize>(x: &[f32]) -> f32 {
    let mut part = [0.; N];
    part.copy_from_slice(&x[..N]);
    part.sort_unstable_by(f32::total_cmp);
    part[N / 2]
}

fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len() as f32
}

pub fn find(shape: &Shape, c: usize, e: Option<usize>, outro: Option<usize>) -> Returns {
    let Some(e) = e.filter(|&e| e > c && e <= shape.beats() && (e - c) % 4 == 0) else { return Returns::default() };
    if shape.high.len() != shape.beats() {
        return Returns::default();
    }
    let (low, loud): (Vec<_>, Vec<_>) = shape.low[c..].chunks_exact(4).zip(shape.high[c..].chunks_exact(4)).map(|(bass, air)| {
        let bass = amplitude(median::<4>(bass));
        (bass, bass + amplitude(median::<4>(air)))
    }).unzip();
    scan(&low, &loud, c, e, outro)
}

fn scan(low: &[f32], loud: &[f32], c: usize, e: usize, outro: Option<usize>) -> Returns {
    let end = (e - c) / 4;
    if end < 16 || end + 4 > low.len() {
        return Returns::default();
    }
    let full = median::<16>(low);
    let total = median::<16>(loud);
    if full < 0.3 || median::<4>(low) < 0.8 * full {
        return Returns::default();
    }
    let on = |x: &[f32]| median::<4>(x) > 0.72 * full;
    let steady = |x: &[f32]| x.windows(8).all(|part| part.iter().filter(|&&b| b > 0.8 * full).count() >= 5);
    let back = |&k: &usize| !on(&low[k - 8..]) && !on(&low[k - 4..]) && on(&low[k..]) && on(&low[k + 4..]);
    let sharp = |&k: &usize| {
        let at = c + 4 * k;
        let before = mean(&low[k - 4..k]);
        let after = mean(&low[k..k + 4]);
        let rise = mean(&loud[k..k + 4]) - mean(&loud[k - 4..k]);
        let close = outro.is_some_and(|h| h <= at + 8 * 4);
        at >= e + 16 * 4 && before < 0.6 * full && after > 0.85 * full && rise > 0.12 * total
            && low[k] > 0.72 * full && low[k - 1] < 0.72 * full
            && median::<16>(&low[k..]) > 0.85 * full
            && (!close || steady(&low[k..k + 16]))
    };
    let last = (16..low.len().saturating_sub(15)).step_by(4).rev().find(back).filter(sharp).map(|k| c + 4 * k);
    let flat = last.is_none() && on(&low[end..]) && steady(&low[..end]);
    Returns { last, flat }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod vectors;
