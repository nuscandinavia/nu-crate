use super::curves::Curves;

const WIDE: f64 = 0.015;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub start: f64,
    pub beat: f64,
    pub height: f64,
    pub share: f64,
}

#[derive(Clone, Copy)]
struct Spot {
    beat: f64,
    at: f64,
    height: f64,
}

fn beats(curves: &Curves, start: f64, beat: f64) -> std::ops::RangeInclusive<i64> {
    let first = (-start / beat).ceil() as i64;
    first..=((curves.seconds() - start) / beat).floor() as i64
}

fn spots(curves: &Curves, line: Line) -> Vec<Spot> {
    let reach = 0.2 * line.beat;
    beats(curves, line.start, line.beat).filter_map(|k| {
        let near = line.start + k as f64 * line.beat;
        let hit = curves.hit(near, WIDE)?;
        ((hit.at - near).abs() <= reach).then_some(Spot { beat: k as f64, at: hit.at, height: hit.height })
    }).collect()
}

fn fit(spots: &[Spot], held: Option<f64>) -> Option<(f64, f64)> {
    let whole: f64 = spots.iter().map(|spot| spot.height).sum();
    if whole <= 0. {
        return None;
    }
    let mean = |pick: fn(&Spot) -> f64| spots.iter().map(|spot| spot.height * pick(spot)).sum::<f64>() / whole;
    let (beat, at) = (mean(|spot| spot.beat), mean(|spot| spot.at));
    if let Some(step) = held {
        return Some((at - beat * step, step));
    }
    let spread: f64 = spots.iter().map(|spot| spot.height * (spot.beat - beat) * (spot.beat - beat)).sum();
    let slope: f64 = spots.iter().map(|spot| spot.height * (spot.beat - beat) * (spot.at - at)).sum();
    if spots.len() < 2 || spread <= 0. {
        return None;
    }
    let step = slope / spread;
    Some((at - beat * step, step))
}

fn close(spots: &[Spot], (start, step): (f64, f64)) -> Vec<Spot> {
    let far = |spot: &Spot| (spot.at - start - spot.beat * step).abs();
    let mut sorted = spots.to_vec();
    sorted.sort_by(|a, b| far(a).total_cmp(&far(b)));
    sorted.truncate((spots.len() * 4).div_ceil(5));
    sorted.retain(|spot| far(spot) <= 0.1 * step);
    sorted
}

fn strong(mut spots: Vec<Spot>) -> Vec<Spot> {
    let mut heights: Vec<f64> = spots.iter().map(|spot| spot.height).collect();
    heights.sort_unstable_by(f64::total_cmp);
    let least = heights.get(heights.len() / 2).map_or(0., |middle| 0.2 * middle);
    spots.retain(|spot| spot.height >= least);
    spots
}

fn follow(curves: &Curves, start: f64, beat: f64) -> Option<(Line, Vec<Spot>)> {
    let mut line = Line { start, beat, height: 0., share: 0. };
    let mut kept = vec![];
    for _ in 0..3 {
        let found = strong(spots(curves, line));
        let Some(first) = fit(&found, None) else { break };
        let near = close(&found, first);
        let Some((start, step)) = fit(&near, None) else { break };
        if (step / beat - 1.).abs() > 0.02 {
            break;
        }
        (line.start, line.beat, kept) = (start, step, near);
    }
    let count = beats(curves, line.start, line.beat).count().max(1);
    line.share = kept.len() as f64 / count as f64;
    line.height = kept.iter().map(|spot| spot.height).sum::<f64>() / count as f64;
    (!kept.is_empty()).then_some((line, kept))
}

fn on(spots: &[Spot], (start, step): (f64, f64)) -> f64 {
    spots.iter().map(|spot| spot.height * (1. - (spot.at - start - spot.beat * step).abs() / 0.01).max(0.)).sum()
}

fn plain((mut line, spots): (Line, Vec<Spot>)) -> Line {
    let whole = (60. / line.beat).round();
    if (60. / line.beat - whole).abs() <= 0.1 {
        let step = 60. / whole;
        let held = fit(&spots, Some(step)).map(|held| fit(&close(&spots, held), Some(step)).unwrap_or(held));
        if let Some(held) = held.filter(|held| on(&spots, *held) >= 0.35 * on(&spots, (line.start, line.beat))) {
            (line.start, line.beat) = held;
        }
    }
    line
}

pub fn lines(curves: &Curves, beat: f64, phase: f64) -> [Line; 2] {
    let [on, off] = [phase, phase + beat / 2.].map(|start| follow(curves, start, beat).map(plain));
    let moved = |line: Line, by: f64| Line { start: line.start + by * line.beat, height: 0., ..line };
    match (on, off) {
        (Some(on), Some(off)) => {
            let far = ((off.start - on.start) / on.beat - 0.5).rem_euclid(1.);
            let apart = far.min(1. - far) > 0.1 || (off.beat / on.beat - 1.).abs() > 1e-4;
            match (apart, on.height >= off.height) {
                (false, _) => [on, off],
                (true, true) => [on, moved(on, 0.5)],
                (true, false) => [moved(off, -0.5), off],
            }
        }
        (Some(on), None) => [on, moved(on, 0.5)],
        (None, Some(off)) => [moved(off, -0.5), off],
        (None, None) => {
            let line = Line { start: phase, beat, height: 0., share: 0. };
            [line, moved(line, 0.5)]
        }
    }
}
