use super::{
    rank::{Ask, Entry, Match, Pool},
    shelf,
    weights::WEIGHTS,
};
use std::ffi::{c_char, CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const FIELDS: usize = 11;

#[repr(C)]
pub struct Table {
    text: *const u8,
    ends: *const u32,
    bpm: *const f64,
    marks: *const u8,
    count: usize,
    plays: *const u32,
    play_count: usize,
    set_ends: *const u32,
    set_count: usize,
    file: *const c_char,
}

#[repr(C)]
pub struct Request {
    song: usize,
    bpm: f64,
    heard: *const u32,
    heard_count: usize,
    key: u8,
    free: bool,
    synced: bool,
}

unsafe fn slice<'a, T>(from: *const T, count: usize) -> Option<&'a [T]> {
    if count == 0 {
        return Some(&[]);
    }
    (!from.is_null()).then(|| std::slice::from_raw_parts(from, count))
}

unsafe fn entries<'a>(table: &Table) -> Option<Vec<Entry<'a>>> {
    if table.count > 1_000_000 {
        return None;
    }
    let ends = slice(table.ends, table.count * FIELDS)?;
    let text = slice(table.text, ends.last().map_or(0, |e| *e as usize))?;
    let (bpm, marks) = (slice(table.bpm, table.count)?, slice(table.marks, table.count * 2)?);
    let field = |n: usize| -> Option<&'a str> {
        let from = if n == 0 { 0 } else { ends[n - 1] as usize };
        std::str::from_utf8(text.get(from..ends[n] as usize)?).ok()
    };
    (0..table.count)
        .map(|n| {
            let f = |i: usize| field(n * FIELDS + i);
            Some(Entry {
                uuid: f(0)?,
                path: f(1)?,
                title: f(2)?,
                artist: f(3)?,
                album: f(4)?,
                genre: f(5)?,
                key: f(6)?,
                label: f(7)?,
                released: f(8)?,
                words: f(9)?,
                tags: f(10)?,
                bpm: bpm[n],
                rating: marks[n * 2],
                color: marks[n * 2 + 1],
            })
        })
        .collect()
}

/// # Safety
/// The table must hold readable columns of the given sizes and a C string or null as its file.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_kin_new(table: *const Table) -> *mut Pool {
    let make = || {
        let table = table.as_ref()?;
        let file = (!table.file.is_null()).then(|| Path::new(OsStr::from_bytes(CStr::from_ptr(table.file).to_bytes())));
        let rows = file.and_then(|f| shelf::read(f).ok()).unwrap_or_default();
        Pool::new(&entries(table)?, &rows, slice(table.plays, table.play_count)?, slice(table.set_ends, table.set_count)?, WEIGHTS)
    };
    make().map_or(std::ptr::null_mut(), |pool| Box::into_raw(Box::new(pool)))
}

/// # Safety
/// pool comes from nu_studio_kin_new and is not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_kin_free(pool: *mut Pool) {
    if !pool.is_null() {
        drop(Box::from_raw(pool));
    }
}

/// # Safety
/// pool comes from nu_studio_kin_new. The table holds count songs, places as many positions.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_kin_update(pool: *mut Pool, table: *const Table, places: *const u32) -> bool {
    let (Some(pool), Some(table)) = (pool.as_mut(), table.as_ref()) else { return false };
    let (Some(entries), Some(places)) = (entries(table), slice(places, table.count)) else { return false };
    pool.update(places.iter().map(|p| *p as usize).zip(&entries))
}

/// # Safety
/// pool comes from nu_studio_kin_new. Counts the songs with a sound profile.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_kin_covered(pool: *const Pool) -> usize {
    pool.as_ref().map_or(0, Pool::covered)
}

/// # Safety
/// pool comes from nu_studio_kin_new. Energy times twenty, or 255.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_kin_energy(pool: *const Pool, song: usize) -> u8 {
    pool.as_ref().map_or(super::rank::UNKNOWN, |p| p.energy(song))
}

/// # Safety
/// pool comes from nu_studio_kin_new, out is writable for cap matches and known for one number. Returns the number of matches
/// written. The first known ones are pairs from earlier sets.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_kin_rank(pool: *const Pool, request: *const Request, out: *mut Match, cap: usize, known: *mut usize) -> usize {
    let (Some(pool), Some(request)) = (pool.as_ref(), request.as_ref()) else { return 0 };
    let Some(heard) = slice(request.heard, request.heard_count) else { return 0 };
    if out.is_null() || known.is_null() {
        return 0;
    }
    let ask = Ask {
        song: (request.song < pool.len()).then_some(request.song),
        bpm: request.bpm,
        key: request.key,
        free: request.free,
        synced: request.synced,
        heard,
    };
    let (found, pairs) = pool.list(&ask);
    let count = found.len().min(cap);
    *known = pairs.min(count);
    std::ptr::copy_nonoverlapping(found.as_ptr(), out, count);
    count
}
