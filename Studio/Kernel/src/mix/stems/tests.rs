use super::shade::nu_rack_room;
use super::*;
use std::f64::consts::TAU;

const RATES: [f64; 3] = [44100., 48000., 96000.];
const TONES: [f64; PARTS] = [440., 1130., 90., 3100.];
const LOUD: f64 = 0.2;

#[derive(Clone, Copy)]
struct Song {
    seconds: f64,
    rate: f64,
    parts: [bool; PARTS],
    stems: bool,
    float: bool,
    mono: bool,
    hole: Option<usize>,
}

const SONG: Song = Song { seconds: 20., rate: 44100., parts: [true; PARTS], stems: true, float: true, mono: false, hole: None };

fn tone(part: usize, at: usize, rate: f64, side: usize) -> i16 {
    let t = at as f64 / rate;
    let turn = if side == 1 { 0.7 } else { 0. };
    ((TAU * TONES[part] * t + turn + part as f64).sin() * LOUD * 32768.).round() as i16
}

struct Booth {
    rack: *mut Rack,
    reels: Vec<*mut Reel>,
    host: u64,
    block: usize,
}

impl Booth {
    fn new(rate: f64, engine: u8) -> Self {
        let rack = nu_rack_new();
        unsafe { nu_rack_open(rack, rate) };
        let booth = Booth { rack, reels: vec![], host: 1, block: 512 };
        booth.send(0, 16, [engine as f64, 0., 0.]);
        booth
    }

    fn load(&mut self, deck: u32, song: Song) -> *mut Reel {
        let frames = (song.seconds * song.rate) as usize;
        let reel = nu_reel_new(frames, song.rate, song.float);
        for chunk in 0..frames.div_ceil(CHUNK) {
            let range = chunk * CHUNK..((chunk + 1) * CHUNK).min(frames);
            let side = |side: usize| if song.mono { 0 } else { side };
            let mix = |which: usize| -> Vec<f32> {
                let whole = |at: usize| (0..PARTS).filter(|k| song.parts[*k]).map(|k| tone(k, at, song.rate, side(which)) as i32).sum::<i32>();
                range.clone().map(|at| whole(at) as f32 / 32768.).collect()
            };
            let (left, right) = (mix(0), mix(1));
            unsafe { nu_reel_fill(reel, chunk, left.as_ptr(), right.as_ptr(), left.len()) };
            if song.stems && song.hole != Some(chunk) {
                Self::stem(reel, chunk, song);
            }
        }
        self.reels.push(reel);
        unsafe { nu_rack_send(self.rack, deck, 11, 0, 0., 0., 0., reel) };
        reel
    }

    fn stem(reel: *mut Reel, chunk: usize, song: Song) {
        let frames = (song.seconds * song.rate) as usize;
        let parts = KEPT.map(|k| -> Vec<i16> {
            let side = |side: usize| if song.mono { 0 } else { side };
            (chunk * CHUNK..((chunk + 1) * CHUNK).min(frames)).flat_map(|at| [0, 1].map(|s| tone(k, at, song.rate, side(s)))).collect()
        });
        unsafe { nu_stems_fill(reel, chunk, parts[0].as_ptr(), parts[1].as_ptr(), parts[2].as_ptr()) };
    }

    fn send(&self, deck: u32, code: u32, [a, b, c]: [f64; 3]) {
        assert!(unsafe { nu_rack_send(self.rack, deck, code, 0, a, b, c, null_mut()) } > 0);
    }

    fn part(&self, deck: u32, index: usize, level: f64, quick: bool) {
        self.send(deck, 48, [level, index as f64, quick as u8 as f64]);
    }

    fn run(&mut self, seconds: f64) -> Vec<[Vec<f32>; 2]> {
        unsafe { nu_rack_commit(self.rack) };
        let mut out = vec![[vec![], vec![]]; DECKS];
        let mut left = (seconds * 44100.) as usize;
        while left > 0 {
            let count = self.block.min(left);
            self.host += 24_000_000 * count as u64 / 44100;
            for (deck, out) in out.iter_mut().enumerate() {
                let mut data = [vec![0f32; count], vec![0f32; count]];
                let [l, r] = &mut data;
                unsafe { nu_rack_render(self.rack, deck as u32, self.host, count as u32, l.as_mut_ptr(), r.as_mut_ptr()) };
                out[0].extend(&data[0]);
                out[1].extend(&data[1]);
            }
            left -= count;
        }
        out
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

fn level(x: &[f32], hertz: f64, rate: f64) -> f64 {
    let (mut s, mut c, mut total) = (0., 0., 0.);
    for (i, value) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / x.len() as f64).cos();
        let (sin, cos) = (TAU * hertz * i as f64 / rate).sin_cos();
        s += *value as f64 * sin * hann;
        c += *value as f64 * cos * hann;
        total += hann;
    }
    2. * (s * s + c * c).sqrt() / total
}

fn bend(x: &[f32]) -> f32 {
    x.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs()).fold(0., f32::max)
}

fn apart(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0., f32::max)
}

fn stamp(booth: &Booth) -> f64 {
    booth.host as f64
}

fn tour(booth: &mut Booth, lock: f64, tempo: f64, key: f64, hand: bool) -> [Vec<f32>; 2] {
    let mut out = [vec![], vec![]];
    let mut go = |booth: &mut Booth, seconds: f64| {
        let [l, r] = booth.run(seconds).swap_remove(0);
        out[0].extend(l);
        out[1].extend(r);
    };
    booth.send(0, 5, [lock, 0., 0.]);
    booth.send(0, 4, [tempo, 0., 0.]);
    booth.send(0, 13, [key, 1., 0.]);
    booth.send(0, 2, [1.03, 0., 0.]);
    booth.send(0, 0, [0.; 3]);
    go(booth, 0.7);
    booth.send(0, 2, [7.31, 0., 0.]);
    go(booth, 0.5);
    booth.send(0, 6, [7.5, 8., 0.]);
    go(booth, 1.6);
    booth.send(0, 6, [0.; 3]);
    go(booth, 0.3);
    booth.send(0, 4, [tempo * 1.013, 0., 0.]);
    go(booth, 0.4);
    booth.send(0, 14, [3., 0.5, 0.06]);
    go(booth, 0.8);
    booth.send(0, 15, [0.02, 0., 0.]);
    go(booth, 0.3);
    if hand {
        let now = stamp(booth);
        booth.send(0, 32, [now, 0., 0.]);
        go(booth, 0.05);
        for i in 0..40 {
            let by = 0.02 * (i as f64 * 0.7).sin();
            let now = stamp(booth);
            booth.send(0, 33, [by, now, 0.]);
            go(booth, 0.012);
        }
        let now = stamp(booth);
        booth.send(0, 34, [1.2, 0.05, now]);
        go(booth, 0.6);
    }
    booth.send(0, 1, [0.; 3]);
    go(booth, 0.1);
    out
}

#[test]
fn all_on_is_the_song_bit_for_bit() {
    for engine in 1..=2 {
        for (lock, tempo, key) in [(1., 1., 0.), (1., 1.06, 0.), (1., 0.91, 0.), (0., 1.08, 0.), (0., 1., 0.), (1., 1., 3.)] {
            for (rate, float) in [(44100., true), (48000., false)] {
                let song = Song { rate, float, seconds: 12., ..SONG };
                let mut plain = Booth::new(44100., engine);
                plain.load(0, Song { stems: false, ..song });
                let mut full = Booth::new(44100., engine);
                full.load(0, song);
                full.part(0, 0, 0.3, false);
                full.part(0, 0, 1., true);
                let (one, two) = (tour(&mut plain, lock, tempo, key, true), tour(&mut full, lock, tempo, key, true));
                assert!(one == two, "{engine} {lock} {tempo} {key} {rate}");
            }
        }
    }
}

#[test]
fn a_part_off_is_a_song_without_it() {
    for rate in RATES {
        for (tempo, hand) in [(1., false), (1.07, false), (0.93, true)] {
            for part in 0..PARTS {
                let mut parts = [true; PARTS];
                parts[part] = false;
                let song = Song { rate, seconds: 12., mono: part == 2, ..SONG };
                let mut without = Booth::new(44100., 2);
                without.load(0, Song { parts, stems: false, ..song });
                let mut muted = Booth::new(44100., 2);
                muted.load(0, song);
                muted.part(0, part, 0., false);
                let (one, two) = (tour(&mut without, 0., tempo, 0., hand), tour(&mut muted, 0., tempo, 0., hand));
                for (one, two) in one.iter().zip(&two) {
                    let far = apart(one, two);
                    assert!(far < 3e-6, "{rate} {tempo} {part} {far}");
                }
            }
        }
    }
}

#[test]
fn only_one_part_and_half_levels() {
    for engine in 1..=2 {
        for (tempo, lock) in [(1., 1.), (1.05, 1.), (1.05, 0.)] {
            let mut booth = Booth::new(44100., engine);
            booth.load(0, SONG);
            booth.send(0, 5, [lock, 0., 0.]);
            booth.send(0, 4, [tempo, 0., 0.]);
            booth.send(0, 2, [2., 0., 0.]);
            booth.send(0, 0, [0.; 3]);
            booth.run(0.5);
            for only in 0..PARTS {
                for part in 0..PARTS {
                    booth.part(0, part, (part == only) as u8 as f64, true);
                }
                booth.run(0.2);
                let out = booth.run(0.5).swap_remove(0);
                let pitch = if lock == 1. { 1. } else { tempo };
                for part in 0..PARTS {
                    let heard = level(&out[0], TONES[part] * pitch, 44100.);
                    if part == only {
                        assert!((heard / LOUD - 1.).abs() < 0.08, "{engine} {tempo} {only} {heard}");
                    } else {
                        assert!(heard < LOUD * 0.01, "{engine} {tempo} {only} {part} {heard}");
                    }
                }
            }
            for part in 0..PARTS {
                booth.part(0, part, 0.5, false);
            }
            booth.run(0.4);
            let out = booth.run(0.5).swap_remove(0);
            for part in 0..PARTS {
                let heard = level(&out[1], TONES[part] * if lock == 1. { 1. } else { tempo }, 44100.);
                assert!((heard / LOUD - 0.5).abs() < 0.04, "{engine} {tempo} {part} {heard}");
            }
        }
    }
}

#[test]
fn changes_never_click_and_are_quick() {
    for engine in 1..=2 {
        for (tempo, lock) in [(1., 1.), (1.05, 1.), (0.95, 0.)] {
            let mut booth = Booth::new(44100., engine);
            booth.load(0, SONG);
            booth.send(0, 5, [lock, 0., 0.]);
            booth.send(0, 4, [tempo, 0., 0.]);
            booth.send(0, 2, [2., 0., 0.]);
            booth.send(0, 0, [0.; 3]);
            booth.run(0.3);
            let usual = bend(&booth.run(0.5)[0][0]);
            let mut worst = 0f32;
            for step in 0..60 {
                booth.part(0, step % PARTS, [0., 1., 0.4, 1.][step / 3 % 4], step % 2 == 0);
                worst = worst.max(bend(&booth.run(0.031)[0][0]));
            }
            assert!(worst < usual * 1.15, "{engine} {tempo} {worst} {usual}");
            for part in 0..PARTS {
                booth.part(0, part, 1., false);
            }
            booth.run(0.4);
            for part in 0..PARTS {
                booth.part(0, part, 0., true);
            }
            let out = booth.run(0.4).swap_remove(0);
            let last = out[0].iter().rposition(|x| x.abs() > 1e-4).unwrap_or(0);
            assert!(last < 900, "{engine} {tempo} {last}");
        }
    }
}

#[test]
fn a_gap_plays_the_whole_song_without_a_jump() {
    for (tempo, lock) in [(1., 0.), (1.04, 0.), (1.04, 1.)] {
        let mut booth = Booth::new(44100., 2);
        let song = Song { hole: Some(3), ..SONG };
        let reel = booth.load(0, song);
        booth.send(0, 5, [lock, 0., 0.]);
        booth.send(0, 4, [tempo, 0., 0.]);
        booth.send(0, 2, [3.2, 0., 0.]);
        for part in 1..PARTS {
            booth.part(0, part, 0., false);
        }
        booth.send(0, 0, [0.; 3]);
        booth.run(0.3);
        let from = ((3 * CHUNK) as f64 / 44100. - 3.5) / tempo;
        let out = booth.run(4.).swap_remove(0);
        let at = |t: f64| (t * 44100.) as usize;
        let pitch = if lock == 1. { 1. } else { tempo };
        let slice = |from: f64, long: f64| level(&out[0][at(from)..at(from + long)], TONES[2] * pitch, 44100.);
        assert!(slice(from - 0.4, 0.2) < LOUD * 0.05, "{}", slice(from - 0.4, 0.2));
        assert!((slice(from + 0.3, 0.6) / LOUD - 1.).abs() < 0.08);
        assert!(slice(from + 1.9 / tempo, 0.3) < LOUD * 0.05);
        let full = bend(&{
            let mut booth = Booth::new(44100., 2);
            booth.load(0, Song { stems: false, ..SONG });
            booth.send(0, 5, [lock, 0., 0.]);
            booth.send(0, 4, [tempo, 0., 0.]);
            booth.send(0, 0, [0.; 3]);
            booth.run(0.3);
            booth.run(0.5).swap_remove(0)
        }[0]);
        assert!(bend(&out[0]) < full * 1.05);
        Booth::stem(reel, 3, song);
        booth.send(0, 2, [4.6, 0., 0.]);
        booth.run(0.3);
        let heard = level(&booth.run(0.5)[0][0], TONES[2] * pitch, 44100.);
        assert!(heard < LOUD * 0.05, "{heard}");
    }
}

#[test]
fn stems_come_and_go_while_a_song_plays() {
    let mut booth = Booth::new(44100., 2);
    let reel = booth.load(0, Song { stems: false, ..SONG });
    booth.send(0, 0, [0.; 3]);
    booth.part(0, 0, 0., true);
    let heard = |booth: &mut Booth| {
        booth.run(0.1);
        let out = booth.run(0.5).swap_remove(0);
        (level(&out[0], TONES[0], 44100.) / LOUD, bend(&out[0]))
    };
    assert!((heard(&mut booth).0 - 1.).abs() < 0.02);
    for chunk in 0..reels(reel) {
        Booth::stem(reel, chunk, SONG);
        assert!(unsafe { nu_stems_ready(reel, chunk) });
        unsafe { nu_stems_wake(reel, chunk) };
    }
    assert!(heard(&mut booth).0 < 0.01);
    booth.part(0, 0, 1., false);
    let out = booth.run(0.5).swap_remove(0);
    assert!(bend(&out[0]) < 0.06);
    let mut plain = Booth::new(44100., 2);
    plain.load(0, Song { stems: false, ..SONG });
    plain.send(0, 0, [0.; 3]);
    plain.run(1.7);
    for chunk in 0..reels(reel) {
        unsafe { nu_stems_evict(reel, chunk) };
    }
    assert!(plain.run(0.5)[0] == booth.run(0.5)[0]);
    booth.part(0, 1, 0., true);
    booth.load(0, SONG);
    booth.send(0, 2, [1., 0., 0.]);
    booth.send(0, 0, [0.; 3]);
    booth.run(0.2);
    let out = booth.run(0.5).swap_remove(0);
    assert!((level(&out[0], TONES[1], 44100.) / LOUD - 1.).abs() < 0.01);
}

fn reels(reel: *const Reel) -> usize {
    unsafe { (*reel).frames.div_ceil(CHUNK) }
}

#[test]
fn an_instant_double_keeps_the_parts() {
    for engine in 1..=2 {
        for (tempo, lock) in [(1., 1.), (1.05, 1.), (1.05, 0.)] {
            let mut booth = Booth::new(44100., engine);
            let one = booth.load(0, SONG);
            booth.send(0, 5, [lock, 0., 0.]);
            booth.send(0, 4, [tempo, 0., 0.]);
            booth.send(0, 2, [2., 0., 0.]);
            booth.send(0, 0, [0.; 3]);
            booth.part(0, 0, 0., true);
            booth.part(0, 3, 0.4, false);
            booth.run(0.7);
            let two = booth.load(1, Song { stems: false, ..SONG });
            for chunk in 0..reels(one) {
                assert!(unsafe { nu_stems_copy(one, two, chunk) });
            }
            unsafe { nu_rack_send(booth.rack, 1, 8, 0, 0., 0., 0., null_mut()) };
            booth.send(1, 0, [0.; 3]);
            booth.run(0.1);
            let out = booth.run(0.6);
            assert!(out[0] == out[1], "{engine} {tempo} {lock} {}", apart(&out[0][0], &out[1][0]));
            assert!(level(&out[1][0], TONES[0] * if lock == 1. { 1. } else { tempo }, 44100.) < LOUD * 0.01);
        }
    }
}

#[test]
fn pitch_changes_and_scratches_keep_the_parts() {
    let mut booth = Booth::new(44100., 2);
    booth.load(0, SONG);
    booth.send(0, 4, [1.04, 0., 0.]);
    booth.send(0, 2, [4., 0., 0.]);
    booth.send(0, 0, [0.; 3]);
    booth.part(0, 0, 0., true);
    booth.run(0.5);
    for engine in [1., 3., 2.] {
        booth.send(0, 16, [engine, 0., 0.]);
        booth.run(0.2);
        assert!(level(&booth.run(0.4)[0][0], TONES[0], 44100.) < LOUD * 0.01, "{engine}");
    }
    booth.send(0, 5, [0., 0., 0.]);
    booth.run(0.2);
    assert!(level(&booth.run(0.4)[0][0], TONES[0] * 1.04, 44100.) < LOUD * 0.01);
    booth.send(0, 5, [1., 0., 0.]);
    booth.run(0.2);
    assert!(level(&booth.run(0.4)[0][0], TONES[0], 44100.) < LOUD * 0.01);
}

fn side(booth: &Booth, deck: u32, mask: u8, room: *mut Reel) {
    assert!(unsafe { nu_rack_send(booth.rack, deck, 49, 0, mask as f64, 0., 0., room) } > 0);
}

fn effect(booth: &Booth, deck: u32, kind: f64, on: bool) {
    for (code, value) in [(20, [kind, 0.5, 1.]), (21, [on as u8 as f64, 0., 0.])] {
        assert!(unsafe { nu_rack_send(booth.rack, deck, code, deck, value[0], value[1], value[2], null_mut()) } > 0);
    }
}

fn swing(x: &[f32], hertz: f64) -> f64 {
    let levels: Vec<f64> = x.chunks_exact(1470).map(|x| level(x, hertz, 44100.)).collect();
    levels.iter().copied().fold(0., f64::max) - levels.iter().copied().fold(1., f64::min)
}

#[test]
fn a_part_can_go_its_own_way_and_still_add_up() {
    for engine in 1..=2 {
        for (lock, tempo, hand) in [(0., 1., true), (0., 1.06, true), (1., 1., false)] {
            let mut plain = Booth::new(44100., engine);
            plain.load(0, Song { stems: false, ..SONG });
            let mut split = Booth::new(44100., engine);
            split.load(0, SONG);
            side(&split, 0, 1, unsafe { nu_rack_room() });
            let (one, two) = (tour(&mut plain, lock, tempo, 0., hand), tour(&mut split, lock, tempo, 0., hand));
            for (one, two) in one.iter().zip(&two) {
                let far = apart(one, two);
                println!("engine {engine}, key lock {lock}, tempo {tempo}: {far}");
                assert!(far < if lock == 1. { 0.05 } else { 1e-5 }, "{engine} {lock} {tempo} {far}");
            }
        }
    }
}

#[test]
fn an_effect_on_one_part_leaves_the_rest() {
    for engine in 1..=2 {
        for (tempo, lock) in [(1., 1.), (1.05, 1.), (1.05, 0.)] {
            let mut booth = Booth::new(44100., engine);
            booth.load(0, SONG);
            booth.send(0, 5, [lock, 0., 0.]);
            booth.send(0, 4, [tempo, 0., 0.]);
            booth.send(0, 2, [2., 0., 0.]);
            booth.send(0, 19, [0., 0.5, 1.]);
            booth.send(0, 0, [0.; 3]);
            booth.run(0.4);
            let usual = bend(&booth.run(0.4)[0][0]);
            side(&booth, 0, 1, unsafe { nu_rack_room() });
            let start = booth.run(0.3).swap_remove(0);
            assert!(bend(&start[0]) < usual * 1.15, "{engine} {tempo} {} {usual}", bend(&start[0]));
            effect(&booth, 0, 6., true);
            booth.run(0.3);
            let out = booth.run(1.).swap_remove(0);
            let pitch = if lock == 1. { 1. } else { tempo };
            assert!(swing(&out[0], TONES[0] * pitch) > LOUD * 0.6, "{engine} {tempo} {}", swing(&out[0], TONES[0] * pitch));
            for part in 1..PARTS {
                let far = swing(&out[0], TONES[part] * pitch);
                assert!(far < LOUD * 0.3, "{engine} {tempo} {part} {far}");
            }
            booth.part(0, 0, 0., true);
            booth.run(0.3);
            assert!(level(&booth.run(0.5)[0][0], TONES[0] * pitch, 44100.) < LOUD * 0.01);
            booth.part(0, 0, 1., true);
            effect(&booth, 0, 6., false);
            booth.run(0.3);
            side(&booth, 0, 0, null_mut());
            let end = booth.run(0.5).swap_remove(0);
            assert!(bend(&end[0]) < usual * 1.15, "{engine} {tempo} {} {usual}", bend(&end[0]));
            for part in 0..PARTS {
                let heard = level(&booth.run(0.4)[0][0], TONES[part] * pitch, 44100.);
                assert!((heard / LOUD - 1.).abs() < 0.08, "{engine} {tempo} {part} {heard}");
            }
        }
    }
}

#[test]
fn without_stems_a_side_is_silent_and_the_song_whole() {
    let mut split = Booth::new(44100., 2);
    for lock in [1., 0.] {
        let mut plain = Booth::new(44100., 2);
        plain.load(0, Song { stems: false, ..SONG });
        split = Booth::new(44100., 2);
        split.load(0, Song { stems: false, ..SONG });
        side(&split, 0, if lock == 1. { 15 } else { 5 }, unsafe { nu_rack_room() });
        split.part(0, 0, 0., true);
        let (one, two) = (tour(&mut plain, lock, 1.04, 0., true), tour(&mut split, lock, 1.04, 0., true));
        assert!(one == two);
    }
    split.load(0, SONG);
    side(&split, 0, 1, null_mut());
    split.send(0, 2, [2., 0., 0.]);
    split.send(0, 0, [0.; 3]);
    split.run(0.3);
    let two = split.run(0.4).swap_remove(0);
    for part in 0..PARTS {
        assert!((level(&two[0], TONES[part] * 1.04 * 1.013, 44100.) / LOUD - 1.).abs() < 0.08);
    }
}

#[test]
fn slip_brings_every_part_back_together() {
    for engine in 1..=2 {
        for (lock, tempo) in [(0., 1.), (0., 1.06), (1., 1.)] {
            let ride = |stems: bool, late: bool| {
                let mut booth = Booth::new(44100., engine);
                booth.load(0, Song { stems, ..SONG });
                let split = |booth: &Booth| side(booth, 0, 1, unsafe { nu_rack_room() });
                if stems && !late {
                    split(&booth);
                }
                for (code, value) in [(5, lock), (4, tempo), (27, 1.), (2, 2.), (0, 0.)] {
                    booth.send(0, code, [value, 0., 0.]);
                }
                let mut parts = vec![booth.run(0.5).swap_remove(0)];
                booth.send(0, 28, [2., 0., 0.]);
                booth.send(0, 6, [2.5, 2.75, 0.]);
                parts.push(booth.run(0.6).swap_remove(0));
                if stems && late {
                    split(&booth);
                }
                parts.push(booth.run(0.5).swap_remove(0));
                booth.send(0, 6, [0.; 3]);
                parts.push(booth.run(0.7).swap_remove(0));
                booth.send(0, 28, [1., 0., 0.]);
                booth.send(0, 2, [9., 0., 0.]);
                parts.push(booth.run(0.5).swap_remove(0));
                booth.send(0, 29, [1., 0., 0.]);
                parts.push(booth.run(0.7).swap_remove(0));
                parts
            };
            let plain = ride(false, false);
            for late in [false, true] {
                for (step, (one, two)) in plain.iter().zip(&ride(true, late)).enumerate() {
                    if late && step == 2 {
                        continue;
                    }
                    let far = one.iter().zip(two).map(|(a, b)| apart(a, b)).fold(0., f32::max);
                    println!("engine {engine}, key lock {lock}, tempo {tempo}, late {late}, step {step}: {far}");
                    assert!(far < if lock == 1. { 0.05 } else { 1e-5 }, "{engine} {lock} {tempo} {late} {step} {far}");
                }
            }
        }
    }
}

#[test]
fn reverse_keeps_the_parts() {
    for engine in 1..=2 {
        for (lock, tempo) in [(0., 1.), (0., 1.06), (1., 1.06)] {
            for code in [35, 36] {
                let mut booth = Booth::new(44100., engine);
                booth.load(0, SONG);
                for (code, value) in [(5, lock), (4, tempo), (2, 12.), (0, 0.)] {
                    booth.send(0, code, [value, 0., 0.]);
                }
                booth.part(0, 0, 0., true);
                booth.run(0.5);
                for step in 0..3 {
                    match step {
                        0 => booth.send(0, code, [0.; 3]),
                        1 => booth.send(0, 6, [10.75, 11., 0.]),
                        _ => booth.send(0, 37, [0.; 3]),
                    }
                    booth.run(0.8);
                    let out = booth.run(0.2).swap_remove(0);
                    let heard = |part: usize| level(&out[0], TONES[part] * if lock == 1. { 1. } else { tempo }, 44100.);
                    let all = [0, 1, 2, 3].map(heard);
                    println!("engine {engine}, key lock {lock}, tempo {tempo}, order {code}, step {step}: {all:.3?}");
                    if step != 1 {
                        assert!(all[0] < LOUD * 0.02 && all[1..].iter().all(|x| (x / LOUD - 1.).abs() < 0.1), "{engine} {lock} {tempo} {code} {step} {all:?}");
                    }
                    if step == 1 {
                        booth.send(0, 6, [0.; 3]);
                    }
                }
            }
        }
    }
}

#[test]
fn a_part_on_its_own_way_turns_with_the_rest() {
    for engine in 1..=2 {
        for (lock, tempo) in [(0., 1.), (0., 1.06), (1., 1.)] {
            for slip in [0., 1.] {
                let ride = |stems: bool, late: bool| {
                    let mut booth = Booth::new(44100., engine);
                    booth.load(0, Song { stems, ..SONG });
                    let split = |booth: &Booth| side(booth, 0, 1, unsafe { nu_rack_room() });
                    if stems && !late {
                        split(&booth);
                    }
                    for (code, value) in [(5, lock), (4, tempo), (27, slip), (2, 8.), (0, 0.)] {
                        booth.send(0, code, [value, 0., 0.]);
                    }
                    let mut parts = vec![booth.run(0.5).swap_remove(0)];
                    for (step, (code, value)) in [(35, [0., 0.5, 0.06]), (37, [0.; 3]), (36, [0.; 3]), (6, [7.5, 8., 0.]), (37, [0.; 3]), (6, [0.; 3])].into_iter().enumerate() {
                        booth.send(0, code, value);
                        if step == 2 && stems && late {
                            booth.run(0.25);
                            split(&booth);
                            parts.push(booth.run(0.5).swap_remove(0));
                        } else {
                            parts.push(booth.run(0.75).swap_remove(0));
                        }
                    }
                    parts
                };
                let plain = ride(false, false);
                for late in [false, true] {
                    for (step, (one, two)) in plain.iter().zip(&ride(true, late)).enumerate() {
                        if late && step == 3 {
                            continue;
                        }
                        let far = one.iter().zip(two).map(|(a, b)| apart(a, b)).fold(0., f32::max);
                        println!("engine {engine}, key lock {lock}, tempo {tempo}, slip {slip}, late {late}, step {step}: {far}");
                        assert!(far < if lock == 1. { 0.05 } else { 1e-5 }, "{engine} {lock} {tempo} {slip} {late} {step} {far}");
                    }
                }
            }
        }
    }
}

#[test]
fn how_long_it_takes() {
    for (name, parts, lock) in [("song", false, 0.), ("parts", true, 0.), ("song, key lock", false, 1.), ("parts, key lock", true, 1.), ("an effect on a part, key lock", true, 1.)] {
        let mut booth = Booth::new(44100., 2);
        booth.load(0, Song { float: false, ..SONG });
        booth.send(0, 5, [lock, 0., 0.]);
        booth.send(0, 4, [1.03, 0., 0.]);
        booth.send(0, 0, [0.; 3]);
        if parts {
            booth.part(0, 0, 0., false);
            booth.part(0, 2, 0.5, false);
        }
        if name.starts_with("an effect") {
            side(&booth, 0, 1, unsafe { nu_rack_room() });
            effect(&booth, 0, 0., true);
        }
        booth.run(0.5);
        let start = std::time::Instant::now();
        booth.run(10.);
        println!("{name}: {:.3} % of a core", start.elapsed().as_secs_f64() * 10.);
    }
}

#[test]
#[ignore = "run alone in a fresh process, with NU_TEST_STEMS set for the stem pass"]
fn rolling_footprint() {
    use std::time::{Duration, Instant};

    fn footprint() -> f64 {
        extern "C" {
            fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut [u64; 12]) -> i32;
        }
        let mut usage = [0; 12];
        assert_eq!(unsafe { proc_pid_rusage(std::process::id() as i32, 0, &mut usage) }, 0);
        usage[9] as f64 / 1048576.
    }

    fn timings(label: &str, mut times: Vec<Duration>) {
        times.sort_unstable();
        let micros = |p: usize| times[times.len() * p / 100].as_secs_f64() * 1e6;
        println!("{label} n={} median {:.3} p95 {:.3} us", times.len(), micros(50), micros(95));
    }

    let stems = std::env::var_os("NU_TEST_STEMS").is_some();
    let mut slots = [None, None];
    let (mut open, mut load, mut fill, mut evict, mut read) = (vec![], vec![], vec![], vec![], vec![]);
    let samples = vec![0.3125; CHUNK];
    let part = vec![10240i16; CHUNK * 2];
    let start = footprint();
    println!("stems {stems} start {start:.2} MiB");
    let seconds = [242, 331, 259, 348, 267, 302, 291, 313, 277, 351, 299, 342];
    for (i, seconds) in seconds.into_iter().enumerate() {
        let frames = seconds * 44100;
        let begin = Instant::now();
        let reel = Box::new(Reel::new(frames, 44100., true));
        if stems {
            unsafe { nu_stems_open(&*reel) };
        }
        open.push(begin.elapsed());
        for chunk in 0..reel.ready.len() {
            let count = (frames - chunk * CHUNK).min(CHUNK);
            let t = Instant::now();
            unsafe {
                reel.fill(chunk, &samples[..count], &samples[..count]);
                if stems {
                    stems::nu_stems_fill(&*reel, chunk, part.as_ptr(), part.as_ptr(), part.as_ptr());
                }
            }
            fill.push(t.elapsed());
            if chunk >= 81 || stems && chunk >= 31 {
                let t = Instant::now();
                unsafe {
                    if chunk >= 81 { reel.evict(chunk - 81); }
                    if stems { stems::nu_stems_evict(&*reel, chunk - 31); }
                }
                if chunk >= 81 { evict.push(t.elapsed()); }
            }
        }
        load.push(begin.elapsed());
        let (mut l, mut r) = ([0.; 512], [0.; 512]);
        let t = Instant::now();
        for block in 0..1024 {
            let at = frames - (block + 1) * 512;
            reel.take(&Head::default(), at as i64, &mut l, &mut r);
            if stems {
                unsafe { stems::nu_stems_bend(&*reel, at, 512, [1., 0., 1., 1.].as_ptr(), l.as_mut_ptr(), r.as_mut_ptr()) };
            }
            std::hint::black_box((&l, &r));
        }
        read.push(t.elapsed() / 1024);
        slots[i % 2] = Some(reel);
        println!("song {} {:.2} MiB", i + 1, footprint());
    }
    let live = footprint();
    drop(slots);
    let end = footprint();
    std::thread::sleep(Duration::from_secs(2));
    let settled = footprint();
    println!("released {end:.2} MiB, after two seconds {settled:.2} MiB");
    timings("open", open);
    timings("load", load);
    timings("fill", fill);
    timings("evict", evict);
    timings("read 512", read);
    assert!(live - start < if stems { 137. } else { 91. });
    assert!(settled - start < 10.);
}

#[test]
fn refills_replace_every_sample_including_the_short_last_page() {
    let frames = CHUNK * 2 + 37;
    for float in [false, true] {
        let reel = Reel::new(frames, 44100., float);
        let copy = Reel::new(frames, 44100., float);
        for pass in 0..3 {
            for chunk in [1, 2, 0] {
                let start = chunk * CHUNK;
                let n = (frames - start).min(CHUNK);
                let sample = |i: usize| (i * 389 + pass * 117 + chunk * 31) as i16;
                let parts = [0, 1, 2].map(|j| (0..2 * n).map(|i| sample(i + j)).collect::<Vec<_>>());
                let channel = |k: usize| (0..n).map(|i| parts[0][2 * i + k] as f32 / 32768.).collect::<Vec<_>>();
                let (l, r) = (channel(0), channel(1));
                unsafe {
                    if pass != 0 {
                        reel.evict(chunk);
                        nu_stems_evict(&reel, chunk);
                        nu_stems_evict(&copy, chunk);
                        assert_eq!(reel.frame(start as i64), [0.; 2]);
                        assert!(!nu_stems_ready(&reel, chunk));
                    }
                    reel.fill(chunk, &l, &r);
                    nu_stems_fill(&reel, chunk, parts[0].as_ptr(), parts[1].as_ptr(), parts[2].as_ptr());
                    assert!(nu_stems_copy(&reel, &copy, chunk));
                }
                let (mut left, mut right) = (vec![0.; n], vec![0.; n]);
                reel.take(&Head::default(), start as i64, &mut left, &mut right);
                assert!(left.iter().chain(&right).zip(l.iter().chain(&r)).all(|(x, y)| x.to_bits() == y.to_bits()));
                for (k, part) in KEPT.into_iter().zip(parts) {
                    let mut levels = [0.; PARTS];
                    levels[k] = 1.;
                    unsafe { nu_stems_bend(&copy, start, n, levels.as_ptr(), left.as_mut_ptr(), right.as_mut_ptr()) };
                    for ((&l, &r), pair) in left.iter().zip(&right).zip(part.chunks_exact(2)) {
                        assert_eq!(l.to_bits(), (pair[0] as f32 / 32768.).to_bits());
                        assert_eq!(r.to_bits(), (pair[1] as f32 / 32768.).to_bits());
                    }
                }
            }
        }
        unsafe {
            reel.evict(1);
            reel.fill(1, &[0.25], &[-0.25]);
        }
        assert_eq!(reel.frame(CHUNK as i64), [0.25, -0.25]);
        assert_eq!(reel.frame(CHUNK as i64 + 1), [0.; 2]);
        assert_eq!(reel.frame((2 * CHUNK - 1) as i64), [0.; 2]);
    }
}

#[test]
fn seeks_during_eviction_and_replacement_never_mix_generations() {
    use std::sync::{Barrier, RwLock};
    let put = |reel: &Reel, chunk: usize, sign: i16| {
        let sample = sign * (chunk as i16 + 1) * 1024;
        let data = vec![sample as f32 / 32768.; CHUNK];
        let stem = vec![sample; CHUNK * 2];
        unsafe {
            reel.fill(chunk, &data, &data);
            nu_stems_fill(reel, chunk, stem.as_ptr(), stem.as_ptr(), stem.as_ptr());
        }
    };
    let new = |float| {
        let reel = nu_reel_new(CHUNK * 4, 44100., float);
        for chunk in 0..4 { put(unsafe { &*reel }, chunk, 1); }
        reel as usize
    };
    let slot = RwLock::new(new(true));
    let start = Barrier::new(5);
    std::thread::scope(|threads| {
        for who in 0..4 {
            let slot = &slot;
            let start = &start;
            threads.spawn(move || {
                let (mut l, mut r) = ([0.; 512], [0.; 512]);
                start.wait();
                for i in 0..if who < 2 { 8192 } else { 512 } {
                    let owner = slot.read().unwrap();
                    let reel = unsafe { &*(*owner as *const Reel) };
                    let chunk = (i * 3 + who) % 4;
                    let at = chunk * CHUNK + (i * 53 % 128) * 512;
                    match who {
                        0 | 1 => {
                            if who == 0 {
                                reel.take(&Head::default(), at as i64, &mut l, &mut r);
                            } else {
                                l.fill(0.);
                                r.fill(0.);
                                unsafe { nu_stems_bend(reel, at, 512, [1., 0., 1., 1.].as_ptr(), l.as_mut_ptr(), r.as_mut_ptr()) };
                            }
                            let level = (chunk + 1) as f32 / 32. * if who == 0 { 1. } else { 3. };
                            assert!(l[0] == 0. || l[0].abs() == level);
                            assert!(l.iter().chain(&r).all(|&v| v == l[0]));
                        }
                        2 => put(reel, chunk, if i & 4 == 0 { 1 } else { -1 }),
                        _ => unsafe {
                            reel.evict(chunk);
                            nu_stems_evict(reel, chunk);
                        }
                    }
                }
            });
        }
        start.wait();
        for i in 0..24 {
            let next = new(i % 2 == 1);
            let old = std::mem::replace(&mut *slot.write().unwrap(), next);
            unsafe { nu_reel_release(old as *mut Reel) };
        }
    });
    unsafe { nu_reel_release(slot.into_inner().unwrap() as *mut Reel) };
}
