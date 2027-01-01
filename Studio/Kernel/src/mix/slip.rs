use super::*;

pub(super) const LOOP: u8 = 2;
pub(super) const REST: u8 = 4;

#[derive(Clone, Copy, Default)]
pub(super) struct Slip {
    pub on: bool,
    pub lent: bool,
    pub at: f64,
    pub shade: Head,
    pub marks: u8,
    pub looped: bool,
    pub away: bool,
    pub fresh: bool,
}

impl Deck {
    pub(super) fn slips(&self) -> bool {
        self.slip.on && (self.playing || self.hand.on && self.hand.resume || self.slip.marks & REST != 0)
    }

    pub(super) fn song(&self) -> f64 {
        if self.slip.away { self.slip.at } else { self.head.at }
    }

    pub(super) fn beneath(&self) -> Option<f64> {
        self.slip.away.then_some(self.soon(self.slip.at))
    }

    pub(super) fn soon(&self, at: f64) -> f64 {
        let debt = if self.slips() { self.base * self.glide.debt(self.now as f64) } else { 0. };
        (at + debt).clamp(0., self.over())
    }

    pub(super) fn over(&self) -> f64 {
        unsafe { self.tape.reel.as_ref() }.map_or(0., |reel| reel.frames as f64)
    }

    pub(super) fn runs(&self) -> bool {
        self.slips() && self.slip.at < self.over()
    }

    pub(super) fn pass(&mut self, by: f64) {
        if !self.slips() {
            return;
        }
        self.slip.at = (self.slip.at + by).min(self.over());
        self.circle(by);
        self.echo(by);
        if self.hand.on {
            self.slip.shade = self.carried(self.slip.shade, by);
        }
    }

    pub(super) fn slide(&mut self, by: f64) {
        if self.slip.away {
            self.slip.at = (self.slip.at + by).clamp(0., self.over());
        }
    }

    pub(super) fn arrange(&mut self, code: u32, value: f64) {
        match code {
            27 if self.keeps(value != 0.) => {}
            27 if (value != 0.) != self.slip.on => {
                self.slip = Slip { on: value != 0., at: self.head.at, shade: self.head, ..Slip::default() };
                self.rev.song = self.head;
            }
            28 if self.slip.on => self.slip.marks |= value as u8,
            29 => self.slip.marks &= !(value as u8),
            30 => self.slip.fresh = self.slip.on,
            _ => {}
        }
    }

    pub(super) fn gripped(&mut self) {
        self.slip.shade = self.head;
    }

    pub(super) fn returns(&self) -> Option<Head> {
        (self.slip.on && self.hand.resume).then_some(Head { skew: 0., ..self.slip.shade })
    }

    pub(super) fn doubled(&mut self, other: &Deck) {
        self.slip = if other.slip.marks & !LOOP == 0 && !other.hand.on && !other.rev.back {
            other.slip
        } else {
            Slip { on: other.slip.on && !other.slip.lent, at: self.head.at, ..Slip::default() }
        };
    }

    fn shaded(&mut self) {
        let old = self.slip.shade.span;
        if old != self.head.span {
            let shade = &mut self.slip.shade;
            shade.span = self.head.span;
            shade.wrapped &= shade.span.is_some_and(|new| old.is_some_and(|old| old.0 == new.0));
            shade.advance(0.);
        }
    }

    pub(super) unsafe fn rejoin(&mut self) {
        if !self.slip.on {
            return;
        }
        if std::mem::take(&mut self.slip.fresh) {
            (self.slip.at, self.slip.marks, self.slip.looped) = (self.head.at, 0, false);
            self.slip.shade.at = self.head.at;
        }
        if self.head.span.is_none() && self.hop.is_none() {
            self.slip.marks &= !LOOP;
        }
        self.slip.looped = !self.slip.lent && self.head.span.is_some() && (self.head.wrapped || self.slip.looped && !self.awaits());
        let busy = self.slip.marks != 0 || self.slip.looped || self.rev.back;
        if self.hand.on {
            self.shaded();
            if !busy {
                self.slip.shade.at = self.slip.at;
            }
            self.slip.away = true;
            return;
        }
        if busy {
            self.slip.away = true;
            return;
        }
        if std::mem::take(&mut self.slip.away) {
            self.place(self.slip.at);
        }
        self.slip.at = self.head.at;
        if self.slip.lent {
            self.slip = Slip::default();
        }
    }
}

#[no_mangle]
unsafe extern "C" fn nu_rack_under(rack: *const Rack, deck: u32, host: u64, after: u64, at: *mut f64) -> bool {
    match (*rack).under(deck as usize, host, after) {
        Some(value) => {
            at.write(value);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests;
