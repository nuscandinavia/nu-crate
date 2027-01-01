#[cfg(test)]
mod tests;

use super::stems::{Shade, Stems};
use super::*;

const STEP: usize = 16;
const POINTS: usize = FEED / STEP + 2;
const LINE: usize = 1 << 10;
const EDGE: f64 = 100.;
const EARLY: f64 = 0.06;
const BACK: f64 = 0.05;
const LEAD: f64 = 0.004;
const HOLD: f64 = 0.01;
const USUAL: f64 = 0.025;
const APART: f64 = 0.08;
const SLACK: f64 = 0.003;
const QUALITY: [f64; 2] = [0.541_196_1, 1.306_563];
const QUIET: f64 = 0.25;
const FROM: f64 = 0.25;
const OVER: f64 = 0.35;
const SHARE: f64 = 0.3;
const RISEN: f64 = 0.3;
const FALLEN: f64 = 0.1;
const OFF: f64 = 0.25;
const FAINT: f64 = -36.;
const PLAIN: f64 = -18.;
const KICK: f64 = 55.;
const DEEPEST: f64 = 18.;

#[derive(Clone, Copy, Default)]
struct Hit {
    start: u64,
    end: u64,
    power: f64,
}

struct Ear {
    past: [[f64; 2]; 2],
    whole: f64,
    fast: f64,
    slow: f64,
    high: f64,
    line: Vec<f32>,
    born: u64,
    last: u64,
    armed: bool,
    at: i64,
    hits: [Hit; 4],
    slot: usize,
    give: f64,
}

struct Dip {
    take: f64,
    now: f64,
    pace: f64,
    flat: bool,
    points: Vec<f32>,
}

#[derive(Default, Clone, Copy)]
struct Paces {
    steps: f64,
    low: [[f64; 5]; 2],
    fall: f64,
    climb: f64,
    sink: f64,
    fade: f64,
    turn: f64,
    bite: f64,
}

pub(super) struct Glue {
    on: bool,
    depth: f64,
    paces: Paces,
    ears: [Ear; DECKS],
    dips: [Dip; DECKS],
    first: u64,
    next: u64,
}

struct Way<'a> {
    stems: &'a Stems,
    view: Head,
    base: f64,
    slack: i64,
    glide: &'a Glide,
    now: f64,
    hop: Option<(f64, Head)>,
}

fn loud(gain: f64) -> f64 {
    ((20. * gain.max(1e-9).log10() - FAINT) / (PLAIN - FAINT)).clamp(0., 1.)
}

fn pace(seconds: f64, steps: f64) -> f64 {
    1. - (-1. / (seconds * steps)).exp()
}

impl Paces {
    fn new(rate: f64) -> Self {
        let steps = rate / STEP as f64;
        let (sin, cos) = (2. * PI * EDGE / steps).sin_cos();
        let low = QUALITY.map(|quality| {
            let (bend, whole) = (sin / (2. * quality), 1. + sin / (2. * quality));
            let edge = (1. - cos) / 2. / whole;
            [edge, 2. * edge, edge, -2. * cos / whole, (1. - bend) / whole]
        });
        Paces {
            steps,
            low,
            fall: 1. - pace(0.03, steps),
            climb: pace(0.045, steps),
            sink: pace(0.15, steps),
            fade: 1. - pace(12., steps),
            turn: pace(0.02, steps),
            bite: pace(0.003, steps),
        }
    }

    fn count(&self, seconds: f64) -> u64 {
        (seconds * self.steps).round() as u64
    }
}

impl Ear {
    fn new() -> Self {
        Ear {
            past: Default::default(),
            whole: 0.,
            fast: 0.,
            slow: 0.,
            high: QUIET,
            line: vec![0.; LINE],
            born: 0,
            last: 0,
            armed: true,
            at: i64::MIN,
            hits: Default::default(),
            slot: 0,
            give: 0.,
        }
    }

    fn quiet(&mut self) {
        (self.past, self.whole, self.fast, self.slow) = (Default::default(), 0., 0., 0.);
        (self.last, self.armed, self.at) = (0, true, i64::MIN);
    }

    fn forget(&mut self) {
        self.quiet();
        (self.high, self.hits) = (QUIET, Default::default());
    }

    fn hear(&mut self, sound: f64, step: u64, paces: &Paces) {
        let low = paces.low.iter().zip(&mut self.past).fold(sound, |x, (k, past)| {
            let y = k[0] * x + past[0];
            *past = [k[1] * x - k[3] * y + past[1], k[2] * x - k[4] * y];
            y
        });
        self.whole = sound.abs().max(self.whole * paces.fall);
        self.fast = low.abs().max(self.fast * paces.fall);
        self.slow += (self.fast - self.slow) * if self.fast > self.slow { paces.climb } else { paces.sink };
        self.high = self.fast.max(self.high * paces.fade).max(QUIET);
        self.line[step as usize % LINE] = self.whole as f32;
        let deep = (self.fast / (SHARE * self.whole.max(1e-9)) - 1.).clamp(0., 1.);
        let power = deep * (((self.fast - self.slow) / self.high - FROM) / OVER).clamp(0., 1.);
        if power < FALLEN {
            self.armed = true;
        } else if power >= RISEN && self.armed && step >= self.last + paces.count(APART) {
            (self.armed, self.last) = (false, step);
            self.slot = (self.slot + 1) % self.hits.len();
            let start = self.onset(step, paces).saturating_sub(paces.count(LEAD));
            self.hits[self.slot] = Hit { start, end: step + paces.count(HOLD), power };
        }
        let hit = &mut self.hits[self.slot];
        if power > hit.power && self.last > 0 && step < self.last + paces.count(BACK) {
            (hit.end, hit.power) = (step + paces.count(HOLD), power);
        }
    }

    fn onset(&self, step: u64, paces: &Paces) -> u64 {
        let from = step.saturating_sub(paces.count(BACK).min(LINE as u64 - 1)).max(self.born);
        let level = |at: u64| self.line[at as usize % LINE];
        let calm = (from..=step).fold(from, |calm, at| if level(at) <= level(calm) { at } else { calm });
        let (low, top) = (level(calm), (calm..=step).map(level).fold(0., f32::max));
        if low > 0.6 * top {
            return step.saturating_sub(paces.count(USUAL)).max(from);
        }
        (calm..=step).find(|&at| level(at) >= low + 0.3 * (top - low)).unwrap_or(step)
    }

    fn listen(&mut self, way: &Way, now: u64, step: u64, paces: &Paces) {
        if !way.goes_on(self.at, step) {
            self.quiet();
            self.hits.iter_mut().filter(|hit| hit.start > now).for_each(|hit| *hit = Hit::default());
            self.born = now + 1;
            for step in now + 1..step {
                self.hear(way.sound(step).0, step, paces);
            }
        }
        let (sound, at) = way.sound(step);
        self.at = at;
        self.hear(sound, step, paces);
    }

    fn push(&self, step: u64) -> (f64, u64) {
        let live = self.hits.iter().filter(|hit| (hit.start..hit.end).contains(&step));
        live.fold((0., 0), |best, hit| if hit.power > best.0 { (hit.power, hit.end - hit.start) } else { best })
    }
}

impl<'a> Way<'a> {
    fn new(deck: &'a Deck) -> Option<Self> {
        let reel = unsafe { deck.tape.reel.as_ref() }?;
        let hop = deck.hop.map(|(wait, to)| {
            let span = deck.head.span.filter(|&(a, b)| (a..b).contains(&to));
            (wait, deck.seen(Head { at: to, span, ..Head::default() }))
        });
        Some(Way {
            stems: reel.stems.get()?,
            view: deck.seen(deck.head),
            base: deck.base,
            slack: (SLACK * reel.rate) as i64,
            glide: &deck.glide,
            now: deck.now as f64,
            hop,
        })
    }

    fn window(&self, step: u64) -> (&Head, std::ops::Range<i64>) {
        let far = |step: u64| self.base * (self.glide.sum((step * STEP as u64) as f64) - self.glide.sum(self.now));
        let (from, to) = (far(step - 1), far(step));
        let (view, by) = self.hop.as_ref().filter(|(wait, _)| to > *wait).map_or((&self.view, 0.), |(wait, view)| (view, *wait));
        let (from, to) = ((view.at + from - by).round() as i64, (view.at + to - by).round() as i64);
        (view, from..to.max(from + 1))
    }

    fn goes_on(&self, at: i64, step: u64) -> bool {
        let (view, range) = self.window(step);
        view.map(range.start).saturating_sub(at).unsigned_abs() <= self.slack as u64
    }

    fn sound(&self, step: u64) -> (f64, i64) {
        let (view, range) = self.window(step);
        let end = view.map(range.end);
        (self.stems.drums(view, range), end)
    }
}

impl Glue {
    pub fn new() -> Self {
        let dip = || Dip { take: 0., now: 0., pace: 0., flat: true, points: vec![1.; POINTS] };
        Glue {
            on: false,
            depth: 0.,
            paces: Paces::new(44100.),
            ears: std::array::from_fn(|_| Ear::new()),
            dips: std::array::from_fn(|_| dip()),
            first: 0,
            next: 0,
        }
    }

    pub fn open(&mut self, rate: f64) {
        (self.paces, self.next) = (Paces::new(rate), 0);
        self.ears.iter_mut().for_each(Ear::forget);
        for dip in &mut self.dips {
            (dip.take, dip.now, dip.flat) = (0., 0., true);
        }
    }

    pub fn aim(&mut self, on: bool, depth: f64) {
        self.on = on;
        if depth.is_finite() {
            self.depth = depth.clamp(0., DEEPEST);
        }
    }

    pub fn forget(&mut self, deck: usize) {
        self.ears[deck].forget();
    }

    pub unsafe fn wake(&self) {
        self.dips.iter().for_each(|dip| dip.points.wake());
        self.ears.iter().for_each(|ear| ear.line.wake());
    }

    fn gives(deck: &Deck, [.., drums]: stems::Levels) -> f64 {
        let knob = deck.sweep.target();
        let filter = nu_mix_filter_level(knob, 0., KICK).min(0.);
        let through = crate::sweep::opening(knob) * 10f64.powf(filter / 20.);
        loud(drums as f64 * deck.trim.target as f64 * deck.gain.target as f64 * deck.iso.low() * through)
    }

    fn takes(deck: &Deck, [vocals, melody, bass, drums]: stems::Levels) -> f64 {
        if vocals.max(melody) <= 0. {
            return 0.;
        }
        (1. - bass.max(drums) as f64 / OFF).clamp(0., 1.) * loud((deck.trim.target * deck.gain.target) as f64)
    }

    pub fn follow(&mut self, decks: &[Deck; DECKS], sides: &[Shade; DECKS], beats: [f64; DECKS], clock: u64, frames: usize) {
        let runs = |deck: &Deck| deck.playing && !deck.waiting && !deck.hand.on;
        let busy = self.on && decks.iter().filter(|deck| runs(deck)).count() > 1;
        if !busy && self.dips.iter().all(|dip| dip.flat && dip.now == 0.) {
            if self.next != 0 {
                self.next = 0;
                self.ears.iter_mut().for_each(Ear::quiet);
            }
            return;
        }
        let first = clock / STEP as u64;
        let last = ((clock + frames as u64).div_ceil(STEP as u64)).min(first + POINTS as u64 - 1);
        let kept = if self.first <= first && first < self.next { (self.next - first) as usize } else { 0 };
        if kept > 0 {
            let skip = (first - self.first) as usize;
            self.dips.iter_mut().for_each(|dip| dip.points.copy_within(skip..skip + kept, 0));
        } else {
            for ear in &mut self.ears {
                ear.quiet();
                (ear.hits, ear.give) = (Default::default(), 0.);
            }
            self.dips.iter_mut().for_each(|dip| dip.take = 0.);
        }
        (self.first, self.next) = (first, first + kept as u64);
        let ways: [Option<Way>; DECKS] = std::array::from_fn(|i| if busy && runs(&decks[i]) { Way::new(&decks[i]) } else { None });
        let gives: [f64; DECKS] = std::array::from_fn(|i| if ways[i].is_some() { Self::gives(&decks[i], sides[i].levels()) } else { 0. });
        let takes: [f64; DECKS] = std::array::from_fn(|i| if ways[i].is_some() { Self::takes(&decks[i], sides[i].levels()) } else { 0. });
        let halves: [f64; DECKS] = std::array::from_fn(|i| 0.5 * beats[i] / decks[i].glide.speed(clock as f64).max(0.05));
        let paces = self.paces;
        let early = paces.count(EARLY);
        for k in self.next..=last {
            for ((ear, way), give) in self.ears.iter_mut().zip(&ways).zip(gives) {
                ear.give += (give - ear.give) * paces.turn;
                if let Some(way) = way {
                    ear.listen(way, k, k + early, &paces);
                } else if ear.at != i64::MIN {
                    ear.quiet();
                }
            }
            for (i, (dip, take)) in self.dips.iter_mut().zip(takes).enumerate() {
                dip.take += (take - dip.take) * paces.turn;
                let mut goal = 0.;
                for (ear, half) in self.ears.iter().zip(halves).enumerate().filter(|(j, _)| *j != i).map(|(_, pair)| pair) {
                    let (power, long) = ear.push(k);
                    if power * ear.give > goal {
                        let rest = if half > 0. { ((half - long as f64 / paces.steps) / 2.3).clamp(0.05, 0.14) } else { 0.1 };
                        (goal, dip.pace) = (power * ear.give, pace(rest, paces.steps));
                    }
                }
                goal *= self.depth * dip.take;
                dip.now += (goal - dip.now) * if goal > dip.now { paces.bite } else { dip.pace };
                if goal < 1e-3 && dip.now < 1e-3 {
                    dip.now = 0.;
                }
                dip.points[(k - first) as usize] = if dip.now == 0. { 1. } else { (dip.now * -std::f64::consts::LN_10 / 20.).exp() as f32 };
            }
        }
        self.next = last + 1;
        let count = (last - first) as usize + 1;
        for dip in &mut self.dips {
            dip.flat = dip.points[..count].iter().all(|gain| *gain == 1.);
        }
    }

    pub fn shape(&self, index: usize, clock: u64, left: &mut [f32], right: &mut [f32]) {
        let dip = &self.dips[index];
        if dip.flat {
            return;
        }
        let start = (clock - self.first * STEP as u64) as usize;
        for (n, (l, r)) in left.iter_mut().zip(right).enumerate() {
            let at = start + n;
            let (k, part) = ((at / STEP).min(POINTS - 2), (at % STEP) as f32 / STEP as f32);
            let level = dip.points[k] + (dip.points[k + 1] - dip.points[k]) * part;
            *l *= level;
            *r *= level;
        }
    }

    pub fn source(&self, index: usize) -> u32 {
        if self.next == 0 || self.dips[index].take < 0.5 {
            return 0;
        }
        let near = (0..DECKS).filter(|&i| i != index).max_by(|&a, &b| self.ears[a].give.total_cmp(&self.ears[b].give));
        near.filter(|&i| self.ears[i].give > 0.5).map_or(0, |i| i as u32 + 1)
    }
}

/// # Safety
/// The rack must be alive.
#[no_mangle]
unsafe extern "C" fn nu_rack_glued(rack: *const Rack, deck: u32) -> u32 {
    (*rack).glued[deck as usize % DECKS].load(Relaxed)
}
