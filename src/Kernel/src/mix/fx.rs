use super::{Smooth, Wake};
use std::f32::consts::{FRAC_PI_2, TAU};

pub(super) type Pair = [f32; 2];

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Echo,
    Reverb,
    Out,
    Roll,
    Flanger,
    Delay,
    Gate,
}

impl Kind {
    pub(super) const ALL: [Kind; 7] =
        [Kind::Echo, Kind::Reverb, Kind::Out, Kind::Roll, Kind::Flanger, Kind::Delay, Kind::Gate];

    pub(super) fn named(value: f64) -> Self {
        Self::ALL[(value.max(0.) as usize).min(Self::ALL.len() - 1)]
    }
}

#[derive(Clone, Copy)]
pub(super) struct Beat {
    pub frames: f64,
    pub at: Option<f64>,
}

struct Ramp {
    now: f32,
    target: f32,
    step: f32,
}

impl Ramp {
    fn new(now: f32, frames: f32) -> Self {
        Ramp { now, target: now, step: 1. / frames.max(1.) }
    }

    fn set(&mut self, now: f32) {
        (self.now, self.target) = (now, now);
    }

    fn still(&self, at: f32) -> bool {
        self.now == at && self.target == at
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.now < self.target {
            self.now = (self.now + self.step).min(self.target);
        } else if self.now > self.target {
            self.now = (self.now - self.step).max(self.target);
        }
        self.now
    }
}

struct Line {
    data: Vec<Pair>,
    at: u64,
    from: u64,
}

impl Line {
    fn new(size: usize) -> Self {
        Line { data: vec![[0.; 2]; size.next_power_of_two()], at: 0, from: 0 }
    }

    fn clear(&mut self) {
        self.from = self.at;
    }

    #[inline]
    fn push(&mut self, value: Pair) {
        let mask = self.data.len() - 1;
        self.data[self.at as usize & mask] = value;
        self.at += 1;
    }

    #[inline]
    fn read(&self, back: usize) -> Pair {
        let mask = self.data.len() - 1;
        if self.at < self.from + back as u64 {
            return [0.; 2];
        }
        self.data[(self.at - back as u64) as usize & mask]
    }

    #[inline]
    fn soft(&self, back: usize, seam: usize) -> Pair {
        let deep = (self.at - self.from).saturating_sub(back as u64) as f32;
        self.read(back).map(|x| x * (deep / seam as f32).min(1.))
    }

    #[inline]
    fn between(&self, back: f32, side: usize) -> f32 {
        let whole = back as usize;
        let t = back - whole as f32;
        let [a, b, c, d] = [whole - 1, whole, whole + 1, whole + 2].map(|n| self.read(n)[side]);
        let (e, f) = (0.5 * (c - a), 0.5 * (d - b));
        let bend = b - c;
        (((2. * bend + e + f) * t - 3. * bend - 2. * e - f) * t + e) * t + b
    }
}

#[derive(Default)]
struct Tap {
    now: usize,
    old: usize,
    left: usize,
}

impl Tap {
    fn aim(&mut self, to: usize, fade: usize) {
        if self.now == 0 {
            self.now = to;
        } else if self.left == 0 && self.now.abs_diff(to) > (to / 2000).max(8) {
            (self.old, self.now, self.left) = (self.now, to, fade);
        }
    }

    #[inline]
    fn read(&mut self, line: &Line, fade: usize) -> Pair {
        let new = line.read(self.now);
        if self.left == 0 {
            return new;
        }
        let old = line.read(self.old);
        let mix = self.left as f32 / (fade + 1) as f32;
        self.left -= 1;
        [0, 1].map(|i| new[i] + (old[i] - new[i]) * mix)
    }
}

#[derive(Default)]
struct Tone {
    high: Pair,
    low: Pair,
}

impl Tone {
    #[inline]
    fn run(&mut self, x: Pair, top: f32, bottom: f32) -> Pair {
        [0, 1].map(|i| {
            self.high[i] += (x[i] - self.high[i]) * top;
            self.low[i] += (self.high[i] - self.low[i]) * bottom;
            self.high[i] - self.low[i]
        })
    }
}

struct Level {
    peak: f32,
    env: f32,
    gain: f32,
    pace: [f32; 4],
}

impl Level {
    fn new(rate: f32) -> Self {
        let pace = [8., 0.4, 0.002, 0.03].map(|t| 1. - (-1. / (t * rate)).exp());
        Level { peak: 0., env: 0., gain: 1., pace }
    }

    #[inline]
    fn hear(&mut self, dry: Pair) {
        self.peak = dry[0].abs().max(dry[1].abs()).max(self.peak - self.peak * self.pace[0]);
    }

    #[inline]
    fn run(&mut self, dry: Pair, wet: Pair) -> Pair {
        self.hear(dry);
        self.env = wet[0].abs().max(wet[1].abs()).max(self.env - self.env * self.pace[1]);
        let limit = self.peak * 1.15;
        let target = if self.env > limit { limit / self.env } else { 1. };
        self.gain += (target - self.gain) * self.pace[if target < self.gain { 2 } else { 3 }];
        wet.map(|x| x * self.gain)
    }
}

const LINES: usize = 8;
const HOLD: usize = 1 << 13;
const SPREAD: usize = 1 << 11;

struct Hall {
    lines: Vec<[f32; LINES]>,
    soft: Vec<[Pair; 4]>,
    at: usize,
    size: [usize; LINES],
    grain: [usize; 4],
    dull: [f32; LINES],
    low: Pair,
    gain: [f32; LINES],
    goal: [f32; LINES],
    level: f32,
    pace: f32,
    damp: f32,
    bottom: f32,
    turn: f32,
    spin: f32,
    rate: f32,
}

impl Hall {
    fn new(rate: f32) -> Self {
        let scale = rate / 48000.;
        Hall {
            lines: vec![[0.; LINES]; HOLD],
            soft: vec![[[0.; 2]; 4]; SPREAD],
            at: 0,
            size: [1151, 1433, 1721, 2003, 2311, 2657, 2971, 3331].map(|n| (n as f32 * scale) as usize),
            grain: [229, 173, 613, 447].map(|n| (n as f32 * scale) as usize),
            dull: [0.; LINES],
            low: [0.; 2],
            gain: [0.; LINES],
            goal: [0.; LINES],
            level: 0.,
            pace: 1. - (-1. / (0.03 * rate)).exp(),
            damp: 1. - (-TAU * 6500. / rate).exp(),
            bottom: 1. - (-TAU * 160. / rate).exp(),
            turn: 0.,
            spin: 0.6 / rate,
            rate,
        }
    }

    fn clear(&mut self) {
        self.lines.fill([0.; LINES]);
        self.soft.fill([[0.; 2]; 4]);
        self.dull = [0.; LINES];
        self.low = [0.; 2];
        self.gain = self.goal;
    }

    fn aim(&mut self, seconds: f32) {
        self.goal = self.size.map(|n| 10f32.powf(-3. * n as f32 / (seconds * self.rate)));
    }

    #[inline]
    fn run(&mut self, x: Pair) -> Pair {
        let (mask, thin) = (HOLD - 1, SPREAD - 1);
        let mut entry = [0, 1].map(|i| {
            self.low[i] += (x[i] - self.low[i]) * self.bottom;
            x[i] - self.low[i]
        });
        for (stage, &size) in self.grain.iter().enumerate() {
            let old = self.soft[self.at.wrapping_sub(size) & thin][stage];
            let hold = if stage < 2 { 0.72 } else { 0.6 };
            let slot = &mut self.soft[self.at & thin][stage];
            for i in 0..2 {
                let inner = entry[i] - hold * old[i];
                slot[i] = inner;
                entry[i] = old[i] + hold * inner;
            }
        }
        self.turn += self.spin;
        if self.turn >= 1. {
            self.turn -= 1.;
        }
        let sway = 5. + 4. * (1. - 4. * (self.turn - 0.5).abs());
        let whole = sway as usize;
        let rest = sway - whole as f32;
        let mut out = [0f32; LINES];
        for (i, out) in out.iter_mut().enumerate() {
            let size = self.size[i];
            *out = if i % 2 == 0 {
                self.lines[self.at.wrapping_sub(size) & mask][i]
            } else {
                let a = self.lines[self.at.wrapping_sub(size + whole) & mask][i];
                let b = self.lines[self.at.wrapping_sub(size + whole + 1) & mask][i];
                a + (b - a) * rest
            };
        }
        let mut mixed = out;
        for i in 0..LINES {
            self.gain[i] += (self.goal[i] - self.gain[i]) * self.pace;
            self.dull[i] += (out[i] - self.dull[i]) * self.damp;
            mixed[i] = self.dull[i] * self.gain[i];
        }
        for span in [4, 2, 1] {
            for i in 0..LINES {
                if i & span == 0 {
                    let (a, b) = (mixed[i], mixed[i + span]);
                    (mixed[i], mixed[i + span]) = (a + b, a - b);
                }
            }
        }
        let slot = &mut self.lines[self.at & mask];
        for i in 0..LINES {
            slot[i] = mixed[i] * 0.353_553_4 + entry[i / 2 % 2] * if i < 4 { 0.5 } else { -0.5 };
        }
        self.at = self.at.wrapping_add(1);
        let mid = self.gain[3];
        self.level = (1. - mid * mid).max(0.02).sqrt() * 1.1;
        [
            (out[0] - out[2] + out[4] - out[7]) * self.level,
            (out[1] - out[3] + out[5] - out[6]) * self.level,
        ]
    }
}

pub(super) struct Unit {
    rate: f32,
    kind: Kind,
    next: Kind,
    on: bool,
    live: bool,
    used: bool,
    beats: f64,
    amount: Smooth,
    pace: f32,
    dry: Ramp,
    feed: Ramp,
    depth: Ramp,
    kill: Ramp,
    past: Line,
    echo: Line,
    tap: Tap,
    fade: usize,
    seam: usize,
    first: usize,
    age: usize,
    quiet: usize,
    tone: Tone,
    hall: Hall,
    level: Level,
    spot: usize,
    left: usize,
    leaving: usize,
    span: usize,
    turn: f64,
    phase: f64,
    swing: f32,
    open: f32,
}

const SILENT: f32 = 3e-5;

impl Unit {
    pub(super) fn new(rate: f64) -> Self {
        let size = (4.4 * rate) as usize;
        let rate = rate as f32;
        Unit {
            rate,
            kind: Kind::Echo,
            next: Kind::Echo,
            on: false,
            live: false,
            used: false,
            beats: 1.,
            amount: Smooth { now: 0.5, target: 0.5 },
            pace: 1. - (-1. / (0.02 * rate)).exp(),
            dry: Ramp::new(1., 0.012 * rate),
            feed: Ramp::new(0., 0.008 * rate),
            depth: Ramp::new(0., 0.012 * rate),
            kill: Ramp::new(1., 0.03 * rate),
            past: Line::new(size),
            echo: Line::new(size),
            tap: Tap::default(),
            fade: (0.03 * rate) as usize,
            seam: (0.005 * rate) as usize,
            first: 0,
            age: 0,
            quiet: 0,
            tone: Tone::default(),
            hall: Hall::new(rate),
            level: Level::new(rate),
            spot: 0,
            left: 0,
            leaving: 0,
            span: 0,
            turn: 0.,
            phase: 0.,
            swing: 0.,
            open: 1.,
        }
    }

    pub(super) fn again(&self, rate: f64) -> Self {
        let mut next = Unit::new(rate);
        (next.kind, next.next, next.beats, next.used) = (self.next, self.next, self.beats, self.used);
        next.amount.aim(self.amount.target as f64, false);
        if self.on {
            next.switch(true);
        }
        next
    }

    pub(super) fn busy(&self) -> bool {
        self.live
    }

    pub(super) fn rings(&self) -> bool {
        self.live && self.kind != Kind::Gate && self.quiet < self.limit()
    }

    fn limit(&self) -> usize {
        self.tap.now.max(self.span).max(HOLD) + self.fade + self.seam
    }

    pub(super) fn choose(&mut self, kind: Kind, beats: f64, amount: f64) {
        self.beats = beats.clamp(0.125, 4.);
        self.amount.aim(amount.clamp(0., 1.), self.live);
        self.next = kind;
        if !self.live && kind != self.kind {
            self.kind = kind;
        }
    }

    pub(super) fn switch(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        self.on = on;
        if !on {
            return;
        }
        if !self.live {
            self.start();
        }
        self.first = 0;
        self.quiet = 0;
    }

    fn start(&mut self) {
        self.live = true;
        self.kind = self.next;
        self.echo.clear();
        self.tap = Tap::default();
        self.tone = Tone::default();
        self.dry.set(1.);
        self.feed.set(0.);
        self.depth.set(0.);
        self.kill.set(1.);
        if self.kind == Kind::Reverb {
            self.hall.clear();
        }
        (self.quiet, self.age, self.first) = (0, 0, 0);
        (self.spot, self.left, self.span, self.turn) = (0, 0, 0, 0.);
        self.open = 1.;
        self.swing = 0.;
    }

    fn period(&self, beat: f64) -> f64 {
        let top = (self.echo.data.len() - self.fade - 4096) as f64;
        let mut period = (self.beats * beat).max(self.seam as f64 * 2. + 8.);
        while period > top {
            period /= 2.;
        }
        period
    }

    pub(super) fn follow(&mut self, left: &[f32], right: &[f32]) {
        self.used = true;
        for (l, r) in left.iter().zip(right.iter()) {
            self.past.push([*l, *r]);
            self.level.hear([*l, *r]);
        }
    }

    pub(super) fn render(&mut self, left: &mut [f32], right: &mut [f32], beat: Beat) {
        if !self.live {
            return self.follow(left, right);
        }
        if self.kind != Kind::Out {
            for (l, r) in left.iter().zip(right.iter()) {
                self.past.push([*l, *r]);
            }
        }
        let beat = Beat { frames: if beat.frames.is_finite() { beat.frames.clamp(1000., 4e5) } else { 0.5 * self.rate as f64 }, ..beat };
        let changing = self.next != self.kind;
        self.kill.target = if changing { 0. } else { 1. };
        let on = self.on && !changing;
        let hold = on as u8 as f32;
        self.feed.target = hold;
        self.depth.target = hold;
        match self.kind {
            Kind::Echo => self.echoes(left, right, beat, true),
            Kind::Delay => self.echoes(left, right, beat, false),
            Kind::Reverb => self.reverb(left, right, beat),
            Kind::Out => self.out(left, right, beat, on),
            Kind::Roll => self.roll(left, right, beat),
            Kind::Flanger => self.flanger(left, right, beat),
            Kind::Gate => self.gate(left, right, beat),
        }
        if changing {
            if self.kill.now == 0. && self.dry.now == 1. && (self.depth.now == 0. || self.tails()) {
                self.start();
                self.live = self.on;
            }
        } else if !self.on {
            let done = if self.tails() { self.quiet >= self.limit() } else { self.depth.now == 0. };
            if done && self.dry.still(1.) {
                self.live = false;
            }
        }
    }

    fn tails(&self) -> bool {
        matches!(self.kind, Kind::Echo | Kind::Delay | Kind::Reverb | Kind::Out)
    }

    #[inline]
    fn hush(&mut self, wet: Pair) {
        self.quiet = if wet[0].abs().max(wet[1].abs()) > SILENT { 0 } else { self.quiet + 1 };
    }

    fn thin(&mut self, share: f32) {
        self.dry.target = if self.feed.target > 0. { 1. - share * self.amount.target } else { 1. };
    }

    fn cut(&self, hertz: f32) -> f32 {
        1. - (-TAU * hertz / self.rate).exp()
    }

    fn echoes(&mut self, left: &mut [f32], right: &mut [f32], beat: Beat, again: bool) {
        self.tap.aim(self.period(beat.frames) as usize, self.fade);
        self.thin(0.25);
        let (top, bottom) = (self.cut(9000.), self.cut(50.));
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r];
            let amount = self.amount.next(self.pace);
            let wet = self.tap.read(&self.echo, self.fade);
            let feed = self.feed.next();
            if again {
                let back = self.tone.run(wet, top, bottom);
                let hold = 0.25 + 0.55 * amount;
                self.echo.push([0, 1].map(|i| x[i] * feed + back[i] * hold));
            } else {
                self.echo.push(x.map(|x| x * feed));
            }
            self.hush(wet);
            let wet = self.level.run(x, wet);
            let share = 0.9 * (amount * FRAC_PI_2).sin() * self.kill.next();
            let dry = self.dry.next();
            *l = x[0] * dry + wet[0] * share;
            *r = x[1] * dry + wet[1] * share;
        }
    }

    fn reverb(&mut self, left: &mut [f32], right: &mut [f32], beat: Beat) {
        let fresh = self.hall.goal[0] == 0.;
        self.hall.aim((0.25 + 2.4 * (self.beats * beat.frames) as f32 / self.rate).clamp(0.3, 10.));
        if fresh {
            self.hall.gain = self.hall.goal;
        }
        self.thin(0.25);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r];
            let amount = self.amount.next(self.pace);
            let feed = self.feed.next();
            let wet = self.hall.run(x.map(|x| x * feed));
            self.hush(wet);
            let wet = self.level.run(x, wet);
            let share = 0.9 * (amount * FRAC_PI_2).sin() * self.kill.next();
            let dry = self.dry.next();
            *l = x[0] * dry + wet[0] * share;
            *r = x[1] * dry + wet[1] * share;
        }
    }

    fn out(&mut self, left: &mut [f32], right: &mut [f32], beat: Beat, on: bool) {
        let period = self.period(beat.frames) as usize;
        self.tap.aim(period, self.fade);
        if self.on && self.first == 0 {
            self.first = period;
            self.age = 0;
        }
        self.dry.target = if on { 0. } else { 1. };
        let (top, bottom) = (self.cut(12000.), self.cut(140.));
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r];
            let amount = self.amount.next(self.pace);
            let mut wet = self.tap.read(&self.echo, self.fade);
            if self.first > 0 && self.age < self.first + self.seam {
                let rise = (self.age as f32 / self.seam as f32).min(1.);
                let fall = 1. - self.age.saturating_sub(self.first) as f32 / self.seam as f32;
                let old = self.past.soft(self.first, self.seam);
                wet = [0, 1].map(|i| wet[i] + old[i] * rise.min(fall));
                self.age += 1;
            }
            let back = self.tone.run(wet, top, bottom);
            let hold = 0.45 + 0.45 * amount;
            self.echo.push(back.map(|x| x * hold));
            self.past.push(x);
            self.hush(wet);
            let wet = self.level.run(x, wet);
            let share = self.kill.next();
            let dry = self.dry.next();
            *l = x[0] * dry + wet[0] * share;
            *r = x[1] * dry + wet[1] * share;
        }
    }

    fn roll(&mut self, left: &mut [f32], right: &mut [f32], beat: Beat) {
        let span = self.period(beat.frames) as usize;
        if self.first == 0 && self.depth.now > 0. {
            self.depth.target = 0.;
        } else if self.first == 0 {
            (self.first, self.age, self.spot, self.left, self.span, self.turn) = (1, 0, 0, 0, span, 0.);
        }
        let size = span as f64 / beat.frames;
        if self.span.abs_diff(span) > span / 10 {
            let spot = ((self.turn / size).fract() * span as f64) as usize;
            (self.leaving, self.left) = (self.spot, self.seam);
            self.spot = spot;
        }
        self.span = span;
        let mask = self.echo.data.len() - 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r];
            if self.age <= mask {
                self.echo.data[self.age] = x;
            }
            if self.spot >= self.span && self.left == 0 {
                (self.leaving, self.left) = (self.spot, self.seam);
                self.spot -= self.span;
            }
            let mut wet = self.echo.data[self.spot & mask];
            if self.left > 0 {
                let old = self.echo.data[self.leaving.min(self.age) & mask];
                let mix = self.left as f32 / (self.seam + 1) as f32;
                wet = [0, 1].map(|i| wet[i] + (old[i] - wet[i]) * mix);
                self.left -= 1;
                self.leaving += 1;
            }
            self.age += 1;
            self.spot += 1;
            self.turn += 1. / beat.frames;
            self.hush(wet);
            let share = (2. * self.amount.next(self.pace)).min(1.) * self.depth.next();
            self.kill.next();
            *l = x[0] + (wet[0] - x[0]) * share;
            *r = x[1] + (wet[1] - x[1]) * share;
        }
    }

    fn drift(&mut self, beat: Beat) -> f64 {
        let step = 1. / (self.beats * beat.frames);
        let Some(at) = beat.at else { return step };
        let away = (at / self.beats - self.phase).rem_euclid(1.);
        let away = if away > 0.5 { away - 1. } else { away };
        step * (1. + (away * 4.).clamp(-0.5, 0.5))
    }

    fn flanger(&mut self, left: &mut [f32], right: &mut [f32], beat: Beat) {
        let step = self.drift(beat);
        self.thin(0.3);
        let period = (self.beats * beat.frames) as f32;
        let reach = (0.0025 * self.rate).min(0.01 * period / std::f32::consts::PI);
        let base = 0.0005 * self.rate + 2.;
        if self.swing == 0. {
            self.swing = reach;
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r];
            let amount = self.amount.next(self.pace);
            self.swing += (reach - self.swing) * self.pace;
            self.phase += step;
            if self.phase >= 1. {
                self.phase -= 1.;
            }
            let (sin, cos) = (self.phase as f32 * TAU).sin_cos();
            let wet = [
                self.echo.between(base + self.swing * (1. - cos), 0),
                self.echo.between(base + self.swing * (1. - sin), 1),
            ];
            let hold = 0.6 * amount;
            let feed = self.feed.next();
            self.echo.push([0, 1].map(|i| x[i] * feed + wet[i] * hold));
            self.hush(wet);
            let wet = self.level.run(x, wet);
            let share = 0.7 * amount * self.depth.next();
            self.kill.next();
            let dry = self.dry.next();
            *l = x[0] * dry + wet[0] * share;
            *r = x[1] * dry + wet[1] * share;
        }
    }

    fn gate(&mut self, left: &mut [f32], right: &mut [f32], beat: Beat) {
        let step = 1. / (self.beats * beat.frames);
        if let Some(at) = beat.at {
            self.phase = (at / self.beats).rem_euclid(1.);
        }
        let pace = 1. / (0.004 * self.rate);
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let shut = self.phase >= 0.5;
            self.open = if shut { (self.open - pace).max(0.) } else { (self.open + pace).min(1.) };
            let shape = self.open * self.open * (3. - 2. * self.open);
            let amount = self.amount.next(self.pace);
            let share = amount * (2. - amount) * self.depth.next();
            self.kill.next();
            let level = 1. - share * (1. - shape);
            *l *= level;
            *r *= level;
            self.phase += step;
            if self.phase >= 1. {
                self.phase -= 1.;
            }
        }
    }

    pub(super) unsafe fn wake(&self) {
        super::wake((self as *const Self).cast(), std::mem::size_of::<Self>());
        if !self.used {
            return;
        }
        for line in [&self.past, &self.echo] {
            line.data.wake();
        }
        self.hall.lines.wake();
        self.hall.soft.wake();
    }
}
