pub mod book;
mod codec;
pub mod lay;
mod scene;
pub mod shape;
pub mod song;

use crate::wave::{shaded, Raster};
use book::Book;
use shape::{outline, Levels, Shade, PARTS};
use std::os::unix::ffi::OsStrExt;
use std::panic::catch_unwind;
use std::path::Path;
use std::ptr::null_mut;
use std::slice::{from_raw_parts, from_raw_parts_mut};

/// # Safety
/// The path holds length bytes.
#[no_mangle]
pub unsafe extern "C" fn nu_book_open(path: *const u8, length: usize) -> *mut Book {
    if path.is_null() {
        return null_mut();
    }
    let path = Path::new(std::ffi::OsStr::from_bytes(from_raw_parts(path, length)));
    catch_unwind(|| Book::open(path, false).map_or(null_mut(), |book| Box::into_raw(Box::new(book)))).unwrap_or(null_mut())
}

/// # Safety
/// The book came from nu_book_open and is closed once.
#[no_mangle]
pub unsafe extern "C" fn nu_book_close(book: *mut Book) {
    if !book.is_null() {
        drop(Box::from_raw(book));
    }
}

/// # Safety
/// The book is open and rate has room for one number.
#[no_mangle]
pub unsafe extern "C" fn nu_book_size(book: *const Book, rate: *mut f64) -> usize {
    *rate = (*book).head.rate as f64;
    (*book).head.frames as usize
}

/// # Safety
/// The book is open.
#[no_mangle]
pub unsafe extern "C" fn nu_book_refresh(book: *const Book) -> usize {
    catch_unwind(|| (*book).refresh().unwrap_or(0)).unwrap_or(0)
}

/// # Safety
/// The book is open.
#[no_mangle]
pub unsafe extern "C" fn nu_book_has(book: *const Book, chunk: usize) -> bool {
    (*book).has(chunk)
}

/// # Safety
/// The book is open and each part has room for a chunk of stereo samples.
#[no_mangle]
pub unsafe extern "C" fn nu_book_load(book: *const Book, chunk: usize, vocals: *mut i16, bass: *mut i16, drums: *mut i16) -> bool {
    let Ok(Some(parts)) = catch_unwind(|| (*book).load(chunk)) else { return false };
    for (part, out) in parts.iter().zip([vocals, bass, drums]) {
        out.copy_from_nonoverlapping(part.as_ptr(), part.len());
    }
    true
}

/// # Safety
/// The book is open. Pixels holds stride * rows words, bins holds count triplets and levels four values.
#[no_mangle]
pub unsafe extern "C" fn nu_book_wave(
    book: *const Book, pixels: *mut u32, raster: *const Raster, bins: *const u8, count: usize, wide: f64, levels: *const f32, soft: bool, gray: u8,
) -> bool {
    if book.is_null() || pixels.is_null() || raster.is_null() || bins.is_null() || !(1..=400_000_000).contains(&count) {
        return false;
    }
    let (raster, levels) = (&*raster, *levels.cast::<Levels>());
    if raster.stride > 1 << 16 || raster.rows > 2048 || !wide.is_finite() || wide <= 0. {
        return false;
    }
    catch_unwind(|| {
        let out = from_raw_parts_mut(pixels, raster.stride * raster.rows);
        (*book).shapes(|shapes| {
            let shade = Shade { shapes, levels, soft };
            shaded(out, raster, from_raw_parts(bins, count * 3), |bins, raster| shade.window(bins, raster, wide), gray)
        })
    })
    .unwrap_or(false)
}

/// # Safety
/// The book is open. Bins holds count triplets and out has room for columns numbers.
#[no_mangle]
pub unsafe extern "C" fn nu_book_outline(book: *const Book, part: usize, bins: *const u8, count: usize, wide: f64, from: f64, step: f64, out: *mut f32, columns: usize) -> bool {
    if book.is_null() || bins.is_null() || out.is_null() || part >= PARTS || !(1..=400_000_000).contains(&count) || columns > 1 << 16 {
        return false;
    }
    if !wide.is_finite() || wide <= 0. || !from.is_finite() || !step.is_finite() || step <= 0. {
        return false;
    }
    catch_unwind(|| (*book).shapes(|shapes| outline(shapes, from_raw_parts(bins, count * 3), wide, part, from, step, from_raw_parts_mut(out, columns)))).is_ok()
}

#[cfg(test)]
mod tests;
