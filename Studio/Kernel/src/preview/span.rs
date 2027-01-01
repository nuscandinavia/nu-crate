use super::{HEIGHT, RADIUS};

const FLOOR: usize = HEIGHT - 40;
const RAIL: usize = 3;
const GAP: usize = RAIL + 2;
const LEAST: usize = 5;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    at: f64,
    end: f64,
    rgb: u32,
    active: u32,
}

fn blend(under: u32, rgb: u32, part: u32) -> u32 {
    let over = (rgb << 8 | 255).to_be_bytes();
    let mut bytes = under.to_ne_bytes();
    for (low, high) in bytes.iter_mut().zip(over) {
        *low = ((*low as u32 * (256 - part) + high as u32 * part) >> 8) as u8;
    }
    u32::from_ne_bytes(bytes)
}

pub fn paint(out: &mut [u32], width: usize, duration: f64, spans: &[Span]) {
    let last = width - RADIUS;
    let place = |time: f64| RADIUS + ((time / duration).clamp(0., 1.) * (last - RADIUS) as f64).round() as usize;
    for span in spans.iter().filter(|s| s.at >= 0. && s.at < duration && s.end > s.at) {
        let to = place(span.end).max(place(span.at) + LEAST).min(last);
        let from = place(span.at).min(to - LEAST);
        let (solid, active) = ((span.rgb << 8 | 255).to_be(), span.active != 0);
        for y in FLOOR..HEIGHT {
            let rail = y >= HEIGHT - RAIL || active && y < FLOOR + RAIL;
            let gap = y >= HEIGHT - GAP || active && y < FLOOR + GAP;
            for x in from..to {
                let post = active && (x < from + 2 || x + 2 >= to);
                let pixel = &mut out[y * width + x];
                *pixel = if rail || post {
                    solid
                } else if gap {
                    255u32.to_be()
                } else {
                    blend(*pixel, span.rgb, 72)
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(width: usize, spans: &[Span]) -> Vec<u32> {
        let mut out = vec![0; width * HEIGHT];
        paint(&mut out, width, 100., spans);
        out
    }
    fn reach(out: &[u32], width: usize, y: usize) -> Vec<usize> {
        (0..width).filter(|x| out[y * width + x] != 0).collect()
    }

    #[test]
    fn a_loop_covers_its_length_and_nothing_else() {
        let span = Span { at: 25., end: 50., rgb: 0x305aff, active: 0 };
        let out = drawn(220, &[span]);
        let shown = reach(&out, 220, HEIGHT - 1);
        assert_eq!((shown[0], shown.len()), (60, 50));
        assert_eq!(out[(HEIGHT - 1) * 220 + 70], 0x305affffu32.to_be());
        assert!(out[..FLOOR * 220].iter().all(|p| *p == 0));
        assert_ne!(out[(FLOOR + 1) * 220 + 80], 0x305affffu32.to_be());
        let active = drawn(220, &[Span { active: 1, ..span }]);
        assert_eq!(active[FLOOR * 220 + 80], 0x305affffu32.to_be());
        assert_eq!(active[(HEIGHT / 2 + 10) * 220 + 60], 0x305affffu32.to_be());
    }

    #[test]
    fn a_short_or_broken_loop_stays_inside() {
        for (at, end) in [(99.99, 100.), (0., 0.01), (99., 300.), (0., 100.)] {
            for width in [192, 1024] {
                let shown = reach(&drawn(width, &[Span { at, end, rgb: 0xffffff, active: 1 }]), width, HEIGHT - 1);
                assert!(shown.len() >= LEAST && shown[0] >= RADIUS && shown[shown.len() - 1] < width - RADIUS, "{at} {end} {width}");
            }
        }
        for (at, end) in [(f64::NAN, 4.), (4., f64::NAN), (8., 4.), (-1., 4.), (100., 104.)] {
            assert!(drawn(192, &[Span { at, end, rgb: 0xffffff, active: 0 }]).iter().all(|p| *p == 0));
        }
    }

    #[test]
    fn the_wave_shows_through() {
        let wave = 0xd9e1ecffu32.to_be();
        assert_eq!(blend(wave, 0xd9e1ec, 72), 0xd9e1ecffu32.to_be());
        let seen = blend(0, 0xffffff, 72).to_ne_bytes();
        assert!(seen.iter().all(|v| *v == seen[3] && (60..80).contains(v)));
    }
}
