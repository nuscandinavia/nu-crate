use super::sound::{Sound, RATE};
use std::f32::consts::PI;

pub(crate) const BLOCK: usize = 4096;
const FRAME: usize = 441;
const REACH: usize = 1000;
const STRETCH: usize = 12;
const EDGES: [f64; 9] = [20., 90., 180., 360., 800., 1800., 4000., 8000., 14000.];
const BANDS: usize = EDGES.len() - 1;
const HEARD: f64 = 1e-5;

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Pair {
    pub offset: i64,
    pub gain: f64,
    pub tone: f64,
    pub swing: f64,
    pub apart: f64,
    pub extra: f64,
    pub agree: f64,
    pub least: f64,
    pub exact: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Same,
    Master,
    Other,
}

impl Pair {
    pub fn verdict(&self) -> Verdict {
        if self.exact {
            return Verdict::Same;
        }
        if self.extra > 1.5 {
            return Verdict::Other;
        }
        let steady = self.tone <= 0.6 && self.swing <= 0.6;
        if steady && self.apart == 0. && self.least > 0.9 && 1. - self.least < 0.02 + 8. * (1. - self.agree) {
            Verdict::Same
        } else if !steady && self.least > 0.9 && self.agree > 0.955 {
            Verdict::Master
        } else {
            Verdict::Other
        }
    }
}

pub(crate) struct Fourier {
    turn: Vec<(f32, f32)>,
    order: Vec<u32>,
    window: Vec<f32>,
}

impl Fourier {
    pub(crate) fn new() -> Self {
        let bits = BLOCK.trailing_zeros();
        Self {
            turn: (0..BLOCK / 2).map(|k| (-2. * PI * k as f32 / BLOCK as f32).sin_cos()).map(|(s, c)| (c, s)).collect(),
            order: (0..BLOCK as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect(),
            window: (0..BLOCK).map(|i| 0.5 - 0.5 * (2. * PI * i as f32 / BLOCK as f32).cos()).collect(),
        }
    }

    pub(crate) fn run(&self, a: &[f32], b: &[f32], re: &mut [f32], im: &mut [f32]) {
        for (i, &to) in self.order.iter().enumerate() {
            re[to as usize] = a[i] * self.window[i];
            im[to as usize] = b[i] * self.window[i];
        }
        let mut half = 1;
        while half < BLOCK {
            let step = BLOCK / 2 / half;
            for start in (0..BLOCK).step_by(half * 2) {
                let (ra, rb) = re[start..start + half * 2].split_at_mut(half);
                let (ia, ib) = im[start..start + half * 2].split_at_mut(half);
                for k in 0..half {
                    let (c, s) = self.turn[k * step];
                    let (x, y) = (rb[k] * c - ib[k] * s, rb[k] * s + ib[k] * c);
                    (rb[k], ib[k]) = (ra[k] - x, ia[k] - y);
                    ra[k] += x;
                    ia[k] += y;
                }
            }
            half *= 2;
        }
    }
}

fn envelope(sound: &[f32]) -> Vec<f32> {
    let mut all: Vec<f32> = sound.chunks_exact(FRAME).map(|c| (c.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).sqrt()).collect();
    let mean = all.iter().sum::<f32>() / all.len().max(1) as f32;
    all.iter_mut().for_each(|x| *x -= mean);
    all
}

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0f32; 16];
    let (x, y) = (a.chunks_exact(16), b.chunks_exact(16));
    let rest: f32 = x.remainder().iter().zip(y.remainder()).map(|(a, b)| a * b).sum();
    for (x, y) in x.zip(y) {
        for i in 0..16 {
            sums[i] += x[i] * y[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

fn shared(a: usize, b: usize, lag: i64) -> Option<(usize, usize, usize)> {
    let (from, to) = ((-lag).max(0) as usize, lag.max(0) as usize);
    let count = a.checked_sub(from)?.min(b.checked_sub(to)?);
    (count > 0).then_some((from, to, count))
}

fn best(a: &[f32], b: &[f32], around: i64, reach: i64) -> Option<(i64, f32)> {
    (around - reach..=around + reach)
        .filter_map(|lag| {
            let (x, y, count) = shared(a.len(), b.len(), lag).filter(|s| s.2 * 2 > a.len().min(b.len()))?;
            let (a, b) = (&a[x..x + count], &b[y..y + count]);
            let power = dot(a, a) * dot(b, b);
            (power > 0.).then(|| (lag, dot(a, b) / power.sqrt()))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
}

fn align(a: &[f32], b: &[f32]) -> Option<i64> {
    let (coarse, match_) = best(&envelope(a), &envelope(b), 0, REACH as i64)?;
    if match_ < 0.5 {
        return None;
    }
    let coarse = coarse * FRAME as i64;
    const PIECE: usize = 32768;
    let (from, to, count) = shared(a.len(), b.len(), coarse).filter(|s| s.2 > PIECE * 4)?;
    let loud = |part: usize| {
        let (start, end) = (from + count * part / 4 + 2 * FRAME, from + count * (part + 1) / 4 - PIECE - 2 * FRAME);
        (start..end).step_by(PIECE).max_by(|x, y| dot(&a[*x..x + PIECE], &a[*x..x + PIECE]).total_cmp(&dot(&a[*y..y + PIECE], &a[*y..y + PIECE])))
    };
    let mut found: Vec<i64> = (0..4)
        .filter_map(|part| {
            let at = loud(part)?;
            let other = at - from + to;
            let piece = &a[at..at + PIECE];
            (-2 * FRAME as i64..=2 * FRAME as i64)
                .filter_map(|lag| {
                    let from = usize::try_from(other as i64 + lag).ok()?;
                    let there = b.get(from..from + PIECE)?;
                    let power = dot(there, there);
                    (power > 0.).then(|| (lag, dot(piece, there).abs() / power.sqrt()))
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|m| m.0)
        })
        .collect();
    found.sort_unstable();
    let middle = *found.get(found.len() / 2)?;
    (found.iter().filter(|x| (**x - middle).abs() <= 2).count() * 2 >= found.len()).then_some(coarse + middle)
}

fn middle(all: &mut [f64], at: f64) -> f64 {
    if all.is_empty() {
        return 0.;
    }
    let n = ((all.len() - 1) as f64 * at) as usize;
    *all.select_nth_unstable_by(n, f64::total_cmp).1
}

fn power(sound: &[f32]) -> f64 {
    f64::from(dot(sound, sound)) / sound.len().max(1) as f64
}

#[derive(Clone, Copy, Default)]
struct Cell {
    a: f64,
    b: f64,
    cross: f64,
}

pub fn compare(a: &Sound, b: &Sound) -> Option<Pair> {
    if a.mid == b.mid && a.side == b.side {
        return Some(Pair { agree: 1., least: 1., exact: true, ..Pair::default() });
    }
    let offset = align(&a.mid, &b.mid)?;
    let (from, to, count) = shared(a.mid.len(), b.mid.len(), offset)?;
    let fourier = Fourier::new();
    let bin = |hz: f64| ((hz * BLOCK as f64 / RATE as f64) as usize).max(1);
    let (mut re, mut im) = (vec![0f32; BLOCK], vec![0f32; BLOCK]);
    let blocks = count / BLOCK;
    let mut cells = vec![[Cell::default(); BANDS]; blocks.div_ceil(STRETCH).max(1)];
    let mut sides = vec![Cell::default(); cells.len()];
    for n in 0..blocks {
        let (x, y) = (from + n * BLOCK, to + n * BLOCK);
        fourier.run(&a.mid[x..x + BLOCK], &b.mid[y..y + BLOCK], &mut re, &mut im);
        for (band, cell) in cells[n / STRETCH].iter_mut().enumerate() {
            for k in bin(EDGES[band])..bin(EDGES[band + 1]) {
                let m = BLOCK - k;
                let (ar, ai, br, bi) = (re[k] + re[m], im[k] - im[m], im[k] + im[m], re[m] - re[k]);
                cell.a += f64::from(ar * ar + ai * ai);
                cell.b += f64::from(br * br + bi * bi);
                cell.cross += f64::from(ar * br + ai * bi);
            }
        }
        let (l, r) = (&a.side[x..x + BLOCK], &b.side[y..y + BLOCK]);
        let side = &mut sides[n / STRETCH];
        side.a += f64::from(dot(l, l));
        side.b += f64::from(dot(r, r));
        side.cross += f64::from(dot(l, r));
    }
    let level = |c: &Cell| 10. * (c.b / c.a).log10();
    let mut tops = [(0f64, 0f64); BANDS];
    for row in &cells {
        for (top, cell) in tops.iter_mut().zip(row) {
            *top = (top.0.max(cell.a), top.1.max(cell.b));
        }
    }
    let top = tops.iter().fold((0f64, 0f64), |t, x| (t.0.max(x.0), t.1.max(x.1)));
    let heard = |c: &Cell| c.a > top.0 * HEARD && c.b > top.1 * HEARD;
    let mut all: Vec<f64> = cells.iter().flatten().filter(|c| heard(c)).map(level).collect();
    let gain = middle(&mut all, 0.5);
    let mut tone = 0f64;
    let mut swings = Vec::new();
    let mut usual = [0f64; BANDS];
    for band in 0..BANDS {
        let mut own: Vec<f64> = cells.iter().map(|r| &r[band]).filter(|c| heard(c)).map(level).collect();
        if own.len() * 4 < cells.len() {
            continue;
        }
        usual[band] = middle(&mut own, 0.5);
        if band < BANDS - 1 {
            tone = tone.max((usual[band] - gain).abs());
            swings.extend(own.iter().map(|x| (x - usual[band]).abs()));
        }
    }
    let swing = middle(&mut swings, 0.9);
    let wide = sides.iter().fold((0f64, 0f64), |s, c| (s.0 + c.a, s.1 + c.b));
    let whole = (f64::from(dot(&a.mid, &a.mid)), f64::from(dot(&b.mid, &b.mid)));
    if wide.0 > whole.0 * 1e-3 || wide.1 > whole.1 * 1e-3 {
        tone = tone.max((10. * (wide.1.max(1e-9) / wide.0.max(1e-9)).log10() - gain).abs().min(99.));
    }
    let mut apart = 0;
    let mut agree = Vec::new();
    for (row, side) in cells.iter().zip(&sides) {
        let loud: Vec<_> = row.iter().enumerate().take(BANDS - 1).filter(|(_, c)| heard(c)).collect();
        if loud.is_empty() {
            continue;
        }
        let sum = loud.iter().fold(Cell::default(), |s, (_, c)| Cell { a: s.a + c.a, b: s.b + c.b, cross: s.cross + c.cross });
        let match_ = sum.cross.abs() / (sum.a * sum.b).sqrt();
        agree.push(match_);
        let gone = row.iter().enumerate().take(BANDS - 1).any(|(band, c)| {
            (c.a > top.0 * 1e-3 || c.b > top.1 * 1e-3) && (level(c) - usual[band]).abs() > 4.5
        });
        let wide = side.a.max(side.b) > 1e-3 * BLOCK as f64 && side.cross.abs() < 0.3 * (side.a * side.b).sqrt();
        if gone || match_ < 0.5 || wide {
            apart += 1;
        }
    }
    let outside = |sound: &[f32], from: usize, count: usize| {
        let usual = power(sound) * 1e-3;
        let loud = |part: &[f32]| part.chunks(RATE / 10).filter(|c| power(c) > usual).count() as f64 / 10.;
        loud(&sound[..from]) + loud(&sound[from + count..])
    };
    let extra = outside(&a.mid, from, count).max(outside(&b.mid, to, count));
    let least = agree.iter().copied().fold(1., f64::min);
    let agree = middle(&mut agree, 0.1);
    Some(Pair { offset, gain, tone, swing, apart: f64::from(apart) / cells.len() as f64, extra, agree, least, exact: false })
}
