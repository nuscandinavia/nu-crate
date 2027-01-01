use super::*;

const RATE: f64 = 44100.;
const LEAD: f64 = 0.012;
const TURN: f64 = 1.8;
const START: u64 = 1 << 40;

struct Booth {
    rack: *mut Rack,
    reels: Vec<*mut Reel>,
    rate: f64,
    block: usize,
    done: usize,
    tick: f64,
    posts: Vec<(f64, u32, u32, [f64; 3])>,
}

impl Booth {
    fn new(rate: f64) -> Self {
        let rack = nu_rack_new();
        unsafe { nu_rack_open(rack, rate) };
        Booth { rack, reels: vec![], rate, block: 512, done: 0, tick: unsafe { (*rack).ticks }, posts: vec![] }
    }

    fn load(&mut self, deck: u32, rate: f64, seconds: f64, wave: impl Fn(f64) -> [f32; 2]) {
        let frames = (rate * seconds) as usize;
        let reel = nu_reel_new(frames, rate, true);
        for chunk in 0..frames.div_ceil(CHUNK) {
            let (left, right): (Vec<f32>, Vec<f32>) = (chunk * CHUNK..((chunk + 1) * CHUNK).min(frames)).map(|i| wave(i as f64 / rate).into()).unzip();
            unsafe { nu_reel_fill(reel, chunk, left.as_ptr(), right.as_ptr(), left.len()) }
        }
        self.reels.push(reel);
        unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
    }

    fn send(&self, deck: u32, code: u32, a: f64, b: f64, c: f64) {
        unsafe { nu_rack_send(self.rack, deck, code, 0, a, b, c, null_mut()) };
    }

    fn now(&self) -> f64 {
        self.done as f64 / self.rate
    }

    fn stamp(&self, time: f64) -> f64 {
        START as f64 + (time / self.tick).round()
    }

    fn post(&mut self, time: f64, late: f64, deck: u32, code: u32, value: [f64; 3]) {
        self.posts.push((time + late, deck, code, value));
    }

    fn touch(&mut self, time: f64, deck: u32) {
        let stamp = self.stamp(time);
        self.post(time, 0.0003, deck, 32, [stamp, 0., 0.]);
    }

    fn free(&mut self, time: f64, deck: u32, speed: f64, slow: f64) {
        let stamp = self.stamp(time);
        self.post(time, 0.0003, deck, 34, [speed, slow, stamp]);
    }

    fn follow(&mut self, deck: u32, turns: &[Turn]) {
        for turn in turns {
            let stamp = self.stamp(turn.time);
            self.post(turn.time, turn.late, deck, 33, [turn.by, stamp, 0.]);
        }
    }

    fn step(&mut self, count: usize) -> Vec<[Vec<f32>; 2]> {
        let heard = self.now() - LEAD;
        self.posts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ready = self.posts.partition_point(|post| post.0 <= heard);
        for (_, deck, code, [a, b, c]) in self.posts.drain(..ready).collect::<Vec<_>>() {
            self.send(deck, code, a, b, c);
        }
        unsafe { nu_rack_commit(self.rack) };
        let host = self.stamp(self.now()) as u64;
        let out = (0..DECKS as u32).map(|deck| {
            let (mut left, mut right) = (vec![0f32; count], vec![0f32; count]);
            unsafe {
                nu_rack_render(self.rack, deck, host, count as u32, left.as_mut_ptr(), right.as_mut_ptr());
                nu_rack_filter(self.rack, deck, count as u32, left.as_mut_ptr(), right.as_mut_ptr());
                nu_rack_strip(self.rack, deck, count as u32, left.as_mut_ptr(), right.as_mut_ptr());
            }
            [left, right]
        });
        let out = out.collect();
        self.done += count;
        out
    }

    fn run(&mut self, seconds: f64) -> Vec<[Vec<f32>; 2]> {
        let mut all = vec![[vec![], vec![]]; DECKS];
        let mut left = (seconds * self.rate) as usize;
        while left > 0 {
            let count = self.block.min(left);
            for (all, part) in all.iter_mut().zip(self.step(count)) {
                for (all, part) in all.iter_mut().zip(part) {
                    all.extend(part);
                }
            }
            left -= count;
        }
        all
    }

    fn at(&self, deck: u32) -> f64 {
        let mut at = 0.;
        let host = self.stamp((self.done as f64 - 1.) / self.rate) as u64;
        assert!(unsafe { nu_rack_head(self.rack, deck, host, 0, &mut at) });
        at
    }

    fn deck(&self, deck: usize) -> &Deck {
        unsafe { &(*(*self.rack).floor.get()).decks[deck] }
    }

    fn state(&self, deck: u32) -> u32 {
        unsafe { nu_rack_hand(self.rack, deck) }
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

#[derive(Clone, Copy)]
struct Turn {
    time: f64,
    by: f64,
    late: f64,
}

struct Luck(u64);

impl Luck {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[derive(Clone, Copy)]
struct Sensor {
    turn: f64,
    poll: f64,
    shake: f64,
    late: f64,
}

impl Sensor {
    fn read(&self, from: f64, seconds: f64, angle: impl Fn(f64) -> f64) -> Vec<Turn> {
        let (mut luck, mut turns) = (Luck(77), vec![]);
        let mut last = (angle(0.) * self.turn).floor();
        let (mut n, mut came) = (1., 0f64);
        while n * self.poll <= seconds + self.poll {
            let time = n * self.poll;
            let now = (angle(time.min(seconds)) * self.turn).floor();
            if now != last {
                let stamp = from + time + self.shake * luck.next();
                came = came.max(stamp + 0.0002 + self.late * luck.next());
                turns.push(Turn { time: stamp, by: (now - last) / self.turn * TURN, late: came - stamp });
            }
            last = now;
            n += 1.;
        }
        turns
    }
}

const LONG: f64 = 60.;

fn ruler(t: f64) -> [f32; 2] {
    [(t / LONG) as f32, 1.]
}

fn places(out: &[Vec<f32>; 2]) -> Vec<f64> {
    out[0].iter().zip(&out[1]).map(|(l, r)| if r.abs() > 1e-3 { *l as f64 / *r as f64 * LONG } else { f64::NAN }).collect()
}

fn meet(seen: &[f64], truth: impl Fn(f64) -> f64, from: f64) -> (f64, f64) {
    let miss = |delay: f64| {
        let errors: Vec<f64> = seen.iter().enumerate().filter(|(_, x)| x.is_finite()).map(|(i, x)| (x - truth(from + i as f64 / RATE - delay)).powi(2)).collect();
        (errors.iter().sum::<f64>() / errors.len().max(1) as f64).sqrt()
    };
    let (mut best, mut step) = (0.03, 0.01);
    while step > 1e-6 {
        best = [best - step, best, best + step].into_iter().min_by(|a, b| miss(*a).total_cmp(&miss(*b))).unwrap();
        step *= 0.7;
    }
    (best, miss(best))
}

#[test]
#[ignore]
fn study() {
    let sensors = [
        ("720, 1 ms", Sensor { turn: 720., poll: 0.001, shake: 0.0002, late: 0.0005 }),
        ("720, 4 ms", Sensor { turn: 720., poll: 0.004, shake: 0.001, late: 0.0005 }),
        ("2944, 8 ms", Sensor { turn: 2944., poll: 0.008, shake: 0.001, late: 0.0005 }),
        ("8192, 1 ms", Sensor { turn: 8192., poll: 0.001, shake: 0.0002, late: 0.0005 }),
        ("8192, 1 ms, late 4", Sensor { turn: 8192., poll: 0.001, shake: 0.0002, late: 0.004 }),
        ("128, 1 ms", Sensor { turn: 128., poll: 0.001, shake: 0.0002, late: 0.0005 }),
    ];
    type Move = (&'static str, fn(f64) -> f64);
    let moves: [Move; 5] = [
        ("steady 1", |t| t / 1.8),
        ("steady 3", |t| 3. * t / 1.8),
        ("slow 0.3", |t| 0.3 * t / 1.8),
        ("scratch 4 Hz", |t| 0.1 * (1. - (2. * PI * 4. * t).cos())),
        ("scratch 8 Hz", |t| 0.05 * (1. - (2. * PI * 8. * t).cos())),
    ];
    for (name, sensor) in sensors {
        for (move_, angle) in moves {
            let mut booth = Booth::new(RATE);
            booth.load(0, RATE, LONG, ruler);
            booth.send(0, 2, 20., 0., 0.);
            booth.touch(0.05, 0);
            let from = 0.1;
            booth.follow(0, &sensor.read(from, 1., angle));
            let out = booth.run(1.3).swap_remove(0);
            let seen = places(&out);
            let truth = |t: f64| 20. + TURN * angle((t - from).clamp(0., 1.));
            let part = (0.3 * RATE) as usize..(1.08 * RATE) as usize;
            let (delay, miss) = meet(&seen[part.clone()], truth, 0.3);
            let speed: Vec<f64> = seen[part.clone()].chunks_exact(44).map(|x| (x[43] - x[0]) / 43. * RATE).collect();
            let real: Vec<f64> = (0..speed.len()).map(|i| { let t = 0.3 + (i * 44) as f64 / RATE - delay; (truth(t + 43. / RATE) - truth(t)) * RATE / 43. }).collect();
            let ripple = (speed.iter().zip(&real).filter(|(a, _)| a.is_finite()).map(|(a, b)| (a - b).powi(2)).sum::<f64>() / speed.len() as f64).sqrt();
            let size = (real.iter().map(|x| x * x).sum::<f64>() / real.len() as f64).sqrt();
            let high = truth(from + 1.).max(20. + TURN * 0.2);
            let over = seen.iter().filter(|x| x.is_finite()).fold(f64::MIN, |a, x| a.max(*x)) - high;
            println!("{name:18} {move_:13} added {:5.2} ms, off {:6.3} ms rms, speed ripple {:5.2} %, over {:+.4} ms, end {:+.5} ms", (delay - LEAD - 512. / RATE) * 1e3, miss * 1e3, ripple / size * 100., over * 1e3,
                (booth.at(0) - 20. - (angle(1.) * sensor.turn).floor() / sensor.turn * TURN) * 1e3);
        }
    }
}

fn tone(pitch: f64) -> impl Fn(f64) -> [f32; 2] {
    move |t| {
        let x = (2. * PI * pitch * t).sin() as f32 * 0.5;
        [x, x]
    }
}

fn even(from: f64, seconds: f64, speed: f64) -> Vec<Turn> {
    (1..=(seconds * 1000.) as usize).map(|n| Turn { time: from + n as f64 / 1000., by: speed / 1000., late: 0.0003 }).collect()
}

fn part(out: &[f32], from: f64, to: f64) -> &[f32] {
    &out[(from * RATE) as usize..(to * RATE) as usize]
}

fn dirt(x: &[f32], pitch: f64) -> f64 {
    let waves = |i: usize| [(2. * PI * pitch * i as f64 / RATE).sin(), (2. * PI * pitch * i as f64 / RATE).cos()];
    let (mut m, mut v) = ([0f64; 3], [0f64; 2]);
    for (i, x) in x.iter().enumerate() {
        let [a, b] = waves(i);
        m = [m[0] + a * a, m[1] + a * b, m[2] + b * b];
        v = [v[0] + a * *x as f64, v[1] + b * *x as f64];
    }
    let det = m[0] * m[2] - m[1] * m[1];
    let (p, q) = ((v[0] * m[2] - v[1] * m[1]) / det, (v[1] * m[0] - v[0] * m[1]) / det);
    let rest: Vec<f32> = x.iter().enumerate().map(|(i, x)| x - (p * waves(i)[0] + q * waves(i)[1]) as f32).collect();
    loud(&rest) / loud(x)
}

fn loud(x: &[f32]) -> f64 {
    (x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

fn jump(x: &[f32]) -> f32 {
    x.windows(2).map(|x| (x[1] - x[0]).abs()).fold(0., f32::max)
}

fn held(speed: f64, wave: impl Fn(f64) -> [f32; 2]) -> Vec<f32> {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, wave);
    booth.send(0, 2, 20., 0., 0.);
    booth.touch(0.05, 0);
    booth.follow(0, &even(0.1, 1., speed));
    let [left, _] = booth.run(1.).swap_remove(0);
    left
}

#[test]
fn it_plays_like_vinyl_at_any_speed() {
    for speed in [1., -1., 0.25, -0.5, 2., 4., -4.] {
        let out = held(speed, tone(441.));
        let steady = part(&out, 0.3, 0.9);
        let dirt = dirt(steady, 441. * speed.abs());
        assert!(dirt < 0.002, "{speed}: {dirt}");
        assert!((loud(steady) - 0.5 / 2f64.sqrt()).abs() < 0.002, "{speed}: {}", loud(steady));
    }
}

#[test]
fn a_hand_at_full_speed_is_normal_play() {
    let wave = |t: f64| tone(1000.)(t).map(|x| x * 0.5 + tone(3313.)(t)[0] * 0.4);
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, wave);
    booth.send(0, 2, 20., 0., 0.);
    booth.touch(0.05, 0);
    booth.follow(0, &even(0.1, 2., 1.));
    booth.run(0.5);
    let from = booth.deck(0).head.at;
    let out = booth.run(1.).swap_remove(0)[0].clone();
    let off: Vec<f32> = out.iter().enumerate().map(|(i, x)| x - wave((from + i as f64) / RATE)[0]).collect();
    assert!(loud(&off) < 5e-4 * loud(&out), "{} {}", loud(&off), loud(&out));
}

#[test]
fn fast_hands_do_not_alias() {
    let out = held(4., tone(8000.));
    assert!(loud(part(&out, 0.3, 0.9)) < 5e-4, "{}", loud(part(&out, 0.3, 0.9)));
    let out = held(12., tone(1000.));
    assert!(dirt(part(&out, 0.3, 0.9), 12000.) < 0.002, "{}", dirt(part(&out, 0.3, 0.9), 12000.));
    let out = held(12., tone(3000.));
    assert!(loud(part(&out, 0.3, 0.9)) < 5e-4);
}

fn bright(t: f64) -> [f32; 2] {
    [(2. * PI * 440. * t).sin() as f32 * 0.4 + 0.1, (2. * PI * 700. * t).sin() as f32 * 0.4 - 0.1]
}

#[test]
fn a_still_hand_is_silent_without_a_click() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    booth.send(0, 0, 0., 0., 0.);
    booth.touch(0.5, 0);
    let out = booth.run(1.).swap_remove(0);
    let usual = jump(part(&out[0], 0.2, 0.4));
    assert!(jump(&out[0]) <= usual * 1.05, "{} {usual}", jump(&out[0]));
    assert!(out[0][(0.65 * RATE) as usize..].iter().all(|x| *x == 0.));
    assert!(loud(part(&out[0], 0.2, 0.5)) > 0.25);
    assert_eq!(booth.state(0), 1);
    let at = booth.at(0);
    booth.run(1.);
    assert_eq!(booth.at(0), at);
}

#[test]
fn a_change_of_direction_has_no_step() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    booth.touch(0.05, 0);
    let angle = |t: f64| 0.08 * (1. - (2. * PI * 5. * t).cos());
    let sensor = Sensor { turn: 2944., poll: 0.002, shake: 0.0004, late: 0.0005 };
    booth.follow(0, &sensor.read(0.1, 2., angle));
    let out = booth.run(2.3).swap_remove(0);
    let most = 0.08 * 2. * PI * 5. * TURN;
    let limit = (2. * PI * 440. * 0.4 / RATE * most * 1.15) as f32;
    assert!(jump(&out[0]) < limit, "{} {limit}", jump(&out[0]));
    assert!(loud(part(&out[0], 0.2, 2.)) > 0.2);
}

#[test]
fn it_ends_where_the_hand_put_it() {
    let mut luck = Luck(5);
    for (poll, turn) in [(0.001, 720.), (0.004, 2944.), (0.008, 128.)] {
        let mut booth = Booth::new(RATE);
        booth.load(0, RATE, LONG, ruler);
        booth.send(0, 2, 30., 0., 0.);
        booth.touch(0.05, 0);
        let mut turns: Vec<Turn> = vec![];
        let (mut time, mut sum, mut speed) = (0.1, 0i64, 0.);
        while time < 20. {
            speed = (speed + luck.next() - 0.5) * 0.98;
            if luck.next() < 0.002 {
                time += luck.next() * 0.4;
            }
            let by = (speed * 6. * poll / TURN * turn).round() as i64;
            if by != 0 && (sum + by).abs() < (10. / TURN * turn) as i64 {
                sum += by;
                turns.push(Turn { time, by: by as f64 / turn * TURN, late: 0.0004 });
            }
            time += poll * (0.8 + 0.4 * luck.next());
        }
        booth.follow(0, &turns);
        booth.run(time + 0.1);
        let want = 30. + sum as f64 / turn * TURN;
        assert!(turns.len() > 500);
        assert!((booth.at(0) - want).abs() < 1e-6, "{poll}: {} {want}", booth.at(0));
    }
}

#[test]
fn it_never_runs_past_the_hand() {
    for (poll, turn) in [(0.001, 720.), (0.003, 2944.), (0.008, 2944.), (0.004, 128.)] {
        let mut booth = Booth::new(RATE);
        booth.load(0, RATE, LONG, ruler);
        booth.send(0, 2, 20., 0., 0.);
        booth.touch(0.05, 0);
        let sensor = Sensor { turn, poll, shake: poll / 5., late: 0.001 };
        booth.follow(0, &sensor.read(0.1, 0.5, |t| 0.4 * (1. - (2. * PI * 2. * t).cos())));
        let out = booth.run(1.).swap_remove(0);
        let level = |i: usize| out[1][i] as f64;
        let most = (0..out[0].len()).filter(|&i| level(i) > 0.999).map(|i| out[0][i] as f64 / level(i) * LONG).fold(0., f64::max);
        assert!(most < 20. + 0.8 * TURN + 2e-4, "{poll} {turn}: {most}");
    }
}

#[test]
fn letting_go_carries_on_from_the_same_spot() {
    for (tempo, lock, key) in [(1., 1., 0.), (1.04, 0., 0.), (1.04, 1., 0.), (0.93, 1., 3.)] {
        let mut booth = Booth::new(RATE);
        booth.load(0, RATE, LONG, bright);
        booth.send(0, 2, 20., 0., 0.);
        booth.send(0, 5, lock, 0., 0.);
        booth.send(0, 13, key, 0., 0.);
        booth.send(0, 4, tempo, 0., 0.);
        booth.send(0, 0, 0., 0., 0.);
        let before = booth.run(1.).swap_remove(0);
        booth.touch(1.2, 0);
        booth.follow(0, &even(1.3, 0.2, -1.));
        booth.free(1.7, 0, 0., 0.03);
        booth.run(0.65);
        let at = booth.at(0);
        let out = booth.run(1.).swap_remove(0);
        let usual = jump(part(&before[0], 0.4, 0.9));
        assert!(jump(&out[0]) < usual * 1.25, "{tempo} {lock} {key}: {} {usual}", jump(&out[0]));
        assert_eq!(booth.state(0), 0);
        let after = part(&out[0], 0.5, 1.);
        assert!((loud(after) - loud(part(&before[0], 0.4, 0.9))).abs() < 0.03, "{} {}", loud(after), loud(part(&before[0], 0.4, 0.9)));
        let gone = booth.at(0) - at;
        let due = (1.65 + 1. - 1.7 - 0.03 - LEAD - 512. / RATE - 0.004) * tempo;
        assert!((gone - due).abs() < 0.012, "{tempo} {lock} {key}: {gone} {due}");
        booth.block = 512;
        let from = booth.at(0);
        booth.run(1.);
        assert!((booth.at(0) - from - tempo).abs() < 1e-3);
    }
}

#[test]
fn a_released_deck_plays_the_file_itself() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    booth.send(0, 0, 0., 0., 0.);
    booth.touch(0.2, 0);
    booth.follow(0, &even(0.3, 0.2, 2.));
    booth.free(0.6, 0, 1., 0.03);
    booth.run(1.5);
    let out = booth.run(0.1).swap_remove(0);
    let from = booth.deck(0).head.at.round() as usize - out[0].len();
    for (i, x) in out[0].iter().enumerate() {
        assert_eq!(*x, bright((from + i) as f64 / RATE)[0]);
    }
}

#[test]
fn a_throw_is_heard_until_the_record_catches_up() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, ruler);
    booth.send(0, 2, 40., 0., 0.);
    booth.send(0, 0, 0., 0., 0.);
    booth.touch(0.1, 0);
    booth.follow(0, &even(0.2, 0.1, -8.));
    booth.free(0.301, 0, -8., 0.12);
    let out = booth.run(1.5).swap_remove(0);
    let seen = places(&out);
    let low = seen.iter().copied().filter(|x| x.is_finite()).fold(f64::MAX, f64::min);
    let want = 40.09 - 0.8 - (8. * 0.12 - 0.12 * 9f64.ln()) + 0.02;
    assert!((low - want).abs() < 0.06, "{low} {want}");
    let speeds: Vec<f64> = seen[(0.36 * RATE) as usize..].chunks_exact(221).map(|x| (x[220] - x[0]) * RATE / 220.).filter(|x| x.is_finite()).collect();
    assert!(speeds.windows(2).all(|x| x[1] > x[0] - 0.02));
    assert!(speeds[0] < -5. && (speeds[speeds.len() - 1] - 1.).abs() < 0.01, "{speeds:?}");
    assert_eq!(booth.state(0), 0);
}

#[test]
fn a_paused_deck_sounds_under_the_hand_and_stays_paused() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    booth.touch(0.1, 0);
    booth.follow(0, &even(0.2, 0.3, 1.));
    booth.free(0.501, 0, 1., 0.12);
    let out = booth.run(3.).swap_remove(0);
    assert!(out[0][..(0.15 * RATE) as usize].iter().all(|x| *x == 0.));
    assert!(loud(part(&out[0], 0.3, 0.5)) > 0.25);
    assert!(loud(part(&out[0], 0.55, 0.6)) > 0.1);
    assert!(out[0][(2.5 * RATE) as usize..].iter().all(|x| *x == 0.));
    let usual = jump(part(&out[0], 0.3, 0.5));
    assert!(jump(&out[0]) <= usual * 1.15, "{} {usual}", jump(&out[0]));
    assert_eq!(booth.state(0), 0);
    assert!(!booth.deck(0).playing);
    assert!((booth.at(0) - 20.42).abs() < 0.005, "{}", booth.at(0));
}

#[test]
fn a_loop_goes_round_both_ways() {
    for speed in [1.5, -1.5, 6., -6.] {
        let mut booth = Booth::new(RATE);
        booth.load(0, RATE, LONG, ruler);
        booth.send(0, 2, 20., 0., 0.);
        booth.send(0, 6, 20., 20.5, 0.);
        booth.send(0, 0, 0., 0., 0.);
        booth.touch(0.2, 0);
        booth.follow(0, &even(0.3, 1., speed));
        let out = booth.run(1.5).swap_remove(0);
        let seen = places(&out);
        let all = seen[1000..].iter().copied().filter(|x| x.is_finite());
        let (low, high) = all.clone().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        assert!(low > 19.94 && high < 20.56, "{speed}: {low} {high}");
        assert!(low < 20.02 && high > 20.48, "{speed}: {low} {high}");
        let turns = seen.windows(400).step_by(400).filter(|x| (x[399] - x[0]).abs() > 0.2).count();
        assert!(turns >= (speed.abs() / 0.5) as usize - 1, "{speed}: {turns}");
        assert!((20. ..20.5).contains(&booth.at(0)));
    }
}

#[test]
fn both_ends_of_the_song_are_hard_stops() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, 10., bright);
    booth.send(0, 2, 0.3, 0., 0.);
    booth.touch(0.1, 0);
    booth.follow(0, &even(0.2, 0.3, -4.));
    booth.run(0.6);
    assert!(booth.at(0).abs() < 1e-9, "{}", booth.at(0));
    booth.follow(0, &even(0.7, 0.1, 1.));
    booth.run(0.4);
    assert!((booth.at(0) - 0.1).abs() < 1e-6, "{}", booth.at(0));
    booth.follow(0, &even(1.1, 0.5, 30.));
    booth.run(0.7);
    assert!((booth.at(0) - (10. - SHORT)).abs() < 1e-4, "{}", booth.at(0));
    booth.follow(0, &even(1.8, 0.1, -1.));
    let out = booth.run(0.5).swap_remove(0);
    assert!((booth.at(0) - (9.9 - SHORT)).abs() < 1e-4, "{}", booth.at(0));
    assert!(out[0].iter().all(|x| x.is_finite() && x.abs() < 0.55));
}

#[test]
fn a_throw_at_an_end_stops_there() {
    for (from, speed, want) in [(0.2, -10., 0.), (9.8, 10., 10. - SHORT)] {
        let mut booth = Booth::new(RATE);
        booth.load(0, RATE, 10., bright);
        booth.send(0, 2, from, 0., 0.);
        booth.touch(0.1, 0);
        booth.follow(0, &even(0.15, 0.01, speed));
        booth.free(0.161, 0, speed, 0.35);
        let out = booth.run(3.).swap_remove(0);
        assert!((booth.at(0) - want).abs() < 1e-4, "{}", booth.at(0));
        assert_eq!(booth.state(0), 0);
        assert!(out[0][(2.5 * RATE) as usize..].iter().all(|x| *x == 0.));
    }
}

#[test]
fn missing_sound_is_silence() {
    let mut booth = Booth::new(RATE);
    let frames = 20 * CHUNK;
    let reel = nu_reel_new(frames, RATE, true);
    for chunk in 8..12 {
        let (left, right): (Vec<f32>, Vec<f32>) = (chunk * CHUNK..(chunk + 1) * CHUNK).map(|i| bright(i as f64 / RATE).into()).unzip();
        unsafe { nu_reel_fill(reel, chunk, left.as_ptr(), right.as_ptr(), CHUNK) }
    }
    booth.reels.push(reel);
    unsafe { nu_rack_send(booth.rack, 0, 11, 0, 0., 0., 0., reel) };
    let mid = 10. * CHUNK as f64 / RATE;
    booth.send(0, 2, mid, 0., 0.);
    booth.touch(0.1, 0);
    booth.follow(0, &even(0.2, 0.5, -10.));
    let out = booth.run(0.8).swap_remove(0);
    assert!(loud(part(&out[0], 0.25, 0.4)) > 0.2);
    assert!(out[0][(0.6 * RATE) as usize..(0.7 * RATE) as usize].iter().all(|x| *x == 0.));
    let limit = (2. * PI * 440. * 0.4 / RATE * 10.) as f32 * 1.1;
    assert!(jump(&out[0]) < limit, "{} {limit}", jump(&out[0]));
    assert!((booth.at(0) - (mid - 5.)).abs() < 1e-6);
    booth.follow(0, &even(0.9, 0.5, 10.));
    let out = booth.run(1.).swap_remove(0);
    assert!(loud(part(&out[0], 0.5, 0.6)) > 0.2);
    assert!((booth.at(0) - mid).abs() < 1e-6);
}

#[test]
fn the_other_decks_do_not_notice() {
    let play = |held: bool| {
        let mut booth = Booth::new(RATE);
        for deck in 0..3 {
            booth.load(deck, RATE, LONG, bright);
            booth.send(deck, 2, 20. + deck as f64, 0., 0.);
            booth.send(deck, 4, 1. + deck as f64 / 50., 0., 0.);
            booth.send(deck, 0, 0., 0., 0.);
        }
        if held {
            booth.touch(0.3, 0);
            booth.follow(0, &even(0.4, 0.5, -3.));
            booth.free(0.9, 0, -3., 0.12);
        }
        booth.run(2.)
    };
    let (with, without) = (play(true), play(false));
    assert!(with[1..] == without[1..]);
    assert!(with[0] != without[0]);
}

#[test]
fn a_seek_under_the_hand_lands_and_the_hand_goes_on() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    booth.send(0, 0, 0., 0., 0.);
    booth.touch(0.1, 0);
    booth.run(0.3);
    booth.send(0, 2, 30., 0., 0.);
    booth.follow(0, &even(0.4, 0.1, 1.));
    booth.run(0.4);
    assert_eq!(booth.state(0), 1);
    assert!((booth.at(0) - 30.1).abs() < 1e-6, "{}", booth.at(0));
    booth.send(0, 1, 0., 0., 0.);
    booth.free(0.8, 0, 0., 0.);
    booth.run(0.5);
    assert_eq!(booth.state(0), 0);
    assert!(!booth.deck(0).playing);
    assert!((booth.at(0) - 30.1).abs() < 1e-6, "{}", booth.at(0));
}

#[test]
fn it_is_the_same_at_any_block_size_and_rate() {
    for (rate, block) in [(44100., 64), (48000., 470), (96000., 1024), (48000., 4096)] {
        let mut booth = Booth::new(rate);
        booth.block = block;
        booth.load(0, RATE, LONG, bright);
        booth.send(0, 2, 20., 0., 0.);
        booth.send(0, 0, 0., 0., 0.);
        booth.touch(0.3, 0);
        booth.follow(0, &even(0.4, 0.3, -2.));
        booth.free(1., 0, 0., 0.03);
        let out = booth.run(0.9).swap_remove(0);
        let limit = (2. * PI * 440. * 0.4 / rate * 2.) as f32 * 1.15;
        assert!(jump(&out[0]) < limit, "{rate} {block}: {} {limit}", jump(&out[0]));
        let at = booth.at(0);
        booth.run(0.05);
        assert!((booth.at(0) - at).abs() < 1e-9);
        booth.run(1.);
        assert_eq!(booth.state(0), 0);
        assert!(booth.at(0) > at + 0.5);
    }
}

#[test]
fn a_blink_of_a_still_hand_changes_nothing() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    booth.send(0, 0, 0., 0., 0.);
    booth.touch(0.1, 0);
    booth.run(0.3);
    let at = booth.at(0);
    for n in 0..5 {
        booth.free(0.35 + n as f64 * 0.1, 0, 0., 0.03);
        booth.touch(0.37 + n as f64 * 0.1, 0);
    }
    booth.run(0.7);
    assert_eq!(booth.state(0), 1);
    assert!((booth.at(0) - at).abs() < 1e-9, "{}", booth.at(0) - at);
}

#[test]
fn a_quick_tap_only_dips() {
    for long in [0.002, 0.01, 0.03] {
        let mut booth = Booth::new(RATE);
        booth.load(0, RATE, LONG, bright);
        booth.send(0, 2, 20., 0., 0.);
        booth.send(0, 0, 0., 0., 0.);
        booth.touch(0.5, 0);
        booth.free(0.5 + long, 0, 0., 0.03);
        let out = booth.run(1.5).swap_remove(0);
        let usual = jump(part(&out[0], 0.2, 0.4));
        assert!(jump(&out[0]) < usual * 1.1, "{long}: {} {usual}", jump(&out[0]));
        let at = booth.deck(0).head.at / RATE;
        assert!((at - (21.5 - long - 0.03)).abs() < 0.0005, "{long}: {at}");
        assert_eq!(booth.state(0), 0);
    }
}

#[test]
fn a_late_main_thread_catches_up_gently() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    booth.touch(0.05, 0);
    let mut turns = even(0.1, 0.8, 1.);
    for turn in &mut turns {
        if (0.4..0.5).contains(&turn.time) {
            turn.late = 0.5 - turn.time;
        }
    }
    booth.follow(0, &turns);
    let out = booth.run(1.1).swap_remove(0);
    let usual = jump(part(&out[0], 0.2, 0.4));
    assert!(jump(&out[0]) < usual * 4.4, "{} {usual}", jump(&out[0]));
    assert!((booth.at(0) - 20.8).abs() < 1e-6);
}

#[test]
fn a_sleeping_engine_still_moves_the_record() {
    let mut booth = Booth::new(RATE);
    booth.load(0, RATE, LONG, bright);
    booth.send(0, 2, 20., 0., 0.);
    let settle = |booth: &Booth| unsafe {
        nu_rack_commit(booth.rack);
        nu_rack_settle(booth.rack, booth.stamp(0.) as u64);
    };
    settle(&booth);
    booth.send(0, 32, 0., 0., 0.);
    settle(&booth);
    for _ in 0..100 {
        booth.send(0, 33, 0.01, booth.stamp(0.), 0.);
        settle(&booth);
    }
    assert_eq!(booth.state(0), 1);
    assert!((booth.deck(0).head.at / RATE - 21.).abs() < 1e-6, "{}", booth.deck(0).head.at / RATE);
    booth.send(0, 34, 0., 0., 0.);
    settle(&booth);
    assert_eq!(booth.state(0), 0);
    assert!((booth.deck(0).head.at / RATE - 21.).abs() < 1e-6);
}

#[test]
#[ignore]
fn cost() {
    for speed in [1., 3., 10., 30.] {
        let mut booth = Booth::new(RATE);
        for deck in 0..2 {
            booth.load(deck, RATE, LONG, bright);
            booth.send(deck, 2, 30., 0., 0.);
            booth.touch(0.05, deck);
            let sensor = Sensor { turn: 2944., poll: 0.001, shake: 0., late: 0.0003 };
            booth.follow(deck, &sensor.read(0.1, 4., move |t| speed / TURN / 2. / PI / 3. * (2. * PI * 3. * t).sin()));
        }
        booth.run(0.5);
        let mut times: Vec<f64> = vec![];
        for _ in 0..250 {
            let start = std::time::Instant::now();
            std::hint::black_box(booth.step(512));
            times.push(start.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(f64::total_cmp);
        println!("two decks, up to {speed}x: {:.0} us middle, {:.0} us worst of a {:.0} us block", times[125], times[249], 512. / RATE * 1e6);
    }
}
