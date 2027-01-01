use crate::db::{Row, Val};
use std::ffi::c_void;
use std::os::macos::fs::MetadataExt;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

const READERS: usize = 4;
const PATIENCE: Duration = Duration::from_secs(10);
const LONGEST: f64 = 86_400.;
const DATALESS: u32 = 0x4000_0000;

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioFileOpenURL(url: *const c_void, access: i8, hint: u32, file: *mut *mut c_void) -> i32;
    fn AudioFileGetProperty(file: *mut c_void, id: u32, size: *mut u32, data: *mut c_void) -> i32;
    fn AudioFileClose(file: *mut c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, bytes: *const u8, count: isize, folder: u8) -> *const c_void;
    fn CFRelease(item: *const c_void);
}

fn exact(path: &Path) -> Option<f64> {
    let about = std::fs::metadata(path).ok()?;
    if !about.is_file() || about.st_flags() & DATALESS != 0 {
        return None;
    }
    let name = path.as_os_str().as_bytes();
    let (mut seconds, mut size) = (0f64, 8u32);
    let state = unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(null(), name.as_ptr(), name.len() as isize, 0);
        if url.is_null() {
            return None;
        }
        let mut file = null_mut();
        let mut state = AudioFileOpenURL(url, 1, 0, &mut file);
        CFRelease(url);
        if state == 0 {
            state = AudioFileGetProperty(file, u32::from_be_bytes(*b"edur"), &mut size, (&mut seconds as *mut f64).cast());
            AudioFileClose(file);
        }
        state
    };
    (state == 0 && size == 8 && seconds.is_finite() && seconds > 0.).then_some(seconds)
}

pub fn seconds(path: &Path) -> Option<i64> {
    exact(path).map(|own| own.min(LONGEST).max(1.) as i64)
}

pub fn fill(songs: &mut [Row], path: usize, length: usize) {
    let open: Vec<(usize, PathBuf)> = songs.iter().enumerate().filter(|(_, r)| !r.vals[length].truthy()).map(|(n, r)| (n, r.vals[path].text().into())).collect();
    for (n, _) in &open {
        songs[*n].vals[length] = Val::Int(0);
    }
    let (all, next, until) = (Arc::new(open), Arc::new(AtomicUsize::new(0)), Instant::now() + PATIENCE);
    let (tell, told) = mpsc::channel();
    for _ in 0..READERS.min(all.len()) {
        let (all, next, tell) = (all.clone(), next.clone(), tell.clone());
        std::thread::spawn(move || {
            while let Some((n, path)) = all.get(next.fetch_add(1, Ordering::Relaxed)).filter(|_| Instant::now() < until) {
                if let Some(own) = seconds(path) {
                    if tell.send((*n, own)).is_err() {
                        return;
                    }
                }
            }
        });
    }
    drop(tell);
    while let Ok((n, own)) = told.recv_timeout(until.saturating_duration_since(Instant::now())) {
        songs[n].vals[length] = Val::Int(own);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(path: &Path, seconds: f64) {
        let bytes = (seconds * 8000.) as u32 * 2;
        let mut data = b"RIFF".to_vec();
        data.extend((bytes + 36).to_le_bytes());
        data.extend(b"WAVEfmt ");
        data.extend(16u32.to_le_bytes());
        data.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes));
        data.extend([8000u32, 16_000].into_iter().flat_map(u32::to_le_bytes));
        data.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
        data.extend(b"data");
        data.extend(bytes.to_le_bytes());
        data.resize(data.len() + bytes as usize, 0);
        std::fs::write(path, data).unwrap();
    }

    #[test]
    fn missing_lengths_come_from_the_file() {
        let room = std::env::temp_dir().join(format!("nu-length-{}", std::process::id()));
        std::fs::create_dir_all(&room).unwrap();
        wave(&room.join("one é.wav"), 3.9);
        wave(&room.join("short.wav"), 0.4);
        std::fs::write(room.join("words.wav"), b"not a sound").unwrap();
        let row = |name: &str, length: Val| Row { vals: vec![Val::Text(room.join(name).to_string_lossy().into_owned()), length], names: Default::default() };
        let mut rows = vec![
            row("one é.wav", Val::Null),
            row("one é.wav", Val::Int(120)),
            row("short.wav", Val::Int(0)),
            row("words.wav", Val::Null),
            row("gone.wav", Val::Null),
        ];
        fill(&mut rows, 0, 1);
        std::fs::remove_dir_all(&room).unwrap();
        assert_eq!(rows.iter().map(|r| r.vals[1].int()).collect::<Vec<_>>(), [3, 120, 1, 0, 0]);
        fill(&mut [], 0, 1);
    }
}
