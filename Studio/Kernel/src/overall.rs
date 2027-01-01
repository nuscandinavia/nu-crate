use crate::preview;
use std::{ffi::{c_char, CStr}, path::Path};

pub const COLUMNS: usize = 1200;
const GAIN: [f64; 3] = [4.35, 3.09, 4.03];

fn estimate(bins: &[u8], out: &mut [u8]) {
    let count = bins.len() / 3;
    for (i, column) in out.chunks_exact_mut(3).enumerate() {
        let from = i * count / COLUMNS;
        let part = &bins[3 * from..3 * ((i + 1) * count / COLUMNS).max(from + 1)];
        for (band, value) in column.iter_mut().enumerate() {
            let sum: u64 = part.iter().skip(band).step_by(3).map(|&v| v as u64).sum();
            *value = (GAIN[band] * (sum as f64 * 3. / part.len() as f64).sqrt()).round() as u8;
        }
    }
}

/// # Safety
/// Path is null or a valid NUL-terminated string. Bins holds count triplets and
/// out holds 1,200 writable triplets. Returns the seconds covered, or zero.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_overall(path: *const c_char, duration: f64, bins: *const u8, count: usize, out: *mut u8) -> f64 {
    if out.is_null() || !(0.01..=86400.).contains(&duration) {
        return 0.;
    }
    std::panic::catch_unwind(|| {
        let out = std::slice::from_raw_parts_mut(out, COLUMNS * 3);
        let stored = (!path.is_null()).then(|| CStr::from_ptr(path).to_str().ok()).flatten();
        if let Some(wave) = stored.and_then(|p| preview::bands(Path::new(p), duration)).filter(|w| w.bars.len() == COLUMNS) {
            out.copy_from_slice(wave.bars.as_flattened());
            return wave.duration;
        }
        if bins.is_null() || !(1..=400_000_000).contains(&count) {
            return 0.;
        }
        estimate(std::slice::from_raw_parts(bins, count * 3), out);
        duration
    })
    .unwrap_or(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overall(path: Option<&CStr>, duration: f64, bins: &[u8]) -> (f64, Vec<u8>) {
        let mut out = vec![7; COLUMNS * 3];
        let path = path.map_or(std::ptr::null(), CStr::as_ptr);
        let span = unsafe { nu_studio_overall(path, duration, bins.as_ptr(), bins.len() / 3, out.as_mut_ptr()) };
        (span, out)
    }

    #[test]
    fn stored_columns_are_used_as_they_are() {
        let folder = std::env::temp_dir().join(format!("nu-overall-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let bars: Vec<u8> = (0..COLUMNS * 3).map(|i| (i % 75) as u8).collect();
        let mut file = b"PMAI".to_vec();
        for word in [28u32, 28 + 20 + 3600, 0, 0, 0, 0] {
            file.extend(word.to_be_bytes());
        }
        file.extend(b"PWV6");
        for word in [20u32, 20 + 3600, 3, 1200] {
            file.extend(word.to_be_bytes());
        }
        file.extend(&bars);
        std::fs::write(folder.join("ANLZ0000.2EX"), &file).unwrap();
        let path = std::ffi::CString::new(folder.join("ANLZ0000.DAT").to_str().unwrap()).unwrap();
        let (span, out) = overall(Some(&path), 240., &[9; 30]);
        let missing = std::ffi::CString::new(folder.join("ANLZ0001.DAT").to_str().unwrap()).unwrap();
        let other = overall(Some(&missing), 240., &[9; 30]);
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!((span, out), (240., bars));
        assert_eq!(other, overall(None, 240., &[9; 30]));
    }

    #[test]
    fn a_track_without_them_is_estimated_from_its_sound() {
        let bins = [[100u8, 0, 0].repeat(5000), [0u8, 64, 25].repeat(5000)].concat();
        let (span, out) = overall(None, 200., &bins);
        assert_eq!(span, 200.);
        assert!(out[..1800].chunks_exact(3).all(|c| c == [44, 0, 0]));
        assert!(out[1800..].chunks_exact(3).all(|c| c == [0, 25, 20]));
        assert!(overall(None, 1., &[255; 3]).1.chunks_exact(3).all(|c| c == [69, 49, 64]));
        assert_eq!(overall(None, 0., &bins).0, 0.);
        assert_eq!(overall(None, 10., &[]).0, 0.);
    }
}
