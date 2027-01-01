const COLUMNS: usize = 400;
const TINY: usize = 100;
const NOTHING: f32 = 0.01;
const FINE_FLOOR: f32 = 327.68;
const FADE: f32 = 0.993_830_3;
const PATIENCE: usize = 9;

#[derive(Clone, Copy)]
struct Clock {
    rest: u32,
    late: u32,
    hold: u32,
}

#[derive(Clone)]
struct Peaks {
    clock: Clock,
    floor: f32,
    ratio: f32,
    heights: Vec<f32>,
    count: usize,
    held: f32,
    age: u32,
    faded: u32,
}

fn below(values: &[f32], bar: f32) -> usize {
    let mut at = 0;
    for part in values.chunks_exact(16) {
        if part.iter().fold(false, |over, v| over | (*v >= bar)) {
            break;
        }
        at += 16;
    }
    at + values[at..].iter().take_while(|v| **v < bar).count()
}

impl Peaks {
    fn new(clock: Clock, floor: f32, ratio: f32) -> Self {
        Self { clock, floor, ratio, heights: vec![], count: 0, held: NOTHING, age: 0, faded: 0 }
    }

    fn put(&mut self, at: usize, value: f32) {
        if self.heights.len() <= at {
            self.heights.resize(at + 1, 0.);
        }
        self.heights[at] = value;
    }

    fn bar(&self) -> f32 {
        if self.held > self.floor { self.held * self.ratio } else { self.floor }
    }

    fn begin(&mut self, value: f32) {
        self.count += 1;
        (self.held, self.age, self.faded) = (value, 0, 0);
    }

    fn fade(&mut self) {
        self.held = (self.held * FADE).max(self.floor);
        self.faded = 0;
    }

    fn meet(&mut self, value: f32, wide: bool) -> bool {
        if self.age < self.clock.rest {
            self.held = self.held.max(value);
            return false;
        }
        self.put(if wide { self.count - 1 } else { self.count }, self.held);
        self.begin(value);
        true
    }

    fn close(&mut self, last: bool) -> usize {
        if last {
            self.put(self.count, self.held);
            self.count += 1;
        }
        self.put(self.count, self.held);
        self.faded = 0;
        self.count
    }

    fn wide(&mut self, values: &[f32]) -> bool {
        let (mut at, mut started) = (0, false);
        while at < values.len() {
            if self.count == 0 {
                let quiet = values[at..].iter().take_while(|v| **v <= self.floor).count();
                at += quiet;
                self.age += quiet as u32;
                if let Some(value) = values.get(at) {
                    self.put(0, *value);
                    self.begin(*value);
                    started = true;
                    at += 1;
                }
                continue;
            }
            let run = below(&values[at..], self.bar()) as u32;
            if run == 0 {
                self.age += 1;
                started |= self.meet(values[at], true);
                at += 1;
                continue;
            }
            let early = self.clock.late.saturating_sub(self.age).min(run);
            if early > 0 {
                self.faded = 0;
            }
            let step = (early + self.clock.hold - self.faded).min(run);
            self.faded += step - early;
            self.age += step;
            at += step as usize;
            if self.faded == self.clock.hold {
                self.fade();
            }
        }
        started
    }

    fn test(&mut self, value: f32) {
        if self.count == 0 {
            if value > self.floor {
                self.put(0, value);
                self.begin(value);
            }
        } else if value >= self.bar() {
            self.meet(value, false);
        } else if self.age <= self.clock.late {
            self.faded = 0;
        } else {
            self.faded += 4;
            if self.faded >= self.clock.hold {
                self.fade();
            }
        }
    }

    fn fine(&mut self, values: &[f32], last: bool) {
        let first = (3 - self.age as usize % 4).min(values.len());
        let (head, rest) = values.split_at(first);
        let top = |part: &[f32]| part.iter().copied().fold(0., f32::max);
        let mut most = top(head);
        self.age += head.len() as u32;
        let mut rest = rest;
        while !rest.is_empty() {
            self.age += 1;
            self.test(most.max(rest[0]));
            rest = &rest[1..];
            let part;
            (part, rest) = rest.split_at((3 - self.age as usize % 4).min(rest.len()));
            most = top(part);
            self.age += part.len() as u32;
        }
        if last && self.age % 4 != 0 {
            self.test(most);
        }
    }
}

struct Block {
    wide: [u32; 3],
    fine: [u32; 2],
    kick: bool,
    mean: Option<f32>,
}

pub struct Blue {
    size: usize,
    sound: Vec<i16>,
    bands: [Vec<f32>; 3],
    wide: [Peaks; 3],
    fine: [Peaks; 2],
    blocks: Vec<Block>,
    sum: f32,
    summed: usize,
}

impl Blue {
    pub fn new(rate: u32) -> Self {
        let rate = rate as f32;
        let clock = Clock { rest: (rate * 0.32).ceil() as u32, late: (rate * 1.714) as u32, hold: ((rate * 0.011_609_977) as u32).max(1) };
        let wide = [0.75, 0.75, 0.66].map(|ratio| Peaks::new(clock, NOTHING, ratio));
        let fine = [0.75; 2].map(|ratio| Peaks::new(clock, FINE_FLOOR, ratio));
        let size = ((rate / 75.) as usize).max(1);
        Self { size, sound: vec![], bands: [const { vec![] }; 3], wide, fine, blocks: vec![], sum: 0., summed: 0 }
    }

    pub fn push(&mut self, sound: &[i16], bands: [&[f32]; 3]) {
        self.sound.extend_from_slice(sound);
        for (band, more) in self.bands.iter_mut().zip(bands) {
            band.extend_from_slice(more);
        }
        let whole = self.sound.len().saturating_sub(1) / self.size;
        for n in 0..whole {
            self.block(n * self.size..(n + 1) * self.size, false);
        }
        let used = whole * self.size;
        self.sound.drain(..used);
        for band in &mut self.bands {
            band.drain(..used);
        }
    }

    fn block(&mut self, span: std::ops::Range<usize>, last: bool) {
        let sound = &self.sound[span.clone()];
        let mut parts = [0_f32; 16];
        parts[0] = self.sum;
        let groups = sound.chunks_exact(16);
        let rest = groups.remainder();
        for group in groups {
            for (part, v) in parts.iter_mut().zip(group) {
                *part += f32::from(v.unsigned_abs());
            }
        }
        const ORDER: [usize; 15] = [8, 4, 0, 13, 9, 5, 1, 14, 10, 6, 2, 15, 11, 7, 3];
        let mut sum = if sound.len() >= 16 { ORDER.iter().fold(parts[12], |sum, n| sum + parts[*n]) } else { self.sum };
        for v in rest {
            sum += f32::from(v.unsigned_abs());
        }
        self.sum = sum;
        self.summed += 1;
        let mut kick = false;
        for (n, (peaks, band)) in self.wide.iter_mut().zip(&self.bands).enumerate() {
            let started = peaks.wide(&band[span.clone()]);
            kick |= started && n == 0;
        }
        for (peaks, band) in self.fine.iter_mut().zip(&self.bands) {
            peaks.fine(&band[span.clone()], last);
        }
        let mean = (self.summed >= PATIENCE || kick).then(|| self.sum / (self.size * self.summed) as f32);
        if mean.is_some() {
            (self.sum, self.summed) = (0., 0);
        }
        let wide = [0, 1, 2].map(|n| self.wide[n].close(last) as u32);
        let fine = [0, 1].map(|n| self.fine[n].close(last) as u32);
        self.blocks.push(Block { wide, fine, kick, mean });
    }

    pub fn finish(mut self, frames: u64) -> (Vec<u8>, Vec<u8>) {
        if frames == 0 {
            return (vec![0xa2; COLUMNS], vec![1; TINY]);
        }
        let left = self.sound.len();
        self.block(0..left, true);
        let total = frames.div_ceil(self.size as u64) as f32;
        let inv = 1. / total;
        let bands = [0, 1, 2].map(|n| self.columns(n, inv, total * 0.005));
        let raw = self.raw(inv);
        let bytes = (0..COLUMNS).map(|at| preview([bands[0][at], bands[1][at], bands[2][at]], raw[at])).collect();
        let width = (((frames - 1) / self.size as u64) as usize / TINY).max(1);
        let fine = [0, 1].map(|n| self.tiny(n, width));
        (bytes, (0..TINY).map(|at| speck(fine[0][at], fine[1][at])).collect())
    }

    fn columns(&self, band: usize, inv: f32, width: f32) -> [f32; COLUMNS] {
        let mut out = [0_f32; COLUMNS];
        let heights = &self.wide[band].heights;
        let (mut at, mut used, mut seen, mut time, mut sum) = (0, 0, 0, 0_f32, 0_f32);
        for (tick, block) in (1_usize..).zip(&self.blocks) {
            let last = tick == self.blocks.len();
            let count = block.wide[band] as usize;
            let stop = if last { count } else { count.saturating_sub(1) };
            if at >= COLUMNS || (!last && used >= stop) {
                continue;
            }
            out[at] = sum;
            time += (tick - seen) as f32;
            for n in used..stop {
                if time >= width {
                    let level = sum * 7500. * inv;
                    out[at] = level;
                    if at + 1 < COLUMNS {
                        out[at + 1] = level;
                    }
                    at += 2;
                    time -= width;
                    while time >= width && at < COLUMNS {
                        at += 2;
                        time -= width;
                    }
                    sum = 0.;
                }
                if at >= COLUMNS {
                    break;
                }
                sum += if last && n + 1 == stop { 0. } else { heights.get(n).copied().unwrap_or(0.).trunc() };
                out[at] = sum;
            }
            (seen, used) = (tick, stop);
        }
        out
    }

    fn raw(&self, inv: f32) -> [f32; COLUMNS] {
        let mut out = [0_f32; COLUMNS];
        let (mut at, mut before, mut first, mut open) = (0, 0_f32, 0, false);
        for (tick, block) in (1_usize..).zip(&self.blocks) {
            let last = tick == self.blocks.len();
            let next = if last { COLUMNS } else { ((tick as f32 * 400. * inv) as usize).min(COLUMNS - 1) };
            out[at.min(COLUMNS - 1)] = before;
            if at < next {
                out[at] = before * 15_000. * inv;
                out[at + 1..next].fill(0.);
                at = next;
            }
            if let Some(mean) = block.mean.filter(|_| at < COLUMNS) {
                if open {
                    out[first] += if at == first { mean } else { mean * 15_000. * inv };
                } else {
                    out[at] += mean;
                    first = at;
                }
            }
            if at < COLUMNS {
                before = out[at];
            }
            open = if block.mean.is_some() { block.kick } else { open || block.kick };
        }
        out
    }

    fn tiny(&self, band: usize, width: usize) -> [i64; TINY] {
        let mut out = [0_i64; TINY];
        let heights = &self.fine[band].heights;
        let (mut at, mut used, mut sum) = (0, 0, 0_i64);
        for (tick, block) in (1_usize..).zip(&self.blocks) {
            if at >= TINY {
                break;
            }
            let next = if tick == self.blocks.len() { TINY } else { (tick / width).min(TINY - 1) };
            out[at] = sum;
            if at < next {
                out[at] = sum * 75 / (2 * width as i64);
                at = next;
                sum = 0;
            }
            let count = block.fine[band] as usize;
            if count > used && tick >= 51 && at < TINY {
                sum += heights.get(used).copied().unwrap_or(0.) as i64;
                out[at] = sum;
            }
            used = count;
        }
        out
    }
}

fn level(value: f32) -> i32 {
    if value <= 0. {
        return 0;
    }
    let loud = (20. * (f64::from(value) / 32768.).log10()) as f32 + 30.5;
    loud.clamp(0., 30.) as i32
}

fn preview([low, mid, high]: [f32; 3], raw: f32) -> u8 {
    const LIMITS: [f32; 23] = [
        50790.4, 39321.6, 30801.92, 25886.72, 23265.28, 21299.2, 19398.4, 17367.04, 15892.48, 14909.44, 13926.4, 12943.36, 11960.32, 10977.28, 9994.24, 9011.2, 8028.16, 7045.12, 6062.08, 5079.04,
        4096., 3112.96, 2195.2,
    ];
    let (l, m, h) = (level(low * 0.5), level(mid * 0.25), level(high));
    let color = match () {
        () if l < 14 => if m - h < 4 { 5 } else { 4 },
        () if m < h => if l <= h { 3 } else { 2 },
        () => u8::from(l <= m),
    };
    let tall = ((1. / 32768.) * low * 0.75 + 0.25).min(1.) * raw;
    let height = LIMITS.iter().position(|limit| tall >= *limit).map_or(2, |n| 25 - n as u8);
    color * 32 + height
}

fn speck(low: i64, mid: i64) -> u8 {
    const LIMITS: [i64; 13] = [20675, 16422, 13045, 10362, 8230, 6538, 5193, 4125, 3276, 2602, 2067, 1642, 1304];
    if low == 0 && mid == 0 {
        return 1;
    }
    LIMITS.iter().position(|limit| low >= *limit).map_or(2, |n| 15 - n as u8)
}
