use super::*;
use std::f64::consts::TAU;

pub fn played(first: f64, count: usize, bpm: impl Fn(f64) -> f64) -> Vec<f64> {
    let mut at = first;
    (0..count).map(|n| (at, at += 60. / bpm(n as f64)).0).collect()
}

pub fn noted(times: &[f64]) -> Vec<Entry> {
    let gap = |n: usize| if n + 1 < times.len() { times[n + 1] - times[n] } else { times[n] - times[n - 1] };
    times
        .iter()
        .enumerate()
        .map(|(n, at)| Entry { number: (n % 4) as u8 + 1, bpm: (6000. / gap(n)).round() / 100., at: (at * 1000.).round() / 1000. })
        .collect()
}

pub fn curves() -> Vec<(&'static str, Vec<f64>)> {
    vec![
        ("slow drift", played(0.35, 640, |n| 118. + 6. * n / 640.)),
        ("live drummer", played(1.2, 700, |n| 112. + 1.4 * (n / 9.).sin() + 0.8 * (n * TAU / 31.).cos())),
        ("one jump", played(0.08, 600, |n| if n < 301. { 104. } else { 111. })),
        ("ritardando", played(0.5, 500, |n| if n < 420. { 126. } else { 126. - 0.6 * (n - 420.) })),
    ]
}

pub fn file(entries: &[Entry]) -> Vec<u8> {
    let mut grid = b"PQTZ".to_vec();
    for word in [24, 24 + 8 * entries.len() as u32, 0, 0x80000, entries.len() as u32] {
        grid.extend(word.to_be_bytes());
    }
    for entry in entries {
        grid.extend((entry.number as u16).to_be_bytes());
        grid.extend(((entry.bpm * 100.).round() as u16).to_be_bytes());
        grid.extend(((entry.at * 1000.).round() as u32).to_be_bytes());
    }
    let mut data = b"PMAI".to_vec();
    for word in [28, 28 + 16 + grid.len() as u32, 0, 0, 0, 0] {
        data.extend(word.to_be_bytes());
    }
    data.extend(b"PPTH");
    for word in [16u32, 16, 0] {
        data.extend(word.to_be_bytes());
    }
    data.extend(grid);
    data
}

#[test]
fn every_beat_stays_within_three_milliseconds() {
    for (name, times) in curves() {
        let map = Beats::read(&noted(&times)).unwrap();
        assert!(map.varies(), "{name}");
        let worst = times.iter().enumerate().map(|(n, at)| (map.time(n as f64) - at).abs()).fold(0., f64::max);
        println!("{name}: {} beats, {} pieces, worst {:.2} ms", times.len(), map.knots.len() - 1, worst * 1000.);
        assert!(worst <= NEAR + 0.0006, "{name} {worst}");
        for n in 0..4000 {
            let at = n as f64 * 0.09 - 5.;
            assert!((map.time(map.beat(at)) - at).abs() < 1e-9);
            assert!(map.beat(at + 0.01) > map.beat(at));
        }
    }
}

#[test]
fn a_steady_grid_is_one_piece() {
    for bpm in [70., 87.5, 120., 127.99, 128.01, 174., 174.03] {
        let mut times = noted(&played(0.123, 900, |_| bpm));
        times.iter_mut().for_each(|e| e.bpm = bpm);
        let map = Beats::read(&times).unwrap();
        assert!(!map.varies() && steady(&times) == Some(true), "{bpm}");
        assert_eq!(map.knots.len(), 2, "{bpm}");
        assert!((60. / map.length(100.) - bpm).abs() < 0.001);
    }
}

#[test]
fn small_rounding_is_steady_and_a_real_change_is_not() {
    let drift = |rise: f64| steady(&noted(&played(0., 600, |n| 120. + rise * n / 600.))).unwrap();
    assert!(drift(0.) && drift(0.01));
    assert!(!drift(0.2) && !drift(2.));
    assert_eq!(steady(&[]), None);
    assert_eq!(steady(&noted(&[0., 0.5])).unwrap(), true);
}

#[test]
fn the_grid_of_a_file_is_read_whole() {
    let entries = noted(&curves()[0].1);
    assert_eq!(super::entries(&file(&entries)).unwrap(), entries);
    let mut short = file(&entries);
    short.truncate(short.len() - 3);
    assert!(super::entries(&short).is_none());
    assert!(super::entries(b"PMAI").is_none());
    assert!(super::entries(b"nothing at all").is_none());
    let folder = std::env::temp_dir().join(format!("nu-beats-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("ANLZ0000.DAT");
    std::fs::write(&path, file(&entries)).unwrap();
    let text = path.to_str().unwrap();
    let map = unsafe { nu_beats_open(text.as_ptr(), text.len()) };
    assert!(unsafe { nu_beats_varies(map) });
    assert_eq!(unsafe { nu_beats_beat(map, 0.35) }.round(), 0.);
    unsafe { nu_beats_close(map) };
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(unsafe { nu_beats_open(text.as_ptr(), text.len()) }.is_null());
}

#[test]
fn quantize_finds_the_played_beat() {
    for (name, times) in curves() {
        let map = Beats::read(&noted(&times)).unwrap();
        let end = times[times.len() - 1] + 4.;
        for (n, at) in times.iter().enumerate().skip(1).take(times.len() - 2) {
            let gap = (times[n + 1] - at).min(at - times[n - 1]);
            for off in [-0.4, 0., 0.4] {
                let found = map.snap(at + off * gap, 1., end);
                assert!((found - at).abs() < 0.0036, "{name} beat {n} at {off}: {found} for {at}");
            }
            let bar = map.snap(*at, 4., times[times.len() - 1] + 0.01);
            assert!(times.iter().step_by(4).any(|t| (t - bar).abs() < 0.0036), "{name} {n}");
            let extended = map.beat(map.snap(*at, 4., end));
            assert!((extended - (extended / 4.).round() * 4.).abs() < 1e-8 && (extended - n as f64).abs() <= 2.01, "{name} {n}: {extended}");
        }
        assert!(map.snap(0., 1., end) >= 0.);
        assert!(map.snap(end - 0.001, 1., end) < end);
    }
}

#[test]
fn loops_hold_their_beats_and_jumps_land_on_the_same_place_in_the_beat() {
    for (name, times) in curves() {
        let map = Beats::read(&noted(&times)).unwrap();
        let end = times[times.len() - 1];
        for n in (4..times.len() - 40).step_by(7) {
            for beats in [1usize, 4, 16, 32] {
                let to = map.step(times[n], beats as f64, end);
                assert!((to - times[n + beats]).abs() < 0.0072, "{name} {n} {beats}");
            }
            let now = times[n] + 0.3 * (times[n + 1] - times[n]);
            let there = map.land(now, times[n + 30], 1., end);
            let phase = map.beat(there).rem_euclid(1.);
            assert!((phase - map.beat(now).rem_euclid(1.)).abs() < 1e-6 && (there - times[n + 30]).abs() < 0.4, "{name}");
        }
    }
}

#[test]
fn a_waiting_cue_starts_on_the_next_beat() {
    for (name, times) in curves() {
        let map = Beats::read(&noted(&times)).unwrap();
        let end = times[times.len() - 1];
        for n in (8..times.len() - 20).step_by(11) {
            let now = times[n] + 0.4 * (times[n + 1] - times[n]);
            let wait = map.hold(now, times[4], 1., 0.06, end);
            assert!((now + wait - times[n + 1]).abs() < 0.0072, "{name} {n} {wait}");
            assert_eq!(map.hold(times[n] + 0.02, times[4], 1., 0.06, end), 0., "{name} {n}");
            let bar = map.hold(now, times[4], 4., 0.06, end);
            assert!(times.iter().step_by(4).any(|t| (t - now - bar).abs() < 0.0072), "{name} {n}");
        }
    }
}

#[test]
fn two_maps_meet_on_the_beat_and_on_the_bar() {
    let all = curves();
    let maps: Vec<_> = all.iter().map(|(_, times)| Beats::read(&noted(times)).unwrap()).chain([Beats::even(0.2, 121.).unwrap()]).collect();
    for own in &maps {
        for lead in &maps {
            for ratio in [0.5, 1., 2.] {
                let at = own.meet(60., lead, 41.3, ratio, 4.);
                let gap = own.beat(at) - lead.beat(41.3) * ratio;
                assert!((gap - 4. * (gap / 4.).round()).abs() < 1e-6);
                assert!((at - 60.).abs() < 2.4 * own.length(60.));
            }
        }
    }
}

#[test]
fn bars_follow_the_numbers_in_the_file() {
    let times = played(0.4, 200, |n| 100. + n / 20.);
    let mut entries = noted(&times);
    for (n, entry) in entries.iter_mut().enumerate() {
        entry.number = if n < 102 { ((n + 2) % 4) as u8 + 1 } else { ((n + 1) % 4) as u8 + 1 };
    }
    let map = Beats::read(&entries).unwrap();
    for (n, entry) in entries.iter().enumerate() {
        assert_eq!(map.number(n as f64).rem_euclid(4.) as u8 + 1, entry.number, "{n}");
    }
    let [origin, length] = map.tangent(times[50] + 0.1);
    assert!((origin - times[50]).abs() < 0.004 && (length - (times[51] - times[50])).abs() < 0.01);
    assert_eq!(map.grid(0.).len(), entries.len());
    assert!(map.grid(0.).iter().zip(&entries).all(|(a, b)| a.number == b.number && (a.at - b.at).abs() < 0.0036));
}

#[test]
fn a_gap_holds_the_last_tempo() {
    let mut times = played(0., 200, |_| 120.);
    let late: Vec<f64> = played(times[199] + 21.23, 200, |_| 126.);
    times.extend(late);
    let mut entries = noted(&times);
    entries[199].bpm = 120.;
    entries.iter_mut().enumerate().for_each(|(n, e)| e.bpm = if n < 200 { 120. } else { 126. });
    let map = Beats::read(&entries).unwrap();
    assert!(map.varies());
    let inside = times[199] + 8.;
    assert!(!map.sure(inside) && map.sure(times[190]) && map.sure(times[210]));
    assert!(!map.covered(times[190], times[210]));
    assert_eq!(map.snap(inside, 1., 600.), inside);
    assert_eq!(map.step(times[190], 64., 600.), times[190]);
    assert_eq!(map.hold(inside, times[210], 4., 0.01, 600.), 0.);
    assert_eq!(map.meet(inside, &map, times[210], 1., 4.), inside);
    assert!((60. / map.length(inside) - 120.).abs() < 0.01);
    assert!((map.pace(inside, 0.2) - 2.).abs() < 1e-3);
    assert!((60. / map.length(times[300]) - 126.).abs() < 0.05);
    assert!((map.beat(times[200] + 0.0005) - map.beat(times[199]) - 42.).abs() < 0.01);
}

#[test]
fn an_anchor_in_the_middle_of_a_beat_is_a_break() {
    let mut times = played(0., 100, |_| 120.);
    times.extend(played(times[99] + 0.15, 100, |_| 120.));
    let mut entries = noted(&times);
    entries.iter_mut().for_each(|e| e.bpm = 120.);
    let map = Beats::read(&entries).unwrap();
    assert!(map.varies() && !map.sure(times[99] + 0.1));
    let before = map.time(98.8);
    let after = map.time(100.1);
    assert_eq!(map.snap(before, 4., 120.), before);
    assert_eq!(map.land(after, before, 4., 120.), before);
    assert_eq!(map.hold(before, after, 4., 0., 120.), 0.);
    assert_eq!(map.meet(before, &map, after, 1., 4.), before);
    assert!((60. / map.length(times[99] + 0.1) - 120.).abs() < 0.01);
}

#[test]
fn damaged_entries_make_no_map() {
    let good = noted(&played(0., 10, |_| 120.));
    for (n, at) in [(0, f64::NAN), (3, 0.2), (0, -1.)] {
        let mut list = good.clone();
        list[n].at = at;
        assert!(Beats::read(&list).is_none());
    }
    let mut list = good.clone();
    list[4].bpm = 0.;
    assert!(Beats::read(&list).is_none());
    assert!(Beats::read(&good[..1]).is_none());
    assert!(Beats::from_knots(&[[0., 0.], [4., 2.], [3., 4.]]).is_none());
    assert!(Beats::even(0., 0.).is_none());
}

#[test]
fn knots_travel_without_loss() {
    for (_, times) in curves() {
        let map = Beats::read(&noted(&times)).unwrap();
        let again = Beats::from_knots(&map.knots()).unwrap();
        assert!((0..900).all(|n| (map.time(n as f64) - again.time(n as f64)).abs() < 1e-9));
    }
}

#[test]
fn lines_are_the_beats_themselves() {
    let (_, times) = &curves()[1];
    let map = Beats::read(&noted(times)).unwrap();
    let mut out = [0f64; 2000];
    let count = unsafe { nu_beats_lines(&map, times[10] - 0.05, times[49] + 0.05, 1., out.as_mut_ptr(), 1000) };
    assert_eq!(count, 40);
    assert!((0..count).all(|n| (out[2 * n] - times[n + 10]).abs() < 0.0036 && out[2 * n + 1] == n as f64 + 10.));
    let bars = unsafe { nu_beats_lines(&map, times[10] - 0.05, times[49] + 0.05, 4., out.as_mut_ptr(), 1000) };
    assert_eq!(bars, 10);
    assert_eq!(unsafe { nu_beats_lines(&map, 0., 1e6, 1., out.as_mut_ptr(), 16) }, 16);
}
