use crate::{iso, sweep};
use std::slice::from_raw_parts;

const FAINT: f64 = 0.01;
const STAGES: [f64; 3] = [30., 15., 5.];
const NEAR: f64 = 0.5;
const QUIET: u32 = 8;
const WINDOW: f64 = 0.2;

#[repr(C)]
#[derive(Clone, Copy)]
struct Channel {
    at: f64,
    end: f64,
    rate: f64,
    fader: f64,
    knobs: [f64; 3],
    filter: f64,
    turn: f64,
    plays: bool,
    cuts: bool,
    circles: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sign {
    channel: i32,
    stage: i32,
    left: f64,
}

const NOTHING: Sign = Sign { channel: -1, stage: 0, left: 0. };

impl Channel {
    fn heard(&self) -> bool {
        let band = |knob: f64| if self.cuts { iso::gain(knob) } else { 10f64.powf(knob / 20.) };
        let open = self.knobs.map(band).into_iter().fold(0., f64::max);
        self.plays && self.fader * open * sweep::opening(self.filter) > FAINT
    }

    fn left(&self) -> f64 {
        let turns = self.turn >= self.at - NEAR && self.turn < self.end;
        if self.circles || turns || self.rate.is_nan() || self.rate <= 0. {
            return f64::INFINITY;
        }
        ((self.end - self.at) / self.rate).max(0.)
    }
}

fn sign(channels: &[Channel]) -> Sign {
    let last = channels.iter().enumerate().filter(|(_, c)| c.heard()).map(|(i, c)| (i, c.left())).reduce(|a, b| if b.1 > a.1 { b } else { a });
    match last {
        Some((channel, left)) if left <= STAGES[0] => {
            Sign { channel: channel as i32, stage: STAGES.iter().filter(|&&s| left <= s).count() as i32, left }
        }
        _ => NOTHING,
    }
}

fn silence(bins: &[u8], rate: f64) -> f64 {
    let loud = |i: usize| bins[3 * i..3 * i + 3].iter().map(|&v| v as u32).sum::<u32>();
    let count = bins.len() / 3;
    let size = ((rate * WINDOW).round() as usize).clamp(1, count.max(1));
    if count == 0 {
        return 0.;
    }
    let mut sum: u32 = (count - size..count).map(loud).sum();
    let mut from = count - size;
    while sum < QUIET * size as u32 {
        if from == 0 {
            return 0.;
        }
        from -= 1;
        sum = sum + loud(from) - loud(from + size);
    }
    let last = (from..from + size).rev().find(|&i| loud(i) >= QUIET).unwrap_or(from);
    (last + 1) as f64 / rate
}

#[no_mangle]
unsafe extern "C" fn nu_studio_ending(channels: *const Channel, count: usize, out: *mut Sign) -> bool {
    if channels.is_null() || out.is_null() || !(1..=16).contains(&count) {
        return false;
    }
    *out = sign(from_raw_parts(channels, count));
    (*out).stage > 0
}

#[no_mangle]
unsafe extern "C" fn nu_studio_silence(bins: *const u8, count: usize, rate: f64) -> f64 {
    if bins.is_null() || !(1..=400_000_000).contains(&count) || !(0.01..=1e6).contains(&rate) {
        return -1.;
    }
    silence(from_raw_parts(bins, count * 3), rate)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SONG: Channel = Channel {
        at: 100.,
        end: 200.,
        rate: 1.,
        fader: 1.,
        knobs: [0.; 3],
        filter: 0.,
        turn: f64::NAN,
        plays: true,
        cuts: true,
        circles: false,
    };

    fn near(left: f64) -> Channel {
        Channel { at: 200. - left, ..SONG }
    }

    fn told(channels: &[Channel]) -> Option<(usize, i32)> {
        let sign = sign(channels);
        (sign.channel >= 0).then_some((sign.channel as usize, sign.stage))
    }

    #[test]
    fn three_steps_toward_the_end() {
        assert_eq!(told(&[SONG]), None);
        assert_eq!(told(&[near(30.01)]), None);
        for (left, stage) in [(30., 1), (15.01, 1), (15., 2), (5.01, 2), (5., 3), (0.1, 3), (0., 3)] {
            assert_eq!(told(&[near(left)]), Some((0, stage)), "{left}");
            assert!((sign(&[near(left)]).left - left).abs() < 1e-9);
        }
    }

    #[test]
    fn the_silent_rest_of_a_file_still_warns_and_shows_zero() {
        let sign = sign(&[near(-4.)]);
        assert_eq!((sign.channel, sign.stage, sign.left), (0, 3, 0.));
    }

    #[test]
    fn the_time_left_follows_the_tempo() {
        assert_eq!(told(&[Channel { rate: 1.1, ..near(32.) }]), Some((0, 1)));
        assert_eq!(told(&[Channel { rate: 0.9, ..near(28.) }]), None);
        assert!((sign(&[Channel { rate: 0.8, ..near(8.) }]).left - 10.).abs() < 1e-9);
        assert_eq!(told(&[Channel { rate: 0., ..near(3.) }]), None);
        assert_eq!(told(&[Channel { rate: f64::NAN, ..near(3.) }]), None);
    }

    #[test]
    fn a_loop_has_no_end() {
        assert_eq!(told(&[Channel { circles: true, ..near(3.) }]), None);
        assert_eq!(told(&[Channel { circles: true, ..near(20.) }, near(10.)]), None);
    }

    #[test]
    fn a_loop_that_starts_by_itself_counts_until_it_is_passed() {
        assert_eq!(told(&[Channel { turn: 190., ..near(20.) }]), None);
        assert_eq!(told(&[Channel { turn: 180., ..near(19.6) }]), None);
        assert_eq!(told(&[Channel { turn: 180., ..near(19.4) }]), Some((0, 1)));
        assert_eq!(told(&[Channel { turn: 201., ..near(20.) }]), Some((0, 1)));
    }

    #[test]
    fn nothing_plays_nothing_warns() {
        assert_eq!(told(&[]), None);
        assert_eq!(told(&[Channel { plays: false, ..near(3.) }]), None);
        assert_eq!(told(&[Channel { fader: 0., ..near(3.) }]), None);
    }

    #[test]
    fn a_deck_that_cannot_be_heard_does_not_help() {
        let closed = |c: Channel| assert_eq!(told(&[near(20.), c]), Some((0, 1)));
        let open = |c: Channel| assert_eq!(told(&[near(20.), c]), None);
        open(SONG);
        closed(Channel { plays: false, ..SONG });
        closed(Channel { fader: 0., ..SONG });
        closed(Channel { fader: 0.005, ..SONG });
        open(Channel { fader: 0.05, ..SONG });
        closed(Channel { knobs: [-24.; 3], ..SONG });
        open(Channel { knobs: [-24., -24., 0.], ..SONG });
        open(Channel { knobs: [-24.; 3], cuts: false, ..SONG });
        closed(Channel { knobs: [-24.; 3], cuts: false, fader: 0.1, ..SONG });
        for side in [-1., 1.] {
            closed(Channel { filter: side, ..SONG });
            open(Channel { filter: 0.9 * side, ..SONG });
        }
    }

    #[test]
    fn the_last_song_warns() {
        assert_eq!(told(&[near(8.), near(20.)]), Some((1, 1)));
        assert_eq!(told(&[near(20.), near(8.)]), Some((0, 1)));
        assert_eq!(told(&[near(8.), near(8.)]), Some((0, 2)));
        assert_eq!(told(&[near(4.), near(12.), near(29.), near(2.)]), Some((2, 1)));
        assert_eq!(told(&[near(4.), near(12.), Channel { fader: 0., ..near(29.) }, near(2.)]), Some((1, 2)));
        assert_eq!(told(&[near(4.), near(12.), near(29.), near(31.)]), None);
    }

    fn wave(parts: &[(usize, u8)]) -> Vec<u8> {
        parts.iter().flat_map(|&(count, v)| std::iter::repeat_n([v, 0, 0], count).flatten()).collect()
    }

    #[test]
    fn the_end_is_where_the_music_stops() {
        let rate = 70.;
        assert_eq!(silence(&wave(&[(700, 90)]), rate), 10.);
        assert_eq!(silence(&wave(&[(700, 90), (350, 0)]), rate), 10.);
        assert_eq!(silence(&wave(&[(700, 90), (350, 3)]), rate), 10.);
        assert_eq!(silence(&wave(&[(700, 90), (140, 20), (350, 2)]), rate), 12.);
        assert_eq!(silence(&wave(&[(350, 90), (700, 0), (70, 90), (70, 0)]), rate), 16.);
    }

    #[test]
    fn a_click_after_the_end_is_not_music_and_a_last_kick_is() {
        let rate = 70.;
        assert_eq!(silence(&wave(&[(700, 90), (140, 0), (1, 100), (140, 0)]), rate), 10.);
        assert_eq!(silence(&wave(&[(700, 90), (140, 0), (7, 60), (140, 0)]), rate), 847. / 70.);
    }

    #[test]
    fn silent_and_tiny_files_are_safe() {
        assert_eq!(silence(&wave(&[(700, 0)]), 70.), 0.);
        assert_eq!(silence(&wave(&[(1, 90)]), 70.), 1. / 70.);
        assert_eq!(silence(&[], 70.), 0.);
        unsafe {
            assert_eq!(nu_studio_silence(std::ptr::null(), 4, 70.), -1.);
            assert_eq!(nu_studio_silence([0u8; 3].as_ptr(), 1, f64::NAN), -1.);
            let mut out = NOTHING;
            assert!(!nu_studio_ending(std::ptr::null(), 2, &mut out));
            assert!(!nu_studio_ending([SONG].as_ptr(), 1, &mut out));
            assert!(nu_studio_ending([SONG, near(4.)].as_ptr().add(1), 1, &mut out));
            assert_eq!((out.channel, out.stage), (0, 3));
        }
    }
}
