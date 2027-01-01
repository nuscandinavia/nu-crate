use super::*;
use crate::second::shape::RATE;

fn made(parts: &[(usize, f32)], half: bool) -> Shape {
    let beat = RATE as usize / 3;
    let wave: Vec<_> = (0..beat).map(|i| (std::f64::consts::TAU * 60. * i as f64 / RATE).sin() as f32).collect();
    let mut noise = 1u32;
    let mut sound = vec![];
    for &(bars, bass) in parts {
        for k in 0..bars * 4 {
            let level = if half && k % 2 == 1 { 0. } else { bass };
            sound.extend(wave.iter().map(|x| {
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                0.6 * level * x + 0.04 * ((noise >> 16) as f32 / 32768. - 1.)
            }));
        }
    }
    Shape::new(&sound, 180., 0., "", false).unwrap()
}

#[test]
fn the_last_drop_is_on_the_grid_of_the_first() {
    for (c, second, last, e) in [(48, 92, 140, 112), (32, 80, 136, 80), (32, 80, 136, 88), (16, 56, 96, 56), (17, 57, 97, 57)] {
        let shape = made(&[(c, 0.), (second - c - 16, 1.), (16, 0.), (last - second - 16, 1.), (16, 0.), (16, 1.)], false);
        for h in [None, Some(last - 4), Some(last + 8), Some(last + 16)] {
            let got = find(&shape, c * 4, Some(e * 4), h.map(|h| h * 4));
            assert_eq!(got, Returns { last: Some(last * 4), flat: false });
        }
        assert_eq!(find(&shape, c * 4, None, None), Returns::default());
        assert_eq!(find(&shape, c * 4, Some(last * 4), None), Returns::default());
    }
}

#[test]
fn two_drops_and_uncertain_returns_stay_put() {
    for (gap, tail, level) in [(0, 0, 0.), (1, 24, 1.), (4, 24, 1.), (16, 24, 0.5), (16, 15, 1.), (15, 24, 1.)] {
        let shape = made(&[(16, 0.), (24, 1.), (16, 0.), (24, 1.), (gap, 0.), (tail, level)], false);
        assert_eq!(find(&shape, 64, Some(224), None), Returns::default(), "{gap} {tail} {level}");
    }
}

#[test]
fn short_fills_and_half_time_leave_the_bass_running() {
    for fill in [0, 1, 3] {
        let shape = made(&[(16, 0.), (24, 1.), (fill, 0.), (40, 1.)], fill != 1);
        assert_eq!(find(&shape, 64, Some(224), None), Returns { last: None, flat: true });
    }
    let shape = made(&[(16, 0.), (24, 1.), (16, 0.), (24, 1.), (16, 0.), (24, 1.)], true);
    assert_eq!(find(&shape, 64, Some(224), None), Returns { last: Some(384), flat: false });
}

#[test]
fn silence_and_missing_data_do_not_decide() {
    let quiet = Shape { low: vec![0.; 480], high: vec![0.; 480], ..Shape::default() };
    for (c, e) in [(64, 224), (64, 0), (64, 1000), (0, 480), (468, 476)] {
        assert_eq!(find(&quiet, c, Some(e), None), Returns::default());
    }
}
