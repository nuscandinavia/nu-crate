use crate::wave::INKS;

const SHIFT: i32 = 14;
const DEEP: f64 = 0.5;
const PALE: f64 = 0.78;

type Turn = [[i32; 3]; 3];

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub from: u32,
    pub rgb: u32,
}

fn shades(rgb: u32) -> [[f64; 3]; 3] {
    let ink = [16, 8, 0].map(|shift| (rgb >> shift & 255) as f64);
    [ink.map(|v| v * DEEP), ink, ink.map(|v| v + (255. - v) * PALE)]
}

fn turn(rgb: u32) -> Turn {
    let [a, b, c] = INKS.map(|ink| ink.map(f64::from));
    let cross = |u: [f64; 3], v: [f64; 3]| [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let parts = [cross(b, c), cross(c, a), cross(a, b)];
    let size = (0..3).map(|k| a[k] * parts[0][k]).sum::<f64>();
    let to = shades(rgb);
    std::array::from_fn(|out| {
        std::array::from_fn(|k| {
            let sum = (0..3).map(|ink| to[ink][out] * parts[ink][k]).sum::<f64>();
            (sum / size * f64::from(1 << SHIFT)).round() as i32
        })
    })
}

fn shade(pixel: u32, turn: &Turn) -> u32 {
    let [r, g, b, a] = pixel.to_ne_bytes();
    let from = [r, g, b].map(i32::from);
    let [r, g, b] = turn.map(|row| ((row[0] * from[0] + row[1] * from[1] + row[2] * from[2] + (1 << (SHIFT - 1))) >> SHIFT).clamp(0, 255) as u8);
    u32::from_ne_bytes([r, g, b, a])
}

pub fn paint(out: &mut [u32], stride: usize, width: usize, tones: &[Tone]) {
    let place = |tone: &Tone| (tone.from as usize).min(width);
    let parts: Vec<_> = (0..tones.len())
        .map(|i| (place(&tones[i]), tones.get(i + 1).map_or(width, place), tones[i].rgb))
        .filter(|(from, to, _)| from < to)
        .map(|(from, to, rgb)| (from, to, turn(rgb)))
        .collect();
    for row in out.chunks_exact_mut(stride) {
        for (from, to, turn) in &parts {
            row[*from..*to].iter_mut().for_each(|pixel| *pixel = shade(*pixel, turn));
        }
    }
}

/// # Safety
/// Pixels holds stride * rows RGBX words and tones holds count sections in order.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_tones(pixels: *mut u32, stride: usize, width: usize, rows: usize, tones: *const Tone, count: usize) -> bool {
    if pixels.is_null() || tones.is_null() || width == 0 || width > stride || stride > 65_536 || !(1..=2048).contains(&rows) || !(1..=4096).contains(&count) {
        return false;
    }
    std::panic::catch_unwind(|| paint(std::slice::from_raw_parts_mut(pixels, stride * rows), stride, width, std::slice::from_raw_parts(tones, count))).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLUE: u32 = 0x305aff;
    const PINK: u32 = 0xff2ea8;

    fn word(rgb: [f64; 3]) -> u32 {
        let [r, g, b] = rgb.map(|v| v.round() as u8);
        u32::from_ne_bytes([r, g, b, 255])
    }
    fn inks() -> [u32; 3] {
        INKS.map(|ink| word(ink.map(f64::from)))
    }
    fn far(a: u32, b: u32) -> i32 {
        a.to_ne_bytes().iter().zip(b.to_ne_bytes()).map(|(a, b)| (i32::from(*a) - i32::from(b)).abs()).max().unwrap()
    }

    #[test]
    fn the_three_bands_become_three_shades_of_the_cue() {
        for rgb in [BLUE, PINK, 0x28e214, 0xf8e330, 0xff7800, 0xb83cff] {
            let turn = turn(rgb);
            for (ink, to) in inks().into_iter().zip(shades(rgb)) {
                assert!(far(shade(ink, &turn), word(to)) <= 1, "{rgb:x} {:x?} {:x?}", shade(ink, &turn).to_ne_bytes(), word(to).to_ne_bytes());
            }
            assert_eq!(shade(0xff00_0000u32.to_le(), &turn), 0xff00_0000u32.to_le());
        }
        assert_eq!(shade(inks()[1], &turn(BLUE)).to_ne_bytes(), [0x30, 0x5a, 0xff, 255]);
    }

    #[test]
    fn soft_edges_stay_between_their_shades() {
        for rgb in [BLUE, PINK] {
            let turn = turn(rgb);
            let to = shades(rgb);
            for (a, b) in [(0, 1), (1, 2), (0, 2)] {
                for part in 0..=20 {
                    let part = f64::from(part) / 20.;
                    let mix = |a: [f64; 3], b: [f64; 3]| -> [f64; 3] { std::array::from_fn(|k| a[k] + (b[k] - a[k]) * part) };
                    let from = word(mix(INKS[a].map(f64::from), INKS[b].map(f64::from)));
                    assert!(far(shade(from, &turn), word(mix(to[a], to[b]))) <= 14, "{rgb:x} {a} {b} {part}");
                }
            }
        }
    }

    #[test]
    fn every_section_starts_at_its_cue_and_ends_at_the_next() {
        let mid = inks()[1];
        let mut out = vec![mid; 12 * 3];
        paint(&mut out, 12, 10, &[Tone { from: 0, rgb: PINK }, Tone { from: 0, rgb: BLUE }, Tone { from: 4, rgb: PINK }, Tone { from: 99, rgb: BLUE }]);
        let [blue, pink] = [BLUE, PINK].map(|rgb| shade(mid, &turn(rgb)));
        for row in out.chunks_exact(12) {
            assert_eq!(row, [[blue; 4].as_slice(), &[pink; 6], &[mid; 2]].concat());
        }
        let mut out = vec![mid; 8];
        paint(&mut out, 8, 8, &[Tone { from: 3, rgb: PINK }]);
        assert_eq!(out, [[mid; 3].as_slice(), &[pink; 5]].concat());
    }

    #[test]
    fn a_bad_call_draws_nothing() {
        let mut out = [7u32; 4];
        let tone = Tone { from: 0, rgb: BLUE };
        for (stride, width, rows, count) in [(2, 3, 2, 1), (4, 0, 1, 1), (4, 4, 0, 1), (4, 4, 1, 0)] {
            assert!(!unsafe { nu_studio_tones(out.as_mut_ptr(), stride, width, rows, &tone, count) });
        }
        assert_eq!(out, [7; 4]);
    }
}
