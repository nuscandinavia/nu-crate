use crate::mix::snap;

const LEAST: f64 = 0.01;
const LONGEST: f64 = 128.;
const HOLD: f64 = 1.;
const PATIENCE: f64 = 10.;
const SAME: f64 = 0.0005;
const STEP: f64 = 0.001;
const HELD_BEATS: f64 = 4.;

const START: u8 = 1;
const END: u8 = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Hand {
    at: f64,
    since: f64,
    owed: f64,
    edge: u8,
    held: u8,
    turned: bool,
    leaving: bool,
    grown: bool,
    spare: [u8; 3],
}

impl Default for Hand {
    fn default() -> Self {
        Hand { at: f64::NAN, since: 0., owed: 0., edge: 0, held: 0, turned: false, leaving: false, grown: false, spare: [0; 3] }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    time: f64,
    at: f64,
    cue: f64,
    beat: f64,
    first: f64,
    end: f64,
    from: f64,
    to: f64,
    snaps: bool,
    gridded: bool,
    playing: bool,
    busy: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reply {
    act: u64,
    from: f64,
    to: f64,
    beats: f64,
}

const NOTHING: Reply = Reply { act: 0, from: 0., to: 0., beats: 0. };
const TAKEN: Reply = Reply { act: 1, ..NOTHING };
const TOO_FAR: Reply = Reply { act: 4, ..NOTHING };

fn marked(at: f64) -> Reply {
    Reply { act: 2, from: at, ..NOTHING }
}

impl Scene {
    fn runs(&self) -> bool {
        self.to > self.from
    }

    fn near(&self, t: f64) -> f64 {
        if self.snaps && self.gridded { snap(t, self.first, self.beat, self.end) } else { t.clamp(0., self.end.max(0.)) }
    }

    fn beats(&self, length: f64) -> f64 {
        if !self.gridded {
            return 0.;
        }
        let beats = length / self.beat;
        let whole = beats.round();
        let part = [0.125, 0.25, 0.5, 0.75, 1.5].into_iter().find(|part| (beats - part).abs() * self.beat < SAME);
        if whole >= 1. && (beats - whole).abs() * self.beat < SAME { whole } else { part.unwrap_or(0.) }
    }

    fn looped(&self, from: f64, to: f64) -> Reply {
        Reply { act: 3, from, to, beats: self.beats(to - from) }
    }
}

impl Hand {
    fn waits(&self) -> bool {
        !self.at.is_nan()
    }

    fn started(&mut self, scene: &Scene) -> Reply {
        if scene.runs() {
            return self.adjust(START, scene);
        }
        *self = Hand { at: scene.near(scene.at), since: scene.time, held: START, ..Hand::default() };
        marked(self.at)
    }

    fn ended(&mut self, scene: &Scene) -> Reply {
        if scene.runs() {
            return self.adjust(END, scene);
        }
        if scene.busy {
            return NOTHING;
        }
        let from = if self.waits() { self.at } else { scene.cue };
        let early = if scene.snaps && scene.gridded { scene.beat / 2. } else { 0. };
        let far = (scene.at - from).abs() > LONGEST * scene.beat;
        if from.is_nan() || scene.at < from - early || far || !self.waits() && scene.near(scene.at) - from < LEAST {
            return NOTHING;
        }
        let mut to = scene.near(scene.at);
        if early > 0. {
            if to - from < early {
                to = from + scene.beat;
            }
        } else {
            to = to.max(from + LEAST);
        }
        to = to.min(scene.end);
        if to - from < LEAST - 1e-9 {
            return TOO_FAR;
        }
        *self = Hand::default();
        scene.looped(from, to)
    }

    fn adjust(&mut self, edge: u8, scene: &Scene) -> Reply {
        self.leaving = self.edge == edge;
        (self.edge, self.held, self.turned, self.owed, self.since, self.grown) = (edge, edge, false, 0., scene.time, false);
        TAKEN
    }

    fn lifted(&mut self, edge: u8, scene: &Scene) -> Reply {
        if self.held != edge {
            return NOTHING;
        }
        if self.edge == edge && (self.leaving || self.turned) {
            self.edge = 0;
        }
        (self.held, self.leaving, self.turned, self.grown, self.since) = (0, false, false, false, scene.time);
        TAKEN
    }

    fn turn(&mut self, by: f64, scene: &Scene) -> Reply {
        if self.edge == 0 || !scene.runs() {
            return NOTHING;
        }
        if !by.is_finite() {
            return TAKEN;
        }
        (self.since, self.turned) = (scene.time, self.turned || self.held == self.edge);
        self.owed += by;
        let step = (self.owed / STEP).trunc() * STEP;
        if step == 0. {
            return TAKEN;
        }
        self.owed -= step;
        let longest = LONGEST * scene.beat;
        let (mut from, mut to) = (scene.from, scene.to);
        let wanted = if self.edge == START {
            let wanted = from + step;
            from = wanted.min(to - LEAST).max((to - longest).max(0.).min(from));
            from - wanted
        } else {
            let wanted = to + step;
            to = wanted.max(from + LEAST).min((from + longest).min(scene.end).max(to));
            to - wanted
        };
        if wanted != 0. {
            self.owed = 0.;
        }
        if (from, to) == (scene.from, scene.to) { TAKEN } else { scene.looped(from, to) }
    }

    fn grow(&mut self, beats: f64, scene: &Scene) -> Reply {
        let (from, to) = (self.at, self.at + beats * scene.beat);
        (self.at, self.grown) = (f64::NAN, true);
        if to > scene.end {
            return TOO_FAR;
        }
        Reply { act: 3, from, to, beats }
    }

    fn sized(&mut self, beats: f64, scene: &Scene) -> Reply {
        if self.held != START || self.edge != 0 {
            return NOTHING;
        }
        if self.waits() {
            return self.grow(beats, scene);
        }
        if std::mem::take(&mut self.grown) && scene.runs() && scene.beats(scene.to - scene.from) == beats { TAKEN } else { NOTHING }
    }

    fn pass(&mut self, scene: &Scene) -> Reply {
        if scene.runs() {
            self.at = f64::NAN;
            if self.edge != 0 && self.held == 0 && scene.time - self.since > PATIENCE {
                self.edge = 0;
            }
            return NOTHING;
        }
        self.edge = 0;
        if !self.waits() {
            return NOTHING;
        }
        if self.held == START && !self.grown && scene.playing && !scene.busy && scene.time - self.since >= HOLD {
            return self.grow(HELD_BEATS, scene);
        }
        if (scene.at - self.at).abs() > LONGEST * scene.beat {
            self.at = f64::NAN;
        }
        NOTHING
    }

    fn cleared(&mut self) -> Reply {
        if !self.waits() {
            return NOTHING;
        }
        self.at = f64::NAN;
        TAKEN
    }

    fn settled(&mut self, from: f64) -> Reply {
        (self.edge, self.owed) = (0, 0.);
        if !from.is_nan() {
            self.at = f64::NAN;
        }
        NOTHING
    }

    fn told(&mut self, what: u8, value: f64, scene: &Scene) -> Reply {
        match what {
            0 => self.started(scene),
            1 => self.lifted(START, scene),
            2 => self.ended(scene),
            3 => self.lifted(END, scene),
            4 => self.turn(value, scene),
            5 => self.pass(scene),
            6 => self.sized(value, scene),
            7 => self.cleared(),
            8 => self.settled(value),
            _ => {
                *self = Hand::default();
                NOTHING
            }
        }
    }
}

/// # Safety
/// hand is writable, scene is readable, reply is writable.
#[no_mangle]
unsafe extern "C" fn nu_loop_hand(hand: *mut Hand, what: u8, value: f64, scene: *const Scene, reply: *mut Reply) {
    reply.write((*hand).told(what, value, &*scene));
}

#[cfg(test)]
mod tests;
