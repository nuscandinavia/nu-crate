use super::super::stems::nu_stems_fill;
use super::*;
use std::f64::consts::TAU;

const DEPTH: f64 = 6.;
const BEAT: f64 = 0.5;
const STILL: f64 = 0.2;

struct Pair {
    rack: *mut Rack,
    reels: Vec<*mut Reel>,
    host: u64,
    block: usize,
    rate: f64,
}

fn kick(t: f64, beat: f64) -> f64 {
    let t = t.rem_euclid(beat);
    0.6 * (-t / 0.09).exp() * (TAU * (55. * t + 3. * (1. - (-t / 0.02).exp()))).sin()
}

fn tops(t: f64) -> f64 {
    let (hat, snare) = ((t + BEAT / 2.).rem_euclid(BEAT), (t + BEAT / 2.).rem_euclid(2. * BEAT));
    0.3 * (-hat / 0.01).exp() * (TAU * 7100. * t).sin() + 0.5 * (-snare / 0.06).exp() * ((TAU * 210. * snare).sin() + 0.4 * (TAU * 3300. * snare).sin())
}

fn bass(t: f64) -> f64 {
    0.4 * (TAU * 48. * t).sin() * (t.rem_euclid(0.37) / 0.02).min(1.)
}

impl Pair {
    fn new(rate: f64, block: usize) -> Self {
        let rack = nu_rack_new();
        unsafe { nu_rack_open(rack, rate) };
        Pair { rack, reels: vec![], host: 1, block, rate }
    }

    fn usual(block: usize) -> Self {
        let mut pair = Pair::new(44100., block);
        pair.load(0, true, [&|_| 0., &|_| 0., &bass, &|t| kick(t, BEAT) + tops(t)]);
        pair.load(1, true, [&|_| 0., &|_| STILL, &bass, &|t| kick(t + 0.2, BEAT)]);
        for deck in 0..2 {
            pair.send(deck, 19, [0., BEAT, 0.]);
            pair.send(deck, 0, [0.; 3]);
        }
        pair.part(1, 2, 0.);
        pair.part(1, 3, 0.);
        pair.glue(true, DEPTH);
        pair
    }

    fn load(&mut self, deck: u32, stems: bool, parts: [&dyn Fn(f64) -> f64; 4]) {
        let frames = (12. * self.rate) as usize;
        let reel = nu_reel_new(frames, self.rate, true);
        for chunk in 0..frames.div_ceil(CHUNK) {
            let range = chunk * CHUNK..((chunk + 1) * CHUNK).min(frames);
            let sound = |part: usize| -> Vec<i16> { range.clone().map(|at| (parts[part](at as f64 / self.rate) * 32768.).round() as i16).collect() };
            let sounds: [Vec<i16>; 4] = std::array::from_fn(sound);
            let whole: Vec<f32> = (0..range.len()).map(|at| sounds.iter().map(|sound| sound[at] as i32).sum::<i32>() as f32 / 32768.).collect();
            let wide = |part: usize| -> Vec<i16> { sounds[part].iter().flat_map(|x| [*x, *x]).collect() };
            let [vocals, bass, drums] = [0, 2, 3].map(wide);
            unsafe {
                nu_reel_fill(reel, chunk, whole.as_ptr(), whole.as_ptr(), whole.len());
                if stems {
                    nu_stems_fill(reel, chunk, vocals.as_ptr(), bass.as_ptr(), drums.as_ptr());
                }
            }
        }
        self.reels.push(reel);
        unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
    }

    fn send(&self, deck: u32, code: u32, [a, b, c]: [f64; 3]) {
        assert!(unsafe { nu_rack_send(self.rack, deck, code, 0, a, b, c, null_mut()) } > 0);
    }

    fn part(&self, deck: u32, part: usize, level: f64) {
        self.send(deck, 48, [level, part as f64, 1.]);
    }

    fn glue(&self, on: bool, depth: f64) {
        self.send(0, 79, [on as u8 as f64, depth, 0.]);
    }

    fn run(&mut self, seconds: f64) -> [Vec<f32>; 2] {
        unsafe { nu_rack_commit(self.rack) };
        let mut out = [vec![], vec![]];
        let mut left = (seconds * self.rate) as usize;
        while left > 0 {
            let count = self.block.min(left);
            self.host += (24_000_000. * count as f64 / self.rate) as u64;
            for deck in 0..DECKS {
                let mut data = [vec![0f32; count], vec![0f32; count]];
                let [l, r] = &mut data;
                unsafe {
                    nu_rack_render(self.rack, deck as u32, self.host, count as u32, l.as_mut_ptr(), r.as_mut_ptr());
                    nu_rack_strip(self.rack, deck as u32, count as u32, l.as_mut_ptr(), r.as_mut_ptr());
                }
                if let Some(out) = out.get_mut(deck) {
                    out.extend(&data[0]);
                }
            }
            left -= count;
        }
        out
    }

    fn glued(&self) -> u32 {
        unsafe { nu_rack_glued(self.rack, 1) }
    }
}

impl Drop for Pair {
    fn drop(&mut self) {
        unsafe {
            drop(Box::from_raw(self.rack));
            self.reels.iter().for_each(|&reel| nu_reel_release(reel));
        }
    }
}

fn dips(out: &[f32]) -> Vec<f64> {
    out.iter().map(|x| 20. * (*x as f64 / STILL).max(1e-6).log10()).collect()
}

fn lowest(dips: &[f64], rate: f64, from: f64, to: f64) -> f64 {
    dips[(from * rate) as usize..((to * rate) as usize).min(dips.len())].iter().copied().fold(0., f64::min)
}

fn smooth(dips: &[f64]) -> f64 {
    dips[600..].windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0., f64::max)
}

#[test]
fn the_kick_of_one_deck_dips_the_other() {
    for (rate, block) in [(44100., 512), (48000., 480), (96000., 1024)] {
        let mut pair = Pair::new(rate, block);
        pair.load(0, true, [&|_| 0., &|_| 0., &bass, &|t| kick(t, BEAT) + tops(t)]);
        pair.load(1, true, [&|_| 0., &|_| STILL, &bass, &|t| kick(t + 0.2, BEAT)]);
        for deck in 0..2 {
            pair.send(deck, 19, [0., BEAT, 0.]);
            pair.send(deck, 0, [0.; 3]);
        }
        pair.part(1, 2, 0.);
        pair.part(1, 3, 0.);
        pair.glue(true, DEPTH);
        let out = pair.run(5.);
        assert_eq!(pair.glued(), 1);
        let dips = dips(&out[1]);
        for beat in 1..9 {
            let at = beat as f64 * BEAT;
            let deep = lowest(&dips, rate, at, at + 0.012);
            assert!((-DEPTH - 0.05..-0.85 * DEPTH).contains(&deep), "{rate} beat {beat}: {deep:.2} dB");
            assert!(lowest(&dips, rate, at - 0.02, at - 0.007) > -0.2, "{rate} beat {beat}: early");
            let half = lowest(&dips, rate, at + 0.27, at + BEAT - 0.007);
            assert!(half > -1.2, "{rate} beat {beat}: {half:.2} dB after the half beat");
            assert!(lowest(&dips, rate, at + 0.4, at + BEAT - 0.007) > -0.4);
        }
        assert!(smooth(&dips) < 0.06, "{}", smooth(&dips));
    }
}

#[test]
fn the_source_stays_as_it_is() {
    let mut with = Pair::usual(512);
    let mut without = Pair::usual(512);
    without.glue(false, DEPTH);
    let (with, without) = (with.run(3.), without.run(3.));
    assert!(with[0] == without[0]);
    assert!(with[1] != without[1]);
}

#[test]
fn only_a_kick_against_a_deck_without_one() {
    let cases: [(&str, &dyn Fn(&mut Pair)); 12] = [
        ("off", &|pair| pair.glue(false, DEPTH)),
        ("no depth", &|pair| pair.glue(true, 0.)),
        ("drums still on", &|pair| pair.part(1, 3, 1.)),
        ("bass still on", &|pair| pair.part(1, 2, 1.)),
        ("the other's drums off", &|pair| pair.part(0, 3, 0.)),
        ("the other's fader down", &|pair| pair.send(0, 10, [0.; 3])),
        ("the other's low out", &|pair| pair.send(0, 17, [0., 0., -24.])),
        ("the other's high-pass", &|pair| pair.send(0, 12, [0.6, 0., 0.])),
        ("the other stands still", &|pair| pair.send(0, 1, [0.; 3])),
        ("no stems there", &|pair| {
            pair.load(0, false, [&|_| 0., &|_| 0., &bass, &|t| kick(t, BEAT)]);
            pair.send(0, 0, [0.; 3]);
        }),
        ("only hats, snare and bass", &|pair| {
            pair.load(0, true, [&|_| 0., &|_| 0., &bass, &tops]);
            pair.send(0, 0, [0.; 3]);
        }),
        ("a held low note", &|pair| {
            pair.load(0, true, [&|_| 0., &|_| 0., &bass, &|t| 0.5 * (TAU * 55. * t).sin() * (t / 2.).min(1.)]);
            pair.send(0, 0, [0.; 3]);
        }),
    ];
    for (name, set) in cases {
        let mut pair = Pair::usual(512);
        set(&mut pair);
        pair.run(0.3);
        let out = pair.run(3.);
        let mut still = Pair::usual(512);
        still.glue(false, DEPTH);
        let steady = still.run(0.1)[1][4000];
        let bare = name.contains("still on");
        if name.starts_with("only hats") {
            let deep = lowest(&dips(&out[1]), 44100., 0., 3.);
            assert!(deep > -0.6, "{name}: {deep:.2} dB");
        } else if bare {
            let mut plain = Pair::usual(512);
            set(&mut plain);
            plain.glue(false, DEPTH);
            plain.run(0.3);
            assert!(plain.run(3.)[1] == out[1], "{name}");
        } else {
            let odd = out[1].iter().position(|x| *x != steady);
            assert!(odd.is_none(), "{name}: {odd:?} {:.3} dB", lowest(&dips(&out[1]), 44100., 0., 3.));
        }
    }
}

#[test]
fn the_block_size_changes_nothing() {
    let first = Pair::usual(512).run(3.);
    for block in [64, 480, 777, 1024] {
        let other = Pair::usual(block).run(3.);
        let far = first[1].iter().zip(&other[1]).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
        assert!(far < 2e-4, "{block}: {far}");
    }
}

#[test]
fn it_follows_tempo_loops_and_jumps() {
    let heard = |out: &[f32], from: f64| {
        let low = (from * 44100.) as usize;
        let level = out[low..].iter().fold(0f32, |most, x| most.max(x.abs()));
        (low + out[low..].iter().position(|x| x.abs() > level * 0.5).unwrap()) as f64 / 44100.
    };
    let song = |t: f64| kick(t, 1.);
    let start = |set: &dyn Fn(&Pair)| {
        let mut pair = Pair::usual(512);
        pair.load(0, true, [&|_| 0., &|_| 0., &|_| 0., &song]);
        pair.send(0, 0, [0.; 3]);
        set(&pair);
        pair
    };
    let mut fast = start(&|pair| {
        pair.send(0, 4, [1.08, 0., 0.]);
        pair.send(0, 5, [1., 0., 0.]);
    });
    let out = fast.run(6.);
    let dip = dips(&out[1]);
    for beat in 2..6 {
        let at = beat as f64 / 1.08;
        let near = heard(&out[0], at - 0.1);
        assert!((near - at).abs() < 0.03, "{near} {at}");
        assert!(lowest(&dip, 44100., at - 0.005, at + 0.015) < -0.8 * DEPTH, "beat {beat} at a new tempo");
        assert!(lowest(&dip, 44100., at + 0.45, at + 0.85) > -0.3);
    }
    let mut round = start(&|pair| pair.send(0, 6, [0.75, 1.25, 0.]));
    let dip = dips(&round.run(4.)[1]);
    for turn in 0..5 {
        let at = 1. + turn as f64 * 0.5;
        assert!(lowest(&dip, 44100., at - 0.005, at + 0.015) < -0.8 * DEPTH, "turn {turn}");
        assert!(lowest(&dip, 44100., at + 0.32, at + 0.46) > -0.8, "after turn {turn}");
    }
    let mut leap = start(&|pair| pair.send(0, 2, [2.5, 0., 0.]));
    leap.run(0.2);
    leap.send(0, 14, [4., 0.25, 0.]);
    let out = leap.run(1.);
    let dip = dips(&out[1]);
    let (kick, low) = (heard(&out[0], 0.), dip.iter().position(|dip| *dip < -0.5 * DEPTH).unwrap() as f64 / 44100.);
    assert!((-0.012..0.012).contains(&(low - kick)), "kick {kick}, dip {low}");
    let mut back = start(&|pair| pair.send(0, 2, [4.3, 0., 0.]));
    back.send(0, 35, [1., 0., 0.]);
    let dip = dips(&back.run(3.)[1]);
    assert!(dip.iter().all(|dip| dip.is_finite()) && smooth(&dip) < 0.06);
    assert!(lowest(&dip, 44100., 0., 3.) < -1.);
}

#[test]
fn every_switch_is_soft() {
    let mut pair = Pair::usual(256);
    let mut out = pair.run(1.013)[1].clone();
    let steps: [&dyn Fn(&Pair); 8] = [
        &|pair| pair.glue(false, DEPTH),
        &|pair| pair.glue(true, 12.),
        &|pair| pair.part(0, 3, 0.),
        &|pair| pair.part(0, 3, 1.),
        &|pair| pair.send(0, 1, [0.; 3]),
        &|pair| pair.send(0, 0, [0.; 3]),
        &|pair| pair.send(0, 32, [1., 0., 0.]),
        &|pair| pair.send(0, 34, [1., 0., 0.]),
    ];
    for step in steps {
        step(&pair);
        out.extend(&pair.run(0.517)[1]);
    }
    let dip = dips(&out);
    assert!(smooth(&dip) < 0.12, "{}", smooth(&dip));
    assert!(lowest(&dip, 44100., 1.9, 2.045) < -9.);
}

#[test]
#[ignore]
fn cost_of_the_glue() {
    for on in [false, true] {
        let mut pair = Pair::usual(512);
        pair.glue(on, DEPTH);
        pair.run(0.5);
        let start = std::time::Instant::now();
        pair.run(10.);
        println!("{on}: {:.2} ms for 10 s", start.elapsed().as_secs_f64() * 1e3);
    }
}

