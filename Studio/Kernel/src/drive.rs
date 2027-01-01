use std::ffi::{c_char, c_int, c_void, CStr, CString, OsStr};
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::Path;

#[repr(C)]
struct Volume {
    sizes: [u32; 2],
    counts: [u64; 5],
    id: [i32; 2],
    owner: u32,
    kind: u32,
    flags: u32,
    sub: u32,
    name: [c_char; 16],
    on: [c_char; 1024],
    from: [c_char; 1024],
    more: [u32; 8],
}

extern "C" {
    #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
    fn statfs(path: *const c_char, out: *mut Volume) -> c_int;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOBSDNameMatching(port: u32, options: u32, name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> u32;
    fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> c_int;
    fn IOObjectRelease(entry: u32) -> c_int;
}

fn device(path: &Path) -> Option<CString> {
    let name = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut found = std::mem::MaybeUninit::<Volume>::zeroed();
    if unsafe { statfs(name.as_ptr(), found.as_mut_ptr()) } != 0 {
        return None;
    }
    let found = unsafe { found.assume_init() };
    let text = |raw: &[c_char; 1024]| unsafe { CStr::from_ptr(raw.as_ptr()) }.to_bytes().to_vec();
    let place = |path: &Path| std::fs::metadata(path).ok().map(|info| (info.dev(), info.ino()));
    if place(Path::new(OsStr::from_bytes(&text(&found.on)))) != Some(place(path)?) {
        return None;
    }
    CString::new(text(&found.from).strip_prefix(b"/dev/")?).ok()
}

pub fn mark(path: &Path) -> Option<u64> {
    let device = device(path)?;
    let mut id = 0;
    unsafe {
        let matching = IOBSDNameMatching(0, 0, device.as_ptr());
        if matching.is_null() {
            return None;
        }
        let entry = IOServiceGetMatchingService(0, matching);
        if entry == 0 {
            return None;
        }
        let state = IORegistryEntryGetRegistryEntryID(entry, &mut id);
        IOObjectRelease(entry);
        (state == 0 && id != 0).then_some(id)
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_drive_mark(path: *const u8, size: usize) -> u64 {
    if path.is_null() || size == 0 {
        return 0;
    }
    let bytes = std::slice::from_raw_parts(path, size);
    std::panic::catch_unwind(|| mark(Path::new(OsStr::from_bytes(bytes)))).ok().flatten().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    fn disk(words: &[&str], more: &[&Path]) -> bool {
        Command::new("/usr/bin/hdiutil").args(words).args(more).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|end| end.success())
    }

    struct Drive(PathBuf);
    impl Drop for Drive {
        fn drop(&mut self) {
            if mark(&self.0).is_some() {
                disk(&["detach", "-force"], &[&self.0]);
            }
        }
    }

    #[test]
    #[ignore = "creates and connects two disk images"]
    fn two_drives_with_one_name_are_told_apart() {
        let home = std::env::temp_dir().join(format!("nu-drive-{}", std::process::id()));
        std::fs::create_dir(&home).unwrap();
        for (system, word) in [("ExFAT", "NÜ"), ("MS-DOS FAT32", "NU"), ("HFS+", "NÜ")] {
            let name = format!("{word} {}", std::process::id() % 10_000);
            let place = Drive(Path::new("/Volumes").join(&name));
            assert!(!place.0.exists());
            let images = ["one", "two"].map(|file| home.join(format!("{file}-{}.dmg", &system[..2])));
            for image in &images {
                assert!(disk(&["create", "-size", "40m", "-fs", system, "-volname", &name], &[image]), "{system}");
            }
            let join = |image: &PathBuf| disk(&["attach", "-nobrowse", "-noautoopen"], &[image]);
            let part = || disk(&["detach"], &[&place.0]);
            assert!(join(&images[0]));
            let first = mark(&place.0);
            assert!(first.is_some() && first == mark(&place.0), "{system}");
            assert!(part() && mark(&place.0).is_none());
            assert!(join(&images[1]));
            let second = mark(&place.0);
            assert!(second.is_some() && second != first, "{system}");
            assert!(part() && join(&images[0]));
            assert!(mark(&place.0).is_some_and(|again| Some(again) != first && Some(again) != second), "{system}");
            assert!(part());
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn only_a_mounted_drive_has_a_mark() {
        let own = mark(Path::new("/System/Volumes/Data"));
        assert!(own.is_some() && own == mark(Path::new("/System/Volumes/Data")));
        for path in ["/System/Volumes/Data/Users", "/usr", "/nothing/here", ""] {
            assert_eq!(mark(Path::new(path)), None, "{path}");
        }
        assert_eq!(unsafe { nu_drive_mark(std::ptr::null(), 4) }, 0);
    }
}
