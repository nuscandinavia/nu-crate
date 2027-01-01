const FRAME: f64 = 117.;
const LIST: f64 = 237.;
const ROW: f64 = 28.;
const STEMS: f64 = 38.;
const STEMS_SMALL: f64 = 25.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wish {
    pub decks: usize,
    pub half: bool,
    pub rows: [bool; 3],
    pub movable: [bool; 3],
    pub room: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Fit {
    pub lane: f64,
    pub strip: f64,
    pub stems: f64,
    pub controls: f64,
    pub slider: f64,
    pub least: f64,
    pub mixer: i32,
    pub rows: u32,
}

fn take(over: &mut f64, most: f64) -> f64 {
    let given = over.max(0.).ceil().min(most);
    *over -= given;
    given
}

pub fn fit(wish: &Wish) -> Fit {
    let count = wish.decks.max(1) as f64;
    let four = wish.decks > 2;
    let half = wish.half && !four;
    let (mut lane, strip, slider, base) = match (four, half) {
        (true, _) => (55., 42., 113., 252.),
        (_, true) => (95., 56., 200., 252.),
        _ => (95., 96., 246., 476. - count * 96.),
    };
    let mut rows = wish.rows;
    let sound = |rows: &[bool; 3]| rows.iter().filter(|on| **on).count() as f64 * ROW;
    let small = 14. - sound(&rows) / 2.;
    let full = count * (lane + 1.) + base + sound(&rows);
    let whole = Fit {
        lane,
        strip,
        stems: if four { strip - small.max(0.) } else { strip },
        controls: base + sound(&rows),
        slider,
        least: FRAME + LIST + full,
        mixer: if half { 1 } else { 0 },
        rows: mask(&rows),
    };
    let mut over = whole.least - wish.room;
    if over.is_nan() || over <= 0. {
        return whole;
    }
    let (near, far) = if four { (44., 38.) } else { (72., 56.) };
    let mut list = LIST;
    let give = |lane: &mut f64, over: &mut f64, floor: f64| {
        let each = (over.max(0.) / count).ceil().min((*lane - floor).max(0.));
        *lane -= each;
        *over -= each * count;
    };
    give(&mut lane, &mut over, near);
    list -= take(&mut over, 37.);
    let steps: &[(f64, i32)] = match (four, half) {
        (true, _) => &[(228., 2)],
        (_, true) => &[(224., 2)],
        _ => &[(252., 1), (224., 2)],
    };
    let (mut controls, mut mixer) = (base, whole.mixer);
    for &(next, size) in steps.iter().filter(|step| step.0 < base) {
        if over > 0. {
            over -= controls - next;
            (controls, mixer) = (next, size);
        }
    }
    give(&mut lane, &mut over, far);
    list -= take(&mut over, 40.);
    for index in [2, 1] {
        if over > 0. && rows[index] && wish.movable[index] {
            rows[index] = false;
            over -= ROW;
        }
    }
    list = (list - over).clamp(120., LIST);
    let controls = controls + sound(&rows);
    let (deck, frame, stem) = if four { ((controls - 1.) / 2., 71., STEMS_SMALL) } else { (controls, 150., STEMS) };
    let strip = if four || half { strip } else { strip.min(controls - sound(&rows) - 168.) };
    let within = |rest: f64| strip.min((deck - rest).floor()).max(12.);
    Fit {
        lane,
        strip: within(frame),
        stems: within(frame + stem),
        controls,
        slider: slider.min((deck - if four { 12. } else { 24. }).floor()),
        least: FRAME + count * (lane + 1.) + controls + list.min(160.),
        mixer,
        rows: mask(&rows),
    }
}

fn mask(rows: &[bool; 3]) -> u32 {
    rows.iter().enumerate().map(|(n, on)| (*on as u32) << n).sum()
}

/// # Safety
/// out points to one writable Fit.
#[no_mangle]
pub unsafe extern "C" fn nu_deck_fit(decks: u32, half: bool, rows: u32, movable: u32, room: f64, out: *mut Fit) {
    let bits = |value: u32| [0, 1, 2].map(|n| value >> n & 1 == 1);
    let wish = Wish { decks: decks.min(4) as usize, half, rows: bits(rows), movable: bits(movable), room };
    if let Some(out) = unsafe { out.as_mut() } {
        *out = fit(&wish);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [bool; 3] = [true; 3];

    fn wish(decks: usize, half: bool, rows: usize, room: f64) -> Wish {
        Wish { decks, half, rows: [0, 1, 2].map(|n| n < rows), movable: [false, true, true], room }
    }

    fn cases() -> impl Iterator<Item = (usize, bool, usize)> {
        [(2, true), (2, false), (4, true), (4, false)].into_iter().flat_map(|(d, h)| (0..4).map(move |r| (d, h, r)))
    }

    #[test]
    fn tall_displays_keep_every_size() {
        for (decks, half, rows) in cases() {
            let sound = rows as f64 * 28.;
            let fit = fit(&wish(decks, half, rows, 946.));
            let low = half && decks == 2;
            let (lane, strip, slider) = if decks == 4 { (55., 42., 113.) } else if low { (95., 56., 200.) } else { (95., 96., 246.) };
            let controls = if low { 252. + sound } else { 476. + sound - decks as f64 * (lane + 1.) };
            assert_eq!((fit.lane, fit.strip, fit.slider, fit.controls), (lane, strip, slider, controls), "{decks} {half} {rows}");
            assert_eq!(fit.least, 354. + decks as f64 * (lane + 1.) + controls);
            assert_eq!(fit.rows.count_ones() as usize, rows);
            let service = if decks == 4 { strip - f64::max(0., 14. - sound / 2.) } else { strip };
            assert_eq!(fit.stems, service);
            assert_eq!(super::fit(&wish(decks, half, rows, f64::INFINITY)), fit);
            assert_eq!(super::fit(&wish(decks, half, rows, f64::NAN)), fit);
        }
    }

    #[test]
    fn low_displays_hold_the_whole_window() {
        for (decks, half, rows) in cases() {
            for room in 670..=946 {
                let room = room as f64;
                let got = fit(&wish(decks, half, rows, room));
                assert!(got.least <= room, "{decks} {half} {rows} {room} {got:?}");
                let list = room - 117. - decks as f64 * (got.lane + 1.) - got.controls;
                assert!(list >= 120., "{decks} {half} {rows} {room} {list} {got:?}");
                assert!(got.lane >= if decks == 4 { 38. } else { 56. });
            }
        }
    }

    #[test]
    fn everything_fits_inside_its_own_deck() {
        for (decks, half, rows) in cases() {
            for room in 600..=946 {
                let got = fit(&wish(decks, half, rows, room as f64));
                let sound = got.rows.count_ones() as f64 * 28.;
                let mixer = [[282., 252., 224.], [252., 252., 228.]][(decks == 4) as usize][got.mixer as usize];
                assert!(mixer + sound <= got.controls, "{decks} {half} {rows} {room} {got:?}");
                let (deck, rest, stems) = if decks == 4 { ((got.controls - 1.) / 2., 71., 25.) } else { (got.controls, 150., 38.) };
                assert!(rest + got.strip <= deck && rest + stems + got.stems <= deck + 0.5, "{decks} {half} {rows} {room} {got:?}");
                assert!(got.slider <= deck && got.slider >= 90.);
            }
        }
    }

    #[test]
    fn a_smaller_room_never_gives_a_larger_part() {
        for (decks, half, rows) in cases() {
            let mut last = fit(&wish(decks, half, rows, 946.));
            for room in (600..946).rev() {
                let next = fit(&wish(decks, half, rows, room as f64));
                assert!(next.lane <= last.lane && next.strip <= last.strip && next.controls <= last.controls, "{decks} {half} {rows} {room}");
                last = next;
            }
        }
    }

    #[test]
    fn effects_stay_and_the_rest_steps_aside_last() {
        let tight = fit(&wish(4, true, 3, 670.));
        assert_eq!(tight.rows & 1, 1);
        assert!(tight.rows.count_ones() < 3);
        let kept = fit(&Wish { movable: [false; 3], ..wish(4, true, 3, 670.) });
        assert_eq!(kept.rows, mask(&ALL));
        assert_eq!(fit(&wish(4, true, 1, 696.)).rows, 1);
    }
}
