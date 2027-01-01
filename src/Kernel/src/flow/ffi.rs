use super::{order, Item, TASTE};
use crate::kin::rank::Pool;
use std::sync::atomic::{AtomicBool, Ordering};

#[repr(C)]
pub struct Songs {
    place: *const u32,
    bpm: *const f64,
    text: *const u8,
    ends: *const u32,
    count: usize,
    chosen: *const u32,
    chosen_count: usize,
    first: usize,
}

#[no_mangle]
pub extern "C" fn nu_studio_flow_flag() -> *mut AtomicBool {
    Box::into_raw(Box::new(AtomicBool::new(false)))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_flow_stop(flag: *mut AtomicBool, free: bool) {
    if free && !flag.is_null() {
        drop(Box::from_raw(flag));
    } else if let Some(flag) = flag.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
}

unsafe fn slice<'a, T>(from: *const T, count: usize) -> Option<&'a [T]> {
    if count == 0 {
        return Some(&[]);
    }
    (!from.is_null()).then(|| std::slice::from_raw_parts(from, count))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_flow_order(pool: *const Pool, songs: *const Songs, flag: *const AtomicBool, out: *mut u32) -> bool {
    let run = || {
        let (pool, songs, flag) = (pool.as_ref()?, songs.as_ref()?, flag.as_ref()?);
        if songs.count > 1_000_000 || out.is_null() {
            return None;
        }
        let (place, bpm, ends) = (slice(songs.place, songs.count)?, slice(songs.bpm, songs.count)?, slice(songs.ends, songs.count * 2)?);
        let text = slice(songs.text, ends.last().map_or(0, |e| *e as usize))?;
        let field = |n: usize| {
            let from = if n == 0 { 0 } else { ends[n - 1] as usize };
            std::str::from_utf8(text.get(from..ends[n] as usize)?).ok()
        };
        let items: Vec<Item> = (0..songs.count)
            .map(|n| Some(Item { song: Some(place[n] as usize).filter(|p| *p < pool.len()), bpm: bpm[n], artist: field(n * 2)?, title: field(n * 2 + 1)? }))
            .collect::<Option<_>>()?;
        let chosen: Vec<usize> = slice(songs.chosen, songs.chosen_count)?.iter().map(|c| *c as usize).collect();
        order(pool, &items, Some(songs.first), &chosen, &TASTE, flag)
    };
    run().is_some_and(|found| {
        std::ptr::copy_nonoverlapping(found.as_ptr(), out, found.len());
        true
    })
}
