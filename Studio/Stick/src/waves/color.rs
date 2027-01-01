use crate::model::Waves;
use std::{f64::consts::PI, ops::Range};

const WIDE: usize = 1200;
const FULL: f64 = 32768.;

#[derive(Clone, Copy)]
pub enum Value {
    Low,
    Mid,
    High,
    Top,
    Bottom,
    Bass,
    Red,
    Green,
    Blue,
    WideRed,
    WideGreen,
    WideBlue,
}

pub const VALUES: usize = 12;

#[derive(Default)]
pub struct Moments {
    rows: [Vec<i16>; VALUES],
}

struct Point {
    from: usize,
    to: usize,
}

impl Point {
    fn wider(&self, by: usize, count: usize) -> Range<usize> {
        self.from.saturating_sub(by)..(self.to + by + 1).min(count)
    }
}

fn points(count: usize, moments: usize) -> Vec<Point> {
    let mut out = Vec::with_capacity(count);
    let (mut sum, mut from) = (0, 0);
    for to in 0..moments {
        sum += count;
        for _ in 0..sum / moments {
            if out.len() < count {
                out.push(Point { from, to });
            }
        }
        if sum >= moments {
            from = to + 1;
            sum %= moments;
        }
    }
    out
}

fn height(peak: i32, top: i32) -> u8 {
    if top < 1 {
        return 0;
    }
    let part = f64::from(peak * 32767 / top);
    (part * part * 2.932_745_123_302_746_6e-8) as u8 & 31
}

struct Band {
    raw: f64,
    gain: u16,
}

impl Moments {
    pub fn push(&mut self, values: [i16; VALUES]) {
        for (row, value) in self.rows.iter_mut().zip(values) {
            row.push(value);
        }
    }

    pub fn len(&self) -> usize {
        self.rows[0].len()
    }

    fn row(&self, value: Value) -> &[i16] {
        &self.rows[value as usize]
    }

    fn most(&self, value: Value, range: Range<usize>) -> i16 {
        self.row(value)[range].iter().copied().fold(i16::MIN, i16::max)
    }

    fn least(&self, value: Value, range: Range<usize>) -> i16 {
        self.row(value)[range].iter().copied().fold(i16::MAX, i16::min)
    }

    fn means(&self, points: &[Point]) -> [Vec<f64>; 3] {
        let count = self.len();
        [(Value::Low, count / 1000), (Value::Mid, 2 * (count / 1000) / 3), (Value::High, count / 3000)].map(|(value, lead)| {
            let mut sums = Vec::with_capacity(count + 1);
            let mut sum = 0_i64;
            sums.push(0);
            for v in self.row(value) {
                sum += i64::from(*v);
                sums.push(sum);
            }
            points.iter().map(|point| (sums[point.to + 1] - sums[point.from.saturating_sub(lead)]) as f64 / (point.to + lead - point.from + 1) as f64).collect()
        })
    }

    fn balance(&self, means: &[Vec<f64>; 3]) -> [Band; 3] {
        let sums = [0, 1, 2].map(|n| means[n].iter().sum::<f64>());
        let most = sums.iter().copied().fold(0., f64::max);
        let equal = sums.map(|sum| if sum == 0. { 1. } else { most / sum });
        let tallest = (0..means[0].len()).map(|at| equal[0] * means[0][at] + equal[1] * means[1][at] + equal[2] * means[2][at]).fold(f64::MIN_POSITIVE, f64::max);
        let whole = 0..self.len();
        let peak = |value| f64::from(self.row(value)[whole.clone()].iter().copied().fold(0, i16::max));
        let limits = [peak(Value::Low), peak(Value::Mid), 16384. * (1. - (PI * peak(Value::High) / FULL).cos())];
        [0, 1, 2].map(|n| {
            let raw = FULL * equal[n] / tallest;
            let held = raw.min(FULL / limits[n].max(1.));
            let gain = if held < 0.8 { 80 } else { (100. * held.min(CAPS[n])) as u16 };
            Band { raw, gain }
        })
    }

    pub fn paint(&self, columns: usize, out: &mut Waves) {
        let count = self.len();
        if count == 0 {
            return;
        }
        let (wide, fine) = (points(WIDE, count), points(columns, count));
        let means = self.means(&wide);
        let bands = self.balance(&means);
        out.gains = [0, 1, 2].map(|n| bands[n].gain);
        let factors = [0, 1, 2].map(|n| bands[n].raw.max(0.8).min(CAPS[n]) / 256.);
        out.pwv6 = (0..wide.len()).flat_map(|at| [0, 1, 2].map(|n| (means[n][at] * factors[n]) as u32 as u8)).collect();
        out.pwv4 = wide.iter().flat_map(|point| self.overview(point)).collect();
        out.pwv7 = self.zoomed(&fine, out.gains);
        out.pwv5 = self.colors(&fine);
    }

    fn overview(&self, point: &Point) -> [u8; 6] {
        let count = self.len();
        let near = || point.wider(0, count);
        [
            self.most(Value::Top, near()),
            self.least(Value::Bottom, near()),
            self.most(Value::Bass, near()),
            self.most(Value::WideRed, point.wider(12, count)),
            self.most(Value::WideGreen, point.wider(1, count)),
            self.most(Value::WideBlue, near()),
        ]
        .map(|value| (value / 256) as i8 as u8)
    }

    fn colors(&self, points: &[Point]) -> Vec<u8> {
        let count = self.len();
        let tall = |range: Range<usize>| {
            let (top, bottom) = (self.most(Value::Top, range.clone()), self.least(Value::Bottom, range));
            i32::from(top).abs().max(i32::from(bottom).abs()).min(32767)
        };
        let highest = tall(0..count);
        let paint = |point: &Point| {
            let rgb = [
                self.most(Value::Red, point.wider(12, count)),
                self.most(Value::Green, point.wider(1, count)),
                self.most(Value::Blue, point.wider(0, count)),
            ];
            let [r, g, b] = shade(rgb).map(u16::from);
            (r << 13 | g << 10 | b << 7 | u16::from(height(tall(point.wider(0, count)), highest)) << 2).to_be_bytes()
        };
        points.iter().flat_map(paint).collect()
    }

    fn zoomed(&self, points: &[Point], gains: [u16; 3]) -> Vec<u8> {
        let mut out = vec![0; points.len() * 3];
        let fades = [(Value::Low, 300, 0.99_f32), (Value::Mid, 200, 0.98), (Value::High, 100, 0.97)];
        for (band, (value, back, fade)) in fades.into_iter().enumerate() {
            let gain = f32::from(gains[band]) * 0.01;
            for (at, level) in envelopes(self.row(value), points, back, fade).into_iter().enumerate() {
                let byte = if band < 2 { level * gain / 256. } else { gain * 64. * (1. - (level * std::f32::consts::PI / 32768.).cos()) };
                out[at * 3 + band] = byte as u32 as u8;
            }
        }
        out
    }
}

const CAPS: [f64; 3] = [3., 3., 5.];

fn envelopes(values: &[i16], points: &[Point], back: usize, fade: f32) -> Vec<f32> {
    let next = |level: f32, value: f32| if value > level { value } else { value + (level - value) * fade };
    let mut whole = Vec::with_capacity(values.len());
    let (mut level, mut fresh) = (0_f32, 0);
    for (at, value) in values.iter().enumerate() {
        let value = f32::from(*value);
        if at == 0 || value >= level {
            fresh = at;
        }
        level = if at == 0 { value } else { next(level, value) };
        whole.push((level, fresh));
    }
    points
        .iter()
        .map(|point| {
            let from = point.to.saturating_sub(back);
            let (level, fresh) = whole[point.to];
            if fresh >= from {
                return level;
            }
            values[from + 1..=point.to].iter().fold(f32::from(values[from]), |level, value| next(level, f32::from(*value)))
        })
        .collect()
}

fn shade([red, green, blue]: [i16; 3]) -> [u8; 3] {
    let most = f32::from(red.max(green).max(blue));
    let mut rgb = [255_f32; 3];
    if most > 0. {
        let [mut r, mut g, mut b] = [red, green, blue].map(|v| f32::from(v) * 255. / most);
        b = b.clamp(0., 255.);
        if b < 64. {
            let less = g * r / 765. * (1. - b / 64.);
            r -= less;
            g -= less;
        }
        g += g * -0.002_343_75 * r.max(b).min(128.);
        b *= 1.3;
        rgb = [r, g, b];
    }
    let whole = rgb.map(|v| v.clamp(0., 255.) as u8);
    if whole.iter().all(|v| *v < 32) {
        let most = whole.iter().copied().fold(0, u8::max);
        return whole.map(|v| u8::from(v == most));
    }
    whole.map(|v| v / 32)
}

pub struct Detail {
    size: usize,
    count: usize,
    peak: i32,
    low: f64,
    blocks: Vec<(u16, u8)>,
}

impl Detail {
    pub fn new(rate: u32) -> Self {
        Self { size: (rate as usize / 150).max(1), count: 0, peak: 0, low: 0., blocks: vec![] }
    }

    pub fn push(&mut self, mut sound: &[i16], mut low: &[f64]) {
        while !sound.is_empty() {
            let take = (self.size - self.count).min(sound.len());
            let (part, rest) = sound.split_at(take);
            let (deep, after) = low.split_at(take);
            self.peak = part.iter().fold(self.peak, |peak, v| peak.max(i32::from(*v).abs()));
            self.low = deep.iter().fold(self.low, |peak, v| peak.max(*v));
            self.count += take;
            (sound, low) = (rest, after);
            if self.count == self.size {
                self.close();
            }
        }
    }

    fn close(&mut self) {
        let (peak, low) = (self.peak.min(32767), (self.low as i32).min(32767));
        let white = if peak == 0 { 7 } else { (0..7).find(|n| 8 * low >= (7 - n) * peak).unwrap_or(7) };
        self.blocks.push((peak as u16, white as u8));
        (self.count, self.peak, self.low) = (0, 0, 0.);
    }

    pub fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.close();
        }
        let top = i32::from(self.blocks.iter().map(|block| block.0).max().unwrap_or(0)).max(1);
        self.blocks.iter().map(|(peak, white)| white * 32 + height((*peak).into(), top)).collect()
    }
}
