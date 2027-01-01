use super::*;

const RATE: f64 = 44100.;
const LONG: f64 = 60.;
const START: u64 = 1 << 40;
const CUE: f64 = 1.;
const ROLL: f64 = 2.;
const PAUSE: f64 = 4.;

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

    fn load(&mut self, deck: u32, seconds: f64, wave: impl Fn(f64) -> f32) {
        let data: Vec<f32> = (0..(RATE * seconds) as usize).map(|i| wave(i as f64 / RATE)).collect();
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

    fn follow(&self, deck: u32, leader: u32, ratio: f64) {
        unsafe { nu_rack_send(self.rack, deck, 7, leader, ratio, 0., 0.5 * ratio, null_mut()) };
    }

    fn play(&self, deck: u32, at: f64) {
        self.send(deck, 27, 1., 0., 0.);
        self.send(deck, 2, at, 0., 0.);
        self.send(deck, 0, 0., 0., 0.);
    }

    fn host(&self) -> u64 {
        START + (self.done as f64 / self.rate / unsafe { (*self.rack).ticks }) as u64
    }

    fn hold(&self, deck: u32) {
        self.send(deck, 32, self.host() as f64, 0., 0.);
    }

    fn free(&self, deck: u32, speed: f64, slow: f64) {
        self.send(deck, 34, speed, slow, self.host() as f64);
    }

    fn step(&mut self, count: usize) -> Vec<Vec<f32>> {
        unsafe { nu_rack_commit(self.rack) };
        let host = self.host();
        let out = (0..DECKS as u32).map(|deck| {
            let (mut left, mut right) = (vec![0f32; count], vec![0f32; count]);
            unsafe { nu_rack_render(self.rack, deck, host, count as u32, left.as_mut_ptr(), right.as_mut_ptr()) };
            left
        }).collect();
        self.done += count;
        out
    }

    fn run(&mut self, frames: usize) -> Vec<Vec<f32>> {
        let mut all = vec![vec![]; DECKS];
        let mut left = frames;
        while left > 0 {
            let count = self.block.min(left);
            all.iter_mut().zip(self.step(count)).for_each(|(all, part)| all.extend(part));
            left -= count;
        }
        all
    }

    fn scratch(&mut self, deck: u32, frames: usize, speed: f64) -> Vec<Vec<f32>> {
        let mut all = vec![vec![]; DECKS];
        for _ in 0..frames / self.block {
            self.send(deck, 33, speed * self.block as f64 / self.rate, self.host() as f64, 0.);
            all.iter_mut().zip(self.step(self.block)).for_each(|(all, part)| all.extend(part));
        }
        all
    }

    fn deck(&self, deck: usize) -> &Deck {
        unsafe { &(*(*self.rack).floor.get()).decks[deck] }
    }

    fn at(&self, deck: usize) -> f64 {
        self.deck(deck).head.at / RATE
    }

    fn under(&self, deck: u32) -> Option<f64> {
        let mut at = 0.;
        let host = START + ((self.done as f64 - 1.) / self.rate / unsafe { (*self.rack).ticks }) as u64;
        unsafe { nu_rack_under(self.rack, deck, host, 0, &mut at) }.then_some(at)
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

fn jump(x: &[f32]) -> f32 {
    x.windows(2).map(|x| (x[1] - x[0]).abs()).fold(0., f32::max)
}

type Act = fn(&mut Booth) -> Vec<f32>;

fn scratch(booth: &mut Booth) -> Vec<f32> {
    booth.hold(0);
    let mut out = booth.run(2048).swap_remove(0);
    out.extend(booth.scratch(0, 30_720, -1.7).swap_remove(0));
    booth.free(0, 0., 0.);
    out
}

fn backspin(booth: &mut Booth) -> Vec<f32> {
    booth.hold(0);
    let mut out = booth.scratch(0, 10_240, -4.).swap_remove(0);
    booth.free(0, -6., 0.12);
    out.extend(booth.run(44_032).swap_remove(0));
    assert!(!booth.deck(0).hand.on);
    out
}

fn manual(booth: &mut Booth) -> Vec<f32> {
    let at = booth.at(0);
    booth.send(0, 6, at - 0.3, at, 0.);
    let out = booth.run(51_200).swap_remove(0);
    assert!(booth.at(0) < at);
    booth.send(0, 6, 0., 0., 0.);
    out
}

fn roll(booth: &mut Booth) -> Vec<f32> {
    let at = booth.at(0);
    booth.send(0, 6, at, at + 0.0625, 0.);
    let mut out = booth.run(20_480).swap_remove(0);
    booth.send(0, 6, at, at + 0.03125, 0.);
    out.extend(booth.run(20_480).swap_remove(0));
    booth.send(0, 6, at + 0.5, at + 0.75, 0.);
    out.extend(booth.run(20_480).swap_remove(0));
    booth.send(0, 6, 0., 0., 0.);
    out
}

fn saved(booth: &mut Booth) -> Vec<f32> {
    booth.send(0, 28, ROLL, 0., 0.);
    booth.send(0, 2, 40., 0., 0.);
    booth.send(0, 6, 40., 41., 0.);
    let out = booth.run(66_560).swap_remove(0);
    assert!((40. ..41.).contains(&booth.at(0)));
    booth.send(0, 6, 0., 0., 0.);
    out
}

fn active(booth: &mut Booth) -> Vec<f32> {
    let at = booth.at(0);
    booth.send(0, 25, at + 0.25, at + 0.75, 0.);
    let out = booth.run(70_656).swap_remove(0);
    assert!((at + 0.25..at + 0.75).contains(&booth.at(0)));
    booth.send(0, 6, 0., 0., 0.);
    out
}

fn cue(booth: &mut Booth) -> Vec<f32> {
    booth.send(0, 28, CUE, 0., 0.);
    booth.send(0, 2, 3., 0., 0.);
    let out = booth.run(40_960).swap_remove(0);
    booth.send(0, 29, CUE, 0., 0.);
    out
}

fn waiting(booth: &mut Booth) -> Vec<f32> {
    booth.send(0, 28, CUE, 0., 0.);
    booth.send(0, 26, 3., 3.5, 0.);
    booth.send(0, 14, 3., 0.5, 0.06);
    let out = booth.run(65_536).swap_remove(0);
    assert!((3. ..3.5).contains(&booth.at(0)), "{}", booth.at(0));
    booth.send(0, 29, CUE, 0., 0.);
    booth.send(0, 6, 0., 0., 0.);
    out
}

fn pause(booth: &mut Booth) -> Vec<f32> {
    booth.send(0, 28, PAUSE, 0., 0.);
    booth.send(0, 1, 0., 0., 0.);
    let out = booth.run(50_176).swap_remove(0);
    assert!(out[TAIL..].iter().all(|x| *x == 0.));
    booth.send(0, 0, 0., 0., 0.);
    booth.send(0, 29, PAUSE, 0., 0.);
    out
}

fn mixed(booth: &mut Booth) -> Vec<f32> {
    let at = booth.at(0);
    booth.send(0, 6, at, at + 0.25, 0.);
    let mut out = booth.run(20_480).swap_remove(0);
    booth.hold(0);
    out.extend(booth.scratch(0, 15_360, 2.3).swap_remove(0));
    booth.free(0, 0., 0.);
    out.extend(booth.run(10_240).swap_remove(0));
    assert!((at..at + 0.25).contains(&booth.at(0)));
    booth.send(0, 28, CUE, 0., 0.);
    booth.send(0, 6, 0., 0., 0.);
    booth.send(0, 2, 7., 0., 0.);
    out.extend(booth.run(10_240).swap_remove(0));
    booth.send(0, 29, CUE, 0., 0.);
    out
}

const ACTS: [(&str, Act); 10] = [
    ("scratch", scratch), ("backspin", backspin), ("manual loop", manual), ("roll", roll), ("saved loop", saved),
    ("active loop", active), ("hot cue", cue), ("waiting hot cue", waiting), ("pause", pause), ("mixed", mixed),
];

#[test]
fn every_return_is_on_the_sample() {
    for (name, act) in ACTS {
        for block in [512, 256] {
            let mut booth = Booth::new(RATE);
            booth.block = block;
            booth.load(0, LONG, hiss);
            booth.play(0, 10.);
            booth.run(20_480);
            assert_eq!(booth.under(0), None, "{name}");
            let from = booth.done;
            let out = act(&mut booth);
            assert_eq!(booth.done - from, out.len());
            assert!(out[2 * TAIL..].iter().enumerate().any(|(i, x)| *x != hiss(10. + (from + 2 * TAIL + i) as f64 / RATE)), "{name} is heard");
            assert!(booth.under(0).is_some() || name == "backspin", "{name}");
            let done = booth.done;
            let out = booth.run(30_720).swap_remove(0);
            for (i, x) in out.iter().enumerate().skip(TAIL) {
                assert_eq!(*x, hiss(10. + (done + i) as f64 / RATE), "{name} {block} {i}");
            }
            assert_eq!(booth.under(0), None, "{name}");
        }
    }
}

#[test]
fn a_scratch_in_a_loop_returns_into_the_loop() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.run(20_480);
    let (at, from) = (booth.at(0), booth.done);
    booth.send(0, 6, at, at + 0.25, 0.);
    booth.run(20_480);
    booth.hold(0);
    booth.scratch(0, 15_360, 2.3);
    booth.free(0, 0., 0.);
    booth.run(10_240);
    let gone = (booth.done - from) as f64 / RATE;
    assert!((booth.at(0) - at - gone % 0.25).abs() < 1e-6, "the loop is where it would have been");
}

#[test]
fn the_silent_song_is_where_it_says() {
    for (name, act) in ACTS {
        let mut booth = Booth::new(RATE);
        booth.load(0, LONG, hiss);
        booth.play(0, 10.);
        booth.run(20_480);
        act(&mut booth);
        if let Some(at) = booth.under(0) {
            assert!((at - 10. - booth.done as f64 / RATE).abs() < 2. / RATE, "{name}: {at}");
        }
    }
}

#[test]
fn no_return_clicks() {
    for (name, act) in ACTS {
        let mut booth = Booth::new(RATE);
        booth.load(0, LONG, tone);
        booth.play(0, 10.);
        let usual = jump(&booth.run(20_480)[0]);
        let last = *act(&mut booth).last().unwrap();
        let mut out = vec![last];
        out.extend(booth.run(4096).swap_remove(0));
        assert!(jump(&out) < usual * 2.2, "{name}: {} {usual}", jump(&out));
    }
}

#[test]
fn a_new_tempo_counts_for_the_silent_song() {
    for (name, act) in ACTS {
        for (lock, key) in [(0., 0.), (1., 0.), (1., 2.)] {
            let twins = [false, true].map(|slips| {
                let mut booth = Booth::new(RATE);
                booth.load(0, LONG, tone);
                booth.send(0, 5, lock, 0., 0.);
                booth.send(0, 13, key, 0., 0.);
                booth.send(0, 4, 1.03, 0., 0.);
                booth.play(0, 10.);
                booth.run(20_480);
                (booth, slips)
            });
            let [(mut plain, _), (mut booth, _)] = twins;
            let middle = |booth: &mut Booth| booth.send(0, 4, 0.94, 0., 0.);
            let from = booth.done;
            match name {
                "scratch" => {
                    booth.hold(0);
                    booth.scratch(0, 10_240, -1.);
                    middle(&mut booth);
                    booth.scratch(0, 10_240, 1.);
                    booth.free(0, 0., 0.);
                }
                "pause" => {
                    booth.send(0, 28, PAUSE, 0., 0.);
                    booth.send(0, 1, 0., 0., 0.);
                    booth.run(10_240);
                    middle(&mut booth);
                    booth.run(10_240);
                    booth.send(0, 0, 0., 0., 0.);
                    booth.send(0, 29, PAUSE, 0., 0.);
                }
                "hot cue" => {
                    booth.send(0, 28, CUE, 0., 0.);
                    booth.send(0, 2, 3., 0., 0.);
                    booth.run(10_240);
                    middle(&mut booth);
                    booth.run(10_240);
                    booth.send(0, 29, CUE, 0., 0.);
                }
                "roll" => {
                    let at = booth.at(0);
                    booth.send(0, 6, at, at + 0.125, 0.);
                    booth.run(10_240);
                    middle(&mut booth);
                    booth.run(10_240);
                    booth.send(0, 6, 0., 0., 0.);
                }
                _ => {
                    middle(&mut booth);
                    act(&mut booth);
                    middle(&mut plain);
                    plain.run(booth.done - from);
                    booth.run(10_240);
                    plain.run(10_240);
                    assert!((booth.at(0) - plain.at(0)).abs() < 1e-7, "{name} {lock} {key}: {}", booth.at(0) - plain.at(0));
                    continue;
                }
            }
            plain.run(10_240);
            middle(&mut plain);
            plain.run(10_240);
            booth.run(10_240);
            plain.run(10_240);
            assert!((booth.at(0) - plain.at(0)).abs() < 1e-7, "{name} {lock} {key}: {}", booth.at(0) - plain.at(0));
        }
    }
}

#[test]
fn a_follower_comes_back_on_the_beat() {
    for (name, act) in ACTS {
        let mut booth = Booth::new(RATE);
        booth.load(0, LONG, hiss);
        booth.load(1, LONG, hiss);
        booth.send(1, 4, 1.04, 0., 0.);
        booth.play(1, 10.);
        booth.play(0, 9.13);
        booth.follow(0, 1, 1.);
        booth.run(20_480);
        let off = |booth: &Booth| wrap(booth.at(0) - booth.at(1), 0.5);
        assert!(off(&booth).abs() < 1e-7);
        act(&mut booth);
        booth.run(5_120);
        assert!(off(&booth).abs() < 1e-7, "{name}: {}", off(&booth));
    }
}

#[test]
fn others_follow_the_silent_song() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.load(1, LONG, hiss);
    booth.play(0, 10.);
    booth.play(1, 12.);
    booth.run(5_120);
    booth.hold(0);
    booth.scratch(0, 10_240, -1.3);
    booth.follow(1, 0, 1.);
    booth.scratch(0, 5_120, -0.7);
    booth.free(0, 0., 0.);
    booth.run(5_120);
    assert!(wrap(booth.at(1) - booth.at(0), 0.5).abs() < 1e-7);
}

#[test]
fn the_song_can_end_underneath() {
    for (name, act) in ACTS {
        let mut booth = Booth::new(RATE);
        booth.load(0, 45., hiss);
        booth.play(0, 44.);
        booth.run(20_480);
        if name == "active loop" || name == "roll" || name == "mixed" {
            let at = booth.at(0);
            booth.send(0, 6, at, at + 0.1, 0.);
            booth.run(60_000);
            booth.send(0, 6, 0., 0., 0.);
        } else {
            act(&mut booth);
            if booth.done < 50_000 {
                continue;
            }
        }
        if let Some(at) = booth.under(0) {
            assert!((at - 45.).abs() < 1e-9, "{name} {at}");
        }
        let out = booth.run(10_240).swap_remove(0);
        assert!(out[TAIL..].iter().all(|x| *x == 0.), "{name}");
        assert!(booth.at(0) >= 45., "{name}");
    }
}

#[test]
fn a_loop_round_the_return_point_is_left_or_kept() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.run(4_096);
    let at = booth.at(0);
    booth.send(0, 25, at + 0.5, at + 1.5, 0.);
    booth.send(0, 28, CUE, 0., 0.);
    booth.send(0, 2, 30., 0., 0.);
    booth.run(44_032);
    booth.send(0, 29, CUE, 0., 0.);
    let done = booth.done;
    let out = booth.run(66_560).swap_remove(0);
    for (i, x) in out.iter().enumerate().skip(TAIL) {
        assert_eq!(*x, hiss(10. + (done + i) as f64 / RATE), "it came back inside the active loop and plays on {i}");
    }

    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.run(4_096);
    let at = booth.at(0);
    booth.send(0, 25, at + 0.5, at + 1.5, 0.);
    booth.send(0, 28, CUE, 0., 0.);
    booth.send(0, 2, 30., 0., 0.);
    booth.run(10_240);
    booth.send(0, 29, CUE, 0., 0.);
    booth.run(80_000);
    let past = (booth.done as f64 / RATE + 10. - at - 0.5) % 1.;
    assert!((booth.at(0) - at - 0.5 - past).abs() < 1e-6, "it came back before the active loop and is caught");
}

#[test]
fn a_loop_goes_on_after_a_cue_in_it() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.run(4_096);
    let at = booth.at(0);
    booth.send(0, 6, at, at + 1., 0.);
    booth.run(60_000);
    booth.send(0, 28, CUE, 0., 0.);
    booth.send(0, 2, at + 0.5, 0., 0.);
    booth.run(10_240);
    booth.send(0, 29, CUE, 0., 0.);
    booth.run(60_000);
    assert!((at..at + 1.).contains(&booth.at(0)));
    booth.send(0, 6, 0., 0., 0.);
    booth.run(1);
    assert!((booth.at(0) - 10. - booth.done as f64 / RATE).abs() < 1e-6);
}

#[test]
fn a_move_by_hand_takes_the_song_along() {
    for hand in [false, true] {
        let mut booth = Booth::new(RATE);
        booth.load(0, LONG, hiss);
        booth.play(0, 10.);
        booth.run(4_096);
        booth.send(0, 28, CUE, 0., 0.);
        booth.send(0, 2, 30., 0., 0.);
        booth.run(4_096);
        if hand {
            booth.hold(0);
            booth.run(4_096);
        }
        booth.send(0, 30, 0., 0., 0.);
        booth.send(0, 2, 20., 0., 0.);
        booth.run(4_096);
        booth.free(0, 0., 0.);
        booth.run(4_096);
        assert_eq!(booth.under(0), None);
        assert!((booth.at(0) - 20. - 8_192. / RATE).abs() < 1e-6, "{hand} {}", booth.at(0));
    }
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.run(4_096);
    booth.send(0, 3, 5., 0., 0.);
    booth.run(4_096);
    assert_eq!(booth.under(0), None);
    assert!((booth.at(0) - 15. - 8_192. / RATE).abs() < 1e-6);
}

#[test]
fn switching_it_off_stays_where_it_sounds() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.run(4_096);
    let at = booth.at(0);
    booth.send(0, 6, at, at + 0.25, 0.);
    booth.run(40_960);
    booth.send(0, 27, 0., 0., 0.);
    booth.run(4_096);
    assert_eq!(booth.under(0), None);
    booth.send(0, 6, 0., 0., 0.);
    booth.run(1);
    assert!((at..at + 0.26).contains(&booth.at(0)));
}

#[test]
fn it_catches_a_running_loop_when_it_is_switched_on() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.send(0, 27, 0., 0., 0.);
    booth.run(4_096);
    let at = booth.at(0);
    booth.send(0, 6, at, at + 0.25, 0.);
    booth.run(20_480);
    let there = booth.at(0);
    booth.send(0, 27, 1., 0., 0.);
    booth.run(40_960);
    booth.send(0, 6, 0., 0., 0.);
    booth.run(512);
    assert!((booth.at(0) - there - 41_472. / RATE).abs() < 1e-6);
}

#[test]
fn a_double_takes_it_along() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.load(1, LONG, hiss);
    booth.play(0, 10.);
    booth.run(4_096);
    let at = booth.at(0);
    booth.send(0, 6, at, at + 0.25, 0.);
    booth.run(40_960);
    booth.send(1, 8, 0., 0., 0.);
    booth.send(1, 0, 0., 0., 0.);
    booth.run(4_096);
    for deck in 0..2 {
        booth.send(deck, 6, 0., 0., 0.);
    }
    let done = booth.done;
    let out = booth.run(4_096);
    for i in TAIL..4_096 {
        assert_eq!([out[0][i], out[1][i]], [hiss(10. + (done + i) as f64 / RATE); 2]);
    }
}

#[test]
fn a_new_song_or_rate_is_safe() {
    let mut booth = Booth::new(RATE);
    booth.load(0, LONG, hiss);
    booth.play(0, 10.);
    booth.run(4_096);
    booth.send(0, 28, CUE, 0., 0.);
    booth.send(0, 2, 30., 0., 0.);
    booth.run(4_096);
    unsafe { nu_rack_open(booth.rack, 48000.) };
    booth.rate = 48000.;
    let done = booth.done as f64 / RATE;
    booth.run(48_000);
    booth.send(0, 29, CUE, 0., 0.);
    booth.run(480);
    assert!((booth.at(0) - 10. - done - 48_480. / 48_000.).abs() < 1e-6, "{}", booth.at(0));
    booth.send(0, 28, CUE, 0., 0.);
    booth.load(0, 20., hiss);
    booth.run(512);
    assert!(!booth.deck(0).slip.on);
    assert_eq!(booth.under(0), None);
}

fn luck(seed: &mut u64, count: u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 20) % count
}

fn party(slips: bool) -> (Vec<Vec<f32>>, f64) {
    let mut booth = Booth::new(RATE);
    for deck in 0..3 {
        booth.load(deck, LONG, hiss);
        booth.send(deck, 2, 5. + deck as f64, 0., 0.);
        booth.send(deck, 0, 0., 0., 0.);
    }
    let (mut seed, mut all, mut most) = (11u64, vec![vec![]; DECKS], 0f64);
    for _ in 0..2500 {
        let deck = luck(&mut seed, 3) as u32;
        let at = luck(&mut seed, 5900) as f64 / 100.;
        let long = [0.01, 0.17, 0.5, 2.7][luck(&mut seed, 4) as usize];
        let pick = luck(&mut seed, 34);
        let small = luck(&mut seed, 400) as f64;
        match pick {
            0 | 1 => booth.send(deck, 0, 0., 0., 0.),
            2 => booth.send(deck, 1, 0., 0., 0.),
            3 => booth.send(deck, 2, at, 0., 0.),
            4 => booth.send(deck, 3, small / 100. - 2., 0., 0.),
            5 => booth.send(deck, 4, 0.8 + small / 1000., 0., 0.),
            6 => booth.send(deck, 5, (small as u64 % 2) as f64, 0., 0.),
            7 | 8 => booth.send(deck, 6, at, at + long, 0.),
            9 | 10 => booth.send(deck, 6, 0., 0., 0.),
            11 => unsafe { _ = nu_rack_send(booth.rack, deck, 7, (deck + 1) % 3, 1., 0.1, 0.5, null_mut()) },
            12 => unsafe { _ = nu_rack_send(booth.rack, deck, 8, (deck + 1) % 3, 0., 0., 0., null_mut()) },
            13 => booth.send(deck, 13, (small as i64 % 7 - 3) as f64, 1., 0.),
            14 | 15 => booth.send(deck, 14, at, 0.5, 0.06),
            16 => booth.send(deck, 15, small / 1000. - 0.2, 0., 0.),
            17 => booth.send(0, 16, (small as u64 % 3 + 1) as f64, 0., 0.),
            18 | 19 => booth.send(deck, 25, at, at + long, 0.),
            20 | 21 => booth.hold(deck),
            22 | 23 => booth.free(deck, small / 50. - 4., 0.03),
            24..=27 => booth.send(deck, 33, small / 4000. - 0.05, booth.host() as f64, 0.),
            28 if slips => booth.send(deck, 27, (small as u64 % 5 > 0) as u64 as f64, 0., 0.),
            29 if slips => booth.send(deck, 28, (small as u64 % 8) as f64, 0., 0.),
            30 | 31 if slips => booth.send(deck, 29, (small as u64 % 8) as f64, 0., 0.),
            32 if slips => booth.send(deck, 30, 0., 0., 0.),
            33 if slips => booth.free(deck, 0., 0.),
            _ => {}
        }
        booth.block = [64, 128, 441, 512][luck(&mut seed, 4) as usize];
        for (all, part) in all.iter_mut().zip(booth.step(booth.block)) {
            most = part.iter().fold(most, |a, x| a.max(x.abs() as f64));
            all.extend(part);
        }
        for deck in 0..3 {
            assert!(booth.at(deck).is_finite());
            assert!(booth.under(deck as u32).is_none_or(|at| (-0.001..=LONG + 0.02).contains(&at)));
        }
    }
    (all, most)
}

#[test]
fn random_orders_never_break_the_sound() {
    let (_, most) = party(true);
    assert!(most < 4., "{most}");
}

#[test]
fn switched_on_but_unused_it_changes_nothing() {
    let play = |slips: f64| {
        let mut booth = Booth::new(RATE);
        for deck in 0..3 {
            booth.load(deck, LONG, hiss);
            booth.send(deck, 13, deck as f64, 1., 0.);
            booth.send(deck, 4, 1. + deck as f64 / 40., 0., 0.);
            booth.send(deck, 2, 10., 0., 0.);
            booth.send(deck, 0, 0., 0., 0.);
            booth.send(deck, 27, slips, 0., 0.);
        }
        let mut all = booth.run(20_000);
        booth.send(0, 3, 4., 0., 0.);
        booth.send(1, 4, 0.97, 0., 0.);
        booth.send(2, 14, 30., 0.5, 0.06);
        all.extend(booth.run(60_000));
        booth.send(0, 1, 0., 0., 0.);
        all.extend(booth.run(5_000));
        all
    };
    assert!(play(0.) == play(1.));
}

#[test]
fn one_print_of_everything_without_slip() {
    print(&party(false).0);
}

#[test]
fn one_print_of_everything_with_slip() {
    print(&party(true).0);
}

fn print(all: &[Vec<f32>]) {
    let mut print = 0xcbf29ce484222325u64;
    for x in all.iter().flatten() {
        print = (print ^ x.to_bits() as u64).wrapping_mul(0x100000001b3);
    }
    println!("print {print:016x} of {} samples", all.iter().map(Vec::len).sum::<usize>());
}

#[test]
#[ignore]
fn cost() {
    for slips in [0., 1.] {
        let mut booth = Booth::new(RATE);
        for deck in 0..4 {
            booth.load(deck, LONG, hiss);
            booth.play(deck, 10.);
            booth.send(deck, 27, slips, 0., 0.);
            booth.send(deck, 6, 10., 10.25, 0.);
        }
        booth.run(44_100);
        let start = std::time::Instant::now();
        std::hint::black_box(booth.run(441_000));
        println!("slip {slips}: {:.2} us a block of 512 with four decks", start.elapsed().as_secs_f64() * 1e6 / (441_000. / 512.));
    }
}
