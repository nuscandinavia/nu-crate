const SAME: f64 = 0.005;
const APART: f64 = 0.25;
const GRIP: f64 = 0.2;

fn points(bpm: f64, near: f64) -> impl Iterator<Item = f64> {
    let own = (bpm - bpm.round()).abs() >= APART;
    let base = near.round();
    (-1..=1)
        .map(move |i| base + i as f64)
        .map(move |v| if (v - bpm).abs() < SAME { bpm } else { v })
        .chain(own.then_some(bpm))
}

fn valid(bpm: f64, rates: &[f64]) -> bool {
    bpm.is_finite() && bpm > 0. && rates.iter().all(|v| v.is_finite() && *v > 0.)
}

fn snap(bpm: f64, now: f64, wanted: f64, low: f64, high: f64) -> f64 {
    if !valid(bpm, &[now, wanted, low, high]) || low > high {
        return wanted;
    }
    let (at, hand) = (bpm * now, bpm * wanted.clamp(low, high));
    let inside = |v: &f64| *v >= bpm * low - 1e-9 && *v <= bpm * high + 1e-9;
    let Some(next) = points(bpm, hand)
        .filter(inside)
        .min_by(|a, b| (a - hand).abs().total_cmp(&(b - hand).abs()))
    else {
        return wanted.clamp(low, high);
    };
    let gain = (hand - at).abs() - (hand - next).abs();
    if gain <= GRIP * (next - at).abs() { now } else { next / bpm }
}

fn step(bpm: f64, now: f64, up: bool) -> f64 {
    if !valid(bpm, &[now]) {
        return now;
    }
    let at = bpm * now;
    let next = if up {
        points(bpm, at).filter(|v| *v > at + SAME).min_by(f64::total_cmp)
    } else {
        points(bpm, at).filter(|v| *v < at - SAME).max_by(f64::total_cmp)
    };
    next.map_or(now, |v| v / bpm)
}

#[no_mangle]
extern "C" fn nu_tempo_snap(bpm: f64, now: f64, wanted: f64, low: f64, high: f64) -> f64 {
    snap(bpm, now, wanted, low, high)
}

#[no_mangle]
extern "C" fn nu_tempo_step(bpm: f64, now: f64, up: bool) -> f64 {
    step(bpm, now, up)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(bpm: f64, start: f64, range: f64, hands: impl IntoIterator<Item = f64>) -> Vec<f64> {
        let mut now = start / bpm;
        hands
            .into_iter()
            .map(|hand| {
                now = snap(bpm, now, hand / bpm, 1. - range, 1. + range);
                bpm * now
            })
            .collect()
    }

    fn whole(v: f64) -> bool {
        (v - v.round()).abs() < 1e-9
    }

    #[test]
    fn a_slow_pull_visits_every_whole_tempo_once() {
        let up = pull(128., 128., 0.1, (0..=1200).map(|i| 128. + i as f64 / 100.));
        assert!(up.iter().all(|v| whole(*v)) && up.windows(2).all(|w| w[1] >= w[0]));
        let mut seen: Vec<_> = up.iter().map(|v| v.round() as i32).collect();
        seen.dedup();
        assert_eq!(seen, (128..=140).collect::<Vec<_>>());
    }

    #[test]
    fn a_trembling_hand_does_not_flutter() {
        let shaky = (0..400).map(|i| 128.5 + if i % 2 == 0 { 0.08 } else { -0.08 });
        assert!(pull(128., 128., 0.1, shaky).iter().all(|v| *v == 128.));
        let shaky = (0..400).map(|i| 128.5 + if i % 2 == 0 { 0.08 } else { -0.08 });
        assert!(pull(128., 129., 0.1, shaky).iter().all(|v| (*v - 129.).abs() < 1e-9));
    }

    #[test]
    fn it_never_moves_against_the_hand() {
        for start in [127.96, 128.13, 128.46, 128.5, 128.87] {
            let up = pull(127.96, start, 0.1, (0..300).map(|i| start + i as f64 / 100.));
            assert!(up.iter().all(|v| *v >= start - 1e-9) && whole(up[299]), "{start}");
            let down = pull(127.96, start, 0.1, (0..300).map(|i| start - i as f64 / 100.));
            assert!(down.iter().all(|v| *v <= start + 1e-9) && whole(down[299]), "{start}");
        }
    }

    #[test]
    fn the_original_tempo_stays_in_reach() {
        assert_eq!(snap(128., 129. / 128., 1.0001, 0.9, 1.1), 1.);
        assert_eq!(snap(127.5, 1.02, 1.0002, 0.9, 1.1), 1.);
        assert_eq!(snap(174.000001, 175. / 174., 1.0001, 0.9, 1.1), 1.);
        let near = 127.96 * snap(127.96, 1.02, 1.0002, 0.9, 1.1);
        assert!((near - 128.).abs() < 1e-9);
        let halves = pull(127.5, 126., 0.1, (0..=300).map(|i| 126. + i as f64 / 100.));
        assert!(halves.contains(&127.5) && halves.iter().any(|v| *v == 128.));
    }

    #[test]
    fn the_ends_hold_the_last_whole_tempo_inside() {
        assert_eq!((128. * snap(128., 1., 1.4, 0.9, 1.1)).round(), 140.);
        assert_eq!((128. * snap(128., 1., 0.4, 0.9, 1.1)).round(), 116.);
        let out = 1.2387654;
        let first = 128. * snap(128., out, out - 0.0002, 0.94, out);
        assert_eq!(first, 128. * out);
        let later = 128. * snap(128., out, out - 0.008, 0.94, out);
        assert!((later - 158.).abs() < 1e-9);
    }

    #[test]
    fn steps_go_to_the_next_whole_tempo() {
        let at = |bpm: f64, now: f64, up| bpm * step(bpm, now / bpm, up);
        for (now, down, up) in [(128., 127., 129.), (128.46, 128., 129.), (127.96, 127., 128.), (128.98, 128., 129.)] {
            assert!((at(128., now, false) - down).abs() < 1e-9, "{now}");
            assert!((at(128., now, true) - up).abs() < 1e-9, "{now}");
        }
        assert_eq!(at(127.5, 128., false), 127.5);
        assert_eq!(at(127.5, 127.5, false).round(), 127.);
        assert_eq!(step(128., 127. / 128., true), 1.);
    }

    #[test]
    fn bad_numbers_leave_the_tempo_alone() {
        assert_eq!(snap(0., 1., 1.03, 0.9, 1.1), 1.03);
        assert_eq!(snap(f64::NAN, 1., 1.03, 0.9, 1.1), 1.03);
        assert_eq!(step(f64::INFINITY, 1.02, true), 1.02);
    }
}
