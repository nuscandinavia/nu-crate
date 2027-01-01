const SLACK: f64 = 0.0005;

fn nearest(times: &[f64], at: f64) -> Option<usize> {
    let set = || times.iter().enumerate().filter(|(_, time)| time.is_finite());
    let gap = set().map(|(_, time)| (time - at).abs()).min_by(f64::total_cmp)?;
    set().filter(|(_, time)| (*time - at).abs() <= gap + SLACK).min_by(|a, b| a.1.total_cmp(b.1)).map(|(slot, _)| slot)
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_nearest_cue(times: *const f64, count: usize, at: f64) -> usize {
    if times.is_null() || count == 0 || !at.is_finite() {
        return 0;
    }
    nearest(std::slice::from_raw_parts(times, count), at).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: f64 = f64::NAN;

    #[test]
    fn the_cue_next_to_the_playhead_wins_on_either_side() {
        let times = [10., 26., 42., NONE, 80., NONE, NONE, 120.];
        for (at, slot) in [(0., 0), (17.9, 0), (18.1, 1), (30., 1), (42., 2), (60., 2), (62., 4), (99., 4), (101., 7), (400., 7), (-3., 0)] {
            assert_eq!(nearest(&times, at), Some(slot), "{at}");
        }
    }

    #[test]
    fn a_tie_takes_the_earlier_cue_whatever_its_letter() {
        assert_eq!(nearest(&[40., 20., NONE], 30.), Some(1));
        assert_eq!(nearest(&[20., 40.], 30.), Some(0));
        assert_eq!(nearest(&[32.2, 0.2 + 32.], 32.2), Some(0));
        let beat = 60. / 174.;
        assert_eq!(nearest(&[beat * 64., beat * 32.], beat * 48.), Some(1));
        assert_eq!(nearest(&[beat * 64., beat * 32.], beat * 48. + 0.001), Some(0));
    }

    #[test]
    fn a_track_without_hot_cues_opens_the_first_pad() {
        assert_eq!(nearest(&[NONE; 8], 12.), None);
        assert_eq!(unsafe { nu_studio_nearest_cue([NONE; 8].as_ptr(), 8, 12.) }, 0);
        assert_eq!(unsafe { nu_studio_nearest_cue(std::ptr::null(), 8, 12.) }, 0);
        assert_eq!(unsafe { nu_studio_nearest_cue([1., 2.].as_ptr(), 2, NONE) }, 0);
        assert_eq!(unsafe { nu_studio_nearest_cue([NONE, 2.].as_ptr(), 2, 12.) }, 1);
    }
}
