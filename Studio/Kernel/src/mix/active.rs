use super::*;

const NEAR: f64 = 0.5;
const NUDGE: f64 = 0.1;

type Span = (f64, f64);

#[derive(Clone, Copy, Default)]
pub(super) struct Auto {
    span: Option<Span>,
    own: bool,
    draft: Option<Span>,
    next: Option<Span>,
}

impl Deck {
    fn ahead(&self, slack: f64) -> bool {
        self.auto.span.is_some_and(|(a, _)| self.head.at <= a + slack)
    }

    fn caught(&self) -> bool {
        self.auto.own && self.playing && self.head.span.is_some_and(|(a, _)| self.head.wrapped || self.head.at > a + NEAR)
    }

    pub(super) fn awaits(&self) -> bool {
        self.auto.own && !self.caught()
    }

    pub(super) unsafe fn arm(&mut self) {
        if self.head.span.is_some() && !self.auto.own {
            return;
        }
        let span = self.auto.span.filter(|_| self.ahead(NEAR) && !self.rev.back);
        if span != self.head.span {
            self.span(span);
        }
        self.auto.own = span.is_some();
    }

    pub(super) unsafe fn activate(&mut self, span: Option<Span>) {
        self.auto.span = span;
        if !self.caught() {
            self.arm();
        }
    }

    pub(super) unsafe fn repeat(&mut self, span: Option<Span>) {
        if span.is_none() && self.auto.own && !self.caught() {
            return;
        }
        self.auto.own = false;
        self.span(span);
        if span.is_none() && self.ahead(-NEAR) {
            self.arm();
        }
    }

    pub(super) fn plan(&mut self, span: Option<Span>) {
        self.auto.draft = span;
    }

    pub(super) unsafe fn planned(&mut self, waits: bool) {
        let span = self.auto.draft.take();
        if waits {
            self.auto.next = span;
        } else if span.is_some() {
            self.repeat(span);
        }
    }

    pub(super) unsafe fn land(&mut self, at: f64) {
        let next = self.auto.next.take();
        if next.is_some() {
            self.head.span = None;
            self.auto.own = false;
        }
        self.place(at);
        if next.is_some() {
            self.repeat(next);
        }
    }

    pub(super) unsafe fn put(&mut self, at: f64) {
        let fresh = self.auto.own || (at - self.head.at).abs() >= NEAR;
        if std::mem::take(&mut self.auto.own) {
            self.head.span = None;
        }
        self.head.at = at;
        self.head.wrapped = false;
        self.fold();
        if fresh {
            self.arm();
        }
    }

    pub(super) fn overshoot(&mut self, to: f64) {
        if self.auto.own && self.head.span.is_some_and(|(a, b)| self.head.at < a && to >= b) {
            self.forget();
        }
    }

    pub(super) unsafe fn moved(&mut self, from: f64) {
        if self.head.span.is_none() && (self.head.at - from).abs() > NUDGE * self.source() {
            self.arm();
        }
    }

    pub(super) fn forget(&mut self) {
        if std::mem::take(&mut self.auto.own) {
            self.head.span = None;
        }
    }

    pub(super) fn unload(&mut self) {
        self.forget();
        self.auto = Auto::default();
    }
}

/// # Safety
/// The rack is alive, from and to are writable.
#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_looping(rack: *const Rack, deck: u32, host: u64, after: u64, from: *mut f64, to: *mut f64) -> bool {
    match (*rack).mark(deck as usize, host, after) {
        Some((_, at, speed, a, b)) if b > a && at >= a && (speed > 0. || at < b && (*rack).turned[deck as usize].load(Relaxed) != 0) => {
            from.write(a);
            to.write(b);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 44100.;
    const START: f64 = 10.;
    const LENGTH: f64 = 2.;

    fn hiss(t: f64) -> f32 {
        let mut x = (t * RATE).round() as u64 ^ (9 << 40);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((x ^ (x >> 31)) >> 40) as f32 / (1 << 23) as f32 * 0.5 - 0.5
    }

    struct Desk {
        rack: *mut Rack,
        reels: Vec<*mut Reel>,
        host: u64,
        block: usize,
    }

    impl Desk {
        fn new(wave: impl Fn(f64) -> f32) -> Self {
            let rack = nu_rack_new();
            unsafe { nu_rack_open(rack, RATE) };
            let mut desk = Desk { rack, reels: vec![], host: 1, block: 512 };
            for deck in 0..2 {
                desk.load(deck, &wave);
            }
            desk
        }
        fn load(&mut self, deck: u32, wave: &impl Fn(f64) -> f32) {
            let data: Vec<f32> = (0..(RATE * 40.) as usize).map(|i| wave(i as f64 / RATE)).collect();
            let reel = nu_reel_new(data.len(), RATE, true);
            for (chunk, part) in data.chunks(CHUNK).enumerate() {
                unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
            }
            self.reels.push(reel);
            unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
        }
        fn send(&self, deck: u32, code: u32, a: f64, b: f64, c: f64) {
            unsafe { nu_rack_send(self.rack, deck, code, 0, a, b, c, null_mut()) };
        }
        fn play(&self, at: f64) {
            self.send(0, 25, START, START + LENGTH, 0.);
            self.send(0, 2, at, 0., 0.);
            self.send(0, 0, 0., 0., 0.);
        }
        fn run(&mut self, seconds: f64) -> Vec<Vec<f32>> {
            unsafe { nu_rack_commit(self.rack) };
            let (mut out, frames, mut done) = (vec![vec![]; 2], (seconds * RATE).round() as usize, 0);
            while done < frames {
                let count = self.block.min(frames - done);
                self.host += 1;
                for deck in 0..DECKS {
                    let (mut left, mut right) = (vec![0.; count], vec![0.; count]);
                    unsafe { nu_rack_render(self.rack, deck as u32, self.host, count as u32, left.as_mut_ptr(), right.as_mut_ptr()) };
                    if let Some(out) = out.get_mut(deck) {
                        out.extend(left);
                    }
                }
                done += count;
            }
            out
        }
        fn at(&mut self, deck: u32) -> f64 {
            self.host += 1;
            unsafe { nu_rack_settle(self.rack, self.host) };
            let mut at = 0.;
            assert!(unsafe { nu_rack_head(self.rack, deck, self.host, 0, &mut at) });
            at
        }
        fn looping(&mut self, deck: u32) -> Option<(f64, f64)> {
            let _ = self.at(deck);
            let (mut a, mut b) = (0., 0.);
            unsafe { nu_rack_looping(self.rack, deck, self.host, 0, &mut a, &mut b) }.then_some((a, b))
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            unsafe {
                drop(Box::from_raw(self.rack));
                self.reels.iter().for_each(|&reel| nu_reel_release(reel));
            }
        }
    }

    fn folded(t: f64) -> f64 {
        if t < START { t } else { START + (t - START) % LENGTH }
    }

    fn clear(desk: &mut Desk, name: &str) {
        assert_eq!(desk.looping(0), None, "{name}");
    }
    fn held(desk: &mut Desk, name: &str) {
        let (a, b) = desk.looping(0).unwrap_or_else(|| panic!("{name}: not looping at {}", desk.at(0)));
        assert!((a - START).abs() < 1e-9 && (b - START - LENGTH).abs() < 1e-9, "{name} {a} {b}");
    }

    #[test]
    fn the_active_loop_starts_and_wraps_on_the_sample() {
        for block in [512, 471, 64] {
            let mut desk = Desk::new(hiss);
            desk.block = block;
            desk.play(8.);
            clear(&mut desk, "before the start");
            let out = desk.run(9.);
            for (i, &x) in out[0].iter().enumerate().skip(TAIL) {
                assert_eq!(x, hiss(folded(8. + i as f64 / RATE)), "{block} {i}");
            }
            held(&mut desk, "inside");
        }
    }

    #[test]
    fn it_catches_from_the_exact_start_but_not_from_the_middle() {
        for (from, loops) in [(START, true), (START - 0.001, true), (START + 0.01, false), (START + 1.5, false), (START + LENGTH, false), (15., false)] {
            let mut desk = Desk::new(hiss);
            desk.play(from);
            desk.run(3.);
            assert_eq!(desk.looping(0).is_some(), loops, "{from}");
            let there = if loops { folded(from + 3.) } else { from + 3. };
            assert!((desk.at(0) - there).abs() < 1e-6, "{from} {} {there}", desk.at(0));
        }
    }

    #[test]
    fn it_waits_for_the_start_after_an_exit() {
        let mut desk = Desk::new(hiss);
        desk.play(9.);
        desk.run(4.5);
        held(&mut desk, "caught");
        let at = desk.at(0);
        desk.send(0, 6, 0., 0., 0.);
        let out = desk.run(3.);
        for (i, &x) in out[0].iter().enumerate() {
            assert_eq!(x, hiss(at + i as f64 / RATE), "{i}");
        }
        clear(&mut desk, "left");
        desk.send(0, 2, START + 1., 0., 0.);
        desk.run(2.);
        clear(&mut desk, "jumped inside");
        desk.send(0, 3, -4., 0., 0.);
        clear(&mut desk, "before the start again");
        desk.run(3.);
        held(&mut desk, "passed again");
    }

    #[test]
    fn a_paused_exit_on_the_start_plays_through() {
        let mut desk = Desk::new(hiss);
        desk.play(9.);
        desk.run(2.);
        desk.send(0, 1, 0., 0., 0.);
        desk.send(0, 6, START, START + LENGTH, 0.);
        desk.send(0, 2, START, 0., 0.);
        desk.send(0, 6, 0., 0., 0.);
        desk.send(0, 2, START, 0., 0.);
        desk.send(0, 0, 0., 0., 0.);
        desk.run(3.);
        clear(&mut desk, "plays through");
    }

    #[test]
    fn a_running_loop_keeps_it_out() {
        let mut desk = Desk::new(hiss);
        desk.play(8.);
        desk.run(0.5);
        desk.send(0, 6, 8.4, 8.9, 0.);
        desk.run(5.);
        assert_eq!(desk.looping(0).map(|(a, b)| ((a * 10.).round(), (b * 10.).round())), Some((84., 89.)));
        desk.send(0, 6, 0., 0., 0.);
        desk.run(3.);
        held(&mut desk, "armed after the other loop");

        let mut over = Desk::new(hiss);
        over.play(9.);
        over.send(0, 6, 9.5, 11., 0.);
        over.run(5.);
        over.send(0, 2, 10.5, 0., 0.);
        over.send(0, 6, 0., 0., 0.);
        over.run(3.);
        clear(&mut over, "left inside the active loop");
    }

    #[test]
    fn a_change_or_a_new_song_is_followed() {
        let mut desk = Desk::new(hiss);
        desk.play(8.);
        desk.send(0, 25, 9., 9.5, 0.);
        desk.run(3.);
        assert!((desk.at(0) - 9. - (2. % 0.5)).abs() < 1e-6 && desk.looping(0).is_some());
        desk.send(0, 25, 0., 0., 0.);
        desk.run(1.);
        assert!(desk.looping(0).is_some(), "a running loop goes on when the mark is cleared");
        desk.send(0, 6, 0., 0., 0.);
        desk.send(0, 2, 8., 0., 0.);
        desk.run(3.);
        clear(&mut desk, "cleared");
        desk.send(0, 25, START + 5., START + 6., 0.);
        desk.load(0, &hiss);
        desk.send(0, 2, START + 4., 0., 0.);
        desk.run(3.);
        clear(&mut desk, "a new song has no active loop");
    }

    #[test]
    fn a_waiting_cue_lands_in_its_loop() {
        for (late, from) in [(false, 5.2), (true, 5.02)] {
            let mut desk = Desk::new(hiss);
            desk.play(from);
            desk.run(0.);
            desk.send(0, 26, 20., 21., 0.);
            desk.send(0, 14, 20., 0.5, 0.06);
            let out = desk.run(6.);
            let wait = if late { 0. } else { 0.3 };
            for i in ((wait * RATE) as usize + 2 * TAIL)..out[0].len() {
                let past = i + if late { 882 } else { 0 } - (wait * RATE).round() as usize;
                assert_eq!(out[0][i], hiss(20. + (past % RATE as usize) as f64 / RATE), "{late} {i}");
            }
            let (a, b) = desk.looping(0).unwrap();
            assert!((a - 20.).abs() < 1e-9 && (b - 21.).abs() < 1e-9);
            if late {
                desk.send(0, 6, 0., 0., 0.);
            }
            desk.send(0, 14, START - 1., 0.5, 0.06);
            desk.run(4.);
            held(&mut desk, "a cue without a loop leaves it and meets the active one");
        }
    }

    #[test]
    fn it_stays_on_the_beat_with_key_lock_and_tempo() {
        let beat = 0.5;
        let ticks = |t: f64| {
            let at = t.rem_euclid(beat);
            if at > 0.02 { 0. } else { ((-at * 700.).exp() * (at * 2500. * 2. * PI).sin()) as f32 }
        };
        let lag = |a: &[f32], b: &[f32]| {
            let score = |shift: i64| -> f64 { (400..a.len() as i64 - 400).map(|i| a[i as usize] as f64 * b[(i + shift) as usize] as f64).sum() };
            (-400..=400).max_by(|&x, &y| score(x).total_cmp(&score(y))).unwrap()
        };
        for (rate, lock) in [(1.06, 1.), (0.94, 1.), (1.06, 0.), (1., 1.)] {
            let mut desk = Desk::new(ticks);
            for deck in 0..2 {
                desk.send(deck, 5, lock, 0., 0.);
                desk.send(deck, 4, rate, 0., 0.);
                desk.send(deck, 2, 8., 0., 0.);
            }
            desk.send(0, 25, START, START + LENGTH, 0.);
            for deck in 0..2 {
                desk.send(deck, 0, 0., 0., 0.);
            }
            desk.run(3.);
            let out = desk.run(6.);
            held(&mut desk, "with tempo");
            let there = folded(8. + 9. * rate);
            assert!((desk.at(0) - there).abs() < 0.02, "{rate} {lock} {} {there}", desk.at(0));
            let error = lag(&out[0], &out[1]);
            assert!(error.abs() <= 1, "{rate} {lock} {error}");
            let peak = out[0].iter().fold(0f32, |a, x| a.max(x.abs()));
            assert!(peak < 1.2, "{peak}");
        }
    }

    #[test]
    fn a_small_correction_over_the_start_still_catches() {
        let mut desk = Desk::new(hiss);
        for deck in 0..2 {
            desk.send(deck, 25, START, START + LENGTH, 0.);
            desk.send(deck, 2, START - 0.01 - deck as f64 * 0.02, 0., 0.);
            desk.send(deck, 0, 0., 0., 0.);
        }
        unsafe { nu_rack_send(desk.rack, 1, 7, 0, 1., 0.03, 2., null_mut()) };
        desk.run(3.);
        assert!(desk.looping(0).is_some() && desk.looping(1).is_some());
    }

    #[test]
    fn a_double_takes_the_state_along() {
        let mut desk = Desk::new(hiss);
        desk.play(9.);
        desk.run(0.5);
        desk.send(1, 25, START, START + LENGTH, 0.);
        desk.send(1, 8, 0., 0., 0.);
        desk.send(1, 0, 0., 0., 0.);
        let out = desk.run(4.);
        assert!(out[0][2 * TAIL..] == out[1][2 * TAIL..], "the same signal");
        assert!(desk.looping(1).is_some());
        desk.send(1, 6, 0., 0., 0.);
        desk.run(2.);
        assert!(desk.looping(0).is_some() && desk.looping(1).is_none());
    }

    #[test]
    fn random_orders_never_break_the_sound() {
        let mut desk = Desk::new(hiss);
        for deck in 0..2 {
            desk.send(deck, 0, 0., 0., 0.);
        }
        let mut seed = 5u64;
        let mut pick = |count: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) % count
        };
        for _ in 0..4000 {
            let (deck, at) = (pick(2) as u32, pick(4200) as f64 / 100. - 1.);
            let end = at + [0.01, 0.17, 0.5, 2.7, 40.][pick(5) as usize];
            match pick(24) {
                0 => desk.send(deck, 0, 0., 0., 0.),
                1 => desk.send(deck, 1, 0., 0., 0.),
                2 => desk.send(deck, 2, at, 0., 0.),
                3 => desk.send(deck, 4, 0.8 + pick(400) as f64 / 1000., 0., 0.),
                4 => desk.send(deck, 6, at, end, 0.),
                5 => desk.send(deck, 6, 0., 0., 0.),
                6..=8 => desk.send(deck, 25, at, end, 0.),
                9 => desk.send(deck, 25, 0., 0., 0.),
                10 | 11 => {
                    desk.send(deck, 26, at, end, 0.);
                    desk.send(deck, 14, at, 0.5, 0.06);
                }
                12 => desk.send(deck, 14, at, 0.5, 0.06),
                13 => unsafe { _ = nu_rack_send(desk.rack, deck, 8, 1 - deck, 0., 0., 0., null_mut()) },
                14 => unsafe { _ = nu_rack_send(desk.rack, deck, 7, 1 - deck, 1., 0.1, 2., null_mut()) },
                15 => desk.send(deck, 15, pick(300) as f64 / 1000. - 0.15, 0., 0.),
                16 => desk.send(deck, 5, pick(2) as f64, 0., 0.),
                _ => {}
            }
            desk.block = [64, 128, 441, 512][pick(4) as usize];
            let count = desk.block as f64 / RATE;
            assert!(desk.run(count).iter().flatten().all(|x| x.abs() < 4.));
        }
    }
}
