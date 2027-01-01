use super::super::{bus, nu_rack_clipped, nu_rack_commit, nu_rack_filter, nu_rack_head, nu_rack_new, nu_rack_open, nu_rack_render, nu_rack_send, nu_rack_strip};
use super::super::{nu_reel_fill, nu_reel_new, nu_reel_release, phones, Reel, CHUNK, DECKS};
use super::*;
use std::f64::consts::{PI, TAU};
use std::ptr::null_mut;

const RATES: [f64; 5] = [44100., 48000., 88200., 96000., 192000.];

fn db(x: f64) -> f64 {
    20. * x.max(1e-12).log10()
}

fn noise(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 40) as f32 / (1 << 23) as f32 - 1.
}

fn bend(x: &[f32]) -> f32 {
    x.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs()).fold(0., f32::max)
}

fn ready(rate: f64, on: bool) -> Limiter {
    let mut limiter = Limiter::new(rate);
    limiter.aim(on as u8 as f64);
    limiter
}

fn run(limiter: &mut Limiter, block: usize, left: &[f32], right: &[f32]) -> ([Vec<f32>; 2], Vec<f32>) {
    let mut out = [left.to_vec(), right.to_vec()];
    let mut cuts = vec![];
    let [a, b] = &mut out;
    for (a, b) in a.chunks_mut(block).zip(b.chunks_mut(block)) {
        cuts.push(limiter.render(a, b).1);
    }
    (out, cuts)
}

fn residue(x: &[f32], rate: f64, hertz: f64) -> f64 {
    let share = 2. / x.len() as f64;
    let wave = |i: usize| (TAU * hertz * i as f64 / rate).sin_cos();
    let (s, c) = x.iter().enumerate().fold((0., 0.), |(s, c), (i, x)| {
        let (sin, cos) = wave(i);
        (s + *x as f64 * sin * share, c + *x as f64 * cos * share)
    });
    let rest: f64 = x.iter().enumerate().map(|(i, x)| (*x as f64 - s * wave(i).0 - c * wave(i).1).powi(2)).sum();
    db((rest * share).sqrt() / s.hypot(c))
}

fn loud(rate: f64, size: usize) -> Vec<(&'static str, Vec<f32>)> {
    let mut seed = 77;
    let mut hiss = || noise(&mut seed);
    let wave = |make: &mut dyn FnMut(f64) -> f64| -> Vec<f32> { (0..size).map(|i| make(i as f64 / rate) as f32).collect() };
    let saw = |t: f64, hertz: f64| 2. * (t * hertz).fract() - 1.;
    let mut low = 0f64;
    vec![
        ("tone between the samples", wave(&mut |t| 2. * (TAU * rate / 4. * t + PI / 4.).sin())),
        ("tone at 0.43 of the rate", wave(&mut |t| 2. * (TAU * rate * 0.43 * t).sin())),
        ("50 Hz", wave(&mut |t| 2. * (TAU * 50. * t).sin())),
        ("sweep", wave(&mut |t| 2.5 * (TAU * 20. * (t * 5.).exp2().min(1000.) * t).sin())),
        ("saws and a kick", wave(&mut |t| {
            let beat = t % 0.345;
            0.7 * (saw(t, 110.) + saw(t, 110.7)) + 1.4 * (-beat * 30.).exp() * (TAU * (50. * beat + 6. * (1. - (-beat * 60.).exp()))).sin()
        })),
        ("square", wave(&mut |t| 1.6 * saw(t, 441.).signum())),
        ("noise", wave(&mut |_| 2. * hiss() as f64)),
        ("clipped noise", {
            let mut seed = 5;
            wave(&mut |_| {
                low += (noise(&mut seed) as f64 - low) * 0.6;
                (low * 4.).clamp(-1., 1.) * 1.8
            })
        }),
        ("single samples", (0..size).map(|i| if i % 977 == 0 { 3. } else { 0. }).collect()),
        ("steps of 12 dB", wave(&mut |t| if (t * 7.).fract() < 0.5 { 0.5 } else { 2. } * (TAU * 1000. * t).sin())),
    ]
}

#[test]
fn nothing_goes_over_the_ceiling() {
    for rate in RATES {
        let size = (rate * 0.6) as usize;
        for (name, wave) in loud(rate, size) {
            let other: Vec<f32> = wave.iter().map(|x| x * -0.7).collect();
            let (out, cuts) = run(&mut ready(rate, true), 471, &wave, &other);
            let samples = out.iter().flatten().fold(0f32, |a, x| a.max(x.abs()));
            println!("{rate} {name}: in {:+.2} dB, out {:.3} dBFS, most {:.1} dB", db(peak(&wave) as f64), db(samples as f64), db(1. - peak(&cuts) as f64));
            assert!(samples <= CEILING, "{rate} {name} {samples}");
        }
    }
}

#[test]
fn quiet_music_and_off_are_the_same_bits_a_moment_later() {
    for rate in RATES {
        for block in [1, 64, 471, 512, 2048] {
            let mut seed = 9;
            let size = if block == 1 { 3000 } else { 30000 };
            let left: Vec<f32> = (0..size).map(|i| noise(&mut seed) * if i % 5000 < 2500 { 1. } else { 1e-6 }).collect();
            let right: Vec<f32> = (0..size).map(|i| (1.5 * (i as f64 * 0.01).sin()).clamp(-1., 1.) as f32).collect();
            let hot: Vec<f32> = left.iter().enumerate().map(|(i, x)| if i % 999 == 7 { f32::NAN } else { x * 9. }).collect();
            let lag = ready(rate, true).lag;
            assert!(lag as f64 / rate < 0.0013);
            for (on, wave) in [(true, &left), (false, &left), (false, &hot)] {
                let (out, cuts) = run(&mut ready(rate, on), block, wave, &right);
                for (out, dry) in out.iter().zip([wave, &right]) {
                    assert!(out[..lag].iter().all(|x| *x == 0.));
                    assert!(out[lag..].iter().zip(dry).all(|(a, b)| a.to_bits() == b.to_bits()), "{rate} {block} {on}");
                }
                assert!(cuts.iter().all(|x| *x == 0.));
            }
        }
    }
}

#[test]
fn the_block_size_does_not_matter() {
    let wave = &loud(48000., 40000)[4].1;
    let whole = run(&mut ready(48000., true), 40000, wave, wave).0;
    for block in [64, 333, 512] {
        assert_eq!(run(&mut ready(48000., true), block, wave, wave).0, whole);
    }
}

#[test]
fn switching_makes_no_click_and_moves_nothing() {
    for rate in [44100., 48000., 96000.] {
        for (level, hertz) in [(1.4, 200.), (1.9, 60.), (1., 200.)] {
            let wave: Vec<f32> = (0..(rate * 4.) as usize).map(|i| (level * (TAU * hertz * i as f64 / rate).sin()) as f32).collect();
            let mut limiter = ready(rate, false);
            let mut out = vec![];
            for (n, part) in wave.chunks(512).enumerate() {
                if n % 60 == 30 {
                    limiter.aim(if limiter.on { 0. } else { 1. });
                }
                out.extend(run(&mut limiter, 512, part, part).0[0].iter());
            }
            let (calm, most) = (bend(&wave), bend(&out[limiter.lag..]));
            println!("{rate} {hertz} Hz at {level}: bend {calm:.6} dry, {most:.6} switched");
            assert!(most < calm * 1.05 + 1e-4 * (48000. / rate) as f32, "{rate} {level} {most} {calm}");
            let lag = limiter.lag;
            if level <= 1. {
                assert!(out[lag..].iter().zip(&wave).all(|(a, b)| a == b));
            }
            let turns = |x: &[f32]| x.windows(2).enumerate().filter(|(_, w)| w[0] < 0. && w[1] >= 0.).map(|(i, _)| i).collect::<Vec<_>>();
            let (dry, wet) = (turns(&wave), turns(&out[lag..]));
            assert!(dry.iter().zip(&wet).all(|(a, b)| a == b));
        }
    }
}

#[test]
fn silence_rests_and_broken_samples_pass_by() {
    let mut limiter = ready(48000., true);
    let quiet = vec![0f32; 512];
    let beep: Vec<f32> = (0..512).map(|i| (i as f32 * 0.3).sin() * 3.).collect();
    let mut step = |wave: &[f32]| {
        let (mut left, mut right) = (wave.to_vec(), wave.to_vec());
        let alive = limiter.render(&mut left, &mut right).0;
        (alive, left)
    };
    assert_eq!(step(&quiet), (false, quiet.clone()));
    assert!(step(&beep).0);
    let (alive, tail) = step(&quiet);
    assert!(alive && tail[..60].iter().any(|x| *x != 0.) && tail[60..].iter().all(|x| *x == 0.));
    assert_eq!(step(&quiet), (false, quiet.clone()));

    let clean: Vec<f32> = (0..96000).map(|i| (1.5 * (TAU * 100. * i as f64 / 48000.).sin()) as f32).collect();
    let mut hurt = clean.clone();
    for (at, bad) in [(1000, f32::NAN), (1001, f32::INFINITY), (2000, f32::NEG_INFINITY), (3000, 1e30), (3001, f32::MIN), (4000, 1e-42)] {
        hurt[at] = bad;
    }
    let out = run(&mut ready(48000., true), 512, &hurt, &clean).0;
    assert!(out.iter().flatten().all(|x| x.is_finite() && x.abs() <= CEILING));
    let fine = run(&mut ready(48000., true), 512, &clean, &clean).0;
    let away = |at: usize| out[0][at..at + 2000].iter().zip(&fine[0][at..]).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
    println!("after broken samples: {:.4} away at once, {:.4} after a second", away(5000), away(50000));
    assert!(away(50000) < 0.01);
}

#[test]
fn a_bass_stays_clean_and_a_hit_is_soon_over() {
    let rate = 48000.;
    for hertz in [40., 55., 80.] {
        for over in [3., 6.] {
            let level = 10f64.powf(over / 20.);
            let wave: Vec<f32> = (0..96000).map(|i| (level * (TAU * hertz * i as f64 / rate).sin()) as f32).collect();
            let out = run(&mut ready(rate, true), 512, &wave, &wave).0;
            let cut: Vec<f32> = wave.iter().map(|x| x.clamp(-1., 1.)).collect();
            let (early, late) = (residue(&out[0][2400..2400 + 9600], rate, hertz), residue(&out[0][48000..96000], rate, hertz));
            println!("{hertz} Hz {over} dB over: clipped {:.1} dB, limited {early:.1} dB at first, {late:.1} dB later", residue(&cut[48000..], rate, hertz));
            assert!(early < -34. && late < -50.);
        }
    }
    let tone = |i: usize| 0.4 * (TAU * 700. * i as f64 / rate).sin();
    let hit = |i: usize| if (24000..24240).contains(&i) { 1.6 * (TAU * 100. * (i - 24000) as f64 / rate).sin() } else { 0. };
    let wave: Vec<f32> = (0..96000).map(|i| (tone(i) + hit(i)) as f32).collect();
    let out = run(&mut ready(rate, true), 512, &wave, &wave).0;
    let level = |ms: usize| {
        let at = 24000 + 60 + ms * 48;
        out[0][at..at + 960].iter().zip(&wave[at - 60..]).map(|(a, b)| (a * b) as f64).sum::<f64>() / wave[at - 60..at + 900].iter().map(|b| (b * b) as f64).sum::<f64>()
    };
    println!("after a 5 ms hit: {:.2} dB at 50 ms, {:.2} dB at 150 ms, {:.2} dB at 600 ms", db(level(50)), db(level(150)), db(level(600)));
    assert!(db(level(150)) > -1.2 && db(level(600)) > -0.8);
}

struct Desk {
    rack: *mut Rack,
    reels: Vec<*mut Reel>,
    host: u64,
    ears: Vec<f32>,
}

impl Desk {
    const RATE: f64 = 48000.;
    const PACE: u64 = 1_000_000_000;

    fn new() -> Self {
        let rack = nu_rack_new();
        unsafe { nu_rack_open(rack, Self::RATE) };
        Desk { rack, reels: vec![], host: Self::PACE, ears: vec![] }
    }

    fn send(&self, deck: u32, code: u32, value: [f64; 3]) {
        unsafe { nu_rack_send(self.rack, deck, code, 0, value[0], value[1], value[2], null_mut()) };
    }

    fn load(&mut self, deck: u32, seconds: f64, wave: &mut dyn FnMut(f64) -> f32) {
        let frames = (Self::RATE * seconds) as usize;
        let reel = nu_reel_new(frames, Self::RATE, true);
        let data: Vec<f32> = (0..frames).map(|i| wave(i as f64 / Self::RATE)).collect();
        for (chunk, part) in data.chunks(CHUNK).enumerate() {
            unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
        }
        self.reels.push(reel);
        unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
        self.send(deck, 0, [0.; 3]);
    }

    fn run(&mut self, seconds: f64) -> Vec<f32> {
        unsafe { nu_rack_commit(self.rack) };
        let mut out = vec![];
        for _ in 0..(seconds * Self::RATE) as usize / 512 {
            let mut sum = vec![0f32; 512];
            for deck in 0..=DECKS as u32 {
                let (mut left, mut right) = (vec![0.; 512], vec![0.; 512]);
                let (l, r, n) = (left.as_mut_ptr(), right.as_mut_ptr(), 512);
                unsafe {
                    if deck == DECKS as u32 {
                        bus::nu_rack_bus(self.rack, n, l, r);
                    } else if nu_rack_render(self.rack, deck, self.host, n, l, r) {
                        nu_rack_filter(self.rack, deck, n, l, r);
                        nu_rack_strip(self.rack, deck, n, l, r);
                    }
                }
                sum.iter_mut().zip(left).for_each(|(a, b)| *a += b);
            }
            out.extend(sum);
            let (mut left, mut right) = (vec![0.; 512], vec![0.; 512]);
            if unsafe { phones::nu_rack_heard(self.rack, false, left.as_mut_ptr(), right.as_mut_ptr(), 512) } > 0 {
                self.ears.extend(left);
            }
            self.host += self.span(512);
        }
        out
    }

    fn span(&self, frames: u64) -> u64 {
        (frames as f64 / Self::RATE / unsafe { (*self.rack).ticks }) as u64
    }

    fn at(&self, deck: u32) -> f64 {
        let mut at = f64::NAN;
        unsafe { nu_rack_head(self.rack, deck, self.host, 0, &mut at) };
        at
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

#[test]
fn the_whole_desk_moves_by_one_constant() {
    let play = |state: Option<f64>, gain: f64| {
        let mut desk = Desk::new();
        if let Some(state) = state {
            desk.send(0, 64, [state, 0., 0.]);
        }
        let mut seeds = [3, 4];
        for deck in 0..2 {
            desk.load(deck, 12., &mut |_| noise(&mut seeds[deck as usize]) * 0.5);
            desk.send(deck, 10, [gain, 0., 0.]);
        }
        let mut out = desk.run(1.);
        for (code, value) in [(4, 1.04), (12, 0.4), (2, 5.), (10, 0.3), (1, 0.), (0, 0.)] {
            desk.send(1, code, [value, 0., 0.]);
            out.extend(desk.run(0.5));
        }
        (out, desk.at(0))
    };
    let (dry, there) = play(None, 0.25);
    for state in [0., 1.] {
        let (wet, at) = play(Some(state), 0.25);
        assert!(wet[..60].iter().all(|x| *x == 0.));
        assert!(wet[60..].iter().zip(&dry).all(|(a, b)| a.to_bits() == b.to_bits()), "{state}");
        assert!(((there - at) * Desk::RATE - 60.).abs() < 0.01, "{}", (there - at) * Desk::RATE);
    }
    let (wet, _) = play(Some(1.), 1.);
    assert!(play(None, 1.).0.iter().any(|x| x.abs() > 1.));
    assert!(wet.iter().all(|x| x.abs() <= CEILING));
}

#[test]
fn headphones_stay_on_the_master() {
    for mix in [0., 1., 0.5] {
        let hear = |state: f64| {
            let mut desk = Desk::new();
            desk.send(0, 64, [state, 0., 0.]);
            let mut seed = 6;
            desk.load(0, 4., &mut |_| noise(&mut seed) * 0.25);
            desk.send(0, 22, [1., 0., 0.]);
            desk.send(0, 23, [mix, 1., 0.]);
            unsafe { phones::nu_rack_listen(desk.rack, false, true) };
            let out = desk.run(1.);
            (out, desk.ears.clone())
        };
        let (dry, near) = hear(-1.);
        let (wet, far) = hear(1.);
        for (a, b) in [(&dry, &wet), (&near, &far)] {
            assert!(b[24060..].iter().zip(&a[24000..]).all(|(a, b)| (a - b).abs() < 1e-6), "{mix}");
        }
        if mix != 0.5 {
            assert!(far[24000..].iter().zip(&wet[24000..]).all(|(a, b)| (a - b).abs() < 1e-5), "{mix}");
        }
    }
}

#[test]
fn the_master_level_moves_only_what_goes_out() {
    let play = |levels: &[f64], split: bool| {
        let mut desk = Desk::new();
        let mut seed = 6;
        desk.load(0, 8., &mut |_| noise(&mut seed) * 0.25);
        desk.send(0, 22, [1., 0., 0.]);
        desk.send(0, 23, [0.5, 1., if split { 2. } else { 0. }]);
        unsafe {
            phones::nu_rack_listen(desk.rack, false, true);
            nu_rack_gauge(desk.rack, true);
        }
        let mut out = vec![];
        for level in levels {
            desk.send(0, 80, [*level, 0., 0.]);
            out.extend(desk.run(1.));
        }
        let mut gauge = [0f32; 7];
        unsafe { nu_rack_master(desk.rack, gauge.as_mut_ptr()) };
        (out, desk.ears.clone(), gauge)
    };
    let (plain, ears, gauge) = play(&[1., 1., 1.], false);
    let (turned, near, shown) = play(&[1., 0.25, 0.], false);
    assert_eq!(gauge, shown);
    assert!(ears.iter().zip(&near).all(|(a, b)| a.to_bits() == b.to_bits()) && ears.len() > 100_000);
    let second = plain.len() / 3;
    assert!(plain[..second].iter().zip(&turned).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!((second * 3 / 2..second * 2).all(|i| (plain[i] * 0.25 - turned[i]).abs() < 1e-6));
    assert!(turned[second * 5 / 2..].iter().all(|x| *x == 0.) && plain[second * 5 / 2..].iter().any(|x| x.abs() > 0.1));
    for i in second..second * 3 {
        let (was, now) = (plain[i - 1], plain[i]);
        assert!((turned[i] - turned[i - 1]).abs() <= (now - was).abs() + 0.01, "{i}");
    }
    let (left, _, _) = play(&[1., 1., 1.], true);
    let (kept, _, _) = play(&[1., 0.25, 0.], true);
    assert!(left.iter().zip(&kept).all(|(a, b)| (a - b).abs() < 1e-5));
    let (plain, _, _) = play(&[1., 1., 1.], false);
    let (back, _, _) = play(&[1., 0.5, 1.], false);
    assert!(back[second * 5 / 2..].iter().zip(&plain[second * 5 / 2..]).all(|(a, b)| a.to_bits() == b.to_bits()));
}

#[test]
fn the_gauge_shows_the_master_and_the_cut() {
    let mut desk = Desk::new();
    desk.send(0, 64, [1., 0., 0.]);
    desk.load(0, 9., &mut |t| (0.7 * (TAU * 100. * t).sin()) as f32);
    desk.load(1, 9., &mut |t| (0.7 * (TAU * 100. * t).sin()) as f32);
    let read = |desk: &Desk| {
        let mut out = [0f32; 7];
        unsafe { nu_rack_master(desk.rack, out.as_mut_ptr()) };
        out
    };
    desk.run(0.5);
    assert_eq!(read(&desk), [0.; 7]);
    unsafe { nu_rack_gauge(desk.rack, true) };
    desk.run(1.);
    let [level, peak, over, _, _, _, cut] = read(&desk);
    assert!((0.67..0.72).contains(&level) && (0.98..=1.).contains(&peak) && over == 0. && (0.28..0.34).contains(&cut), "{level} {peak} {cut}");
    assert!(unsafe { nu_rack_clipped(desk.rack, 0, false) && nu_rack_clipped(desk.rack, 1, true) });
    desk.send(0, 64, [0., 0., 0.]);
    desk.run(1.);
    let [_, peak, over, _, _, _, cut] = read(&desk);
    assert!(peak > 1.35 && over == 1. && cut < 0.001, "{peak} {over} {cut}");
}

#[test]
#[ignore]
fn cost() {
    let size = 48000 * 20;
    let mut seed = 8;
    let loud: Vec<f32> = (0..size).map(|i| noise(&mut seed) * 0.4 + (i as f32 * 0.007).sin()).collect();
    let calm: Vec<f32> = loud.iter().map(|x| x * 0.2).collect();
    let mut limiter = ready(48000., true);
    for (name, wave, on) in [("off", &loud, false), ("quiet", &calm, true), ("limiting", &loud, true)] {
        limiter.aim(on as u8 as f64);
        let (mut left, mut right) = (wave.clone(), wave.clone());
        let mut times = vec![];
        for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
            let clock = std::time::Instant::now();
            limiter.render(l, r);
            times.push(clock.elapsed().as_secs_f64() * 1e6);
        }
        times.sort_by(f64::total_cmp);
        println!("limiter {name}: {:.2} us a block of 512, 99 in 100 under {:.2} us", times[times.len() / 2], times[times.len() * 99 / 100]);
    }
    for (name, state) in [("without the stage", -1.), ("limiter off", 0.), ("limiter on", 1.)] {
        let mut desk = Desk::new();
        desk.send(0, 64, [state, 0., 0.]);
        let mut seed = 2;
        for deck in 0..4 {
            desk.load(deck, 45., &mut |_| noise(&mut seed) * 0.5);
        }
        desk.run(1.);
        let clock = std::time::Instant::now();
        desk.run(40.);
        println!("four decks, {name}: {:.2} us a block of 512", clock.elapsed().as_secs_f64() / (40. * 48000. / 512.) * 1e6);
    }
}
