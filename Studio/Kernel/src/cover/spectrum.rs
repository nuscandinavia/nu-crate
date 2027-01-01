const BINS: usize = 72;
const COLOR: u64 = 1_000_000;

#[derive(Clone, Copy, Default)]
struct Bin {
    mass: f64,
    sum: [f64; 3],
}

impl Bin {
    fn add(&mut self, weight: f64, rgb: [f64; 3]) {
        self.mass += weight;
        for (sum, channel) in self.sum.iter_mut().zip(rgb) {
            *sum += weight * channel;
        }
    }
}

fn hue([r, g, b]: [f64; 3]) -> f64 {
    let high = r.max(g).max(b);
    let span = high - r.min(g).min(b);
    let sector = if span == 0. {
        0.
    } else if high == r {
        (g - b) / span
    } else if high == g {
        2. + (b - r) / span
    } else {
        4. + (r - g) / span
    };
    (60. * sector).rem_euclid(360.)
}

fn lightness([r, g, b]: [f64; 3]) -> f64 {
    (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.
}

fn rank(pixels: &[u8]) -> u64 {
    let mut bins = [Bin::default(); BINS];
    let (mut total, mut gray, mut color) = (0., 0., 0.);
    for pixel in pixels.chunks_exact(4) {
        if pixel[3] < 128 {
            continue;
        }
        let rgb = [pixel[0], pixel[1], pixel[2]].map(f64::from);
        let [r, g, b] = rgb;
        total += 1.;
        gray += lightness(rgb);
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        let weight = ((chroma - 8.) / 32.).clamp(0., 1.);
        if weight > 0. {
            let index = (hue(rgb) / 5.).round() as usize % BINS;
            bins[index].add(weight, rgb);
            color += weight;
        }
    }
    if total == 0. {
        return u64::MAX;
    }
    if color < total * 0.20 {
        return (gray / total * (COLOR - 1) as f64).round() as u64;
    }
    let mut winner = Bin::default();
    for center in 0..BINS {
        let mut cluster = Bin::default();
        for (offset, weight) in [1., 2., 3., 4., 4., 4., 4., 4., 3., 2., 1.].into_iter().enumerate() {
            let source = bins[(center + BINS + offset - 5) % BINS];
            cluster.mass += source.mass * weight;
            for (sum, value) in cluster.sum.iter_mut().zip(source.sum) {
                *sum += value * weight;
            }
        }
        if cluster.mass > winner.mass {
            winner = cluster;
        }
    }
    let rgb = winner.sum.map(|v| v / winner.mass);
    let degrees = hue(rgb).round() as u64 % 360;
    COLOR + degrees * 10_000 + (lightness(rgb) * 9_999.).round() as u64
}

/// # Safety
/// A non-null pointer must cover width × height tightly packed sRGB RGBA8 pixels.
#[no_mangle]
pub unsafe extern "C" fn nu_cover_sort_key(pixels: *const u8, width: usize, height: usize) -> u64 {
    let Some(bytes) = width.checked_mul(height).and_then(|n| n.checked_mul(4)) else { return u64::MAX };
    if pixels.is_null() || bytes == 0 || bytes > isize::MAX as usize {
        return u64::MAX;
    }
    rank(std::slice::from_raw_parts(pixels, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid([r, g, b]: [u8; 3]) -> u64 {
        unsafe { nu_cover_sort_key([r, g, b, 255].as_ptr(), 1, 1) }
    }

    #[test]
    fn neutrals_then_hue_then_lightness() {
        let keys = [[0; 3], [125; 3], [255; 3], [99, 0, 0], [255, 0, 0], [255, 127, 0],
                    [255, 255, 0], [0, 255, 0], [0, 255, 255], [0, 0, 255], [255, 0, 255], [255, 0, 30]].map(solid);
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!((keys[0], keys[2], keys[7]), (0, 999_999, 2_207_151));
    }

    #[test]
    fn square_edges_count_and_transparent_pixels_do_not() {
        let mut pixels = [[0, 0, 255, 255]; 16];
        for at in [5, 6, 9, 10] { pixels[at] = [255, 0, 0, 255]; }
        assert_eq!(unsafe { nu_cover_sort_key(pixels.as_flattened().as_ptr(), 4, 4) }, solid([0, 0, 255]));
        for p in &mut pixels { if p[2] == 255 { p[3] = 127; } }
        assert_eq!(unsafe { nu_cover_sort_key(pixels.as_flattened().as_ptr(), 4, 4) }, solid([255, 0, 0]));
    }

    #[test]
    fn tiny_accents_do_not_override_gray_or_muted_art() {
        let mut pixels = [[132, 129, 134, 255]; 10];
        pixels[0] = [240, 20, 150, 255];
        assert!(unsafe { nu_cover_sort_key(pixels.as_flattened().as_ptr(), 5, 2) } < COLOR);
        assert!(solid([103, 110, 122]) > COLOR);
    }

    #[test]
    fn neighboring_reds_beat_a_smaller_opposite_field() {
        let mut pixels = [[0, 255, 255, 255]; 10];
        pixels[..3].fill([255, 0, 20, 255]);
        pixels[3..6].fill([255, 20, 0, 255]);
        assert_eq!(unsafe { nu_cover_sort_key(pixels.as_flattened().as_ptr(), 2, 5) }, solid([255, 10, 10]));
    }

    #[test]
    fn missing_is_distinct_from_black() {
        let pixel = [0; 4];
        for (pointer, width, height) in [(std::ptr::null(), 1, 1), (pixel.as_ptr(), 1, 1), (pixel.as_ptr(), 0, 1),
            (pixel.as_ptr(), usize::MAX, 2), (pixel.as_ptr(), usize::MAX / 4, 1)] {
            assert_eq!(unsafe { nu_cover_sort_key(pointer, width, height) }, u64::MAX);
        }
    }
}
