const EXACT: u8 = 1;
const RELATIVE: u8 = 2;
const NEIGHBOR: u8 = 3;
const DIAGONAL: u8 = 4;
const TWO_STEPS: u8 = 5;
const FAR: u8 = 6;

fn known(key: u8) -> bool {
    (1..=24).contains(&key)
}

pub fn relate(key: u8, reference: u8) -> Option<(u8, i8)> {
    if !known(key) || !known(reference) {
        return None;
    }
    let wheel = |k: u8| ((k - 1) % 12) as i8;
    let steps = (wheel(key) - wheel(reference) + 18) % 12 - 6;
    let same = (key <= 12) == (reference <= 12);
    let relation = match (same, steps) {
        (true, 0) => EXACT,
        (false, 0) => RELATIVE,
        (true, -1 | 1) => NEIGHBOR,
        (false, -1 | 1) => DIAGONAL,
        (true, -2 | 2) => TWO_STEPS,
        _ => FAR,
    };
    Some((relation, steps))
}

pub fn tempo(bpm: f64, reference: f64) -> Option<(f64, i8)> {
    if ![bpm, reference].iter().all(|b| b.is_finite() && *b > 0.) {
        return None;
    }
    [(1., 0), (2., -1), (0.5, 1)]
        .map(|(scale, octave)| ((reference / (bpm * scale) - 1.) * 100., octave))
        .into_iter()
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::nu_studio_key_relation;

    #[test]
    fn relations_extend_the_wheel_used_by_the_browser() {
        for a in 1..=24 {
            for b in 1..=24 {
                let shared = nu_studio_key_relation(a, b);
                match relate(a, b) {
                    Some((r, _)) if r <= NEIGHBOR => assert_eq!(r, shared),
                    _ => assert_eq!(shared, 0),
                }
                let (there, back) = (relate(a, b).unwrap(), relate(b, a).unwrap());
                assert_eq!(there.0, back.0);
                assert!(there.1 == -back.1 || there.1 == -6 && back.1 == -6);
            }
            assert_eq!((1..=24).filter(|&b| relate(a, b).unwrap().0 < FAR).count(), 8);
        }
        assert_eq!(relate(1, 12), Some((NEIGHBOR, 1)));
        assert_eq!(relate(12, 2), Some((TWO_STEPS, -2)));
        assert_eq!(relate(21, 8), Some((DIAGONAL, 1)));
        assert_eq!(relate(8, 14), Some((FAR, -6)));
        assert_eq!(relate(0, 8), None);
        assert_eq!(relate(25, 8), None);
    }

    #[test]
    fn half_and_double_time_count() {
        assert_eq!(tempo(87., 174.), Some((0., -1)));
        assert_eq!(tempo(348., 174.), Some((0., 1)));
        assert_eq!(tempo(174., 174.), Some((0., 0)));
        let (pitch, octave) = tempo(172., 174.).unwrap();
        assert!((pitch - 1.1628).abs() < 0.001 && octave == 0);
        assert_eq!(tempo(0., 174.), None);
        assert_eq!(tempo(174., f64::NAN), None);
    }
}
