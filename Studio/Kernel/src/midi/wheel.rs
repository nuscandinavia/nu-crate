use super::port::{now, seconds};
use std::collections::VecDeque;
use std::sync::Mutex;

pub const TURN: f64 = 1.8;
const NUDGE: f64 = 0.2;
const SEEK: f64 = 0.4;
const GRACE: f64 = 0.04;
const LOOK: f64 = 0.08;
const QUICK: f64 = 0.008;
const QUIET: f64 = 0.12;
const STILL: f64 = 0.02;
const FASTEST: f64 = 40.0;
const FEELS: [f64; 3] = [0.03, 0.12, 0.35];
const DECKS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pull {
    pub by: f64,
    pub lean: f64,
    pub speed: f64,
    pub slow: f64,
    pub hold: bool,
    pub start: bool,
    pub busy: bool,
    pub thrown: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum State {
    #[default]
    Free,
    Held,
}

#[derive(Debug, Default)]
pub struct Wheel {
    state: State,
    marks: VecDeque<(f64, f64)>,
    lifted: Option<f64>,
    went: bool,
    last: f64,
    coast: bool,
    feel: u8,
}

impl Wheel {
    pub fn feel(&mut self, feel: u8) {
        self.feel = feel.min(2);
    }

    pub fn touch(&mut self, down: bool, now: f64) -> Pull {
        if down {
            if self.lifted.take().is_none() && self.state != State::Held {
                self.marks.clear();
            }
            (self.state, self.coast) = (State::Held, false);
        } else if self.state == State::Held && self.lifted.is_none() {
            if self.speed(now).abs() < STILL {
                return self.free(0.0, 0.0);
            }
            (self.lifted, self.went) = (Some(now), false);
        }
        self.say(0.0)
    }

    pub fn turn(&mut self, turns: f64, now: f64, pace: Option<f64>) -> Pull {
        if !turns.is_finite() {
            return self.say(0.0);
        }
        let fresh = now - self.last > QUIET;
        self.last = now;
        match self.state {
            State::Held => {
                let by = turns * TURN;
                self.marks.push_back((now, by));
                while self.marks.front().is_some_and(|(time, _)| now - time > LOOK) {
                    self.marks.pop_front();
                }
                self.went |= self.lifted.is_some();
                self.say(by)
            }
            State::Free => {
                self.coast &= !fresh;
                if self.coast {
                    return self.say(0.0);
                }
                Pull { lean: turns * if pace.is_some() { NUDGE } else { SEEK }, ..self.say(0.0) }
            }
        }
    }

    fn gap(&self) -> f64 {
        let (Some(first), Some(last)) = (self.marks.front(), self.marks.back()) else { return GRACE };
        if self.marks.len() > 1 { (last.0 - first.0) / (self.marks.len() - 1) as f64 } else { GRACE }
    }

    fn speed(&self, now: f64) -> f64 {
        let (Some(first), Some(last)) = (self.marks.front(), self.marks.back()) else { return 0.0 };
        let rest: f64 = self.marks.iter().skip(1).map(|(_, by)| by).sum();
        let idle = now - last.0;
        if idle > LOOK {
            return 0.0;
        }
        let long = (last.0 - first.0).max(0.004);
        let speed = if self.marks.len() > 1 { rest / long } else { first.1 / LOOK };
        (speed * (2.0 * self.gap().max(0.001) / idle).min(1.0)).clamp(-FASTEST, FASTEST)
    }

    pub fn tick(&mut self, now: f64, pace: Option<f64>) -> Pull {
        let (State::Held, Some(lifted)) = (self.state, self.lifted) else { return self.say(0.0) };
        let quiet = now - self.marks.back().map_or(lifted, |last| last.0);
        if now - lifted < GRACE && (self.went || quiet < (3.0 * self.gap()).max(QUICK)) {
            return self.say(0.0);
        }
        if self.went {
            let speed = self.speed(now);
            return Pull { thrown: true, ..self.free(0.0, speed) };
        }
        let (goal, slow, speed) = (pace.unwrap_or(0.0), self.slow(), self.speed(lifted));
        let left = (-(now - lifted) / slow).exp();
        self.free(goal * (now - lifted) + (speed - goal) * slow * (1.0 - left), goal + (speed - goal) * left)
    }

    fn slow(&self) -> f64 {
        FEELS[usize::from(self.feel)]
    }

    fn free(&mut self, by: f64, speed: f64) -> Pull {
        (self.state, self.lifted, self.coast) = (State::Free, None, true);
        self.marks.clear();
        Pull { by, speed, slow: self.slow(), start: true, ..Pull::default() }
    }

    fn say(&self, by: f64) -> Pull {
        Pull { by, hold: self.state == State::Held, busy: self.lifted.is_some(), ..Pull::default() }
    }
}

static WHEELS: Mutex<[Wheel; DECKS]> = Mutex::new([const { Wheel { state: State::Free, marks: VecDeque::new(), lifted: None, went: false, last: 0.0, coast: false, feel: 1 } }; DECKS]);

pub fn wheel<T>(deck: u8, usual: T, work: impl FnOnce(&mut Wheel) -> T) -> T {
    let mut wheels = WHEELS.lock().unwrap_or_else(|broken| broken.into_inner());
    match usize::from(deck).checked_sub(1).and_then(|n| wheels.get_mut(n)) {
        Some(wheel) => work(wheel),
        None => usual,
    }
}

fn pace(playing: bool, rate: f64) -> Option<f64> {
    (playing && rate.is_finite() && rate != 0.0).then_some(rate)
}

unsafe fn give(out: *mut Pull, pull: Pull) {
    if let Some(out) = out.as_mut() {
        *out = pull;
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_wheel_touch(deck: u8, down: bool, time: u64, out: *mut Pull) {
    give(out, wheel(deck, Pull::default(), |wheel| wheel.touch(down, seconds(time))));
}

#[no_mangle]
pub unsafe extern "C" fn nu_wheel_turn(deck: u8, turns: f64, time: u64, playing: bool, rate: f64, out: *mut Pull) {
    give(out, wheel(deck, Pull::default(), |wheel| wheel.turn(turns, seconds(time), pace(playing, rate))));
}

#[no_mangle]
pub unsafe extern "C" fn nu_wheel_tick(deck: u8, playing: bool, rate: f64, out: *mut Pull) {
    give(out, wheel(deck, Pull::default(), |wheel| wheel.tick(seconds(now()), pace(playing, rate))));
}

#[no_mangle]
pub extern "C" fn nu_wheel_free(deck: u8) {
    wheel(deck, (), |wheel| *wheel = Wheel { feel: wheel.feel, ..Wheel::default() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Song {
        at: f64,
        speed: f64,
        goal: f64,
        slow: f64,
        hold: bool,
    }

    impl Song {
        fn take(&mut self, pull: Pull) {
            self.at += pull.by;
            if pull.start {
                (self.speed, self.slow) = (pull.speed, pull.slow);
            }
            self.hold = pull.hold || self.hold && !pull.start;
        }

        fn go(&mut self, step: f64) {
            if !self.hold {
                self.at += ideal(self.speed, self.goal, self.slow, step);
                self.speed = self.goal + (self.speed - self.goal) * (-step / self.slow).exp();
            }
        }
    }

    fn ideal(v0: f64, rate: f64, slow: f64, time: f64) -> f64 {
        rate * time + (v0 - rate) * slow * (1.0 - (-time / slow).exp())
    }

    #[test]
    fn a_turn_is_a_record_turn() {
        let mut wheel = Wheel::default();
        wheel.touch(true, 0.0);
        let sum: f64 = (0..720).map(|n| wheel.turn(1.0 / 720.0, f64::from(n) * 0.0025, Some(1.0)).by).sum();
        assert!((sum - 1.8).abs() < 1e-9);
        let mut wheel = Wheel::default();
        assert!((wheel.turn(1.0, 9.0, Some(1.0)).lean - NUDGE).abs() < 1e-12 && !wheel.turn(1.0, 9.0, None).hold);
    }

    #[test]
    fn it_lets_go_like_a_record() {
        for (feel, slow) in FEELS.into_iter().enumerate() {
            for v0 in [0.0, 1.0, -3.0, 6.0] {
                let mut wheel = Wheel::default();
                wheel.feel(feel as u8);
                let mut song = Song { goal: 1.0, hold: true, ..Song::default() };
                song.take(wheel.touch(true, 0.0));
                let mut now = 0.0;
                while now < 0.3 {
                    now += 0.004;
                    song.take(wheel.turn(v0 * 0.004 / TURN, now, Some(1.0)));
                }
                let (from, start) = (now, song.at);
                song.take(wheel.touch(false, now));
                let (mut worst, mut back) = (0.0f64, 0.0);
                while now - from < 3.0 {
                    now += 0.004;
                    song.go(0.004);
                    if song.hold {
                        back = now - from;
                    }
                    song.take(wheel.tick(now, Some(1.0)));
                    if !song.hold {
                        worst = worst.max((song.at - start - ideal(v0, 1.0, slow, now - from)).abs());
                    }
                }
                assert!(worst < 1e-9 && back < 0.017 && !song.hold && (song.speed - 1.0).abs() < 0.01, "{feel} {v0}: {worst} {back}");
            }
        }
    }

    #[test]
    fn a_still_hand_lets_go_at_once() {
        let mut wheel = Wheel::default();
        wheel.touch(true, 0.0);
        let pull = wheel.touch(false, 1.0);
        assert!(pull.start && !pull.hold && !pull.busy && (pull.by, pull.speed, pull.slow) == (0.0, 0.0, FEELS[0]));
        wheel.touch(true, 2.0);
        for n in 0..50 {
            wheel.turn(0.01, 2.0 + f64::from(n) * 0.002, Some(1.0));
        }
        assert!(wheel.touch(false, 2.2).start);
    }

    #[test]
    fn a_wheel_that_spins_on_is_followed_and_then_caught() {
        let mut wheel = Wheel::default();
        wheel.touch(true, 0.0);
        let (mut now, mut speed, mut given) = (0.0, 4.0, vec![]);
        while now < 0.3 {
            now += 0.002;
            if now > 0.2 {
                speed *= 0.99;
            }
            if (0.2..0.202).contains(&now) {
                assert!(wheel.touch(false, now).hold);
            }
            wheel.turn(speed * 0.002 / TURN, now, Some(1.0));
            let pull = wheel.tick(now, Some(1.0));
            if pull.start {
                given.push((now, pull));
            }
        }
        let [(time, pull)] = given[..] else { panic!("{given:?}") };
        assert!((0.24..0.246).contains(&time) && pull.by == 0.0 && (3.2..4.0).contains(&pull.speed), "{time} {pull:?}");
    }

    #[test]
    fn a_short_loss_of_touch_changes_nothing() {
        let mut wheel = Wheel::default();
        wheel.touch(true, 0.0);
        let mut sum = 0.0;
        for n in 1..=300 {
            let now = f64::from(n) * 0.004;
            if n % 25 == 0 {
                assert!(wheel.touch(false, now).hold);
            }
            if n % 25 == 5 {
                wheel.touch(true, now);
            }
            sum += wheel.turn(0.002, now, Some(1.0)).by;
            let pull = wheel.tick(now, Some(1.0));
            assert!(pull.hold && !pull.start && pull.by == 0.0);
        }
        assert!((sum - 300.0 * 0.002 * TURN).abs() < 1e-9);
    }

    #[test]
    fn a_paused_deck_rolls_out_and_rests() {
        let mut wheel = Wheel::default();
        wheel.feel(1);
        let mut song = Song { hold: true, ..Song::default() };
        song.take(wheel.touch(true, 0.0));
        let mut now = 0.0;
        while now < 0.2 {
            now += 0.005;
            song.take(wheel.turn(0.01, now, None));
        }
        song.take(wheel.touch(false, now));
        let start = now;
        while now - start < 2.0 {
            now += 0.004;
            song.go(0.004);
            song.take(wheel.tick(now, None));
        }
        let v0 = 0.01 * TURN / 0.005;
        assert!((song.at - 40.0 * 0.01 * TURN - v0 * 0.12).abs() < 1e-6 && song.speed.abs() < 1e-3, "{}", song.at);
        wheel.touch(true, now);
        for n in 0..50 {
            wheel.turn(0.01, now + f64::from(n) * 0.002, None);
        }
        wheel.touch(false, now + 0.1);
        assert!(wheel.tick(now + 0.12, None).start);
        assert_eq!(wheel.turn(0.01, now + 0.13, None).lean, 0.0);
        assert!(wheel.turn(0.01, now + 0.5, None).lean > 0.0);
    }
}
