use super::fx::{Beat, Kind, Unit};
use super::*;
use std::f64::consts::TAU;

const BEATS: [f64; 6] = [0.125, 0.25, 0.5, 1., 2., 4.];
const RATES: [f64; 3] = [44100., 48000., 96000.];

fn noise(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 40) as f32 / (1 << 23) as f32 - 1.
}

struct Play {
    unit: Unit,
    rate: f64,
    done: usize,
    out: [Vec<f32>; 2],
}

impl Play {
    fn new(rate: f64) -> Self {
        Play { unit: Unit::new(rate), rate, done: 0, out: Default::default() }
    }

    fn run(&mut self, seconds: f64, wave: &mut dyn FnMut(f64) -> f32) {
        let beat = self.rate * 60. / 125.;
        let end = self.done + (seconds * self.rate) as usize;
        while self.done < end {
            let count = (end - self.done).min(512);
            let mut left: Vec<f32> = (0..count).map(|i| wave((self.done + i) as f64 / self.rate)).collect();
            let mut right = left.clone();
            self.unit.render(&mut left, &mut right, Beat { frames: beat, at: Some(self.done as f64 / beat) });
            self.out[0].extend(left);
            self.out[1].extend(right);
            self.done += count;
        }
    }
}

fn bend(x: &[f32]) -> f32 {
    x.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs()).fold(0., f32::max)
}

fn top(x: &[f32]) -> f32 {
    x.iter().fold(0., |a, x| a.max(x.abs()))
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

pub(super) fn residue(x: &[f32], rate: f64, hertz: f64) -> (f64, f64) {
    let (mut s, mut c, mut ss, mut cc, mut sc) = (0., 0., 0., 0., 0.);
    for (i, x) in x.iter().enumerate() {
        let (sin, cos) = (TAU * hertz * i as f64 / rate).sin_cos();
        s += *x as f64 * sin;
        c += *x as f64 * cos;
        ss += sin * sin;
        cc += cos * cos;
        sc += sin * cos;
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((s * cc - c * sc) / det, (c * ss - s * sc) / det);
    let rest: f64 = x
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let (sin, cos) = (TAU * hertz * i as f64 / rate).sin_cos();
            (*x as f64 - a * sin - b * cos).powi(2)
        })
        .sum();
    let level = (a * a + b * b).sqrt();
    (level, 20. * ((rest / x.len() as f64).sqrt() / (level / 2f64.sqrt())).log10())
}

#[test]
fn an_idle_effect_leaves_every_bit_alone() {
    for kind in Kind::ALL {
        let mut seed = 7;
        let mut play = Play::new(48000.);
        play.unit.choose(kind, 1., 0.7);
        let mut dry = vec![];
        let mut wave = |_: f64| {
            let x = noise(&mut seed) * 0.5;
            dry.push(x);
            x
        };
        play.run(1., &mut wave);
        play.unit.switch(true);
        play.run(0.7, &mut wave);
        play.unit.switch(false);
        let mut left = 0.;
        while play.unit.busy() {
            play.run(0.5, &mut |_| 0.);
            left += 0.5;
            assert!(left < 60., "{kind:?} never rests");
        }
        let mut again = vec![];
        let from = play.out[0].len();
        play.run(0.5, &mut |t| {
            let x = (t * 3000.).sin() as f32;
            again.push(x);
            x
        });
        assert_eq!(play.out[0][..48000], dry[..48000]);
        assert_eq!(play.out[0][from..], again);
        println!("{kind:?} rests after {left} s");
    }
}

#[test]
fn no_clicks_and_no_runaway() {
    for rate in RATES {
        for kind in Kind::ALL {
            let (mut worst, mut loud, mut tail) = (0f32, 0f32, 0f32);
            for amount in [0., 0.5, 1.] {
                let mut play = Play::new(rate);
                play.unit.choose(kind, 1., amount);
                let mut wave = |t: f64| (0.5 * (t * TAU * 200.).sin()) as f32;
                play.run(1.1, &mut wave);
                play.unit.switch(true);
                play.run(1.37, &mut wave);
                for beats in BEATS {
                    play.unit.choose(kind, beats, amount);
                    play.run(0.61, &mut wave);
                }
                play.unit.choose(kind, 0.125, 1. - amount);
                play.run(4., &mut wave);
                play.unit.switch(false);
                play.run(0.503, &mut wave);
                play.unit.switch(true);
                play.run(0.203, &mut wave);
                play.unit.switch(false);
                play.run(0.004, &mut wave);
                play.unit.switch(true);
                play.run(0.501, &mut wave);
                for other in Kind::ALL {
                    play.unit.choose(other, 0.5, amount);
                    play.run(0.313, &mut wave);
                }
                play.unit.switch(false);
                play.run(12., &mut wave);
                let scale = (rate / 48000.) as f32;
                worst = worst.max(play.out.iter().map(|x| bend(x) * scale).fold(0., f32::max));
                loud = loud.max(play.out.iter().map(|x| top(x)).fold(0., f32::max));
                let end = play.out[0].len() - 4800;
                tail = tail.max(top(&play.out[0][end..]));
            }
            println!("{rate} {kind:?} bend {worst:.5} top {loud:.3} end {tail:.3}");
            assert!(worst < 0.012, "{rate} {kind:?} click {worst}");
            assert!(loud < 1.1, "{rate} {kind:?} level {loud}");
        }
    }
}

#[test]
fn loud_noise_stays_level() {
    for kind in Kind::ALL {
        for beats in BEATS {
            let mut seed = 99;
            let mut play = Play::new(44100.);
            play.unit.choose(kind, beats, 1.);
            let mut wave = |_: f64| noise(&mut seed) * 0.5;
            play.run(1., &mut wave);
            play.unit.switch(true);
            play.run(12., &mut wave);
            let dry = rms(&play.out[0][..44100]);
            let wet = rms(&play.out[0][44100 * 5..]);
            let gain = 20. * (wet.max(1e-9) / dry).log10();
            println!("{kind:?} {beats} beats {gain:+.1} dB, top {:.2}", top(&play.out[0]));
            assert!(gain < 3.1 && top(&play.out[0]) < 1.4);
        }
    }
}

#[test]
fn repeats_land_on_the_beat() {
    for rate in RATES {
        for beats in BEATS {
            for kind in [Kind::Echo, Kind::Delay] {
                let mut play = Play::new(rate);
                play.unit.choose(kind, beats, 1.);
                play.unit.switch(true);
                let hit = (rate * 0.1) as usize;
                play.run(0.1 + beats * 0.48 + 0.1, &mut |t| if (t * rate).round() as usize == hit { 0.5 } else { 0. });
                let from = hit + 40;
                let (at, _) = play.out[0][from..].iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap();
                let far = (at + from - hit) as f64 - beats * rate * 60. / 125.;
                assert!(far.abs() <= 1., "{rate} {beats} {kind:?} {far}");
            }
        }
    }
}

#[test]
fn a_roll_repeats_its_first_slice() {
    let mut play = Play::new(48000.);
    let mut seed = 5;
    play.unit.choose(Kind::Roll, 0.5, 1.);
    let mut wave = |_: f64| noise(&mut seed) * 0.4;
    play.run(1., &mut wave);
    play.unit.switch(true);
    play.run(2., &mut wave);
    let span = 48000 * 60 / 125 / 2;
    let (a, seam) = (48000 + 700, 300);
    let first = &play.out[0][a..a + span - 700];
    for n in 1..6 {
        let next = &play.out[0][a + n * span..][..span - 700];
        let far = first.iter().zip(next).skip(seam).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
        assert!(far < 1e-6, "{n} {far}");
    }
}

#[test]
fn echo_out_cuts_the_track_and_fades() {
    let mut play = Play::new(48000.);
    let mut seed = 5;
    play.unit.choose(Kind::Out, 1., 0.5);
    let mut wave = |_: f64| noise(&mut seed) * 0.4;
    play.run(2., &mut wave);
    play.unit.switch(true);
    play.run(10., &mut wave);
    let beat = 23040;
    let level = |n: usize| rms(&play.out[0][96000 + n * beat + 1000..][..beat - 2000]);
    let start = rms(&play.out[0][..96000]);
    println!("{:.2} {:.2} {:.2} {:.4}", level(0) / start, level(1) / start, level(2) / start, level(15) / start);
    assert!((level(0) / start - 1.).abs() < 0.1);
    assert!(level(1) < level(0) * 0.8 && level(4) < level(0) * 0.2 && level(15) < 1e-3);
    let moved = |a: usize| {
        let (old, new) = (&play.out[0][96000 - beat + a..][..4000], &play.out[0][96000 + a..][..4000]);
        old.iter().zip(new).map(|(a, b)| (a - b).abs()).fold(0., f32::max)
    };
    assert!(moved(1000) < 1e-6);
}

#[test]
fn effects_stay_clean() {
    for kind in [Kind::Echo, Kind::Reverb, Kind::Delay] {
        for amount in [0.5, 1.] {
            let mut play = Play::new(48000.);
            play.unit.choose(kind, 0.5, amount);
            play.unit.switch(true);
            play.run(14., &mut |t| (0.5 * (t * TAU * 997.).sin()) as f32);
            let (level, rest) = residue(&play.out[0][48000 * 12..], 48000., 997.);
            let own = &play.out[0][48000 * 12..];
            let bent = [2., 3., 4., 5.].map(|n| residue(own, 48000., 997. * n).0).iter().map(|x| x * x).sum::<f64>().sqrt();
            let bent = 20. * (bent / level).log10();
            println!("{kind:?} amount {amount}: level {level:.3}, THD {bent:.1} dB, THD+N {rest:.1} dB");
            assert!(bent < -80. && (kind == Kind::Reverb || rest < -90.));
        }
    }
}

struct Desk {
    rack: *mut Rack,
    reels: Vec<*mut Reel>,
    host: u64,
    rate: f64,
    bus: bool,
    ears: [Vec<f32>; 2],
}

impl Desk {
    fn new(rate: f64, bus: bool) -> Self {
        let rack = nu_rack_new();
        unsafe { nu_rack_open(rack, rate) };
        Desk { rack, reels: vec![], host: 1, rate, bus, ears: Default::default() }
    }

    fn send(&self, deck: u32, code: u32, other: u32, value: [f64; 3]) {
        unsafe { nu_rack_send(self.rack, deck, code, other, value[0], value[1], value[2], null_mut()) };
    }

    fn load(&mut self, deck: u32, tag: u32, seconds: f64, wave: &mut dyn FnMut(f64) -> f32) {
        let frames = (self.rate * seconds) as usize;
        let reel = nu_reel_new(frames, self.rate, true);
        let data: Vec<f32> = (0..frames).map(|i| wave(i as f64 / self.rate)).collect();
        for (chunk, part) in data.chunks(CHUNK).enumerate() {
            unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
        }
        self.reels.push(reel);
        unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
        self.send(deck, 24, 0, [tag as f64, 0., 0.]);
        self.send(deck, 19, 0, [0., 0.48, 1.]);
    }

    fn run(&mut self, seconds: f64) -> [Vec<f32>; 2] {
        unsafe { nu_rack_commit(self.rack) };
        let mut out: [Vec<f32>; 2] = Default::default();
        let mut rest = (seconds * self.rate) as usize;
        while rest > 0 {
            let count = rest.min(512);
            rest -= count;
            self.host += 1;
            let mut sum = [vec![0f32; count], vec![0f32; count]];
            for deck in 0..DECKS as u32 {
                let (mut left, mut right) = (vec![0.; count], vec![0.; count]);
                let (l, r, n) = (left.as_mut_ptr(), right.as_mut_ptr(), count as u32);
                unsafe {
                    if nu_rack_render(self.rack, deck, self.host, n, l, r) {
                        nu_rack_filter(self.rack, deck, n, l, r);
                        nu_rack_strip(self.rack, deck, n, l, r);
                    }
                }
                sum[0].iter_mut().zip(left).for_each(|(a, b)| *a += b);
                sum[1].iter_mut().zip(right).for_each(|(a, b)| *a += b);
            }
            if self.bus {
                let (mut left, mut right) = (vec![0.; count], vec![0.; count]);
                unsafe { bus::nu_rack_bus(self.rack, count as u32, left.as_mut_ptr(), right.as_mut_ptr()) };
                sum[0].iter_mut().zip(left).for_each(|(a, b)| *a += b);
                sum[1].iter_mut().zip(right).for_each(|(a, b)| *a += b);
                let (mut left, mut right) = (vec![0.; count], vec![0.; count]);
                if unsafe { phones::nu_rack_heard(self.rack, false, left.as_mut_ptr(), right.as_mut_ptr(), count) } > 0 {
                    self.ears[0].extend(left);
                    self.ears[1].extend(right);
                }
            }
            for (out, sum) in out.iter_mut().zip(sum) {
                out.extend(sum);
            }
        }
        out
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        unsafe {
            drop(Box::from_raw(self.rack));
            self.reels.iter().for_each(|reel| nu_reel_release(*reel));
        }
    }
}

fn session(bus: bool, more: bool) -> [Vec<f32>; 2] {
    let mut desk = Desk::new(48000., bus);
    let mut seeds = [11, 12];
    for deck in 0..2 {
        desk.load(deck, deck + 1, 12., &mut |_| noise(&mut seeds[deck as usize]) * 0.4);
        desk.send(deck, 10, 0, [0.5, 0., 0.]);
        desk.send(deck, 0, 0, [0.; 3]);
    }
    let mut out = desk.run(1.5);
    if more {
        unsafe { phones::nu_rack_listen(desk.rack, false, true) };
        desk.send(0, 22, 0, [0.5, 0., 0.]);
        desk.send(0, 23, 0, [0.3, 0.7, 1.]);
        for unit in 0..5 {
            desk.send(0, 20, unit, [unit as f64, 1., 0.9]);
        }
    }
    for (code, value) in [(4, 1.04), (12, 0.4), (2, 5.), (10, 0.3), (1, 0.), (0, 0.)] {
        desk.send(1, code, 0, [value, 0., 0.]);
        for (out, next) in out.iter_mut().zip(desk.run(0.9)) {
            out.extend(next);
        }
    }
    out
}

#[test]
fn everything_off_is_the_same_sound_to_the_bit() {
    let plain = session(false, false);
    assert!(plain[0].iter().any(|x| *x != 0.));
    assert_eq!(plain, session(true, false));
    assert_eq!(plain, session(true, true));
}

#[test]
fn a_master_effect_takes_over_without_a_step() {
    let mut desk = Desk::new(48000., true);
    let wave = |t: f64| (0.4 * (t * TAU * 200.).sin()) as f32;
    for deck in 0..2 {
        desk.load(deck, 1, 20., &mut { wave });
        desk.send(deck, 10, 0, [0.5, 0., 0.]);
        desk.send(deck, 0, 0, [0.; 3]);
    }
    let mut out = desk.run(1.)[0].clone();
    let clean = out.clone();
    desk.send(0, 20, 4, [1., 1., 0.]);
    desk.send(0, 21, 4, [1., 0., 0.]);
    out.extend(&desk.run(1.)[0]);
    desk.send(0, 21, 4, [0., 0., 0.]);
    out.extend(&desk.run(3.)[0]);
    assert!(bend(&out[2000..]) < 1.5 * bend(&clean[2000..]) + 1e-4);
    for part in [&out[48000..90000], &out[200000..]] {
        assert!((rms(part) - rms(&clean[2000..])).abs() < 1e-3);
    }
}

#[test]
fn tails_ring_after_the_deck_stops() {
    let mut desk = Desk::new(48000., true);
    let mut seed = 4;
    desk.load(0, 1, 20., &mut |_| noise(&mut seed) * 0.4);
    desk.send(0, 0, 0, [0.; 3]);
    desk.send(0, 20, 0, [0., 0.5, 0.6]);
    desk.send(0, 21, 0, [1., 0., 0.]);
    desk.run(2.);
    desk.send(0, 1, 0, [0.; 3]);
    desk.send(0, 21, 0, [0.; 3]);
    let tail = &desk.run(1.)[0];
    assert!(rms(&tail[12000..20000]) > 0.02);
    assert!(unsafe { bus::nu_rack_ringing(desk.rack) });
    desk.run(20.);
    assert!(!unsafe { bus::nu_rack_ringing(desk.rack) });
    assert!(desk.run(0.1)[0].iter().all(|x| *x == 0.));
}

#[test]
fn headphones_follow_cue_mix_level_and_split() {
    let hear = |fader: f64, mix: f64, level: f64, split: f64| {
        let mut desk = Desk::new(48000., true);
        desk.load(0, 1, 5., &mut |t| (0.4 * (t * TAU * 480.).sin()) as f32);
        desk.load(1, 2, 5., &mut |t| (0.4 * (t * TAU * 1200.).sin()) as f32);
        for deck in 0..2 {
            desk.send(deck, 0, 0, [0.; 3]);
        }
        desk.send(0, 10, 0, [fader, 0., 0.]);
        desk.send(1, 10, 0, [0.5, 0., 0.]);
        desk.send(0, 22, 0, [0.5, 0., 0.]);
        desk.send(0, 23, 0, [mix, level, split]);
        unsafe { phones::nu_rack_listen(desk.rack, false, true) };
        let out = desk.run(2.);
        [&desk.ears[0], &desk.ears[1], &out[0], &out[1]].map(|side| {
            let part = &side[48000..];
            [480., 1200.].map(|hertz| (residue(part, 48000., hertz).0 * 1000.).round() / 1000.)
        })
    };
    assert_eq!(hear(0., 0., 1., 0.), [[0.2, 0.], [0.2, 0.], [0., 0.2], [0., 0.2]]);
    assert_eq!(hear(0.5, 1., 1., 0.), [[0.2, 0.2]; 4]);
    assert_eq!(hear(0., 0.5, 0.5, 1.), [[0.1, 0.], [0., 0.1], [0., 0.2], [0., 0.2]]);
    assert_eq!(hear(0., 0., 0.5, 2.)[2..], [[0.1, 0.], [0., 0.2]]);
}

#[test]
#[ignore]
fn effect_cost() {
    for kind in Kind::ALL {
        let mut play = Play::new(48000.);
        let mut seed = 3;
        let hiss: Vec<f32> = (0..48000).map(|_| noise(&mut seed) * 0.4).collect();
        play.unit.choose(kind, 1., 0.7);
        play.unit.switch(true);
        let (mut left, mut right) = (hiss.clone(), hiss.clone());
        let mut most = 0f64;
        let clock = std::time::Instant::now();
        for lap in 0..20 {
            for (n, (l, r)) in left.chunks_mut(512).zip(right.chunks_mut(512)).enumerate() {
                l.copy_from_slice(&hiss[..l.len()]);
                r.copy_from_slice(&hiss[..r.len()]);
                let one = std::time::Instant::now();
                play.unit.render(l, r, Beat { frames: 23040., at: Some((lap * 48000 + n * 512) as f64 / 23040.) });
                most = most.max(one.elapsed().as_secs_f64());
            }
        }
        let share = clock.elapsed().as_secs_f64() / 20. * 100.;
        println!("{kind:?} {share:.3} % of one core, longest block {:.0} us of 10667", most * 1e6);
        assert!(share < 1.);
    }
}

#[test]
#[ignore]
fn everything_on_cost() {
    for (name, all) in [("off", false), ("all five effects, headphones and recording", true)] {
        let mut desk = Desk::new(48000., true);
        let mut seed = 2;
        for deck in 0..4 {
            desk.load(deck, deck + 1, 65., &mut |_| noise(&mut seed) * 0.3);
            desk.send(deck, 0, 0, [0.; 3]);
        }
        if all {
            unsafe { phones::nu_rack_listen(desk.rack, false, true) };
            desk.send(0, 22, 0, [0.5, 0., 0.]);
            for unit in 0..5 {
                desk.send(0, 20, unit, [[0., 1., 4., 2., 1.][unit as usize], 1., 0.7]);
                desk.send(0, 21, unit, [1., 0., 0.]);
            }
        }
        desk.run(1.);
        let clock = std::time::Instant::now();
        desk.run(60.);
        println!("{name}: {:.2} % of one core", clock.elapsed().as_secs_f64() / 60. * 100.);
    }
}

fn tone(hertz: f64) -> impl FnMut(f64) -> f32 {
    move |t| (0.4 * (t * TAU * hertz).sin()) as f32
}

fn levels(side: &[f32], tones: &[f64]) -> Vec<f64> {
    let part = &side[side.len() - 48000..];
    tones.iter().map(|hertz| (residue(part, 48000., *hertz).0 * 100.).round() / 100.).collect()
}

impl Desk {
    fn sample(&mut self, rate: f64, seconds: f64, wave: &mut dyn FnMut(f64) -> f32) {
        let data: Vec<f32> = (0..(rate * seconds) as usize).map(|i| wave(i as f64 / rate)).collect();
        let reel = nu_reel_new(data.len(), rate, true);
        for (chunk, part) in data.chunks(CHUNK).enumerate() {
            unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
        }
        self.reels.push(reel);
        unsafe { nu_rack_send(self.rack, 0, 72, 0, 0., 0., 0., reel) };
    }

    fn booth(&self, size: usize) -> Vec<f32> {
        let (mut left, mut right) = (vec![0.; size], vec![0.; size]);
        unsafe { phones::nu_rack_heard(self.rack, true, left.as_mut_ptr(), right.as_mut_ptr(), size) };
        left
    }
}

#[test]
fn a_preview_reaches_only_the_headphones() {
    let mut desk = Desk::new(48000., true);
    unsafe {
        phones::nu_rack_listen(desk.rack, false, true);
        phones::nu_rack_listen(desk.rack, true, true);
    }
    desk.send(0, 64, 0, [1., 0., 0.]);
    desk.load(0, 1, 20., &mut tone(480.));
    desk.send(0, 0, 0, [0.; 3]);
    desk.send(0, 23, 0, [1., 1., 0.]);
    desk.send(0, 77, 0, [0.5, 0., 0.]);
    desk.sample(44100., 9., &mut tone(1200.));
    desk.send(0, 74, 0, [0.5, 0., 0.]);
    desk.send(0, 73, 0, [2., 0., 0.]);
    let out = desk.run(2.);
    assert_eq!(levels(&out[0], &[480., 1200.]), [0.4, 0.]);
    assert_eq!(levels(&desk.ears[0], &[480., 1200.]), [0.4, 0.2]);
    let booth = desk.booth(12000);
    assert!((residue(&booth, 48000., 480.).0 - 0.2).abs() < 0.002 && residue(&booth, 48000., 1200.).0 < 0.001);
    assert!((unsafe { taste::nu_rack_taste(desk.rack) } - 4.).abs() < 0.03);
    desk.ears = Default::default();
    desk.send(0, 1, 0, [0.; 3]);
    desk.run(0.2);
    for at in [1., 5.5, 3.] {
        desk.send(0, 73, 0, [at, 0., 0.]);
        desk.run(0.31);
    }
    desk.send(0, 75, 0, [0.; 3]);
    desk.run(0.2);
    assert!(unsafe { taste::nu_rack_taste(desk.rack) }.is_nan());
    let ears = &desk.ears[0][4800..];
    assert!(bend(ears) < 0.2 * (TAU * 1200. / 48000.).powi(2) as f32 * 1.6, "{}", bend(ears));
    assert!(ears[ears.len() - 4800..].iter().all(|x| *x == 0.));
}

#[test]
fn a_preview_without_headphones_never_meets_a_playing_deck() {
    let mut desk = Desk::new(48000., true);
    desk.load(0, 1, 20., &mut tone(480.));
    desk.sample(48000., 9., &mut tone(1200.));
    desk.send(0, 74, 0, [0.5, 0., 0.]);
    desk.send(0, 73, 0, [0., 0., 0.]);
    assert!(desk.run(0.5)[0].iter().all(|x| *x == 0.));
    desk.send(0, 73, 0, [0., 1., 0.]);
    assert_eq!(levels(&desk.run(1.5)[0], &[480., 1200.]), [0., 0.2]);
    desk.send(0, 0, 0, [0.; 3]);
    let out = desk.run(1.5);
    assert_eq!(levels(&out[0], &[480., 1200.]), [0.4, 0.]);
    assert!(unsafe { taste::nu_rack_taste(desk.rack) }.is_nan());
    desk.send(0, 73, 0, [0., 1., 0.]);
    assert_eq!(levels(&desk.run(1.5)[0], &[480., 1200.]), [0.4, 0.]);
}

#[test]
fn a_preview_in_worn_headphones_plays_over_a_quieter_mix() {
    let mut desk = Desk::new(48000., true);
    unsafe { phones::nu_rack_listen(desk.rack, true, true) };
    desk.load(0, 1, 30., &mut tone(480.));
    desk.sample(48000., 20., &mut tone(1200.));
    desk.send(0, 74, 0, [0.5, 0., 0.]);
    desk.send(0, 77, 0, [0.5, 0., 0.]);
    desk.send(0, 0, 0, [0.; 3]);
    desk.run(0.2);
    desk.send(0, 73, 0, [1., 2., 0.]);
    assert_eq!(levels(&desk.run(2.)[0], &[480., 1200.]), [0.14, 0.13]);
    let booth = desk.booth(12000);
    assert!((residue(&booth, 48000., 480.).0 - 0.2).abs() < 0.002 && residue(&booth, 48000., 1200.).0 < 0.001);
    desk.send(0, 75, 0, [0.; 3]);
    assert_eq!(levels(&desk.run(2.)[0], &[480., 1200.]), [0.4, 0.]);
    desk.send(0, 1, 0, [0.; 3]);
    desk.run(0.2);
    desk.send(0, 73, 0, [1., 2., 0.]);
    assert_eq!(levels(&desk.run(1.5)[0], &[480., 1200.]), [0., 0.2]);
    desk.send(0, 0, 0, [0.; 3]);
    assert_eq!(levels(&desk.run(2.)[0], &[480., 1200.]), [0.4, 0.]);
    assert!(unsafe { taste::nu_rack_taste(desk.rack) }.is_nan());
}

#[test]
fn a_reopened_master_starts_without_preview_tail_or_ducking() {
    let first = |preview: bool, stop: bool| {
        let mut desk = Desk::new(48000., true);
        desk.load(0, 1, 2., &mut tone(480.));
        desk.send(0, 0, 0, [0.; 3]);
        if preview {
            desk.sample(48000., 2., &mut |_| 0.4);
            desk.send(0, 73, 0, [0., 2., 0.]);
        }
        desk.run(0.3);
        if stop {
            desk.send(0, 75, 0, [0.; 3]);
            unsafe { nu_rack_commit(desk.rack); nu_rack_settle(desk.rack, desk.host + 1) };
        }
        unsafe { nu_rack_open(desk.rack, 48000.) };
        let out = desk.run(0.1);
        assert!(unsafe { taste::nu_rack_taste(desk.rack) }.is_nan());
        out
    };
    for stop in [false, true] {
        let dry = first(false, stop);
        assert!(dry == first(true, stop));
    }
}

#[test]
fn a_short_read_keeps_only_the_valid_prefix_until_refilled() {
    let reel = Reel::new(CHUNK + 6, 44100., true);
    for chunk in 0..2 {
        let count = if chunk == 0 { CHUNK } else { 6 };
        let full = vec![0.25; count];
        unsafe {
            reel.fill(chunk, &full, &full);
            reel.evict(chunk);
            reel.fill(chunk, &[0.5; 3], &[0.5; 3]);
            assert!(!nu_reel_ready(&reel, chunk));
        }
        let at = (chunk * CHUNK) as f64;
        assert!(reel.has(at, at + 2.) && !reel.has(at, at + 3.));
        let (mut left, mut right) = ([0.; 4], [0.; 4]);
        reel.take(&Head::default(), at as i64, &mut left, &mut right);
        assert_eq!(left, [0.5, 0.5, 0.5, 0.]);
        assert_eq!(left, right);
        unsafe {
            reel.fill(chunk, &full, &full);
            assert!(nu_reel_ready(&reel, chunk));
        }
        assert_eq!(reel.frame(at as i64 + 3), [0.25; 2]);
    }
}

#[test]
fn pulled_headphones_never_send_the_preview_to_the_speakers() {
    for (open, busy) in [(0., true), (0., false), (1., true), (1., false)] {
        let mut desk = Desk::new(48000., true);
        if busy {
            desk.load(0, 1, 20., &mut tone(480.));
            desk.send(0, 0, 0, [0.; 3]);
        }
        unsafe { phones::nu_rack_listen(desk.rack, false, true) };
        desk.sample(44100., 9., &mut |_| 0.4);
        desk.send(0, 74, 0, [1., 0., 0.]);
        desk.send(0, 73, 0, [2., open, 0.]);
        desk.run(0.5);
        unsafe { phones::nu_rack_listen(desk.rack, false, false) };
        let out = desk.run(0.3);
        let mean = out[0].iter().sum::<f32>() / out[0].len() as f32;
        assert!(mean.abs() < 1e-3 && (busy || out[0].iter().all(|x| *x == 0.)), "{open} {busy} {mean}");
        assert!(unsafe { taste::nu_rack_taste(desk.rack) }.is_nan());
        desk.sample(44100., 9., &mut |_| 0.4);
        desk.send(0, 73, 0, [2., 0., 0.]);
        assert!(busy || desk.run(0.2)[0].iter().all(|x| *x == 0.));
    }
}

#[test]
fn a_preview_of_any_rate_plays() {
    for rate in [8000., 44100., 96000., 192000., 384000., 768000.] {
        let mut desk = Desk::new(44100., true);
        desk.sample(rate, 2., &mut tone(1200.));
        desk.send(0, 74, 0, [0.5, 0., 0.]);
        desk.send(0, 73, 0, [0.2, 1., 0.]);
        let out = desk.run(1.3);
        let part = &out[0][out[0].len() - 44100..];
        assert!((residue(part, 44100., 1200.).0 - 0.2).abs() < 0.002, "{rate} {}", residue(part, 44100., 1200.).0);
        desk.send(0, 75, 0, [0.; 3]);
        desk.run(0.1);
    }
}

#[test]
fn the_end_of_a_preview_is_silent() {
    let mut desk = Desk::new(48000., true);
    desk.sample(44100., 1., &mut tone(1200.));
    desk.send(0, 73, 0, [0.5, 1., 0.]);
    desk.run(1.);
    assert!(unsafe { taste::nu_rack_taste(desk.rack) }.is_nan());
    assert!(desk.run(0.2)[0].iter().all(|x| *x == 0.));
    desk.send(0, 73, 0, [7., 1., 0.]);
    assert!(desk.run(0.2)[0].iter().all(|x| x.abs() < 1e-3));
}

#[test]
fn the_microphone_talks_over_the_music_but_stays_out_of_the_booth() {
    let speak = |booth: f64, over: f64, on: f64| {
        let mut desk = Desk::new(48000., true);
        let ticks = phones::ticks();
        unsafe { phones::nu_rack_listen(desk.rack, true, true) };
        desk.send(0, 64, 0, [1., 0., 0.]);
        desk.send(0, 77, 0, [1., 0., 0.]);
        desk.load(0, 1, 20., &mut tone(480.));
        desk.send(0, 0, 0, [0.; 3]);
        desk.send(0, 76, 0, [on, over, booth]);
        let voice: Vec<f32> = (0..48000 * 4).map(|i| (0.25 * (i as f64 / 48000. * TAU * 1200.).sin()) as f32).collect();
        let (mut out, mut made) = (vec![], 0);
        for block in 0..4 * 48000 / 512 {
            let host = 1_000_000 + (block as f64 * 512. / 48000. / ticks) as u64;
            let from = host - (0.012 / ticks) as u64;
            unsafe { mic::nu_rack_say(desk.rack, from, 48000., voice[made..].as_ptr(), 512) };
            made += 512;
            desk.host = host - 1;
            out.extend(desk.run(512. / 48000. + 1e-9)[0].clone());
        }
        let booth = desk.booth(12000);
        [levels(&out, &[480., 1200.]), [480., 1200.].map(|hertz| (residue(&booth, 48000., hertz).0 * 100.).round() / 100.).to_vec()]
    };
    assert_eq!(speak(0., 1., 1.), [[0.1, 0.25], [0.1, 0.]]);
    assert_eq!(speak(1., 0., 1.), [[0.4, 0.25], [0.4, 0.25]]);
    assert_eq!(speak(0., 1., 0.), [[0.4, 0.], [0.4, 0.]]);
}

#[test]
fn a_cue_before_the_eq_keeps_what_the_knobs_take_away() {
    let hear = |early: f64| {
        let mut desk = Desk::new(48000., true);
        desk.load(0, 1, 5., &mut tone(60.));
        desk.send(0, 0, 0, [0.; 3]);
        desk.send(0, 17, 0, [0., 0., -24.]);
        desk.send(0, 18, 0, [1., 0., 0.]);
        desk.send(0, 22, 0, [0.5, 0., 0.]);
        desk.send(0, 23, 0, [0., 1., 0.]);
        desk.send(0, 78, 0, [early, 0., 0.]);
        unsafe { phones::nu_rack_listen(desk.rack, false, true) };
        desk.run(2.);
        levels(&desk.ears[0], &[60.])[0]
    };
    assert_eq!(hear(1.), 0.2);
    assert!(hear(0.) < 0.02);
}
