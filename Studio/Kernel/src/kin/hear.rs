pub(super) const BANDS: usize = 11;
pub(super) const STEPS: usize = 8;
const FRAMES: f32 = 44_100. / 1024.;
const WEIGHT: [f32; BANDS] = [0.7, 0.9, 1., 1., 1., 1., 1.1, 1.6, 1.8, 1.5, 1.];
const LOUD: f32 = 0.446_683_6;
const CALM: f32 = 0.158_489_3;
const SHORTEST: usize = 32;

pub const NAMES: [&str; RAW] = [
    "loud", "p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p9", "p10", "voice", "lowmix", "n_low", "n_mid", "n_high", "o_low",
    "o_mid", "o_high", "r_low", "r_high", "a_high4", "a_high12", "a_low4", "c_low", "c_mid", "c_high", "q_sub", "q_mid", "beats", "melody",
];
pub const RAW: usize = 32;

pub(super) fn db(x: f32) -> f32 {
    10. * (x + 1e-12).log10()
}

fn point(values: &[f32], share: f32) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let at = share * (sorted.len() - 1) as f32;
    let low = at.floor() as usize;
    let high = (low + 1).min(sorted.len() - 1);
    sorted[low] + (sorted[high] - sorted[low]) * (at - low as f32)
}

fn smooth(values: &[f32], width: usize) -> Vec<f32> {
    let mut sums = Vec::with_capacity(values.len() + 1);
    sums.push(0f64);
    values.iter().for_each(|v| sums.push(sums[sums.len() - 1] + f64::from(*v)));
    (0..values.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(width / 2), (i + width - width / 2).min(values.len()));
            ((sums[b] - sums[a]) / (b - a) as f64) as f32
        })
        .collect()
}

pub(super) fn mean(values: impl Iterator<Item = f32>) -> f32 {
    let (sum, count) = values.fold((0f64, 0usize), |(s, n), v| (s + f64::from(v), n + 1));
    if count == 0 { 0. } else { (sum / count as f64) as f32 }
}

pub(super) fn spread(values: &[f32]) -> f32 {
    let middle = mean(values.iter().copied());
    mean(values.iter().map(|v| (v - middle).powi(2))).sqrt()
}

pub(super) fn beat(bands: &[f32], n: usize, step: usize) -> &[f32] {
    let at = (n * STEPS + step) * BANDS;
    &bands[at..at + BANDS]
}

struct Rhythm {
    rate: f32,
    rise: f32,
    first: f32,
    after: [f32; 2],
}

fn rhythm(bands: &[f32], main: &[usize], of: std::ops::Range<usize>, lags: [usize; 2]) -> Rhythm {
    let power: Vec<f32> = main.iter().flat_map(|&n| (0..STEPS).map(move |s| (n, s))).map(|(n, s)| beat(bands, n, s)[of.clone()].iter().sum()).collect();
    let usual = mean(power.iter().copied()).max(1e-20);
    let mut level: Vec<f32> = power.iter().map(|p| (p + usual * 0.01).ln()).collect();
    let middle = mean(level.iter().copied());
    level.iter_mut().for_each(|v| *v -= middle);
    let whole = mean(level.iter().map(|v| v * v)) + 1e-9;
    let rises: Vec<f32> = std::iter::once(0.).chain(level.windows(2).map(|w| (w[1] - w[0]).max(0.))).collect();
    let again = |lag: usize| if level.len() > lag + 8 { mean(level[lag..].iter().zip(&level).map(|(a, b)| a * b)) / whole } else { 0. };
    Rhythm {
        rate: mean(rises.iter().map(|r| f32::from(u8::from(*r > 0.7)))) * STEPS as f32,
        rise: mean(rises.iter().copied()),
        first: mean(power.iter().step_by(STEPS).copied()) / usual,
        after: lags.map(again),
    }
}

fn voices(frames: &[f32], wide: usize) -> Option<(f32, f32)> {
    let count = frames.len() / wide;
    let column = |c: usize| frames.chunks_exact(wide).map(move |f| f[c]);
    let whole: Vec<f32> = column(0).collect();
    let middle: Vec<f32> = column(1).collect();
    let level = smooth(&whole, (8. * FRAMES) as usize);
    let main = point(&level, 0.9) * LOUD;
    let floor = db(point(&middle, 0.9)) - 20.;
    let (mut sung, mut low, mut mid, mut total) = (0usize, 0f64, 0f64, 0usize);
    for (i, voice) in column(2).enumerate().filter(|(i, _)| level[*i] > main) {
        total += 1;
        low += f64::from((whole[i] - middle[i]).max(1e-9));
        mid += f64::from(middle[i]);
        sung += usize::from(db(voice + 1e-9) - db(middle[i] + 1e-9) > -9. && db(middle[i] + 1e-9) > floor);
    }
    (count > 0 && total > 0).then(|| (sung as f32 / total as f32, db((low / total as f64) as f32) - db((mid / total as f64) as f32)))
}

pub(super) struct Parts {
    pub main: Vec<usize>,
    pub calm: Vec<usize>,
}

pub(super) fn parts(bands: &[f32], frames: &[f32], wide: usize) -> Option<Parts> {
    let beats = bands.len() / (STEPS * BANDS);
    if beats < SHORTEST || bands.len() != beats * STEPS * BANDS || wide < 3 || frames.len() < wide * 50 || frames.len() % wide != 0 {
        return None;
    }
    if bands.iter().chain(frames).any(|v| !v.is_finite() || *v < 0.) {
        return None;
    }
    let heard: Vec<f32> = (0..beats)
        .map(|n| (0..STEPS).map(|s| beat(bands, n, s).iter().zip(WEIGHT).map(|(p, w)| p * w).sum::<f32>()).sum::<f32>() / STEPS as f32)
        .collect();
    let level = smooth(&heard, 32);
    let top = point(&level, 0.9);
    (top > 0.).then(|| Parts { main: (0..beats).filter(|n| level[*n] > top * LOUD).collect(), calm: (0..beats).filter(|n| level[*n] < top * CALM).collect() })
}

pub fn measure(bands: &[f32], frames: &[f32], wide: usize) -> Option<[f32; RAW]> {
    let Parts { main, calm } = parts(bands, frames, wide)?;
    let beats = bands.len() / (STEPS * BANDS);
    let shape = |of: &[usize]| -> [f32; BANDS] {
        std::array::from_fn(|b| mean(of.iter().flat_map(|&n| (0..STEPS).map(move |s| beat(bands, n, s)[b]))))
    };
    let (full, quiet) = (shape(&main), shape(&calm));
    let whole: f32 = full.iter().sum();
    let part = |of: std::ops::Range<usize>, usual: f32| {
        if calm.is_empty() { usual } else { db(quiet[of.clone()].iter().sum()) - db(full[of].iter().sum()) }
    };
    let sway = |b: usize| {
        let level: Vec<f32> = main.iter().map(|&n| db(mean((0..STEPS).map(|s| beat(bands, n, s)[b])) + 1e-3)).collect();
        spread(&level)
    };
    let low = rhythm(bands, &main, 0..2, [4, 12]);
    let mid = rhythm(bands, &main, 3..6, [4, 12]);
    let high = rhythm(bands, &main, 7..11, [4, 12]);
    let (voice, lowmix) = voices(frames, wide)?;
    let mut out = [0.; RAW];
    out[0] = db(whole);
    full.iter().enumerate().for_each(|(b, p)| out[1 + b] = db(p / whole));
    out[12..].copy_from_slice(&[
        voice,
        lowmix,
        low.rate,
        mid.rate,
        high.rate,
        low.rise,
        mid.rise,
        high.rise,
        low.first,
        high.first,
        high.after[0],
        high.after[1],
        low.after[0],
        part(0..2, -10.),
        part(3..6, -6.),
        part(7..11, -6.),
        sway(0),
        sway(4),
        beats as f32,
        db(quiet[4..8].iter().sum::<f32>().max(full[4..8].iter().sum::<f32>() * 0.01)) - db(whole),
    ]);
    out.iter().all(|v| v.is_finite()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(beats: usize, level: impl Fn(usize, usize, usize) -> f32) -> Vec<f32> {
        (0..beats).flat_map(|n| (0..STEPS).flat_map(move |s| (0..BANDS).map(move |b| (n, s, b)))).map(|(n, s, b)| level(n, s, b)).collect()
    }
    fn voice(frames: usize, share: f32) -> Vec<f32> {
        (0..frames).flat_map(|i| [10., 5., if (i as f32) < frames as f32 * share { 4. } else { 0.001 }, 0., 0., 0.]).collect()
    }
    fn at(raw: &[f32; RAW], name: &str) -> f32 {
        raw[NAMES.iter().position(|n| *n == name).unwrap()]
    }

    #[test]
    fn hears_the_loud_part_not_the_break() {
        let drop = |n: usize| (64..192).contains(&n);
        let bands = song(256, |n, s, b| if drop(n) { if b < 2 && s % 4 == 0 { 50. } else { 1. } } else { 0.01 });
        let raw = measure(&bands, &voice(3000, 0.5), 6).unwrap();
        let flat = measure(&song(256, |_, _, _| 1.), &voice(3000, 0.), 6).unwrap();
        assert!(at(&raw, "p0") > at(&flat, "p0") + 3.);
        assert!(at(&raw, "n_low") > 1.5 && at(&flat, "n_low") == 0.);
        assert!(at(&raw, "c_low") < -20. && at(&flat, "c_low") == -10.);
        assert!((at(&raw, "voice") - 0.5).abs() < 0.05 && at(&flat, "voice") == 0.);
        assert_eq!(at(&raw, "beats"), 256.);
        assert!(raw.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn louder_drums_mean_more_energy() {
        let play = |level: f32| crate::kin::energy(&measure(&song(256, |_, s, b| if s % 2 == 0 { level * (b + 1) as f32 } else { level * 0.1 }), &voice(3000, 0.), 6).unwrap(), 174.);
        assert!(play(4.) >= play(1.) && play(1.) >= play(0.02));
        assert!((0. ..=10.).contains(&play(1e6)) && (0. ..=10.).contains(&play(1e-6)));
    }

    #[test]
    fn refuses_what_cannot_be_heard() {
        let good = song(64, |_, _, _| 1.);
        let frames = voice(500, 0.5);
        assert!(measure(&good, &frames, 6).is_some());
        assert!(measure(&good[1..], &frames, 6).is_none());
        assert!(measure(&good[..BANDS * STEPS * 8], &frames, 6).is_none());
        assert!(measure(&good, &frames[..12], 6).is_none());
        assert!(measure(&good, &frames, 0).is_none());
        assert!(measure(&song(64, |_, _, _| 0.), &frames, 6).is_none());
        let mut bad = good.clone();
        bad[40] = f32::NAN;
        assert!(measure(&bad, &frames, 6).is_none());
        assert_eq!(point(&[1., 2., 3., 4.], 0.5), 2.5);
        assert_eq!(smooth(&[0., 3., 0.], 2), [0., 1.5, 1.5]);
    }
}
