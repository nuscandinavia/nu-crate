use super::*;
use slip::{Slip, LOOP};

const REVERSE: u32 = 35;
const CENSOR: u32 = 36;

#[derive(Clone, Copy, Default)]
pub(super) struct Reverse {
    pub back: bool,
    pub soft: bool,
    held: bool,
    wait: Option<(f64, f64)>,
    cue: Option<(f64, f64)>,
    pub song: Head,
}

impl Head {
    fn turned(self) -> Head {
        let span = self.span.filter(|&(a, _)| self.at >= a).map(|(a, b)| (1. - b, 1. - a));
        Head { at: -self.at, skew: -self.skew, span, wrapped: self.wrapped, back: true }
    }

    pub(super) fn covers(&self, from: f64, to: f64, has: impl Fn(f64, f64) -> bool) -> bool {
        match self.span {
            Some((a, b)) if to > b => has(1. - b, -from) && has((1. - a - (to - b)).max(1. - b), 1. - a),
            _ => has(-to, -from),
        }
    }
}

impl Reel {
    pub(super) fn take_back(&self, head: &Head, start: i64, left: &mut [f32], right: &mut [f32]) {
        let end = start + left.len() as i64;
        if head.span.is_none_or(|(a, b)| end <= b.round() as i64 && !(head.wrapped && start < a.round() as i64 + self.sewn())) {
            self.take(&Head::default(), 1 - end, left, right);
            left.reverse();
            right.reverse();
        } else {
            for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
                [*l, *r] = self.looped(head, start + i as i64);
            }
        }
    }
}

impl Deck {
    pub(super) fn heading(&self) -> f64 {
        if self.rev.back { -1. } else { 1. }
    }

    pub(super) fn astray(&self) -> bool {
        self.rev.back && !self.slip.away
    }

    pub(super) fn seen(&self, head: Head) -> Head {
        if self.rev.back { head.turned() } else { head }
    }

    pub(super) fn kept(&self, view: Head, span: Option<(f64, f64)>) -> Head {
        if !view.back {
            return view;
        }
        let mut head = Head { at: -view.at, skew: -view.skew, span, wrapped: view.wrapped, back: false };
        if let Some((a, b)) = span.filter(|&(a, _)| view.span.is_some() && head.at < a) {
            head.at += b - a;
            head.wrapped = true;
        }
        head
    }

    pub(super) fn carried(&self, head: Head, by: f64) -> Head {
        let mut view = self.seen(head);
        view.advance(by);
        self.kept(view, head.span)
    }

    pub(super) fn fold(&mut self) {
        if !self.rev.back {
            self.head.advance(0.);
        }
    }

    pub(super) fn fit(&self, next: &mut Head) {
        if !self.rev.back {
            return next.advance(0.);
        }
        let Some((a, b)) = next.span else { return };
        let inside = self.head.span.is_some_and(|(a, b)| (a..b).contains(&self.head.at));
        if next.at < a || inside && next.at >= b {
            next.at = a + (next.at - a).rem_euclid(b - a);
            next.wrapped = true;
        }
    }

    pub(super) fn waits(&self, now: f64, target: f64, step: f64, slack: f64, end: f64) -> f64 {
        if self.rev.back { hold(-now, -target, step, slack, 0.) } else { hold(now, target, step, slack, end) }
    }

    pub(super) unsafe fn reverse(&mut self, code: u32, [first, step, slack]: [f64; 3]) {
        let back = matches!(code, REVERSE | CENSOR);
        (self.rev.held, self.rev.wait) = (code == CENSOR, None);
        if back == self.rev.back {
            return self.lend();
        }
        if !self.playing || !(step > 0.) || !back && self.slip.on {
            self.flip(None);
            return if !back { self.regain() };
        }
        let (rate, now) = (self.source(), self.head.at / self.source());
        let since = (self.heading() * (now - first)).rem_euclid(step);
        if slack >= step {
            let near = if since > step / 2. { step - since } else { -since };
            return self.flip(Some(near * rate));
        }
        let end = self.tape.reel.as_ref().map_or(0., |reel| reel.frames as f64 / rate);
        let wait = self.waits(now, first, step, slack, end) * rate;
        if wait == 0. {
            return self.flip(Some(-since * rate));
        }
        let lead = if back { 0. } else { (ATTACK as f64 * self.base * self.glide.speed(self.now as f64)).min(wait) };
        self.rev.wait = Some((wait - lead, lead));
    }

    unsafe fn regain(&mut self) {
        self.rejoin();
        if !self.slip.away {
            return;
        }
        let song = self.rev.song.at;
        if self.hand.on {
            if self.slip.marks != 0 || self.slip.looped {
                self.slip.shade.at = song;
            }
        } else if self.playing {
            self.rev.soft &= (song - self.head.at).abs() < 0.5;
            self.place(song);
        }
    }

    pub(super) fn echo(&mut self, by: f64) {
        if self.rev.back {
            let song = &mut self.rev.song;
            song.span = self.head.span.filter(|&(_, b)| self.head.wrapped || song.at < b);
            song.advance(by);
        }
    }

    pub(super) fn home(&self) -> Option<f64> {
        (self.rev.back && self.slip.away).then(|| self.soon(self.heard()))
    }

    unsafe fn flip(&mut self, beat: Option<f64>) {
        if self.playing {
            self.touch(true);
            match beat {
                Some(_) => self.sharpen(),
                None => self.rev.soft = !self.sings(),
            }
        }
        let by = beat.map_or(0., |beat| 2. * beat * self.heading());
        self.rev.back = !self.rev.back;
        if self.rev.back {
            self.rev.song = self.head;
        }
        self.lend();
        if self.playing && by != 0. {
            let at = self.head.at + by;
            self.head.at = match self.head.span {
                Some((a, b)) if (a..b).contains(&self.head.at) && !(a..b).contains(&at) => {
                    self.head.wrapped = true;
                    a + (at - a).rem_euclid(b - a)
                }
                _ => at.max(0.),
            };
        }
        if !self.rev.back {
            self.arm();
        }
    }

    fn lend(&mut self) {
        if !self.rev.back {
            return;
        }
        if self.rev.held && !self.slip.on {
            self.slip = Slip { on: true, lent: true, shade: self.head, ..Slip::default() };
        } else if !self.rev.held && self.slip.lent {
            self.slip = Slip::default();
        }
        if self.slip.on && !self.slip.away {
            (self.slip.at, self.slip.away) = (self.head.at, true);
        }
    }

    pub(super) fn keeps(&mut self, slips: bool) -> bool {
        if self.slip.on && self.slip.lent == slips && self.rev.held {
            let at = if self.rev.back { self.heard() } else { self.head.at };
            self.slip = Slip { lent: !slips, at, marks: 0, looped: false, ..self.slip };
            return true;
        }
        false
    }

    pub(super) fn circle(&mut self, by: f64) {
        let Some((a, b)) = self.head.span.filter(|_| self.slip.lent) else { return };
        if self.slip.at >= b && self.slip.at - by < b {
            self.slip.at = a + (self.slip.at - a) % (b - a);
        }
    }

    pub(super) unsafe fn flips(&mut self) {
        if self.rev.wait.is_some() && !self.playing {
            self.rev.wait = None;
            self.flip(None);
        }
    }

    pub(super) unsafe fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len();
        let Some((wait, lead)) = self.rev.wait.filter(|_| self.playing) else { return self.play(left, right) };
        let (count, far) = self.until(wait, frames);
        if far < wait {
            self.rev.wait = Some((wait - far, lead));
            return self.play(left, right);
        }
        self.play(&mut left[..count], &mut right[..count]);
        self.rev.wait = None;
        self.flip(Some(lead - (far - wait)));
        self.settle(frames - count);
        self.play(&mut left[count..], &mut right[count..]);
    }

    fn sings(&self) -> bool {
        self.rev.back && self.slip.away && !self.slip.looped && self.slip.marks & !LOOP == 0
    }

    pub(super) fn sing(&mut self, code: u32, [a, b, _]: [f64; 3]) {
        if !self.rev.back {
            return;
        }
        let (rate, song) = (self.source(), self.heard());
        match code {
            2 => self.reached(self.head.at),
            3 => self.reached(song + a * rate),
            14 if self.hop.is_some() => self.rev.cue = Some((a * rate, b * rate)),
            14 => self.reached(song + landing(song / rate, a, b) * rate),
            _ => {}
        }
    }

    fn heard(&self) -> f64 {
        if self.sings() { self.slip.at } else { self.rev.song.at }
    }

    fn reached(&mut self, song: f64) {
        self.rev.song.at = song.max(0.);
        if self.sings() {
            self.slip.at = song.clamp(0., self.over());
        }
    }

    pub(super) fn landed(&mut self, at: f64) {
        if let Some((cue, step)) = self.rev.cue.take().filter(|_| self.rev.back) {
            let song = self.heard();
            self.reached(song + landing(song, 2. * cue - at, step));
        }
    }

    pub(super) unsafe fn depart(&mut self, other: &Deck) {
        let under = other.rev.back && other.slip.away;
        self.rev = Reverse { back: other.rev.back && !under, song: self.head, ..Reverse::default() };
        if under {
            (self.cloned, self.jumped) = (false, true);
            self.put(if other.sings() { other.slip.at } else { other.head.at });
        }
    }
}

#[no_mangle]
unsafe extern "C" fn nu_rack_turned(rack: *const Rack, deck: u32) -> bool {
    (*rack).turned[deck as usize].load(Relaxed) != 0
}

#[no_mangle]
unsafe extern "C" fn nu_rack_home(rack: *const Rack, deck: u32, host: u64, after: u64, at: *mut f64) -> bool {
    let rack = &*rack;
    match rack.newest(deck as usize, host, after, |mark| [&mark.home, &mark.pace]) {
        Some((time, [home, pace])) if !home.is_nan() => {
            at.write(home + ((host - time) as f64 * rack.ticks).min(0.1) * pace);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
