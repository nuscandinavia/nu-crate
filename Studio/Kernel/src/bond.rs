const MAJOR: [u32; 2] = [rgba(255, 215), rgba(0, 170)];
const PHRASE: [u32; 2] = [rgba(255, 245), rgba(0, 185)];
const RUNG: [u32; 2] = [rgba(255, 150), rgba(0, 90)];
const ROOM: f64 = 18.;

const fn rgba(white: u32, alpha: u32) -> u32 {
    let ink = white * alpha / 255;
    ink << 24 | ink << 16 | ink << 8 | alpha
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Tie {
    pub beats: [i32; 2],
    pub starts: [i32; 2],
}

fn tie(scales: [f64; 2], beats: [f64; 2]) -> Option<Tie> {
    if !scales.iter().all(|v| v.is_finite() && *v > 0.) || !beats.iter().all(|v| v.is_finite() && v.abs() < 1e7) {
        return None;
    }
    let slow = scales[0].min(scales[1]);
    let paces = scales.map(|v| v / slow);
    if paces.iter().any(|v| (v - v.round()).abs() > 1e-6 || *v > 64.) {
        return None;
    }
    let lead = if paces[0] <= paces[1] { 0 } else { 1 };
    let starts = [0, 1].map(|i| if i == lead { 0 } else { (beats[i] - beats[lead] * paces[i]).round() as i32 });
    Some(Tie { beats: paces.map(|v| v.round() as i32), starts })
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rail {
    pub width: usize,
    pub pixels: f64,
    pub origin: f64,
    pub beat: f64,
    pub end: f64,
    pub lane: usize,
}

fn stroke(row: &mut [u32], x: f64, dots: usize, [ink, halo]: [u32; 2]) {
    let left = (x - dots as f64 / 2.).round() as i64;
    for i in left - 1..left + dots as i64 + 1 {
        if let Some(pixel) = usize::try_from(i).ok().and_then(|i| row.get_mut(i)) {
            let wanted = if (left..left + dots as i64).contains(&i) { ink } else { halo };
            if wanted & 255 >= *pixel & 255 {
                *pixel = wanted;
            }
        }
    }
}

fn lines(wave: &mut [u32], gap: &mut [u32], rail: &Rail, tie: &Tie) {
    let every = tie.beats[rail.lane] as f64;
    let start = tie.starts[rail.lane] as f64;
    let space = rail.beat * every;
    let Some(step) = [1i64, 4, 16, 64, 256].into_iter().find(|s| *s as f64 * space >= ROOM * rail.pixels) else { return };
    let at = |j: i64| rail.origin + (start + j as f64 * every) * rail.beat;
    let first = (((-rail.origin / rail.beat).max(0.) - start) / every).ceil() as i64;
    let last = (((rail.width as f64).min(rail.end) - rail.origin) / rail.beat - start) / every;
    let mut j = first.div_euclid(step) * step + if first.rem_euclid(step) == 0 { 0 } else { step };
    while j as f64 <= last {
        let shared = (0..2).all(|i| (tie.starts[i] as i64 + j * tie.beats[i] as i64) % 4 == 0);
        let dots = |v: f64| ((v * rail.pixels).round() as usize).max(1);
        if shared && j % (step * 16) == 0 {
            stroke(wave, at(j), dots(1.), PHRASE);
            stroke(gap, at(j), dots(1.), PHRASE);
        } else if shared && j % (step * 4) == 0 {
            stroke(wave, at(j), dots(0.5), MAJOR);
            stroke(gap, at(j), dots(0.5), MAJOR);
        } else {
            stroke(gap, at(j), dots(0.5), RUNG);
        }
        j += step;
    }
}

/// # Safety
/// Out points to one writable tie.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_tie(scale_a: f64, scale_b: f64, beat_a: f64, beat_b: f64, out: *mut Tie) -> bool {
    match tie([scale_a, scale_b], [beat_a, beat_b]) {
        Some(found) if !out.is_null() => {
            *out = found;
            true
        }
        _ => false,
    }
}

/// # Safety
/// Wave and gap each hold rail.width premultiplied RGBA words.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_bond(wave: *mut u32, gap: *mut u32, rail: *const Rail, tie: *const Tie) -> bool {
    let (Some(rail), Some(tie)) = (rail.as_ref(), tie.as_ref()) else { return false };
    if wave.is_null()
        || gap.is_null()
        || !(1..=16384).contains(&rail.width)
        || rail.lane > 1
        || tie.beats.iter().any(|v| !(1..=64).contains(v))
        || ![rail.pixels, rail.origin, rail.beat].iter().all(|v| v.is_finite())
        || rail.end.is_nan()
        || rail.pixels <= 0.
        || rail.beat <= 0.
        || rail.origin.abs() > 1e12
    {
        return false;
    }
    let (rail, tie) = (*rail, *tie);
    std::panic::catch_unwind(|| {
        let wave = std::slice::from_raw_parts_mut(wave, rail.width);
        let gap = std::slice::from_raw_parts_mut(gap, rail.width);
        lines(wave, gap, &rail, &tie);
        [wave, gap].into_iter().flatten().for_each(|pixel| *pixel = pixel.to_be());
        true
    })
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rail(width: usize, origin: f64, beat: f64, lane: usize) -> Rail {
        Rail { width, pixels: 2., origin, beat, end: f64::INFINITY, lane }
    }

    fn drawn(rail: &Rail, tie: &Tie) -> [Vec<(usize, bool)>; 2] {
        let (mut wave, mut gap) = (vec![0; rail.width], vec![0; rail.width]);
        assert!(unsafe { nu_studio_bond(wave.as_mut_ptr(), gap.as_mut_ptr(), rail, tie) });
        [wave, gap].map(|row| {
            let ink: Vec<u32> = row.into_iter().map(u32::from_be).collect();
            (0..ink.len()).filter(|&i| ink[i] >> 8 != 0 && (i == 0 || ink[i - 1] >> 8 == 0)).map(|i| (i, ink[i] == RUNG[0])).collect()
        })
    }

    #[test]
    fn equal_tempos_share_every_beat_and_only_common_bars() {
        let even = tie([1., 1.], [37.2, 5.2]).unwrap();
        assert_eq!(even, Tie { beats: [1, 1], starts: [0, -32] });
        let [bars, gap] = drawn(&rail(900, 10., 100., 0), &even);
        assert_eq!(bars.iter().map(|b| b.0).collect::<Vec<_>>(), [9, 410, 810]);
        assert_eq!(gap.len(), 9);
        assert_eq!(gap.iter().filter(|g| g.1).count(), 6);
        let apart = tie([1., 1.], [37.2, 6.2]).unwrap();
        let [bars, gap] = drawn(&rail(900, 10., 100., 0), &apart);
        assert!(bars.is_empty());
        assert_eq!(gap.len(), 9);
        assert!(gap.iter().all(|g| g.1));
    }

    #[test]
    fn half_time_meets_on_the_same_places_in_both_lanes() {
        for (scales, beats) in [([2., 1.], [193.5, 32.75]), ([1., 0.5], [193.5, 32.75])] {
            let found = tie(scales, beats).unwrap();
            assert_eq!(found, Tie { beats: [2, 1], starts: [128, 0] });
            let at = 500.;
            let fast = rail(1000, at - beats[0] * 50., 50., 0);
            let slow = rail(1000, at - beats[1] * 100., 100., 1);
            assert_eq!(drawn(&fast, &found), drawn(&slow, &found));
            assert_eq!(drawn(&fast, &found)[0].len(), 3);
        }
    }

    #[test]
    fn ties_need_whole_steps_and_real_positions() {
        assert!(tie([1., 1.5], [0., 0.]).is_none());
        assert!(tie([1., 0.], [0., 0.]).is_none());
        assert!(tie([1., 1.], [f64::NAN, 0.]).is_none());
        assert_eq!(tie([1., 4.], [3., 13.]).unwrap(), Tie { beats: [1, 4], starts: [0, 1] });
    }

    #[test]
    fn far_out_the_lines_thin_out_and_never_crowd() {
        let even = tie([1., 1.], [64., 0.]).unwrap();
        for beat in [100., 40., 20., 9., 3., 1., 0.4] {
            let [bars, gap] = drawn(&rail(4000, 0., beat, 0), &even);
            assert!(gap.windows(2).all(|w| w[1].0 - w[0].0 >= 35), "{beat}");
            assert!(gap.len() >= 4 && gap.len() >= bars.len() && !bars.is_empty(), "{beat}");
        }
        let [bars, gap] = drawn(&rail(4000, 0., 0.01, 0), &even);
        assert!(bars.is_empty() && gap.is_empty());
    }

    #[test]
    fn nothing_before_the_first_beat_or_after_the_end() {
        let even = tie([1., 1.], [0., 0.]).unwrap();
        let [_, gap] = drawn(&Rail { end: 700., ..rail(1000, 250., 100., 0) }, &even);
        assert_eq!(gap.iter().map(|g| g.0).collect::<Vec<_>>(), [249, 350, 450, 550, 650]);
        let mut pixel = [0u32; 2];
        let (first, second) = pixel.split_at_mut(1);
        let bad = Rail { beat: 0., ..rail(1, 0., 1., 0) };
        assert!(!unsafe { nu_studio_bond(first.as_mut_ptr(), second.as_mut_ptr(), &bad, &even) });
    }
}
