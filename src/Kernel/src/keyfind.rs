pub mod ear;
pub mod lessons;
#[cfg(test)]
mod tests;

use serde::Deserialize;
use serde_json::json;
use std::path::Path;

const NAMES: [&str; 24] = [
    "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B", "Cm", "Dbm", "Dm", "Ebm", "Em", "Fm", "F#m", "Gm", "Abm", "Am", "Bbm", "Bm",
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub place: usize,
    pub sure: f32,
    pub unsure: bool,
}

impl Found {
    pub fn key(&self) -> String {
        let (tonic, minor) = (self.place % 12, self.place >= 12);
        format!("{}{}", (tonic * 7 + if minor { 4 } else { 7 }) % 12 + 1, if minor { 'A' } else { 'B' })
    }

    pub fn name(&self) -> &'static str {
        NAMES[self.place]
    }
}

#[derive(Deserialize)]
struct Heard {
    place: usize,
    sure: f32,
    unsure: bool,
    chances: Vec<f32>,
}

fn heard(path: &Path) -> Option<Option<Heard>> {
    let answer = crate::ask::ask(&json!({"key": path.to_str()?}))?;
    answer.is_object().then(|| serde_json::from_value(answer).ok().filter(|own: &Heard| own.place < NAMES.len() && own.chances.len() == NAMES.len()))
}

pub fn find(path: &Path) -> Option<Option<Found>> {
    heard(path).map(|own| own.map(|own| Found { place: own.place, sure: own.sure, unsure: own.unsure }))
}

pub fn chances(path: &Path) -> Vec<(String, f32)> {
    let list = heard(path).flatten().map_or(vec![], |own| own.chances);
    list.into_iter().enumerate().map(|(place, chance)| (Found { place, sure: 0., unsure: true }.key(), chance)).collect()
}

/// # Safety
/// The path must be readable for len bytes. Release the result with nu_studio_key_release.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_key_find(path: *const u8, len: usize, size: *mut usize) -> *mut u8 {
    if path.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let path = std::os::unix::ffi::OsStrExt::from_bytes(std::slice::from_raw_parts(path, len));
    let found = std::panic::catch_unwind(|| find(Path::new::<std::ffi::OsStr>(path))).ok().flatten();
    let Some(found) = found else { return std::ptr::null_mut() };
    let answer = match found {
        Some(f) => serde_json::json!({"key": f.key(), "name": f.name(), "sure": (f64::from(f.sure) * 100.).round() / 100., "unsure": f.unsure}),
        None => serde_json::json!({"key": "", "name": "", "sure": 0., "unsure": true}),
    };
    let data = answer.to_string().into_bytes().into_boxed_slice();
    size.write(data.len());
    Box::into_raw(data) as *mut u8
}

/// # Safety
/// Pass the unmodified pointer and length returned by nu_studio_key_find once.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_key_release(data: *mut u8, size: usize) {
    if !data.is_null() {
        drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(data, size)));
    }
}
