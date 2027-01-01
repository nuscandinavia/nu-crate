use super::*;
use crate::beats::Beats;
use std::ptr::null;

const GAIN: f64 = 2.;
const MOST: f64 = 0.03;
const TURN: f64 = 0.25;
const REACH: f64 = 0.2;
const LATE: f64 = 0.024;
const CLOSE: f64 = 0.02;

#[derive(Clone, Copy)]
pub(super) struct Chase {
    map: *const Beats,
    on: bool,
    leader: usize,
    ratio: f64,
    cycle: f64,
    pace: f64,
    offset: f64,
    loose: bool,
}

impl Default for Chase {
    fn default() -> Self {
        Chase { map: null(), on: false, leader: 0, ratio: 1., cycle: 1., pace: 0., offset: 0., loose: false }
    }
}

impl Chase {
    pub fn plan(&mut self, map: *const Beats) {
        self.map = map;
    }

    pub fn map(&self) -> Option<&Beats> {
        unsafe { self.map.as_ref() }
    }

    fn aim(&mut self, leader: usize, [ratio, cycle, on]: [f64; 3]) {
        let fresh = !self.on || self.leader != leader || self.ratio != ratio;
        (self.on, self.leader, self.ratio, self.cycle) = (on != 0. && ratio > 0., leader, ratio, cycle.max(0.));
        if fresh {
            (self.pace, self.offset, self.loose) = (0., 0., true);
        }
    }

    fn wrapped(&self, beats: f64) -> f64 {
        if self.cycle > 0. { wrap(beats, self.cycle) } else { 0. }
    }
}

impl Deck {
    fn follows(&self) -> bool {
        self.playing && !self.astray() && !self.hand.on && self.chase.map().is_some() && !self.tape.reel.is_null()
    }

    fn chase_distance(&self, time: f64) -> f64 {
        self.base * (self.glide.sum(time) - self.glide.sum(self.now as f64) + self.glide.rest())
    }

    fn reaches(&self, time: f64) -> f64 {
        let by = self.chase_distance(time);
        if self.slip.away {
            return (self.slip.at + by) / self.source();
        }
        if let Some((wait, to)) = self.hop.filter(|(wait, _)| by >= *wait) {
            return (to + by - wait) / self.source();
        }
        let mut head = self.head;
        head.advance(by);
        head.at / self.source()
    }

    fn pulse_at(&self, map: &Beats, time: f64, at: f64) -> f64 {
        let late = LATE * self.glide.target;
        let soon = at + late;
        if !self.slip.away {
            let rate = self.source();
            if let Some((wait, to)) = self.hop {
                let left = (wait - self.chase_distance(time)) / rate - late;
                if left.abs() < REACH {
                    let (out, into) = ((self.head.at + wait) / rate, to / rate);
                    let (before, after) = (REACH + left, REACH - left);
                    if map.covered(out - before, out) && map.covered(into, into + after) {
                        return (map.beat(out) - map.beat(out - before) + map.beat(into + after) - map.beat(into)) / (2. * REACH);
                    }
                }
            } else if let Some((a, b)) = self.head.span {
                let (start, end) = (a / rate, b / rate);
                let (from, to) = (soon - REACH, soon + REACH);
                if end > start && (to > end || from < start && self.head.wrapped) && at >= start {
                    let len = end - start;
                    let count = map.beat(end) - map.beat(start);
                    let position = |t: f64| {
                        let laps = ((t - start) / len).floor();
                        map.beat(t - laps * len) + laps * count
                    };
                    return (position(to) - position(from)) / (2. * REACH);
                }
            }
        }
        map.pace(soon, REACH)
    }

    pub(super) unsafe fn hop_by_map(&mut self, [target, step, slack]: [f64; 3]) {
        let rate = self.source();
        let (now, end) = (self.head.at / rate, self.over() / rate);
        let Some(map) = self.chase.map().filter(|_| step > 0.) else { return self.planned(false) };
        let wait = if self.playing && !self.rev.back { map.hold(now, target, step, slack, end) } else { 0. };
        if wait > 0. {
            let lead = (ATTACK as f64 * self.base * self.glide.speed(self.now as f64)).min(wait * rate).min(target * rate);
            self.hop = Some((wait * rate - lead, target * rate - lead));
        } else {
            let at = map.land(now, target, step, end);
            self.place(at * rate);
        }
        self.planned(wait > 0.);
    }

    pub(super) unsafe fn meet(&mut self, leader: &Deck, [ratio, own, period]: [f64; 3]) {
        let (Some(map), Some(lead)) = (self.chase.map(), leader.chase.map()) else { return };
        let (rate, led) = (self.source(), leader.song() / leader.source());
        let met = |at: f64| map.meet(at / rate, lead, led, ratio, period) * rate;
        let (at, song) = (met(self.head.at), self.song());
        let by = met(song) - song;
        let k = ratio * map.length(at / rate) / lead.length(led);
        let k = (k * leader.glide.target).clamp(0.5, 2.) / leader.glide.target;
        if leader.astray() {
            self.align(self.head.at, &leader.glide, k);
        } else {
            self.slide(by);
            self.align(if self.rev.back { self.head.at } else { at }, &leader.glide, k);
        }
        if own > 0. {
            self.glide.target = own;
        }
    }
}

impl Floor {
    fn phase(&self, own: usize) -> Option<f64> {
        let deck = &self.decks[own];
        let chase = &deck.chase;
        let leader = self.decks.get(chase.leader).filter(|_| chase.on && chase.leader != own)?;
        if !deck.follows() || !leader.follows() {
            return None;
        }
        let time = (deck.glide.end * TICK as u64) as f64;
        Some(chase.map()?.beat(deck.reaches(time)) - leader.chase.map()?.beat(leader.reaches(time)) * chase.ratio)
    }

    pub(super) fn phases(&self) -> [Option<f64>; DECKS] {
        std::array::from_fn(|own| if self.decks[own].chase.on { self.phase(own) } else { None })
    }

    pub(super) fn chased(&mut self, order: &Order, own: usize, other: usize) {
        match order.code {
            2 | 3 | 8 | 15 => {
                for (index, deck) in self.decks.iter_mut().enumerate() {
                    deck.chase.loose |= deck.chase.on && (index == own || deck.chase.leader == own);
                }
            }
            7 | 83 => {
                for (index, deck) in self.decks.iter_mut().enumerate() {
                    if deck.chase.on && (index == own || index == other || deck.chase.leader == own) {
                        (deck.chase.loose, deck.chase.offset) = (false, 0.);
                    }
                }
            }
            82 => self.decks[own].chase.aim(other, order.value),
            _ => {}
        }
    }

    pub(super) fn chase(&mut self, before: [Option<f64>; DECKS], frames: usize) {
        for own in 0..DECKS {
            if !self.decks[own].chase.on {
                continue;
            }
            let Some(phase) = self.phase(own) else {
                self.decks[own].chase.pace = 0.;
                continue;
            };
            let deck = &self.decks[own];
            let mut chase = deck.chase;
            let leader = &self.decks[chase.leader];
            if std::mem::take(&mut chase.loose) {
                let offset = chase.wrapped(before[own].map_or(phase, |old| chase.offset + phase - old));
                chase.offset = if offset.abs() < CLOSE { 0. } else { offset };
            }
            let (Some(map), Some(lead)) = (deck.chase.map(), leader.chase.map()) else { continue };
            let time = (deck.glide.end * TICK as u64) as f64;
            let (at, led) = (deck.reaches(time), leader.reaches(time));
            let pace = deck.pulse_at(map, time, at);
            let wanted = chase.ratio * leader.pulse_at(lead, time, led) / pace;
            let gap = if map.sure(at) && lead.sure(led) { chase.wrapped(phase - chase.offset) / pace } else { 0. };
            let next = wanted * (1. - (gap * GAIN).clamp(-MOST, MOST));
            let last = if chase.pace > 0. { chase.pace } else { deck.glide.target / leader.glide.target };
            let most = TURN * frames as f64 / (self.rate * leader.glide.target.max(1.));
            chase.pace = next.clamp(last - most, last + most);
            let requested = leader.glide.target * chase.pace;
            let target = requested.clamp(0.5, 2.);
            if requested != target {
                chase.pace = target / leader.glide.target;
            }
            let target = if (target - 1.).abs() < 1e-9 { 1. } else { target };
            let deck = &mut self.decks[own];
            (deck.chase, deck.glide.target) = (chase, target);
            if let Some(shade) = self.sides[own].live() {
                shade.glide.target = target;
            }
        }
    }
}

/// # Safety
/// The rack is alive.
#[no_mangle]
unsafe extern "C" fn nu_rack_pace(rack: *const Rack, deck: u32) -> f64 {
    f64::from_bits((*rack).paces[deck as usize % DECKS].load(Relaxed))
}

#[cfg(test)]
mod tests;
