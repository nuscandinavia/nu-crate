mod bank;
mod blue;
mod color;

use crate::model::Waves;
use bank::{Bank, Chains, Curve, DELAY, OUT};
use blue::Blue;
use color::{Detail, Moments};

const BLOCK: usize = 8192;
const FULL: f64 = 32767.;

const PLAIN_LOW: usize = 0;
const LOW: usize = 1;
const BASS: usize = 2;
const RED: usize = 3;
const BLUE: usize = 4;
const MID: usize = 5;
const HIGH: usize = 6;
const GREEN: usize = 7;
const WIDE_RED: usize = 8;
const WIDE_BLUE: usize = 9;
const OLD_LOW: usize = 10;
const OLD_HIGH: usize = 11;
const WIDE_GREEN: usize = 12;
const OLD_MID: usize = 13;

#[derive(Clone, Default)]
struct Slice {
    peaks: [f64; OUT],
    top: f64,
    bottom: f64,
    led: [u32; 3],
    count: u32,
}

pub struct Waver {
    rate: u64,
    frames: u64,
    done: u64,
    edge: u64,
    primed: usize,
    bank: Bank,
    now: Slice,
    moments: Moments,
    detail: Detail,
    blue: Blue,
    wide: Vec<f64>,
    plain: Vec<i16>,
    deep: Vec<f64>,
    bands: [Vec<f32>; 3],
}

fn joined([left, right]: [i16; 2]) -> f64 {
    let (l, r) = (f64::from(left) / FULL, f64::from(right) / FULL);
    let (size, other) = (l.abs(), r.abs());
    let louder = if size > other { l } else { r };
    if (size - other).abs() >= 0.001 { (l + r) / 2. } else { louder }
}

fn whole(value: f64) -> i16 {
    (value * 32768.) as i16
}

impl Slice {
    fn close(&mut self) -> [i16; color::VALUES] {
        let peak = self.peaks.map(whole);
        let share = |value: i16, band: usize| if value == i16::MAX || self.count == 0 { value } else { (i64::from(value) * i64::from(self.led[band]) / i64::from(self.count)) as i16 };
        let out = [
            peak[LOW],
            peak[MID],
            peak[HIGH],
            whole(self.top),
            whole(self.bottom),
            peak[BASS],
            peak[RED],
            peak[GREEN],
            peak[BLUE],
            share(peak[WIDE_RED], 0),
            share(peak[WIDE_GREEN], 1),
            share(peak[WIDE_BLUE], 2),
        ];
        *self = Self::default();
        out
    }
}

impl Waver {
    pub fn new(rate: u32) -> Self {
        let hz = f64::from(rate);
        let (low, high) = (|f| Curve::low(f, hz), |f| Curve::high(f, hz));
        let (under, over) = (|f| Curve::blue_low(f, hz), |f| Curve::blue_high(f, hz));
        let chains = Chains {
            short: [Curve::bass(150., hz), low(300.), low(400.), low(100.), high(1500.)],
            pairs: [
                [high(250.), low(1200.)],
                [high(3000.), low(9000.)],
                [high(300.), low(3000.)],
                [low(200.); 2],
                [high(2000.); 2],
                [Curve::blue_band(150., hz); 2],
                [over(7900.); 2],
            ],
            long: [[high(200.), high(200.), low(2000.), low(2000.)], [over(283.), under(7900.), over(283.), under(7900.)]],
        };
        Self {
            rate: rate.into(),
            frames: 0,
            done: 0,
            edge: u64::from(rate).div_ceil(1000),
            primed: 0,
            bank: Bank::new(&chains),
            now: Slice::default(),
            moments: Moments::default(),
            detail: Detail::new(rate),
            blue: Blue::new(rate),
            wide: vec![],
            plain: vec![],
            deep: vec![],
            bands: [const { vec![] }; 3],
        }
    }

    pub fn push(&mut self, frames: &[[i16; 2]]) {
        self.frames += frames.len() as u64;
        for part in frames.chunks(BLOCK) {
            self.wide.extend(part.iter().map(|frame| joined(*frame)));
            self.plain.extend(part.iter().map(|[left, right]| ((i32::from(*left) + i32::from(*right)) / 2) as i16));
            self.run();
        }
    }

    fn run(&mut self) {
        while self.primed < DELAY && self.primed < self.wide.len() {
            self.bank.step([self.wide[self.primed], f64::from(self.plain[self.primed])]);
            self.primed += 1;
        }
        let count = self.wide.len().saturating_sub(DELAY);
        self.deep.clear();
        self.bands.iter_mut().for_each(Vec::clear);
        let mut at = 0;
        while at < count {
            let take = (count - at).min((self.edge - self.done) as usize);
            self.listen(at, take);
            at += take;
            self.done += take as u64;
            if self.done == self.edge {
                self.moments.push(self.now.close());
                self.edge = ((self.moments.len() as u64 + 1) * self.rate).div_ceil(1000);
            }
        }
        self.detail.push(&self.plain[..count], &self.deep);
        let [low, mid, high] = &self.bands;
        self.blue.push(&self.plain[..count], [low, mid, high]);
        self.wide.drain(..count);
        self.plain.drain(..count);
    }

    fn listen(&mut self, at: usize, take: usize) {
        let mut now = self.now.clone();
        let inputs = self.wide[at + DELAY..][..take].iter().zip(&self.plain[at + DELAY..][..take]);
        for ((wide, plain), x) in inputs.zip(&self.wide[at..][..take]) {
            let y = self.bank.step([*wide, f64::from(*plain)]);
            let mut size = [0.; OUT];
            for lane in 0..OUT {
                size[lane] = y[lane].abs();
                now.peaks[lane] = now.peaks[lane].max(size[lane]);
            }
            now.top = now.top.max(*x);
            now.bottom = now.bottom.min(*x);
            let (red, green, blue) = (y[WIDE_RED], y[WIDE_GREEN], y[WIDE_BLUE]);
            let first = red >= green && red >= blue;
            let second = !first && green >= blue;
            now.led[0] += u32::from(first);
            now.led[1] += u32::from(second);
            now.led[2] += u32::from(!first && !second);
            self.deep.push(size[PLAIN_LOW]);
            for (band, lane) in self.bands.iter_mut().zip([OLD_LOW, OLD_MID, OLD_HIGH]) {
                band.push(size[lane] as f32);
            }
        }
        now.count += take as u32;
        self.now = now;
    }

    pub fn finish(mut self) -> Waves {
        self.wide.extend([0.; DELAY]);
        self.plain.extend([0; DELAY]);
        self.run();
        if self.now.count > 0 {
            self.moments.push(self.now.close());
        }
        while (self.moments.len() as u64) < (self.frames * 1000).div_ceil(self.rate) {
            self.moments.push(Default::default());
        }
        let mut out = Waves { pwv3: self.detail.finish(), ..Default::default() };
        (out.pwav, out.pwv2) = self.blue.finish(self.frames);
        self.moments.paint((self.frames * 150).div_ceil(self.rate) as usize, &mut out);
        out
    }
}
