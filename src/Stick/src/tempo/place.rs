use super::{
    curves::{Color, Curves},
    line::Line,
    weights::PLACE,
};

pub const EDGE: f64 = 0.015;
const SPANS: [usize; 4] = [8, 16, 32, 64];
const GROUPS: [std::ops::Range<usize>; 4] = [0..3, 3..7, 7..10, 10..12];
const RINGS: usize = 7;
pub const SIZE: usize = 2 * SPANS.len() + 8 * RINGS + 3;

type Ring = [f64; 8];

fn halves(curves: &Curves, line: &Line) -> (i64, Vec<Color>) {
    let half = line.beat / 2.;
    let first = (-line.start / half).ceil() as i64;
    let last = ((curves.seconds() - line.start) / half).floor() as i64;
    let colors = (first..last).map(|k| {
        let from = curves.color_at(line.start + k as f64 * half).ceil().max(0.) as usize;
        let to = curves.color_at(line.start + (k + 1) as f64 * half).ceil().max(0.) as usize;
        let to = to.max(from + 1).min(curves.colors.len());
        let part = &curves.colors[from.min(to)..to];
        let mut mean = [0.; 12];
        part.iter().for_each(|color| mean.iter_mut().zip(color).for_each(|(sum, value)| *sum += value / part.len() as f32));
        mean
    }).collect();
    (first, colors)
}

fn changes(colors: &[Color], span: usize) -> Vec<f64> {
    let mut sums = vec![[0_f64; 12]];
    for color in colors {
        let mut next = sums[sums.len() - 1];
        next.iter_mut().zip(color).for_each(|(sum, value)| *sum += f64::from(*value));
        sums.push(next);
    }
    let change = |at: usize| {
        if at < span || at + span > colors.len() {
            return 0.;
        }
        let far = (0..12).map(|band| {
            let (before, after) = (sums[at][band] - sums[at - span][band], sums[at + span][band] - sums[at][band]);
            ((after - before) / span as f64).powi(2)
        });
        far.sum::<f64>().sqrt()
    };
    (0..=colors.len()).map(change).collect()
}

fn ring(first: i64, values: &[f64]) -> Ring {
    let (mut sums, mut counts) = ([0.; 8], [0.; 8]);
    for (at, value) in values.iter().enumerate() {
        let place = (first + at as i64).rem_euclid(8) as usize;
        sums[place] += value;
        counts[place] += 1.;
    }
    let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
    std::array::from_fn(|place| if mean > 0. { (sums[place] / f64::max(counts[place], 1.) / mean - 1.).clamp(-2., 3.) } else { 0. })
}

fn top(curve: &[f32], from: f64, to: f64) -> f64 {
    let from = from.ceil().max(0.) as usize;
    let to = (to.floor().max(0.) as usize + 1).min(curve.len());
    curve.get(from..to).unwrap_or_default().iter().copied().fold(0., f32::max).into()
}

fn jumps(colors: &[Color], bands: std::ops::Range<usize>) -> Vec<f32> {
    std::iter::once(0.).chain(colors.windows(2).map(|pair| bands.clone().map(|band| (pair[1][band] - pair[0][band]).clamp(0., 4.)).sum())).collect()
}

fn rings(curves: &Curves, line: &Line, first: i64, colors: &[Color]) -> [Ring; RINGS] {
    let wide = 0.1 * line.beat;
    let around = |curve: &[f32], place: &dyn Fn(f64) -> f64, more: f64| {
        let values: Vec<f64> = (0..colors.len()).map(|at| {
            let time = line.start + (first + at as i64) as f64 * line.beat / 2.;
            top(curve, place(time - wide), place(time + wide) + more)
        }).collect();
        ring(first, &values)
    };
    let low: Vec<f64> = colors.iter().map(|color| f64::from(color[0].max(color[1]).max(color[2])).exp().sqrt()).collect();
    let [a, b, c, d] = GROUPS.map(|bands| around(&jumps(&curves.colors, bands), &|time| curves.color_at(time), 1.));
    let kick = around(&curves.kick, &|time| curves.kick_at(time), 0.);
    let rise = around(&curves.rise, &|time| curves.rise_at(time), 0.);
    [kick, rise, a, b, c, d, ring(first, &low)]
}

fn shares(first: i64, colors: &[Color]) -> [Ring; SPANS.len()] {
    SPANS.map(|span| {
        let change = changes(colors, span);
        let mut share = [0.; 8];
        for at in 1..change.len().saturating_sub(1) {
            if change[at] > 0. && change[at] >= change[at - 1] && change[at] > change[at + 1] {
                share[(first + at as i64).rem_euclid(8) as usize] += change[at];
            }
        }
        let whole: f64 = share.iter().sum();
        if whole > 0. { share.map(|value| value * 8. / whole) } else { share }
    })
}

fn heard(curves: &Curves, share: f32) -> f64 {
    let most = curves.attack.iter().copied().fold(0., f32::max);
    curves.attack.iter().position(|value| *value > share * most).map_or(0., |at| at as f64 * curves.grain())
}

pub fn features(curves: &Curves, line: &Line) -> Vec<[f64; SIZE]> {
    let half = line.beat / 2.;
    let (first, colors) = halves(curves, line);
    let (rings, shares) = (rings(curves, line, first, &colors), shares(first, &colors));
    let near = |time: f64, reach: f64| {
        let place = (time - line.start) / half;
        ((place - place.round()).abs() * half <= reach).then_some((place.round() as i64).rem_euclid(8) as usize)
    };
    let hints = [near(heard(curves, 0.1), 0.1 * line.beat), near(heard(curves, 0.002), 0.03), near(0., 0.03)];
    (0..8).map(|place| {
        let change = shares.iter().flat_map(|share| [share[place], share[(place + 7) % 8]]);
        let sound = rings.iter().flat_map(|ring| (0..8).map(|far| ring[(place + far) % 8]));
        let start = hints.iter().map(|hint| f64::from(*hint == Some(place)));
        let mut out = [0.; SIZE];
        out.iter_mut().zip(change.chain(sound).chain(start)).for_each(|(to, value)| *to = value);
        out
    }).collect()
}

pub fn first(curves: &Curves, lines: &[Line; 2]) -> f64 {
    let side = usize::from(lines[1].height > lines[0].height);
    let (line, other) = (&lines[side], &lines[1 - side]);
    if curves.seconds() < 32. * line.beat {
        return line.start + ((heard(curves, 0.002) - EDGE - line.start) / line.beat).ceil() * line.beat;
    }
    let scores: Vec<f64> = features(curves, line).iter().map(|row| super::sum(row, &PLACE)).collect();
    let place = super::likely(&scores).map_or(0, |(place, _)| place);
    let one = line.start + place as f64 * line.beat / 2.;
    if place % 2 == 0 { one } else { other.start + ((one - other.start) / other.beat).round() * other.beat }
}
