use super::*;
use crate::beats::tests::{curves, noted, played};

const RATE: f64 = 44100.;
const BLOCK: usize = 512;

struct Song {
    beats: Vec<f64>,
    map: Box<Beats>,
}

impl Song {
    fn new(beats: Vec<f64>) -> Self {
        Song { map: Box::new(Beats::read(&noted(&beats)).unwrap()), beats }
    }

    fn part(times: &[f64], from: usize, seconds: f64) -> Self {
        let start = times[from] - 0.5;
        Song::new(times[from..].iter().map(|t| t - start).take_while(|t| *t < seconds).collect())
    }

    fn even(bpm: f64, seconds: f64) -> Self {
        let beats = played(0.3, (seconds * bpm / 60.) as usize, |_| bpm);
        Song { map: Box::new(Beats::even(0.3, bpm).unwrap()), beats }
    }
}

fn songs() -> Vec<(&'static str, Song)> {
    let from = [40, 0, 270, 390];
    curves().iter().zip(from).map(|((name, times), from)| (*name, Song::part(times, from, 58.))).collect()
}

struct Desk {
    rack: *mut Rack,
    reels: Vec<*mut Reel>,
    host: u64,
    paces: Vec<[f64; 2]>,
    places: Vec<[f64; 2]>,
    sound: [Vec<f32>; 2],
}

impl Desk {
    fn new(songs: [&Song; 2]) -> Self {
        let rack = nu_rack_new();
        unsafe { nu_rack_open(rack, RATE) };
        let mut desk = Desk { rack, reels: vec![], host: 1, paces: vec![], places: vec![], sound: [vec![], vec![]] };
        for (deck, song) in songs.into_iter().enumerate() {
            let count = ((song.beats[song.beats.len() - 1] + 1.) * RATE) as usize;
            let mut data = vec![0f32; count];
            for at in &song.beats {
                let first = (at * RATE).ceil() as usize;
                for (i, x) in data[first..].iter_mut().take(900).enumerate() {
                    let t = i as f64 / RATE;
                    *x = ((-t * 700.).exp() * (t * 2500. * std::f64::consts::TAU).sin()) as f32;
                }
            }
            let reel = nu_reel_new(count, RATE, true);
            for (chunk, part) in data.chunks(CHUNK).enumerate() {
                unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
            }
            desk.reels.push(reel);
            desk.give(deck as u32, 11, 0, [0.; 3], reel);
            desk.give(deck as u32, 81, 0, [0.; 3], (&*song.map as *const Beats).cast());
        }
        desk
    }

    fn give(&self, deck: u32, code: u32, other: u32, [a, b, c]: [f64; 3], reel: *const Reel) {
        unsafe { nu_rack_send(self.rack, deck, code, other, a, b, c, reel) };
    }

    fn send(&self, deck: u32, code: u32, value: [f64; 3]) {
        self.give(deck, code, 1 - deck, value, null_mut());
    }

    fn at(&self, deck: u32) -> f64 {
        let mut at = 0.;
        assert!(unsafe { nu_rack_head(self.rack, deck, self.host, 0, &mut at) });
        at
    }

    fn run(&mut self, seconds: f64) {
        unsafe { nu_rack_commit(self.rack) };
        for _ in 0..(seconds * RATE / BLOCK as f64) as usize {
            self.host += 1;
            for deck in 0..DECKS as u32 {
                let (mut left, mut right) = (vec![0.; BLOCK], vec![0.; BLOCK]);
                unsafe { nu_rack_render(self.rack, deck, self.host, BLOCK as u32, left.as_mut_ptr(), right.as_mut_ptr()) };
                if deck < 2 {
                    self.sound[deck as usize].extend(left);
                }
            }
            self.paces.push([0, 1].map(|deck| unsafe { nu_rack_pace(self.rack, deck) }));
            self.places.push([0, 1].map(|deck| self.at(deck)));
        }
    }

    fn start(&mut self, songs: [&Song; 2], ratio: f64, at: [f64; 2]) {
        let rate = ratio * songs[1].map.length(at[1]) / songs[0].map.length(at[0]);
        self.send(0, 2, [at[0], 0., 0.]);
        self.send(0, 0, [0.; 3]);
        self.send(1, 4, [rate, 0., 0.]);
        self.send(1, 2, [at[1], 0., 0.]);
        self.send(1, 82, [ratio, ratio.min(1.), 1.]);
        self.send(1, 83, [ratio, 0., ratio.min(1.)]);
        self.send(1, 0, [0.; 3]);
    }

    fn gaps(&self, songs: [&Song; 2], ratio: f64) -> Vec<f64> {
        let cycle = ratio.min(1.);
        self.places
            .iter()
            .map(|at| wrap(songs[1].map.beat(at[1]) - ratio * songs[0].map.beat(at[0]), cycle) * songs[1].map.length(at[1]) * 1000.)
            .collect()
    }

    fn hits(&self, deck: usize) -> Vec<f64> {
        let data = &self.sound[deck];
        let mut found = vec![];
        let mut n = 0;
        while n < data.len() {
            if data[n].abs() > 0.12 {
                found.push(n as f64 / RATE);
                n += 6000;
            } else {
                n += 1;
            }
        }
        found
    }

    fn turns(&self) -> f64 {
        let step = BLOCK as f64 / RATE;
        self.paces.windows(2).map(|pair| (pair[1][1] / pair[1][0] - pair[0][1] / pair[0][0]).abs() / step).fold(0., f64::max)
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

fn worst(values: &[f64]) -> f64 {
    values.iter().fold(0., |most, x| most.max(x.abs()))
}

fn heard(desk: &Desk, from: f64) -> f64 {
    let (one, two) = (desk.hits(0), desk.hits(1));
    let near = |t: f64| one.iter().map(|x| t - x).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap();
    worst(&two.iter().filter(|t| **t > from).map(|t| near(*t) * 1000.).collect::<Vec<_>>())
}

fn pair(name: &str, songs: [&Song; 2], lock: f64) -> f64 {
    let mut desk = Desk::new(songs);
    desk.send(1, 5, [lock, 0., 0.]);
    desk.start(songs, 1., [songs[0].beats[3], songs[1].beats[3]]);
    desk.run(48.);
    let gaps = desk.gaps(songs, 1.);
    let (all, late) = (worst(&gaps[2..]), worst(&gaps[200..]));
    let clicks = heard(&desk, 0.5);
    println!("{name}: beats {all:.2} ms apart at most, {late:.2} after the start, clicks {clicks:.2}, tempo turns {:.3} a second", desk.turns());
    assert!(desk.turns() <= TURN + 1e-6, "{name}");
    assert!(all < 9., "{name}: {all}");
    assert!(clicks < 13.0, "{name}: {clicks}");
    late
}

#[test]
fn a_song_that_changes_follows_a_steady_one() {
    let steady = Song::even(120., 60.);
    for (name, song) in songs() {
        for lock in [0., 1.] {
            let late = pair(&format!("{name} follows, key lock {lock}"), [&steady, &song], lock);
            assert!(late < 7., "{name} {late}");
        }
    }
}

#[test]
fn a_steady_song_follows_one_that_changes() {
    let steady = Song::even(118., 60.);
    for (name, song) in songs() {
        for lock in [0., 1.] {
            let late = pair(&format!("{name} leads, key lock {lock}"), [&song, &steady], lock);
            assert!(late < 7., "{name} {late}");
        }
    }
}

#[test]
fn two_changing_songs_stay_together() {
    let all = songs();
    for (one, two) in [(0, 1), (1, 2), (3, 1)] {
        pair(&format!("{} leads {}", all[one].0, all[two].0), [&all[one].1, &all[two].1], 0.);
    }
}

#[test]
fn half_and_double_time_hold_too() {
    let (slow, song) = (Song::even(59., 60.), &songs()[1].1);
    for (songs, ratio) in [([&slow, song], 2.), ([song, &slow], 0.5)] {
        let mut desk = Desk::new(songs);
        desk.start(songs, ratio, [songs[0].beats[4], songs[1].beats[4]]);
        desk.run(40.);
        let gaps = desk.gaps(songs, ratio);
        assert!(worst(&gaps[2..]) < 9., "{ratio} {}", worst(&gaps[2..]));
    }
}

#[test]
fn the_tempo_fader_of_the_leader_moves_both_at_once() {
    let (steady, song) = (Song::even(118., 60.), &songs()[1].1);
    let pair = [&steady, song];
    let mut desk = Desk::new(pair);
    desk.start(pair, 1., [2., 2.]);
    desk.run(6.);
    let before = desk.paces[desk.paces.len() - 1];
    desk.send(0, 4, [1.06, 0., 0.]);
    desk.run(BLOCK as f64 / RATE * 1.01);
    let after = desk.paces[desk.paces.len() - 1];
    assert!((after[1] / before[1] - 1.06).abs() < 0.004, "{before:?} {after:?}");
    desk.run(10.);
    let gaps = desk.gaps(pair, 1.);
    assert!(worst(&gaps[2..]) < 7., "{}", worst(&gaps[2..]));
}

#[test]
fn a_follower_leaves_both_speed_limits_as_soon_as_it_can() {
    let steady = Song::even(120., 60.);
    for (bpm, count, limit) in [(42., 7., 0.5), (300., 50., 2.)] {
        let fast = Song::new(played(0.3, 135, |n| if n >= 8. && n < 8. + count { bpm } else { 120. }));
        let songs = [&fast, &steady];
        let mut desk = Desk::new(songs);
        desk.start(songs, 1., [0.3, 0.3]);
        desk.run(30.);
        assert!(desk.turns() <= TURN + 1e-6);
        assert!(desk.paces.iter().all(|p| (0.5..=2.).contains(&p[1])));
        let pace = |t: f64| desk.paces[(t * RATE / BLOCK as f64) as usize][1];
        assert_eq!(pace(13.), limit);
        assert!((pace(14.7) - limit).abs() > 0.1, "{bpm}: {}", pace(14.7));
        assert!((pace(29.) - 1.).abs() < 0.005, "{bpm}: {}", pace(29.));
    }
}

#[test]
fn a_nudge_stays_and_a_new_meeting_clears_it() {
    let (steady, song) = (Song::even(118., 60.), &songs()[0].1);
    let pair = [&steady, song];
    let mut desk = Desk::new(pair);
    desk.start(pair, 1., [2., 2.]);
    desk.run(4.);
    desk.send(1, 15, [0.08, 0., 0.]);
    desk.run(12.);
    let gaps = desk.gaps(pair, 1.);
    assert!(gaps[gaps.len() - 700..].iter().all(|gap| (gap - 80.).abs() < 4.), "{}", gaps[gaps.len() - 1]);
    desk.send(0, 15, [0.08, 0., 0.]);
    desk.run(6.);
    let gaps = desk.gaps(pair, 1.);
    assert!(worst(&gaps[gaps.len() - 100..]) < 6., "{}", gaps[gaps.len() - 1]);
    desk.send(1, 15, [0.1, 0., 0.]);
    desk.run(3.);
    desk.send(1, 83, [1., 0., 1.]);
    desk.run(3.);
    let gaps = desk.gaps(pair, 1.);
    assert!(worst(&gaps[gaps.len() - 200..]) < 4., "{}", gaps[gaps.len() - 1]);
}

#[test]
fn loops_and_jumps_keep_the_beat() {
    let steady = Song::even(118., 60.);
    for (name, song) in songs() {
        for songs in [[&steady, &song], [&song, &steady]] {
            for looped in [0u32, 1] {
                let own = songs[looped as usize];
                let mut desk = Desk::new(songs);
                desk.start(songs, 1., [own.beats[1]; 2]);
                desk.run(4.);
                let from = own.map.snap(desk.at(looped) + 0.1, 1., 58.);
                desk.send(looped, 6, [from, own.map.step(from, 4., 58.), 0.]);
                desk.run(12.);
                desk.send(looped, 6, [0.; 3]);
                desk.run(3.);
                let to = own.map.step(own.map.snap(desk.at(looped), 1., 58.), 16., 58.);
                desk.send(looped, 84, [to, 1., 0.]);
                desk.run(8.);
                let gaps = desk.gaps(songs, 1.);
                println!("{name}, deck {looped} loops and jumps: {:.2} ms worst, {:.2} ms at the end", worst(&gaps[2..]), worst(&gaps[gaps.len() - 200..]));
                assert!(desk.turns() <= TURN + 1e-6);
                assert!(worst(&gaps[2..]) < 12., "{name} {looped}: {}", worst(&gaps[2..]));
                assert!(worst(&gaps[gaps.len() - 200..]) < 7., "{name} {looped}: {}", worst(&gaps[gaps.len() - 200..]));
            }
        }
    }
}

#[test]
fn a_waiting_cue_lands_on_the_played_beat() {
    for (name, song) in songs() {
        let mut desk = Desk::new([&song, &song]);
        let from = song.map.time(7.4);
        desk.send(0, 2, [from, 0., 0.]);
        desk.send(0, 0, [0.; 3]);
        desk.run(BLOCK as f64 / RATE * 1.01);
        let now = desk.at(0) + BLOCK as f64 / RATE;
        desk.send(0, 84, [song.map.time(24.), 1., 0.02]);
        let wait = song.map.hold(now, song.map.time(24.), 1., 0.02, 58.);
        assert!(wait > 0., "{name}");
        desk.run(2.);
        let there = song.map.time(24.) + desk.places.len() as f64 * BLOCK as f64 / RATE - (now - from) - wait - BLOCK as f64 / RATE;
        assert!((desk.at(0) - there).abs() < 1e-4, "{name} {} {there}", desk.at(0));
    }
}

#[test]
fn a_gap_in_the_grid_holds_the_tempo_and_then_comes_back() {
    let mut beats = played(0.5, 24, |_| 120.);
    beats.extend(played(beats[23] + 8.3, 60, |_| 124.));
    let mut entries = noted(&beats);
    entries[23].bpm = 120.;
    let gap = Song { map: Box::new(Beats::read(&entries).unwrap()), beats: beats.clone() };
    let steady = Song::even(118., 60.);
    for (songs, own) in [([&steady, &gap], 1), ([&gap, &steady], 0)] {
        let mut desk = Desk::new(songs);
        desk.start(songs, 1., [2., 2.]);
        desk.run(50.);
        let inside: Vec<f64> = desk.places.iter().zip(&desk.paces).filter(|(at, _)| (beats[23] + 0.6..beats[24] - 0.6).contains(&at[own])).map(|(_, pace)| pace[1]).collect();
        assert!(inside.len() > 300 && inside.iter().all(|x| (x - inside[0]).abs() < 1e-6), "{own}");
        let gaps = desk.gaps(songs, 1.);
        assert!(worst(&gaps[gaps.len() - 200..]) < 5., "{own} {}", worst(&gaps[gaps.len() - 200..]));
        assert!(desk.turns() <= TURN + 1e-6);
    }
}

#[test]
fn steady_songs_never_notice_a_map() {
    let (one, two) = (Song::even(174., 40.), Song::even(170., 40.));
    let runs: Vec<_> = [false, true]
        .into_iter()
        .map(|maps| {
            let mut desk = Desk::new([&one, &two]);
            if !maps {
                desk.give(0, 81, 0, [0.; 3], null_mut());
                desk.give(1, 81, 0, [0.; 3], null_mut());
            }
            desk.send(0, 2, [1., 0., 0.]);
            desk.send(0, 0, [0.; 3]);
            desk.send(1, 4, [174. / 170., 0., 0.]);
            desk.send(1, 7, [174. / 170., 0.3 - 0.3 * 174. / 170., 60. / 170.]);
            desk.send(1, 0, [0.; 3]);
            desk.run(5.);
            desk.send(0, 4, [1.03, 0., 0.]);
            desk.send(1, 4, [1.03 * 174. / 170., 0., 0.]);
            desk.run(5.);
            desk.sound.clone().map(|side| side.iter().map(|x| x.to_bits()).collect::<Vec<_>>())
        })
        .collect();
    assert!(runs[0] == runs[1]);
}

#[test]
fn letting_go_keeps_the_tempo() {
    let (steady, song) = (Song::even(118., 60.), &songs()[0].1);
    let mut desk = Desk::new([&steady, song]);
    desk.start([&steady, song], 1., [2., 2.]);
    desk.run(5.);
    desk.send(1, 82, [1., 1., 0.]);
    desk.run(5.);
    let last = desk.paces.len() - 1;
    assert_eq!(desk.paces[last][1], desk.paces[last - 420][1]);
    desk.send(1, 11, [0.; 3]);
    desk.send(0, 11, [0.; 3]);
    desk.run(0.1);
}
