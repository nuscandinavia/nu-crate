use super::*;
use crate::mix::bus::Bus;
use crate::mix::fx::Beat;

const CLOSING: usize = 8192;

pub(in crate::mix) struct Shade {
    deck: *mut Deck,
    mask: u8,
    closing: usize,
    levels: Levels,
    out: [Wave; 2],
}

impl Default for Shade {
    fn default() -> Self {
        Shade { deck: null_mut(), mask: 0, closing: 0, levels: FULL, out: [Wave::new(0), Wave::new(0)] }
    }
}

impl Drop for Shade {
    fn drop(&mut self) {
        if !self.deck.is_null() {
            drop(unsafe { Box::from_raw(self.deck) });
        }
    }
}

impl Shade {
    pub fn on(&self) -> bool {
        !self.deck.is_null() && (self.mask != 0 || self.closing > 0)
    }

    pub fn live(&mut self) -> Option<&mut Deck> {
        if self.on() { unsafe { self.deck.as_mut() } } else { None }
    }

    pub fn level(&mut self, deck: &mut Deck, index: usize, level: f64, quick: bool) {
        self.levels[index % PARTS] = if level.is_finite() { level.clamp(0., LOUDEST) as f32 } else { 1. };
        self.apply(deck, quick);
    }

    fn apply(&mut self, deck: &mut Deck, quick: bool) {
        for (part, level) in self.levels.map(f64::from).into_iter().enumerate() {
            let away = self.mask >> part & 1 == 1;
            unsafe { deck.part(part, if away { 0. } else { level }, quick) };
            if let Some(shade) = self.live() {
                unsafe { shade.part(part, if away { level } else { 0. }, quick) };
            }
        }
    }

    pub unsafe fn pick(&mut self, deck: &mut Deck, mask: u8, room: *mut Deck) {
        if !room.is_null() && self.deck.is_null() {
            self.deck = room;
            self.out = [Wave::new(SLICE), Wave::new(SLICE)];
        }
        let mask = mask & 15;
        if mask == self.mask || self.deck.is_null() {
            return;
        }
        let fresh = !self.on();
        self.mask = mask;
        self.closing = if mask == 0 { CLOSING } else { 0 };
        if fresh {
            let shade = &mut *self.deck;
            shade.tape.reel = deck.tape.reel;
            (shade.base, shade.now, shade.playing, shade.waiting) = (deck.base, deck.now, deck.playing, deck.waiting);
            shade.pitch.engine = deck.pitch.engine;
            (shade.tailed, shade.touched, shade.hand.on) = (TAIL, true, false);
            shade.mirror(deck);
            shade.hand.copy(&deck.hand);
            shade.slip = deck.slip;
            shade.chase = deck.chase;
            (shade.touched, shade.jumped, shade.cloned, shade.attack) = (deck.stretching, false, false, 0);
            shade.tape.blend = Blend::nothing();
        }
        self.apply(deck, true);
    }

    pub fn close(&mut self, levels: Levels) {
        (self.mask, self.closing, self.levels) = (0, 0, levels);
    }

    pub fn levels(&self) -> Levels {
        self.levels
    }

    pub unsafe fn play(&mut self, bus: &mut Bus, index: usize, rate: f64, left: &mut [f32], right: &mut [f32]) {
        if !self.on() {
            return;
        }
        self.closing = self.closing.saturating_sub(left.len());
        let shade = &mut *self.deck;
        let count = left.len();
        let [one, two] = &mut self.out;
        let (one, two) = (&mut one[..count], &mut two[..count]);
        shade.run(one, two);
        let beat = bus.beat(index, shade, rate, count).unwrap_or(Beat { frames: rate / 2., at: None });
        bus.units[index].render(one, two, beat);
        for ((l, r), (a, b)) in left.iter_mut().zip(right).zip(one.iter().zip(two.iter())) {
            *l += a;
            *r += b;
        }
    }
}

impl Rack {
    pub(in crate::mix) unsafe fn twice(&self, floor: &mut Floor, order: Order) {
        let index = order.deck as usize % DECKS;
        if !floor.sides[index].on() || matches!(order.code, 8..=12 | 16..=24 | 48..=80) {
            return;
        }
        let shade = floor.sides[index].deck;
        std::mem::swap(&mut floor.decks[index], &mut *shade);
        self.obey(floor, order);
        std::mem::swap(&mut floor.decks[index], &mut *shade);
    }
}

/// # Safety
/// Never on the audio thread. The rack takes the room with order 49.
#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_room() -> *mut Reel {
    let deck = Box::new(Deck::new());
    deck.tape.wake();
    deck.hand.wake();
    for engine in 1..=2 {
        deck.pitch.wake(engine);
    }
    Box::into_raw(deck).cast()
}
