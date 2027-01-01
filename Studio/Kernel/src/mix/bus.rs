use super::fx::{Beat, Kind, Unit};
use super::limit::{peak, Gauge, Limiter};
use super::mic::Voice;
use super::phones::{ticks, Link};
use super::record::Tape;
use super::taste::{Shown, Taste};
use super::{Deck, Floor, Order, Rack, Smooth, DECKS};
use std::f64::consts::FRAC_PI_2;

use std::slice::from_raw_parts_mut;
use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering::*};

pub(super) const WIDE: usize = 8192;
const MASTER: usize = DECKS;
const UNDER: f64 = 0.35;

#[derive(Clone, Copy, Default)]
struct Grid {
    first: f64,
    beat: f64,
    lead: bool,
}

struct Lane {
    grid: Grid,
    cue: Smooth,
    tag: u32,
    power: f64,
}

pub(super) struct Bus {
    pub units: [Unit; DECKS + 1],
    lanes: [Lane; DECKS],
    cue: [Vec<f32>; 2],
    mix: Smooth,
    level: Smooth,
    apart: Smooth,
    split: Smooth,
    early: bool,
    taste: Taste,
    under: Smooth,
    share: Smooth,
    out: Smooth,
    voice: Voice,
    room: Limiter,
    booth: [Vec<f32>; 2],
    loud: Smooth,
    host: u64,
    taken: bool,
    pub limit: Limiter,
    pub hot: [bool; 2],
}

#[derive(Default)]
pub(super) struct Side {
    pub link: Link,
    pub tape: AtomicPtr<Tape>,
    pub gauge: Gauge,
    pub booth: Link,
    pub mic: Link,
    pub voice: AtomicU32,
    pub taste: Shown,
    ringing: AtomicU32,
}

impl Bus {
    pub(super) fn new() -> Self {
        let smooth = |now: f32| Smooth { now, target: now };
        Bus {
            units: std::array::from_fn(|_| Unit::new(44100.)),
            lanes: std::array::from_fn(|_| Lane { grid: Grid::default(), cue: smooth(0.), tag: 0, power: 0. }),
            cue: [vec![0.; WIDE], vec![0.; WIDE]],
            mix: smooth(0.),
            level: smooth(0.5),
            apart: smooth(0.),
            split: smooth(0.),
            early: false,
            taste: Taste::new(),
            under: smooth(1.),
            share: smooth(1.),
            out: smooth(1.),
            voice: Voice::new(44100., ticks()),
            room: Limiter::new(44100.),
            booth: [vec![0.; WIDE], vec![0.; WIDE]],
            loud: smooth(0.5),
            host: 0,
            taken: false,
            limit: Limiter::new(44100.),
            hot: [false; 2],
        }
    }

    pub(super) fn open(&mut self, rate: f64) {
        self.taste.reset();
        self.under.aim(1., false);
        self.share.aim(1., false);
        for unit in &mut self.units {
            *unit = unit.again(rate);
        }
        self.limit = self.limit.again(rate);
        self.room = self.room.again(rate);
        self.voice = self.voice.again(rate, ticks());
    }

    pub(super) fn begin(&mut self, host: u64, side: &Side) {
        self.host = host;
        self.taken = self.limit.fitted() || self.units[MASTER].busy() || self.divided() || self.voice.active() || self.ducked() || self.turned();
        side.ringing.store(self.units.iter().any(Unit::rings) as u32, Relaxed);
        for lane in &mut self.lanes {
            lane.power = 0.;
        }
        for cue in &mut self.cue {
            cue.fill(0.);
        }
    }

    pub(super) fn obey(&mut self, order: Order, sounds: bool, rate: f64) {
        let [a, b, c] = order.value;
        let lane = &mut self.lanes[order.deck as usize % DECKS];
        let unit = &mut self.units[order.other as usize % (DECKS + 1)];
        match order.code {
            19 => lane.grid = Grid { first: a, beat: b, lead: c != 0. },
            20 => unit.choose(Kind::named(a), b, c),
            21 => unit.switch(a != 0.),
            22 => lane.cue.aim(a, sounds),
            23 => {
                self.mix.aim(a.clamp(0., 1.), true);
                self.level.aim(b.clamp(0., 1.), true);
                self.apart.aim((c == 1.) as u8 as f64, true);
                self.split.aim((c == 2.) as u8 as f64, true);
            }
            24 => lane.tag = a as u32,
            64 => {
                self.limit.aim(a);
                self.room.aim(a);
            }
            72..=75 => self.taste.obey(order.code, order.value, order.reel, rate),
            76 => self.voice.aim(order.value),
            77 => self.loud.aim(a.clamp(0., 1.), true),
            78 => self.early = a != 0.,
            80 => self.out.aim(a.clamp(0., 1.), true),
            _ => {}
        }
    }

    fn ducked(&self) -> bool {
        self.under.now != 1. || self.under.target != 1.
    }

    fn turned(&self) -> bool {
        self.out.now != 1. || self.out.target != 1.
    }

    fn divided(&self) -> bool {
        self.split.now != 0. || self.split.target != 0.
    }

    pub(super) fn rings(&self, deck: usize) -> bool {
        self.units[deck].rings()
    }

    pub(super) unsafe fn wake(&self) {
        self.units.iter().for_each(|unit| unit.wake());
        self.limit.wake();
        self.room.wake();
        self.cue.iter().chain(&self.booth).for_each(|cue| super::wake(cue.as_ptr().cast(), cue.len() * 4));
        self.taste.wake();
    }

    pub(super) fn beat(&self, index: usize, deck: &Deck, rate: f64, frames: usize) -> Option<Beat> {
        let grid = self.lanes[index].grid;
        if !(grid.beat > 0.05) || deck.tape.reel.is_null() {
            return None;
        }
        let speed = deck.glide.speed(deck.now as f64).max(0.05);
        let span = grid.beat * rate / speed;
        let end = deck.heading() * (deck.goes() / deck.source() - grid.first) / grid.beat;
        Some(Beat { frames: span, at: deck.playing.then_some(end - frames as f64 / span) })
    }

    pub(super) fn beats(&self) -> [f64; DECKS] {
        std::array::from_fn(|i| self.lanes[i].grid.beat)
    }

    fn lead(&self, decks: &[Deck; DECKS], rate: f64, frames: usize) -> Beat {
        let live = |i: &usize| decks[*i].playing;
        let pick = (0..DECKS)
            .filter(live)
            .max_by_key(|&i| (self.lanes[i].grid.lead, decks[i].gain.now > 0., DECKS - i))
            .or_else(|| (0..DECKS).find(|&i| self.lanes[i].grid.lead));
        pick.and_then(|i| self.beat(i, &decks[i], rate, frames)).unwrap_or(Beat { frames: rate / 2., at: None })
    }
}

impl Floor {
    #[inline]
    pub(super) fn listen(&mut self, index: usize, left: &[f32], right: &[f32], early: bool) {
        if self.bus.early != early {
            return;
        }
        let lane = &mut self.bus.lanes[index];
        if lane.cue.now == 0. && lane.cue.target == 0. {
            return;
        }
        let [cue_left, cue_right] = &mut self.bus.cue;
        for (((l, r), a), b) in left.iter().zip(right).zip(cue_left).zip(cue_right) {
            let level = lane.cue.next(self.pace);
            *a += l * level;
            *b += r * level;
        }
    }

    #[inline]
    pub(super) fn touch_up(&mut self, index: usize, left: &mut [f32], right: &mut [f32], taped: bool) {
        if taped {
            let sum: f32 = left.iter().chain(right.iter()).map(|x| x * x).sum();
            self.bus.lanes[index].power += sum as f64;
        }
        if self.sides[index].on() {
            return;
        }
        let beat = self.bus.beat(index, &self.decks[index], self.rate, left.len());
        self.bus.units[index].render(left, right, beat.unwrap_or(Beat { frames: self.rate / 2., at: None }));
    }

    pub(super) fn taken(&self) -> bool {
        self.bus.taken && self.frames <= WIDE
    }
}

impl Rack {
    pub(super) fn tape(&self) -> Option<&Tape> {
        unsafe { self.side.tape.load(Acquire).as_ref() }
    }

    unsafe fn finish(&self, left: &mut [f32], right: &mut [f32]) -> bool {
        let floor = &mut *self.floor.get();
        let count = left.len().min(WIDE);
        let taken = floor.taken();
        if taken {
            let beat = floor.bus.lead(&floor.decks, floor.rate, count);
            let [a, b] = &mut floor.sum;
            floor.bus.units[MASTER].render(&mut a[..count], &mut b[..count], beat);
            floor.summed = floor.summed.max(count);
        } else if floor.summed > 0 {
            let [a, b] = &floor.sum;
            floor.bus.units[MASTER].follow(&a[..count], &b[..count]);
        }
        let [a, b] = &mut floor.sum;
        let (a, b) = (&mut a[..count], &mut b[..count]);
        let bus = &mut floor.bus;
        let monitored = self.side.booth.wanted();
        let [booth_left, booth_right] = &mut bus.booth;
        let (booth_left, booth_right) = (&mut booth_left[..count], &mut booth_right[..count]);
        let (mut alive, mut cut) = (true, 0.);
        if taken {
            let spoken = bus.voice.active();
            if spoken {
                bus.voice.hear(&self.side.mic, bus.host, count, floor.pace, &self.side.voice);
                bus.voice.part(a, b);
            }
            if monitored {
                booth_left.copy_from_slice(a);
                booth_right.copy_from_slice(b);
            }
            if spoken {
                bus.voice.add(a, b);
                if bus.voice.booth && monitored {
                    bus.voice.add(booth_left, booth_right);
                }
            }
            bus.hot = [peak(a) > 1., peak(b) > 1.];
            (alive, cut) = bus.limit.render(a, b);
            if monitored {
                bus.room.render(booth_left, booth_right);
            }
        } else if monitored {
            booth_left.copy_from_slice(a);
            booth_right.copy_from_slice(b);
        }
        let (a, b) = (&*a, &*b);
        self.side.gauge.show(a, b, cut, floor.rate);
        if let Some(tape) = self.tape() {
            let lanes = &bus.lanes;
            tape.push(a, b, std::array::from_fn(|i| (lanes[i].tag, lanes[i].power)));
        }
        if monitored {
            for (l, r) in booth_left.iter_mut().zip(booth_right.iter_mut()) {
                let level = bus.loud.next(floor.pace);
                *l = (*l * level).clamp(-1., 1.);
                *r = (*r * level).clamp(-1., 1.);
            }
            self.side.booth.push(bus.host, floor.rate, booth_left, booth_right);
        }
        let heard = self.side.link.wanted();
        let divided = bus.divided();
        let busy = floor.decks.iter().any(|deck| deck.playing || deck.hand.on);
        let tasted = bus.taste.render(count, floor.rate, floor.pace, heard || divided, busy, &self.side.taste);
        let taste = &bus.taste.out;
        if !heard && !divided {
            bus.limit.drop_cue();
            if taken {
                left[..count].copy_from_slice(a);
                right[..count].copy_from_slice(b);
                if bus.turned() {
                    for (l, r) in left[..count].iter_mut().zip(&mut right[..count]) {
                        let out = bus.out.next(floor.pace);
                        *l *= out;
                        *r *= out;
                    }
                    bus.out.rest();
                }
            }
            bus.under.aim(if bus.taste.beside() { UNDER } else { 1. }, true);
            bus.share.aim(if bus.taste.met { 1. - UNDER } else { 1. }, tasted);
            if bus.ducked() {
                for (l, r) in left[..count].iter_mut().zip(&mut right[..count]) {
                    let under = bus.under.next(floor.pace * 0.1);
                    *l *= under;
                    *r *= under;
                }
                if (bus.under.target - bus.under.now).abs() < 1e-3 {
                    bus.under.now = bus.under.target;
                }
            }
            if tasted {
                for i in 0..count {
                    let share = bus.share.next(floor.pace);
                    left[i] += taste[0][i] * share;
                    right[i] += taste[1][i] * share;
                }
            }
            return taken && alive || tasted;
        }
        let [cue_left, cue_right] = &mut bus.cue;
        bus.limit.cue(&mut cue_left[..count], &mut cue_right[..count]);
        for i in 0..count {
            let mix = bus.mix.next(floor.pace) as f64;
            let (near, far) = ((mix * FRAC_PI_2).cos() as f32, (mix * FRAC_PI_2).sin() as f32);
            let near = if mix == 1. { 0. } else { near };
            let level = bus.level.next(floor.pace);
            let apart = bus.apart.next(floor.pace);
            let split = bus.split.next(floor.pace);
            let (cl, cr) = (cue_left[i], cue_right[i]);
            let (tl, tr) = if tasted { (taste[0][i], taste[1][i]) } else { (0., 0.) };
            let ears = [cl * near + a[i] * far + tl, cr * near + b[i] * far + tr];
            let one = 0.5 * (cl + cr) * (2. - 2. * mix as f32).min(1.) + 0.5 * (tl + tr);
            let two = 0.5 * (a[i] + b[i]) * (2. * mix as f32).min(1.);
            cue_left[i] = ((ears[0] + (one - ears[0]) * apart) * level).clamp(-1., 1.);
            cue_right[i] = ((ears[1] + (two - ears[1]) * apart) * level).clamp(-1., 1.);
            if taken {
                let own = 0.5 * (ears[0] + ears[1]) * level;
                let out = bus.out.next(floor.pace);
                let (l, r) = (a[i] * out, b[i] * out);
                left[i] = l + (own - l) * split;
                right[i] = r + (0.5 * (l + r) - r) * split;
            }
        }
        bus.out.rest();
        if heard {
            self.side.link.push(bus.host, floor.rate, &cue_left[..count], &cue_right[..count]);
        }
        taken && (alive || divided)
    }
}

#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_bus(rack: *const Rack, frames: u32, left: *mut f32, right: *mut f32) -> bool {
    let count = frames as usize;
    let (left, right) = (from_raw_parts_mut(left, count), from_raw_parts_mut(right, count));
    left.fill(0.);
    right.fill(0.);
    (*rack).finish(left, right)
}

#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_ringing(rack: *const Rack) -> bool {
    (*rack).side.ringing.load(Relaxed) != 0
}

