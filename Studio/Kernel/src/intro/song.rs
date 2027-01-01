use std::f32::consts::TAU;

const RATE: usize = 44_100;
pub const BPM: f64 = 174.;
pub const BARS: usize = 156;
pub const CUES: [(char, usize); 7] = [('A', 8), ('B', 24), ('C', 40), ('F', 72), ('D', 88), ('E', 104), ('H', 136)];
pub const MEMORY: [usize; 10] = [8, 24, 40, 56, 72, 88, 104, 120, 128, 136];
pub const VOCAL: [(usize, usize); 3] = [(24, 40), (56, 72), (72, 88)];
const BEAT: f64 = RATE as f64 * 60. / BPM;
const BAR: f64 = BEAT * 4.;
pub const LOOP: usize = 8;
pub const BIN: usize = 256;

pub fn voiced(bar: usize) -> bool {
    VOCAL.iter().any(|&(from, to)| (from..to).contains(&bar))
}
pub fn start(bar: f64) -> usize {
    (bar * BAR).round() as usize
}

struct Noise(u32);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2. - 1.
    }
}

#[derive(Clone, Copy, Default)]
struct Filter {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}
enum Shape {
    Low,
    High,
    Band,
}
impl Filter {
    fn new(shape: Shape, hertz: f32, q: f32) -> Self {
        let mut one = Self::default();
        one.tune(shape, hertz, q);
        one
    }
    fn tune(&mut self, shape: Shape, hertz: f32, q: f32) {
        let turn = TAU * hertz.clamp(16., 19_000.) / RATE as f32;
        let (sin, cos) = turn.sin_cos();
        let alpha = sin / (2. * q);
        let over = 1. / (1. + alpha);
        self.b = match shape {
            Shape::Low => [(1. - cos) * 0.5, 1. - cos, (1. - cos) * 0.5],
            Shape::High => [(1. + cos) * 0.5, -1. - cos, (1. + cos) * 0.5],
            Shape::Band => [alpha, 0., -alpha],
        }
        .map(|v| v * over);
        self.a = [-2. * cos * over, (1. - alpha) * over];
    }
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

type Pair = [f32; 2];

fn note(semis: f32) -> f32 {
    440. * ((semis - 69.) / 12.).exp2()
}
fn saw(phase: f32, step: f32) -> f32 {
    let mut out = 2. * phase - 1.;
    if phase < step {
        let t = phase / step;
        out -= 2. * t - t * t - 1.;
    } else if phase > 1. - step {
        let t = (phase - 1.) / step;
        out -= t * t + 2. * t + 1.;
    }
    out
}

fn kick(out: &mut [Pair], at: usize, gain: f32) {
    let mut noise = Noise(7);
    let mut turn = 0.;
    for (i, frame) in out.iter_mut().skip(at).take(RATE / 3).enumerate() {
        let t = i as f32 / RATE as f32;
        turn += (47. + 150. * (-t * 42.).exp() + 420. * (-t * 260.).exp()) / RATE as f32;
        let body = (TAU * turn).sin() * (-t * 8.5).exp() * (1. - (-t * 1800.).exp());
        let click = noise.next() * (-t * 700.).exp() * 0.35;
        let hit = ((body * 1.5 + click) * 1.3).tanh() * gain * (1. - t * 3.).clamp(0., 1.);
        frame[0] += hit;
        frame[1] += hit;
    }
}
fn snare(out: &mut [Pair], at: usize, gain: f32, seed: u32) {
    let mut noise = Noise(seed | 1);
    let (mut crack, mut air) = (Filter::new(Shape::Band, 2_300., 0.6), Filter::new(Shape::High, 5_200., 0.7));
    let mut turn = [0f32; 2];
    for (i, frame) in out.iter_mut().skip(at).take(RATE * 3 / 10).enumerate() {
        let t = i as f32 / RATE as f32;
        let drop = 1. + 0.9 * (-t * 95.).exp();
        turn[0] += 196. * drop / RATE as f32;
        turn[1] += 331. * drop / RATE as f32;
        let body = (TAU * turn[0]).sin() * (-t * 19.).exp() + 0.5 * (TAU * turn[1]).sin() * (-t * 27.).exp();
        let raw = noise.next();
        let snap = crack.run(raw) * 2.1 * (-t * 20.).exp() + air.run(raw) * 0.62 * (-t * 13.).exp();
        let hit = ((body * 0.85 + snap) * 1.35).tanh() * gain * (1. - t * 3.3).clamp(0., 1.);
        let wide = raw * 0.1 * (-t * 16.).exp() * gain;
        frame[0] += hit + wide;
        frame[1] += hit - wide;
    }
}
fn hat(out: &mut [Pair], at: usize, gain: f32, fall: f32, side: f32, seed: u32) {
    let mut noise = Noise(seed | 1);
    let mut high = Filter::new(Shape::High, 7_800., 0.8);
    for (i, frame) in out.iter_mut().skip(at).take((RATE as f32 * 5. / fall) as usize).enumerate() {
        let t = i as f32 / RATE as f32;
        let ring = [5_320f32, 7_140., 8_930.].iter().map(|f| (TAU * f * t).sin().signum()).sum::<f32>() * 0.16;
        let hit = high.run(noise.next() * 0.8 + ring) * (-t * fall).exp() * gain * (1. - (-t * 3000.).exp());
        frame[0] += hit * (1. - side);
        frame[1] += hit * (1. + side);
    }
}

fn at(bar: usize, sixteenth: f64) -> usize {
    ((bar as f64 * 16. + sixteenth) * BEAT / 4.).round() as usize
}

fn drums(fill: bool) -> Vec<Pair> {
    let mut out = vec![[0.; 2]; at(LOOP, 0.) + RATE / 3];
    for bar in 0..LOOP {
        let turn = fill && bar == LOOP - 1;
        let kicks: &[f64] = if turn { &[0., 7.] } else if bar % 4 == 3 { &[0., 6., 10.] } else { &[0., 10.] };
        for &step in kicks {
            kick(&mut out, at(bar, step), 0.92);
        }
        for step in [4., 12.] {
            snare(&mut out, at(bar, step), 0.84, 91 + bar as u32);
        }
        for (step, gain) in [(7., 0.13), (9., 0.18), (14.98, 0.12)] {
            snare(&mut out, at(bar, step), gain, 400 + bar as u32);
        }
        if turn {
            for (n, step) in [8., 10., 13., 14., 15.].into_iter().enumerate() {
                snare(&mut out, at(bar, step), 0.3 + 0.1 * n as f32, 700 + n as u32);
            }
        }
        for step in 0..16 {
            let swing = if step % 2 == 1 { 0.16 } else { 0. };
            let (gain, fall) = if step % 4 == 2 { (0.20, 26.) } else { ([0.12, 0.05, 0., 0.07][step % 4], 85.) };
            hat(&mut out, at(bar, step as f64 + swing), gain, fall, if step % 8 < 4 { -0.25 } else { 0.25 }, 1_000 + (bar * 16 + step) as u32);
        }
    }
    let tail = out.split_off(at(LOOP, 0.));
    for (frame, extra) in out.iter_mut().zip(tail) {
        frame[0] += extra[0];
        frame[1] += extra[1];
    }
    out
}

const ROOTS: [f32; 4] = [29., 25., 32., 27.];

fn bass(second: bool) -> Vec<Pair> {
    let len = at(LOOP, 0.);
    let mut out = vec![[0.; 2]; len];
    let rhythm: &[(f64, f64, f32)] = if second {
        &[(0., 3., 0.), (3., 1.6, 0.), (6., 3., 0.), (9., 1., 12.), (10., 4., 0.), (14., 1.8, -2.)]
    } else {
        &[(0., 5.4, 0.), (6., 3.6, 0.), (10., 3., 0.), (13., 2.6, 3.)]
    };
    let mut turn = [0f32, 0.31, 0.62, 0.17, 0.77];
    let (mut left, mut right) = (Filter::default(), Filter::default());
    let mut sub = 0f32;
    for bar in 0..LOOP {
        let root = ROOTS[bar / 2];
        for (n, &(step, long, shift)) in rhythm.iter().enumerate() {
            let (from, count) = (at(bar, step), (long * BEAT / 4.) as usize);
            let pitch = note(root + shift);
            for i in 0..count.min(len - from) {
                let t = i as f32 / RATE as f32;
                let along = i as f32 / count as f32;
                let gate = (t * 260.).min(1.) * ((1. - along) * count as f32 / 420.).min(1.);
                if i % 32 == 0 {
                    let wob = 0.5 - 0.5 * (TAU * along * if second && n % 2 == 0 { 2. } else { 1. } + 0.4).cos();
                    let open = 150. + 1_500. * wob * (0.55 + 0.45 * ((bar % 4) as f32 / 3.));
                    left.tune(Shape::Low, open, 1.9);
                    right.tune(Shape::Low, open * 1.07, 1.9);
                }
                sub = (sub + pitch / RATE as f32).fract();
                let mut sides = [0f32; 2];
                for (k, detune) in [0.988f32, 1.011, 1., 0.994, 1.006].into_iter().enumerate() {
                    let step = 2. * pitch * detune / RATE as f32;
                    turn[k] = (turn[k] + step).fract();
                    let voice = saw(turn[k], step);
                    sides[0] += voice * [0.9, 0.2, 0.5, 0.8, 0.3][k];
                    sides[1] += voice * [0.2, 0.9, 0.5, 0.3, 0.8][k];
                }
                let low = (TAU * sub).sin() * 0.62;
                let frame = &mut out[from + i];
                frame[0] = (low + (left.run(sides[0]) * 0.42).tanh() * 0.42) * gate;
                frame[1] = (low + (right.run(sides[1]) * 0.42).tanh() * 0.42) * gate;
            }
        }
    }
    out
}

struct Room {
    lines: [Vec<f32>; 4],
    at: usize,
    damp: [f32; 4],
}
impl Room {
    fn new() -> Self {
        Self { lines: [1_557, 1_997, 2_683, 3_301].map(|n| vec![0.; n]), at: 0, damp: [0.; 4] }
    }
    fn run(&mut self, x: Pair, hold: f32) -> Pair {
        let mut tap = [0f32; 4];
        for k in 0..4 {
            let line = &self.lines[k];
            let raw = line[self.at % line.len()];
            self.damp[k] += (raw - self.damp[k]) * 0.42;
            tap[k] = self.damp[k];
        }
        let half = tap.iter().sum::<f32>() * 0.5;
        for k in 0..4 {
            let size = self.lines[k].len();
            self.lines[k][self.at % size] = (tap[k] - half) * -hold + x[k % 2];
        }
        self.at += 1;
        [tap[0] + tap[2], tap[1] + tap[3]]
    }
}

const CHORDS: [[f32; 5]; 4] = [[53., 56., 60., 63., 67.], [53., 56., 60., 61., 68.], [51., 56., 60., 63., 70.], [51., 55., 58., 62., 67.]];

fn pads() -> Vec<Pair> {
    let len = at(LOOP, 0.);
    let mut out = vec![[0.; 2]; len];
    let mut turn = [[0f32; 2]; 5];
    for (k, voice) in turn.iter_mut().enumerate() {
        *voice = [k as f32 * 0.21 % 1., k as f32 * 0.37 % 1.];
    }
    let mut low = [Filter::default(); 2];
    let mut room = Room::new();
    let mut now = CHORDS[0].map(note);
    for pass in 0..2 {
        for i in 0..len {
            let bar = i as f64 / BAR;
            let chord = CHORDS[(bar / 2.) as usize % 4];
            if i % 64 == 0 {
                let open = 700. + 900. * (0.5 - 0.5 * (TAU * bar as f32 / 8.).cos());
                low[0].tune(Shape::Low, open, 0.7);
                low[1].tune(Shape::Low, open * 1.1, 0.7);
            }
            let mut sides = [0f32; 2];
            for (k, semis) in chord.into_iter().enumerate() {
                now[k] += (note(semis) - now[k]) * 0.0009;
                for side in 0..2 {
                    let step = now[k] * [0.9965, 1.0035][side] / RATE as f32;
                    turn[k][side] = (turn[k][side] + step).fract();
                    sides[side] += saw(turn[k][side], step) * 0.11;
                }
            }
            let dry = [low[0].run(sides[0]), low[1].run(sides[1])];
            let wet = room.run(dry, 0.86);
            if pass == 1 {
                out[i] = [dry[0] * 0.7 + wet[0] * 0.4, dry[1] * 0.7 + wet[1] * 0.4];
            }
        }
    }
    out
}

fn voice() -> Vec<Pair> {
    let len = at(LOOP, 0.);
    let mut out = vec![[0.; 2]; len];
    let line: [(f64, f64, f32, [f32; 3]); 9] = [
        (0., 6., 72., [760., 1_240., 2_600.]), (6., 5., 75., [420., 2_050., 2_800.]), (12., 9., 70., [560., 1_020., 2_500.]),
        (32., 6., 72., [760., 1_240., 2_600.]), (38., 4., 77., [330., 2_300., 3_000.]), (43., 12., 75., [560., 1_020., 2_500.]),
        (64., 7., 79., [420., 2_050., 2_800.]), (72., 14., 75., [760., 1_240., 2_600.]), (96., 22., 72., [560., 1_020., 2_500.]),
    ];
    let mut room = Room::new();
    let mut noise = Noise(77);
    let mut dry = vec![0f32; len];
    for (step, long, semis, vowel) in line {
        let (from, count) = (at(0, step), (long * BEAT / 4.) as usize);
        let mut bands = [0, 1, 2].map(|k| Filter::new(Shape::Band, vowel[k], [6., 9., 10.][k]));
        let mut turn = 0f32;
        for i in 0..count.min(len - from) {
            let t = i as f32 / RATE as f32;
            let along = i as f32 / count as f32;
            let bend = -1.6 * (-t * 22.).exp() + 0.22 * (TAU * 5.4 * t).sin() * (t * 3. - 0.6).clamp(0., 1.);
            let step = note(semis + bend) / RATE as f32;
            turn = (turn + step).fract();
            let source = saw(turn, step) * 0.8 + noise.next() * 0.08;
            let sung = bands[0].run(source) * 1.9 + bands[1].run(source) * 1.35 + bands[2].run(source) * 0.8;
            dry[from + i] += sung * (t * 34.).min(1.) * ((1. - along) * 5.).min(1.).powf(1.4);
        }
    }
    let echo = (BEAT * 0.75) as usize;
    for i in echo..len {
        dry[i] += dry[i - echo] * 0.34;
    }
    for (frame, &sung) in out.iter_mut().zip(&dry) {
        let wet = room.run([sung, sung], 0.8);
        *frame = [sung * 0.5 + wet[0] * 0.26, sung * 0.5 + wet[1] * 0.26];
    }
    out
}

struct Part {
    from: usize,
    to: usize,
    drums: (f32, f32),
    cut: (f32, f32),
    bass: f32,
    pads: (f32, f32),
    voice: f32,
}
const fn part(from: usize, to: usize, drums: (f32, f32), cut: (f32, f32), bass: f32, pads: (f32, f32), voice: f32) -> Part {
    Part { from, to, drums, cut, bass, pads, voice }
}
const PARTS: [Part; 11] = [
    part(0, 8, (0., 0.), (0., 0.), 0., (0.12, 0.62), 0.),
    part(8, 24, (0.34, 0.5), (1_400., 5_000.), 0.16, (0.62, 0.72), 0.),
    part(24, 39, (0.16, 0.34), (320., 3_200.), 0., (0.62, 1.), 0.5),
    part(39, 40, (0., 0.), (0., 0.), 0., (0.5, 0.05), 0.3),
    part(40, 56, (1., 1.), (0., 0.), 0.95, (0.22, 0.22), 0.),
    part(56, 72, (1., 1.), (0., 0.), 1., (0.3, 0.3), 0.36),
    part(72, 88, (0., 0.), (0., 0.), 0., (0.8, 0.6), 0.6),
    part(88, 103, (0.1, 0.4), (260., 4_200.), 0., (0.5, 0.95), 0.),
    part(103, 104, (0., 0.), (0., 0.), 0., (0.4, 0.03), 0.),
    part(104, 136, (1., 1.), (0., 0.), 1., (0.26, 0.26), 0.),
    part(136, 156, (0.9, 0.3), (0., 0.), 0.1, (0.3, 0.02), 0.),
];

struct Loops {
    drums: [Vec<Pair>; 2],
    bass: [Vec<Pair>; 2],
    pads: Vec<Pair>,
    voice: Vec<Pair>,
}
fn loops() -> Loops {
    std::thread::scope(|scope| {
        let loops = [false, true].map(|fill| scope.spawn(move || drums(fill)));
        let basses = [false, true].map(|second| scope.spawn(move || bass(second)));
        let (pads, voice) = (scope.spawn(pads), scope.spawn(voice));
        Loops { drums: loops.map(|t| t.join().unwrap()), bass: basses.map(|t| t.join().unwrap()), pads: pads.join().unwrap(), voice: voice.join().unwrap() }
    })
}
fn dip(beat: f32) -> f32 {
    let since = if beat < 2.5 { beat } else { beat - 2.5 };
    1. - 0.75 * (-since * 4.2).exp()
}

const NOTES: [[(f32, f32); 6]; 2] =
    [[(0., 1.), (0.75, 0.6), (1.5, 0.82), (2.25, 0.46), (3., 0.7), (3.5, 0.54)], [(0., 0.86), (0.75, 0.5), (1.5, 0.68), (2.25, 1.), (3., 0.58), (3.5, 0.78)]];

fn played(i: usize) -> f32 {
    let bar = (i as f64 / BAR) as usize;
    let beat = (i as f64 % BAR / BEAT) as f32;
    let (from, tall) = NOTES[bar % 2].into_iter().rev().find(|n| n.0 <= beat).unwrap_or(NOTES[0][0]);
    let since = beat - from;
    tall * (0.6 + 0.4 * (-since * 2.6).exp()) * (0.55 + 0.45 * (since * 14.).min(1.))
}

fn parts(loops: &Loops) -> [Vec<[f32; 3]>; 4] {
    let duck = |i: usize| dip((i as f64 % BAR / BEAT) as f32);
    let bins = |sound: &[Pair], pump: &dyn Fn(usize) -> f32| -> Vec<[f32; 3]> {
        let loud: Vec<f32> = sound.chunks(BIN).enumerate().map(|(n, bin)| bin.iter().fold(0f32, |top, f| top.max((f[0] + f[1]).abs() * 0.5)) * pump(n * BIN)).collect();
        let mut order = loud.clone();
        order.sort_by(f32::total_cmp);
        let top = order[order.len() * 97 / 100].max(1e-4);
        let mut meter = Meter::new();
        meter.hear(sound);
        loud.into_iter().zip(meter.done()).map(|(v, bands)| {
            let (v, share) = ((v / top * 0.94).min(1.), 1. / bands.iter().sum::<f32>().max(1e-6));
            bands.map(|band| v * band * share)
        }).collect()
    };
    [bins(&loops.voice, &|i| 0.35 + 0.65 * duck(i)), bins(&loops.pads, &played), bins(&loops.bass[0], &duck), bins(&loops.drums[0], &|_| 1.)]
}

fn mix(all: &Loops, mut hear: impl FnMut(&[Pair])) {
    let Loops { drums: loops, bass: basses, pads, voice } = all;
    let mut noise = Noise(2_026);
    for part in &PARTS {
        let mut cut = [Filter::default(); 2];
        let mut rise = Filter::default();
        let (from, to) = (start(part.from as f64), start(part.to as f64));
        for bar in part.from..part.to {
            let place = (bar - part.from) % LOOP;
            let last = bar + 1 == part.to || (bar - part.from) % 16 == 15;
            let drums = &loops[(last || (bar - part.from) % LOOP == LOOP - 1 && (bar - part.from) % 16 == 15) as usize];
            let bass = &basses[((bar - part.from) / LOOP % 2 == 1 || part.from == 104) as usize];
            let (a, b, base) = (start(bar as f64), start(bar as f64 + 1.).min(to), at(place, 0.));
            let fill = if last && drums.len() > at(LOOP - 1, 0.) { at(LOOP - 1, 0.) } else { base };
            let mut out = vec![[0f32; 2]; b - a];
            for i in a..b {
                let along = (i - from) as f32 / (to - from) as f32;
                let mix = |pair: (f32, f32)| pair.0 + (pair.1 - pair.0) * along;
                let (n, m) = (base + i - a, fill + i - a);
                let beat = ((i - a) as f64 / BEAT) as f32;
                let duck = if part.drums.0 >= 0.9 { dip(beat) } else { 1. };
                let mut kit = drums.get(m).copied().unwrap_or([0.; 2]);
                if part.cut.1 > 0. {
                    if i % 64 == 0 {
                        let hertz = part.cut.0 * (part.cut.1 / part.cut.0).powf(along);
                        cut.iter_mut().for_each(|f| f.tune(Shape::Low, hertz, 0.8));
                    }
                    kit = [cut[0].run(kit[0]), cut[1].run(kit[1])];
                }
                let mut wind = 0.;
                if (part.from == 24 || part.from == 88) && along > 0.45 {
                    let up = (along - 0.45) / 0.55;
                    if i % 64 == 0 {
                        rise.tune(Shape::Band, 500. * 16f32.powf(up), 1.6);
                    }
                    wind = rise.run(noise.next()) * up * up * 0.55;
                }
                let none = [0.; 2];
                let (low, wash, sung) = (bass.get(n).unwrap_or(&none), pads.get(n).unwrap_or(&none), voice.get(n).unwrap_or(&none));
                for side in 0..2 {
                    let sum = kit[side] * mix(part.drums) + low[side] * part.bass * duck + (wash[side] * mix(part.pads) + sung[side] * part.voice) * (0.35 + 0.65 * duck) + wind;
                    out[i - a][side] = (sum * 0.92).tanh();
                }
            }
            hear(&out);
        }
    }
}

pub struct Song {
    pub bins: Vec<[f32; 3]>,
    pub parts: [Vec<[f32; 3]>; 4],
}

fn column(part: &[[f32; 3]]) -> [f32; 3] {
    let mean = part.iter().fold([0f32; 3], |sum, bin| [0, 1, 2].map(|k| sum[k] + bin[k] * bin[k])).map(|v| (v / part.len() as f32).sqrt());
    let peak = part.iter().fold([0f32; 3], |top, bin| [0, 1, 2].map(|k| top[k].max(bin[k])));
    [0, 1, 2].map(|k| mean[k] * 0.55 + peak[k] * 0.45)
}

impl Song {
    pub fn make() -> Self {
        let mut meter = Meter::new();
        let loops = loops();
        mix(&loops, |bar| meter.hear(bar));
        Self { bins: meter.done(), parts: parts(&loops) }
    }

    pub fn part(&self, which: usize, count: usize) -> Vec<[f32; 3]> {
        let bins = &self.parts[which];
        let step = bins.len() as f64 / count as f64;
        (0..count)
            .map(|i| {
                let lo = ((i as f64 * step) as usize).min(bins.len() - 1);
                column(&bins[lo..(((i + 1) as f64 * step).ceil() as usize).clamp(lo + 1, bins.len())])
            })
            .collect()
    }

    pub fn columns(&self, from: f64, to: f64, count: usize) -> Vec<[f32; 3]> {
        let bin = |bar: f64| start(bar) as f64 / BIN as f64;
        let (a, step) = (bin(from), (bin(to) - bin(from)) / count as f64);
        (0..count)
            .map(|i| {
                let lo = ((a + i as f64 * step) as usize).min(self.bins.len() - 1);
                let hi = ((a + (i + 1) as f64 * step).ceil() as usize).clamp(lo + 1, self.bins.len());
                column(&self.bins[lo..hi])
            })
            .collect()
    }
}

struct Meter {
    low: [Filter; 2],
    high: [Filter; 2],
    top: [f32; 3],
    count: usize,
    bins: Vec<[f32; 3]>,
}
impl Meter {
    fn new() -> Self {
        Self { low: [Filter::new(Shape::Low, 170., 0.7); 2], high: [Filter::new(Shape::High, 3_000., 0.7); 2], top: [0.; 3], count: 0, bins: Vec::with_capacity(start(BARS as f64) / BIN + 1) }
    }
    fn hear(&mut self, sound: &[Pair]) {
        for frame in sound {
            let x = (frame[0] + frame[1]) * 0.5;
            let bass = self.low.iter_mut().fold(x, |v, f| f.run(v));
            let air = self.high.iter_mut().fold(x, |v, f| f.run(v));
            for (best, v) in self.top.iter_mut().zip([bass, x - bass - air, air]) {
                *best = best.max(v.abs());
            }
            self.count += 1;
            if self.count == BIN {
                self.bins.push(std::mem::take(&mut self.top));
                self.count = 0;
            }
        }
    }
    fn done(mut self) -> Vec<[f32; 3]> {
        if self.count > 0 {
            self.bins.push(self.top);
        }
        let most = self.bins.iter().map(|b| b[0] * 0.8 + b[1] * 0.8 + b[2] * 0.9).fold(0.01, f32::max);
        for bin in &mut self.bins {
            *bin = [bin[0] * 0.8 / most, bin[1] * 0.8 / most, bin[2] * 0.9 / most];
        }
        self.bins
    }
}
