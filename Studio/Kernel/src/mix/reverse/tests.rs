use super::*;

const RATE: f64 = 44100.;
const LONG: f64 = 40.;
const START: u64 = 1 << 40;
const FORWARD: u32 = 37;
const BEAT: f64 = 0.5;

struct Booth {
    rack: *mut Rack,
    reels: Vec<*mut Reel>,
    rate: f64,
    block: usize,
    done: usize,
}

impl Booth {
    fn new(rate: f64) -> Self {
        let rack = nu_rack_new();
        unsafe { nu_rack_open(rack, rate) };
        Booth { rack, reels: vec![], rate, block: 512, done: 0 }
    }

    fn with(wave: impl Fn(f64) -> f32) -> Self {
        let mut booth = Booth::new(RATE);
        booth.load(0, &wave);
        booth
    }

    fn load(&mut self, deck: u32, wave: impl Fn(f64) -> f32) {
        self.fill(deck, RATE, (0..(RATE * LONG) as usize).map(|i| wave(i as f64 / RATE)).collect());
    }

    fn fill(&mut self, deck: u32, rate: f64, data: Vec<f32>) {
        let reel = nu_reel_new(data.len(), rate, true);
        for (chunk, part) in data.chunks(CHUNK).enumerate() {
            unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
        }
        self.reels.push(reel);
        unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
    }

    fn send(&self, deck: u32, code: u32, a: f64, b: f64, c: f64) {
        unsafe { nu_rack_send(self.rack, deck, code, 0, a, b, c, null_mut()) };
    }

    fn pair(&self, deck: u32, code: u32, other: u32, a: f64, b: f64, c: f64) {
        unsafe { nu_rack_send(self.rack, deck, code, other, a, b, c, null_mut()) };
    }

    fn turn(&self, deck: u32, code: u32) {
        self.send(deck, code, 0., 0., 0.);
    }

    fn meet(&self, deck: u32, code: u32) {
        self.send(deck, code, 0., BEAT, 0.06);
    }

    fn play(&self, deck: u32, at: f64) {
        self.send(deck, 2, at, 0., 0.);
        self.send(deck, 0, 0., 0., 0.);
    }

    fn host(&self) -> u64 {
        START + (self.done as f64 / self.rate / unsafe { (*self.rack).ticks }) as u64
    }

    fn run(&mut self, frames: usize) -> Vec<Vec<f32>> {
        let mut all = vec![vec![]; DECKS];
        let mut rest = frames;
        while rest > 0 {
            unsafe { nu_rack_commit(self.rack) };
            let (count, host) = (self.block.min(rest), self.host());
            for (deck, all) in all.iter_mut().enumerate() {
                let (mut left, mut right) = (vec![0f32; count], vec![0f32; count]);
                unsafe { nu_rack_render(self.rack, deck as u32, host, count as u32, left.as_mut_ptr(), right.as_mut_ptr()) };
                all.extend(left);
            }
            self.done += count;
            rest -= count;
        }
        all
    }

    fn one(&mut self, frames: usize) -> Vec<f32> {
        self.run(frames).swap_remove(0)
    }

    fn deck(&self, deck: usize) -> &Deck {
        unsafe { &(*(*self.rack).floor.get()).decks[deck] }
    }

    fn at(&self, deck: usize) -> f64 {
        self.deck(deck).head.at / self.deck(deck).source()
    }

    fn shown(&mut self, deck: u32) -> f64 {
        let mut at = 0.;
        unsafe { nu_rack_commit(self.rack) };
        unsafe { nu_rack_settle(self.rack, self.host()) };
        assert!(unsafe { nu_rack_head(self.rack, deck, self.host(), 0, &mut at) });
        at
    }

    fn looping(&self, deck: u32) -> bool {
        let (mut a, mut b) = (0., 0.);
        unsafe { active::nu_rack_looping(self.rack, deck, u64::MAX, 0, &mut a, &mut b) }
    }
}

impl Drop for Booth {
    fn drop(&mut self) {
        unsafe {
            drop(Box::from_raw(self.rack));
            self.reels.iter().for_each(|&reel| nu_reel_release(reel));
        }
    }
}

fn hiss(t: f64) -> f32 {
    let mut x = (t * RATE).round() as u64 ^ (9 << 40);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((x ^ (x >> 31)) >> 40) as f32 / (1 << 23) as f32 * 0.5 - 0.5
}

fn tone(t: f64) -> f32 {
    (2. * PI * 220. * t).sin() as f32 * 0.5
}

fn drums(t: f64) -> f32 {
    let at = t.rem_euclid(BEAT);
    let kick = (-at * 30.).exp() * (at * 60. * 2. * PI).sin();
    let hat = (-(t.rem_euclid(BEAT / 2.)) * 200.).exp() * hiss(t) as f64 * 0.4;
    let pad = 0.1 * (t * 440. * 2. * PI).sin() + 0.1 * (t * 554.37 * 2. * PI).sin();
    (0.5 * kick + hat + pad) as f32
}

fn jump(x: &[f32]) -> f32 {
    x.windows(2).map(|x| (x[1] - x[0]).abs()).fold(0., f32::max)
}

fn power(x: &[f32]) -> f64 {
    (x.iter().map(|&x| x as f64 * x as f64).sum::<f64>() / x.len() as f64).sqrt()
}

#[test]
fn every_turn_is_on_the_sample() {
    for (block, first, back) in [(512, 20_480, 30_720), (471, 14_130, 9_891), (64, 6400, 640), (512, 20_480, 1_024)] {
        let mut booth = Booth::with(hiss);
        booth.block = block;
        booth.play(0, 10.);
        booth.run(first);
        booth.turn(0, REVERSE);
        let from = 441_000 + first as i64;
        for (i, x) in booth.one(back).into_iter().enumerate().skip(TAIL) {
            assert_eq!(x, hiss((from - i as i64) as f64 / RATE), "back {block} {i}");
        }
        assert_eq!(booth.deck(0).head.at, (from - back as i64) as f64);
        booth.turn(0, FORWARD);
        for (i, x) in booth.one(back + 5120).into_iter().enumerate().skip(TAIL) {
            assert_eq!(x, hiss((from - back as i64 + i as i64) as f64 / RATE), "forward {block} {i}");
        }
        assert_eq!(booth.deck(0).head.at, (from + 5120) as f64);
    }
}

#[test]
fn backwards_sounds_like_the_mirrored_song() {
    for wave in [drums as fn(f64) -> f32, hiss] {
        for rate in [44100., 48000.] {
            for engine in [1., 2.] {
                for (tempo, lock, key) in [(1., 1., 0.), (1.06, 1., 0.), (0.9, 1., 0.), (1.06, 0., 0.), (0.93, 0., 0.), (1., 1., 3.), (1.04, 1., -2.)] {
                    let data: Vec<f32> = (0..(RATE * LONG) as usize).map(|i| wave(i as f64 / RATE)).collect();
                    let last = data.len() - 1;
                    let mut booth = Booth::new(rate);
                    booth.fill(0, RATE, data.clone());
                    booth.fill(1, RATE, data.into_iter().rev().collect());
                    let from = 20 * 44100 + 7;
                    for deck in 0..2 {
                        booth.send(deck, 16, engine, 0., 0.);
                        booth.send(deck, 5, lock, 0., 0.);
                        booth.send(deck, 13, key, 1., 0.);
                        booth.send(deck, 4, tempo, 0., 0.);
                    }
                    booth.turn(0, REVERSE);
                    booth.play(0, from as f64 / RATE);
                    booth.play(1, (last - from) as f64 / RATE);
                    let first = booth.run(60_000);
                    for deck in 0..2 {
                        booth.send(deck, 4, tempo * 1.03, 0., 0.);
                    }
                    let then = booth.run(60_000);
                    for out in [first, then] {
                        let apart: Vec<f32> = out[0].iter().zip(&out[1]).map(|(a, b)| a - b).collect();
                        let (rest, loud) = (power(&apart), power(&out[1]));
                        assert!(loud > 0.05 && rest < loud * 2e-3, "{rate} engine {engine}, {tempo} {lock} {key}: {rest} of {loud}");
                    }
                    let sum = booth.deck(0).head.at + booth.deck(1).head.at;
                    assert!((sum - last as f64).abs() < 1e-5, "{sum}");
                }
            }
        }
    }
}

#[test]
fn a_loop_goes_round_backwards() {
    let (a, b) = (441_000i64, 463_050i64);
    for block in [512, 471, 64] {
        for from in [450_000i64, 470_000] {
            let mut booth = Booth::with(hiss);
            booth.block = block;
            booth.turn(0, REVERSE);
            booth.send(0, 2, from as f64 / RATE, 0., 0.);
            booth.send(0, 6, a as f64 / RATE, b as f64 / RATE, 0.);
            booth.send(0, 0, 0., 0., 0.);
            for (i, x) in booth.one(80_000).into_iter().enumerate().skip(TAIL) {
                let at = from - i as i64;
                let at = if at >= a { at } else { a + (at - a).rem_euclid(b - a) };
                assert_eq!(x, hiss(at as f64 / RATE), "{block} {from} {i}");
            }
            assert!((a..b).contains(&(booth.deck(0).head.at as i64)) && booth.looping(0));
            booth.turn(0, FORWARD);
            let from = booth.deck(0).head.at as i64;
            for (i, x) in booth.one(50_000).into_iter().enumerate().skip(TAIL) {
                assert_eq!(x, hiss((a + (from + i as i64 - a) % (b - a)) as f64 / RATE), "{block} forward {i}");
            }
            booth.turn(0, REVERSE);
            booth.send(0, 6, 0., 0., 0.);
            let from = booth.deck(0).head.at as i64;
            for (i, x) in booth.one(50_000).into_iter().enumerate().skip(TAIL) {
                assert_eq!(x, hiss((from - i as i64) as f64 / RATE), "{block} out {i}");
            }
            assert!(!booth.looping(0));
        }
    }
}

#[test]
fn a_loop_that_lies_ahead_is_left_alone() {
    let mut booth = Booth::with(hiss);
    booth.play(0, 9.);
    booth.send(0, 25, 10., 11., 0.);
    booth.run(22_050);
    booth.turn(0, REVERSE);
    for (i, x) in booth.one(22_050).into_iter().enumerate().skip(TAIL) {
        assert_eq!(x, hiss((418_950 - i as i64) as f64 / RATE), "{i}");
    }
    assert!(!booth.looping(0));
    booth.turn(0, FORWARD);
    booth.run(110_250);
    assert!(booth.looping(0) && (booth.at(0) - 10.5).abs() < 1e-9, "{}", booth.at(0));
    booth.turn(0, REVERSE);
    booth.run(44_100);
    assert!(booth.looping(0) && (booth.at(0) - 10.5).abs() < 1e-9, "{}", booth.at(0));
}

#[test]
fn a_new_loop_size_keeps_its_place_backwards() {
    let mut booth = Booth::with(hiss);
    booth.turn(0, REVERSE);
    booth.send(0, 2, 13.5, 0., 0.);
    booth.send(0, 6, 10., 14., 0.);
    booth.send(0, 0, 0., 0., 0.);
    booth.run(1024);
    booth.send(0, 6, 10., 12., 0.);
    booth.run(512);
    assert!((booth.at(0) - 11.5 + 1536. / RATE).abs() < 1e-9, "{}", booth.at(0));
    booth.run(88_200);
    assert!((booth.at(0) - 11.5 + 1536. / RATE).abs() < 1e-9, "{}", booth.at(0));
}

#[test]
fn before_the_first_sample_there_is_silence() {
    for (engine, tempo) in [(1., 1.), (1., 1.06), (2., 1.06), (3., 1.06)] {
        for censor in [false, true] {
            let mut booth = Booth::with(hiss);
            booth.send(0, 16, engine, 0., 0.);
            booth.send(0, 4, tempo, 0., 0.);
            booth.play(0, 0.1);
            booth.run(4410);
            booth.turn(0, if censor { CENSOR } else { REVERSE });
            let out = booth.one(44_100);
            assert!(out.iter().all(|x| x.is_finite() && x.abs() < 1.5));
            assert!(out[20_000..].iter().all(|x| x.abs() < 1e-4), "{engine} {tempo}");
            assert!(booth.at(0) < 0.);
            booth.turn(0, FORWARD);
            booth.run(4410);
            let song = 0.1 + 52_920. * tempo / RATE;
            assert_eq!((booth.at(0) - song).abs() < 1e-6, censor, "{} {song}", booth.at(0));
            assert!(power(&booth.one(88_200)[44_100..]) > 0.1);
        }
    }
}

#[test]
fn letting_go_is_where_the_song_would_have_been() {
    for own in [false, true] {
        for code in [CENSOR, REVERSE] {
            for block in [512, 441] {
                let mut booth = Booth::with(hiss);
                booth.block = block;
                booth.send(0, 27, own as u8 as f64, 0., 0.);
                booth.play(0, 10.);
                booth.run(22_050);
                booth.turn(0, code);
                for (i, x) in booth.one(22_050).into_iter().enumerate().skip(TAIL) {
                    assert_eq!(x, hiss((463_050 - i as i64) as f64 / RATE), "{own} {code} {i}");
                }
                assert_eq!(booth.deck(0).slip.away, own || code == CENSOR);
                booth.turn(0, FORWARD);
                let from = if own || code == CENSOR { 485_100 } else { 441_000 };
                for (i, x) in booth.one(22_050).into_iter().enumerate().skip(TAIL) {
                    assert_eq!(x, hiss((from + i as i64) as f64 / RATE), "{own} {code} {i}");
                }
                assert_eq!((booth.deck(0).slip.on, booth.deck(0).slip.away), (own, false));
            }
        }
    }
}

#[test]
fn a_held_reverse_in_a_loop_comes_back_into_the_loop() {
    let mut booth = Booth::with(hiss);
    booth.play(0, 10.);
    booth.send(0, 6, 10., 10.5, 0.);
    booth.run(30_000);
    booth.turn(0, CENSOR);
    booth.run(50_000);
    booth.turn(0, FORWARD);
    for (i, x) in booth.one(60_000).into_iter().enumerate().skip(TAIL) {
        assert_eq!(x, hiss((441_000 + (80_000 + i) % 22_050) as f64 / RATE), "{i}");
    }
    assert!(!booth.deck(0).slip.on && booth.looping(0));
}

#[test]
fn a_loop_or_a_held_cue_under_slip_goes_on_where_it_would_be() {
    for code in [CENSOR, REVERSE] {
        for case in 0..6 {
            let mut booth = Booth::new(RATE);
            for deck in 0..2 {
                booth.load(deck, hiss);
                booth.send(deck, 27, 1., 0., 0.);
                booth.play(deck, if case == 4 { LONG - 3. } else { 10. });
            }
            booth.run(512);
            for deck in 0..2 {
                match case {
                    0 => booth.send(deck, 6, 10., 12., 0.),
                    1 => {
                        booth.send(deck, 28, 1., 0., 0.);
                        booth.send(deck, 2, 30., 0., 0.);
                    }
                    4 => booth.send(deck, 6, LONG - 3., LONG - 1., 0.),
                    _ => {}
                }
            }
            booth.run(150_000);
            booth.turn(0, code);
            booth.run(31_000);
            for deck in 0..2 {
                match case {
                    2 => booth.send(deck, 6, 11., 12.5, 0.),
                    3 => {
                        booth.send(deck, 28, 1., 0., 0.);
                        booth.send(deck, 2, 30., 0., 0.);
                    }
                    5 => booth.send(deck, 14, 20., BEAT, 1.),
                    _ => {}
                }
            }
            booth.run(77_777);
            assert!(booth.deck(0).rev.back && booth.at(0) != booth.at(1), "{code} {case}");
            booth.turn(0, FORWARD);
            booth.run(512);
            let (own, other) = (booth.at(0), booth.at(1));
            if case == 5 {
                assert!(wrap(own - other, BEAT).abs() < 1e-9 && (own - other).abs() < 0.6, "{code}: {own} {other}");
                continue;
            }
            assert!((own - other).abs() < 1e-9 && booth.deck(0).slip.at == booth.deck(1).slip.at, "{code} {case}: {own} {other}");
            let out = booth.run(100_000);
            assert!(out[0] == out[1] && out[0].iter().any(|x| *x != 0.), "{code} {case}");
        }
    }
}

#[test]
fn slip_switched_off_in_a_held_reverse_keeps_the_loop() {
    for early in [true, false] {
        let mut booth = Booth::new(RATE);
        for deck in 0..2 {
            booth.load(deck, hiss);
            booth.send(deck, 27, 1., 0., 0.);
            booth.play(deck, 10.);
            booth.send(deck, 6, 10., 12., 0.);
        }
        booth.run(150_000);
        booth.turn(0, CENSOR);
        booth.run(20_000);
        let off = |booth: &Booth| for deck in 0..2 { booth.send(deck, 27, 0., 0., 0.) };
        if early { off(&booth) }
        booth.run(20_000);
        booth.turn(0, FORWARD);
        if !early { off(&booth) }
        booth.run(20_000);
        assert!((booth.at(0) - booth.at(1)).abs() < 1e-9 && !booth.deck(0).slip.on && booth.looping(0), "{early}");
    }
}

#[test]
fn a_twin_that_never_turned_is_at_the_same_place() {
    for engine in [1., 2.] {
        for lock in [0., 1.] {
            let mut booth = Booth::new(48000.);
            for deck in 0..3 {
                booth.load(deck, drums);
                booth.send(deck, 16, engine, 0., 0.);
                booth.send(deck, 5, lock, 0., 0.);
                booth.play(deck, 10.);
            }
            booth.run(20_000);
            booth.turn(0, CENSOR);
            for tempo in [1.04, 0.95, 1., 1.08] {
                for deck in 0..3 {
                    booth.send(deck, 4, tempo, 0., 0.);
                }
                booth.run(15_000);
            }
            assert!(booth.at(0) < booth.at(1) - 1.);
            booth.turn(0, FORWARD);
            booth.send(2, 2, 15., 0., 0.);
            booth.send(2, 2, booth.at(1), 0., 0.);
            booth.run(30_000);
            assert!((booth.deck(0).head.at - booth.deck(1).head.at).abs() < 1e-5, "{engine} {lock}");
            let out = booth.run(60_000);
            let score = |deck: usize, shift: i64| -> f64 { (400..59_600i64).map(|i| out[deck][i as usize] as f64 * out[1][(i + shift) as usize] as f64).sum() };
            let [best, sought] = [0, 2].map(|deck| (-300..=300).max_by(|&x, &y| score(deck, x).total_cmp(&score(deck, y))).unwrap());
            println!("engine {engine}, lock {lock}: {best} samples off after a turn and back, {sought} after a jump to the same place");
            assert!(best.abs() <= 1 || lock == 1. && best.abs() <= sought.abs().max(8), "{engine} {lock} {best} {sought}");
        }
    }
}

#[test]
fn on_the_beat_it_stays_on_the_beat() {
    for (offset, waits) in [(0.21, true), (0.03, false), (0.45, true)] {
        for tempo in [1., 1.04] {
            let mut booth = Booth::new(RATE);
            for deck in 0..2 {
                booth.load(deck, drums);
                booth.send(deck, 4, tempo, 0., 0.);
                booth.play(deck, 10. + offset);
            }
            booth.run(512);
            booth.meet(0, REVERSE);
            booth.run(512);
            assert_eq!(booth.deck(0).rev.back, !waits, "{offset}");
            booth.run(80_000);
            let (own, other) = (booth.at(0), booth.at(1));
            let apart = wrap(-own - other, BEAT);
            assert!(apart.abs() < 1e-9 && booth.deck(0).rev.back, "{offset} {tempo}: {apart}");
            booth.meet(0, FORWARD);
            booth.run(40_000);
            let apart = wrap(booth.at(0) - booth.at(1), BEAT);
            assert!(apart.abs() < 1e-9 && !booth.deck(0).rev.back, "{offset} {tempo}: {apart}");
        }
    }
}

#[test]
fn a_waiting_turn_can_be_called_off() {
    let mut booth = Booth::with(hiss);
    booth.play(0, 10.);
    booth.run(4096);
    booth.meet(0, CENSOR);
    booth.run(512);
    booth.turn(0, FORWARD);
    for (i, x) in booth.one(44_100).into_iter().enumerate() {
        assert_eq!(x, hiss(10. + (4608 + i) as f64 / RATE), "{i}");
    }
    assert!(!booth.deck(0).slip.on);
    booth.meet(0, REVERSE);
    booth.run(512);
    booth.send(0, 1, 0., 0., 0.);
    booth.run(512);
    assert!(booth.deck(0).rev.back && !booth.deck(0).playing);
}

#[test]
fn a_hot_cue_is_played_backwards_on_the_beat() {
    for (step, rest) in [(0., 0), (BEAT, 0)] {
        let mut booth = Booth::new(RATE);
        for deck in 0..2 {
            booth.load(deck, hiss);
            booth.play(deck, 20.);
        }
        booth.meet(0, REVERSE);
        booth.run(10_000 + rest);
        if step > 0. { booth.send(0, 14, 5., step, 0.06) } else { booth.send(0, 2, 5., 0., 0.) }
        let from = booth.done;
        booth.run(44_100);
        assert!(booth.at(0) < 5.);
        if step > 0. {
            let there = 5. - (booth.done as f64 / RATE - (from as f64 / RATE / BEAT).ceil() * BEAT);
            assert!((booth.at(0) - there).abs() < 1e-9, "{} {there}", booth.at(0));
        }
    }
}

#[test]
fn a_cue_under_a_held_reverse_moves_the_song() {
    for early in [true, false] {
        let mut booth = Booth::new(RATE);
        for deck in 0..2 {
            booth.load(deck, hiss);
            booth.play(deck, 20.);
        }
        booth.run(9_000);
        booth.meet(0, CENSOR);
        booth.run(30_000);
        booth.send(0, 14, 5., BEAT, if early { 0. } else { 1. });
        booth.run(33_000);
        let held = booth.at(0);
        booth.turn(0, FORWARD);
        booth.run(3_000);
        let (own, other) = (booth.at(0), booth.at(1));
        assert!(held < 5.2 && own > 5. && own < 7., "{early} {held} {own}");
        assert!(wrap(own - other, BEAT).abs() < 1e-9, "{early} {own} {other}");
    }
    let mut booth = Booth::with(hiss);
    booth.play(0, 20.);
    booth.run(4410);
    booth.turn(0, CENSOR);
    booth.run(4410);
    booth.send(0, 3, 4., 0., 0.);
    booth.run(4410);
    booth.turn(0, FORWARD);
    booth.run(4410);
    assert!((booth.at(0) - 24.4).abs() < 1e-9, "{}", booth.at(0));
}

#[test]
fn no_turn_clicks() {
    for engine in [1., 2.] {
        for (tempo, lock) in [(1., 1.), (1.06, 1.), (1.06, 0.)] {
            for own in [0., 1.] {
                for code in [REVERSE, CENSOR] {
                    let mut booth = Booth::with(tone);
                    booth.send(0, 16, engine, 0., 0.);
                    booth.send(0, 5, lock, 0., 0.);
                    booth.send(0, 4, tempo, 0., 0.);
                    booth.send(0, 27, own, 0., 0.);
                    booth.play(0, 10.);
                    let usual = jump(&booth.one(30_000)[TAIL..]);
                    let mut out = vec![];
                    for (code, frames) in [(code, 7_133), (FORWARD, 9_871), (code, 3_000), (FORWARD, 5_000), (code, 100), (FORWARD, 5_000)] {
                        booth.turn(0, code);
                        out.extend(booth.one(frames));
                    }
                    assert!(jump(&out) < usual * 2.2, "{engine} {tempo} {lock} {own} {code}: {} {usual}", jump(&out));
                    let loud = out.iter().fold(0f32, |a, x| a.max(x.abs()));
                    let most = if own == 1. || code == CENSOR { 0.5 * (2. - ATTACK as f32 / TAIL as f32) + 0.01 } else { 0.75 };
                    assert!(loud < most, "{engine} {tempo} {lock} {own} {code}: {loud} {most}");
                }
            }
        }
    }
}

#[test]
fn a_turned_leader_pulls_no_one() {
    for (code, moves) in [(REVERSE, false), (CENSOR, true)] {
        let mut booth = Booth::new(RATE);
        for deck in 0..2 {
            booth.load(deck, drums);
            booth.play(deck, 10. + deck as f64 * 0.07);
        }
        booth.run(20_000);
        booth.turn(0, code);
        booth.run(20_000);
        let before = booth.at(1);
        booth.pair(1, 7, 0, 1., 0., BEAT);
        booth.run(5_120);
        let by = booth.at(1) - before - 5_120. / RATE;
        assert!((by + if moves { 0.07 } else { 0. }).abs() < 1e-6, "{code} {by}");
        let before = booth.at(0);
        booth.pair(0, 7, 1, 1., 0.1, BEAT);
        booth.run(5_120);
        assert!((booth.at(0) - before + 5_120. / RATE).abs() < 1e-9, "the turned deck does not jump");
        booth.turn(0, FORWARD);
        booth.run(5_120);
        if moves {
            assert!(wrap(booth.at(0) - booth.at(1) - 0.1, BEAT).abs() < 1e-6);
        }
    }
}

#[test]
fn a_nudge_pushes_the_record() {
    for (code, by) in [(REVERSE, 0.03), (REVERSE, -0.03)] {
        let mut booth = Booth::with(hiss);
        booth.play(0, 10.);
        booth.turn(0, code);
        booth.run(10_000);
        booth.send(0, 15, by, 0., 0.);
        booth.run(100_000);
        assert!((booth.at(0) - 10. + 110_000. / RATE - by).abs() < 2e-4, "{}", booth.at(0));
        booth.send(0, 15, 0.4, 0., 0.);
        booth.run(5_120);
        assert!((booth.at(0) - 10. + 115_120. / RATE - by - 0.4).abs() < 2e-4, "{}", booth.at(0));
    }
    let mut booth = Booth::with(hiss);
    booth.play(0, 10.);
    booth.turn(0, CENSOR);
    booth.run(10_000);
    booth.send(0, 15, 0.03, 0., 0.);
    booth.run(100_000);
    booth.turn(0, FORWARD);
    booth.run(512);
    assert!((booth.at(0) - 10.03 - 110_512. / RATE).abs() < 2e-4, "{}", booth.at(0));
}

#[test]
fn a_scratch_goes_on_backwards() {
    for (code, own) in [(REVERSE, 0.), (REVERSE, 1.), (CENSOR, 0.)] {
        for thrown in [false, true] {
            let mut booth = Booth::with(hiss);
            booth.send(0, 27, own, 0., 0.);
            booth.play(0, 20.);
            booth.run(10_240);
            booth.turn(0, code);
            booth.run(10_240);
            booth.send(0, 32, booth.host() as f64, 0., 0.);
            booth.run(5_120);
            for _ in 0..20 {
                booth.send(0, 33, 0.01, booth.host() as f64, 0.);
                booth.run(512);
            }
            assert!(booth.deck(0).hand.on && booth.at(0) > 20.02 - 0.05);
            booth.send(0, 34, if thrown { -3. } else { 0. }, if thrown { 0.1 } else { 0. }, booth.host() as f64);
            booth.run(44_032);
            assert!(!booth.deck(0).hand.on && booth.deck(0).playing);
            let before = booth.at(0);
            booth.run(5_120);
            assert!((booth.at(0) - before + 5_120. / RATE).abs() < 1e-9, "{code} {own} {thrown}");
            booth.turn(0, FORWARD);
            booth.run(5_120);
            let song = 20. + booth.done as f64 / RATE;
            assert_eq!((booth.at(0) - song).abs() < 1e-9, code == CENSOR || own == 1., "{} {song}", booth.at(0));
        }
    }
}

#[test]
fn a_scratch_back_to_the_start_lets_go() {
    let mut booth = Booth::with(hiss);
    booth.play(0, 0.4);
    booth.turn(0, REVERSE);
    booth.run(512);
    booth.send(0, 32, booth.host() as f64, 0., 0.);
    for _ in 0..30 {
        booth.send(0, 33, -0.03, booth.host() as f64, 0.);
        booth.run(512);
    }
    booth.send(0, 34, -2., 0.2, booth.host() as f64);
    booth.run(44_032);
    assert!(!booth.deck(0).hand.on && booth.deck(0).playing && booth.at(0) <= 0.);
}

#[test]
fn a_double_goes_the_same_way() {
    for (tempo, lock) in [(1., 1.), (1.06, 1.), (1.06, 0.)] {
        for code in [REVERSE, CENSOR] {
            let mut booth = Booth::new(RATE);
            for deck in 0..2 {
                booth.load(deck, hiss);
                booth.send(deck, 4, tempo, 0., 0.);
                booth.send(deck, 5, lock, 0., 0.);
            }
            booth.play(0, 10.);
            booth.run(20_480);
            booth.turn(0, code);
            booth.run(20_480);
            booth.pair(1, 8, 0, 0., 0., 0.);
            booth.send(1, 0, 0., 0., 0.);
            let out = booth.run(20_480);
            if code == REVERSE {
                assert!(booth.deck(1).rev.back && out[0][TAIL..] == out[1][TAIL..], "{tempo} {lock}");
            } else {
                let song = 10. + 61_440. * tempo / RATE;
                assert!(!booth.deck(1).rev.back && (booth.at(1) - song).abs() < 1e-6, "{} {song}", booth.at(1));
                booth.turn(0, FORWARD);
                booth.run(512);
                assert!((booth.at(0) - booth.at(1)).abs() < 1e-6);
            }
        }
    }
}

#[test]
fn slip_can_change_hands_under_a_held_reverse() {
    let song = |booth: &Booth| (booth.at(0) - 20. - booth.done as f64 / RATE).abs() < 1e-9;
    let mut booth = Booth::with(hiss);
    booth.play(0, 20.);
    booth.turn(0, CENSOR);
    booth.run(5_120);
    booth.send(0, 27, 1., 0., 0.);
    booth.run(5_120);
    booth.turn(0, FORWARD);
    booth.run(512);
    assert!(song(&booth) && booth.deck(0).slip.on);
    booth.turn(0, CENSOR);
    booth.run(5_120);
    booth.send(0, 27, 0., 0., 0.);
    booth.run(5_120);
    booth.turn(0, FORWARD);
    booth.run(512);
    assert!(song(&booth) && !booth.deck(0).slip.on);
    booth.turn(0, CENSOR);
    booth.run(5_120);
    booth.turn(0, REVERSE);
    booth.run(5_120);
    assert!(booth.deck(0).rev.back && !booth.deck(0).slip.on);
    booth.turn(0, FORWARD);
    booth.run(512);
    assert!((booth.at(0) - 20. - (21_504. - 10_240. - 9_728.) / RATE).abs() < 0.5, "{}", booth.at(0));
}

#[test]
fn a_new_song_starts_forwards() {
    let mut booth = Booth::with(hiss);
    booth.play(0, 10.);
    booth.turn(0, REVERSE);
    booth.run(5_120);
    booth.send(0, 1, 0., 0., 0.);
    booth.load(0, hiss);
    booth.play(0, 5.);
    booth.run(5_120);
    assert!((booth.at(0) - 5. - 5_120. / RATE).abs() < 1e-9 && !booth.deck(0).rev.back);
}

#[test]
fn paused_it_waits_for_play() {
    let mut booth = Booth::with(hiss);
    booth.send(0, 2, 10., 0., 0.);
    booth.meet(0, REVERSE);
    assert!(booth.one(5_120).iter().all(|x| *x == 0.));
    assert_eq!(booth.shown(0), 10.);
    booth.send(0, 0, 0., 0., 0.);
    booth.run(5_120);
    assert!((booth.at(0) - 10. + 5_120. / RATE).abs() < 1e-9);
    booth.send(0, 1, 0., 0., 0.);
    booth.turn(0, FORWARD);
    booth.run(512);
    booth.send(0, 0, 0., 0., 0.);
    booth.run(5_120);
    assert!((booth.at(0) - 10.).abs() < 1e-9);
}

#[test]
fn a_part_that_is_not_there_yet_is_waited_for() {
    let mut booth = Booth::new(RATE);
    let reel = nu_reel_new(CHUNK * 6, RATE, true);
    let part = |chunk: usize| -> Vec<f32> { (0..CHUNK).map(|i| hiss((chunk * CHUNK + i) as f64 / RATE)).collect() };
    let put = |chunk: usize| unsafe { nu_reel_fill(reel, chunk, part(chunk).as_ptr(), part(chunk).as_ptr(), CHUNK) };
    (3..6).for_each(put);
    booth.reels.push(reel);
    unsafe { nu_rack_send(booth.rack, 0, 11, 0, 0., 0., 0., reel) };
    booth.play(0, (3 * CHUNK + 4096) as f64 / RATE);
    booth.turn(0, REVERSE);
    let out = booth.one(8192);
    assert!(out[1024..2048].iter().any(|x| *x != 0.) && out[4608..].iter().all(|x| *x == 0.));
    assert!(booth.deck(0).waiting);
    put(2);
    for (i, x) in booth.one(8192).into_iter().enumerate().skip(TAIL) {
        assert_eq!(x, hiss((3 * CHUNK + 4096 - 8192 - i) as f64 / RATE), "{i}");
    }
}

#[test]
fn the_shown_place_follows() {
    let mut booth = Booth::with(hiss);
    booth.play(0, 10.);
    booth.turn(0, REVERSE);
    booth.run(5_120);
    let mut at = 0.;
    let later = booth.host() + (0.005 / unsafe { (*booth.rack).ticks }) as u64;
    assert!(unsafe { nu_rack_head(booth.rack, 0, later, 0, &mut at) });
    assert!((at - 10. + (5_120. / RATE + 0.005)).abs() < 1e-6, "{at}");
    booth.send(0, 6, 8., 9., 0.);
    booth.run(512);
    let later = booth.host();
    assert!(unsafe { nu_rack_head(booth.rack, 0, later, 0, &mut at) });
    assert!((at - 10. + 5_632. / RATE).abs() < 1e-6, "a loop further back is not entered early: {at}");
}

#[test]
fn an_effect_keeps_the_beat_backwards() {
    let mut booth = Booth::with(drums);
    booth.play(0, 10.);
    booth.meet(0, REVERSE);
    booth.run(20_480);
    let deck = booth.deck(0);
    let end = deck.heading() * deck.goes() / RATE / BEAT;
    assert!((end.rem_euclid(1.) - (20_480. / RATE / BEAT).rem_euclid(1.)).abs() < 1e-9);
}

#[test]
fn random_orders_never_break_the_sound() {
    let mut seed = std::env::var("NU_SEED").map_or(11u64, |seed| seed.parse().unwrap());
    let rounds = std::env::var("NU_ROUNDS").map_or(12, |n| n.parse().unwrap());
    let mut pick = move |count: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) % count
    };
    for round in 0..rounds {
        let mut booth = Booth::new([44100., 48000.][round % 2]);
        for deck in 0..2 {
            booth.load(deck, hiss);
            booth.send(deck, 2, 10., 0., 0.);
            booth.send(deck, 0, 0., 0., 0.);
        }
        for step in 0..700 {
            let (deck, at) = (pick(2) as u32, pick(4200) as f64 / 100. - 1.);
            let end = at + [0.01, 0.17, 0.5, 2.7, 40.][pick(5) as usize];
            match pick(34) {
                0 | 1 => booth.send(deck, 0, 0., 0., 0.),
                2 => booth.send(deck, 1, 0., 0., 0.),
                3 => booth.send(deck, 2, at, 0., 0.),
                4 => booth.send(deck, 3, at / 10. - 2., 0., 0.),
                5 => booth.send(deck, 4, 0.8 + pick(400) as f64 / 1000., 0., 0.),
                6 => booth.send(deck, 4, 1., 0., 0.),
                7 => booth.send(deck, 6, at, end, 0.),
                8 => booth.send(deck, 6, 0., 0., 0.),
                9 => booth.send(deck, 25, at, end, 0.),
                10 => {
                    booth.send(deck, 26, at, end, 0.);
                    booth.send(deck, 14, at, BEAT, 0.06);
                }
                11 => booth.send(deck, 14, at, BEAT, 0.06),
                12 => booth.pair(deck, 8, 1 - deck, 0., 0., 0.),
                13 => booth.pair(deck, 7, 1 - deck, 1., 0.1, 2.),
                14 => booth.send(deck, 15, pick(300) as f64 / 1000. - 0.15, 0., 0.),
                15 => booth.send(deck, 5, pick(2) as f64, 0., 0.),
                16 => booth.send(deck, 13, pick(25) as f64 - 12., 1., 0.),
                17 => booth.send(0, 16, 1. + pick(3) as f64, 0., 0.),
                18 => booth.send(deck, 27, pick(2) as f64, 0., 0.),
                19 => booth.send(deck, 28, (1 << pick(3)) as f64, 0., 0.),
                20 | 21 => booth.send(deck, 29, (1 << pick(3)) as f64, 0., 0.),
                22 => booth.send(deck, 30, 0., 0., 0.),
                23 => booth.send(deck, 32, booth.host() as f64, 0., 0.),
                24 => booth.send(deck, 33, pick(100) as f64 / 1000. - 0.05, booth.host() as f64, 0.),
                25 => booth.send(deck, 34, pick(12) as f64 - 6., pick(3) as f64 * 0.05, booth.host() as f64),
                26 | 27 => booth.turn(deck, 35 + pick(3) as u32),
                28 => booth.send(deck, 35 + pick(3) as u32, 0.1, BEAT, pick(2) as f64),
                _ => booth.meet(deck, 35 + pick(3) as u32),
            }
            booth.block = [64, 128, 441, 512][pick(4) as usize];
            let count = booth.block * (1 + pick(3) as usize);
            assert!(booth.run(count).iter().flatten().all(|x| x.is_finite() && x.abs() < 6.), "{round} {step}");
            for deck in 0..2 {
                let deck = booth.deck(deck);
                assert!(deck.head.at.is_finite() && deck.slip.at.is_finite());
                assert!(!deck.slip.lent || deck.slip.on, "{round} {step}");
                assert!(deck.rev.back || !deck.slip.lent || deck.slip.away, "a lent slip ends with the turn");
            }
        }
        for deck in 0..2 {
            booth.send(deck, 34, 0., 0., booth.host() as f64);
            booth.send(deck, 29, 7., 0., 0.);
            booth.turn(deck, FORWARD);
        }
        booth.run(44_100);
        for deck in 0..2 {
            let own = booth.deck(deck);
            assert!(!own.hand.on && !own.slip.lent && !own.rev.back && own.slip.marks == 0, "{round}");
            for order in [(1, 0.), (27, 0.), (37, 0.), (6, 0.), (25, 0.), (4, 1.), (2, 10.), (0, 0.)] {
                booth.send(deck as u32, order.0, order.1, 0., 0.);
            }
        }
        booth.run(44_100);
        for deck in 0..2 {
            let own = booth.deck(deck);
            assert!((booth.at(deck) - 10. - 44_100. / booth.rate).abs() < 0.05 && own.playing && !own.rev.back && !own.slip.on, "{round} {}", booth.at(deck));
        }
    }
}

#[test]
fn how_long_it_takes() {
    for engine in [1., 2.] {
        for tempo in [1., 1.06] {
            let [there, back] = [false, true].map(|turned| {
                let mut booth = Booth::with(drums);
                booth.send(0, 16, engine, 0., 0.);
                booth.send(0, 4, tempo, 0., 0.);
                if turned {
                    booth.turn(0, REVERSE);
                }
                booth.play(0, 20.);
                booth.run(44_100);
                let start = std::time::Instant::now();
                booth.run(441_000);
                start.elapsed().as_secs_f64() * 1e6 / (441_000. / 512.)
            });
            println!("engine {engine}, tempo {tempo}: {there:.1} µs a block forwards, {back:.1} µs backwards");
        }
    }
}
