use crate::home::{read, SETTINGS};
use crate::span::Span;
use crate::takeover::xml::tags;
use std::fs;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

const RANGES: [[f64; 2]; 10] = [[70., 180.], [48., 95.], [58., 115.], [68., 135.], [78., 155.], [88., 175.], [98., 195.], [108., 215.], [118., 235.], [128., 255.]];

type Stamp = [Option<(SystemTime, u64)>; 2];
type Seen = (PathBuf, Stamp, Option<Span>);

fn chosen(text: &str) -> Option<Span> {
    let last = tags(text).filter(|tag| tag.kind == "VALUE" && tag.word("name").as_deref() == Some("trackAnalysisBpmRange")).last()?;
    let number: usize = last.word("val")?.trim().parse().ok()?;
    Some(Span::from(*RANGES.get(number.checked_sub(1)?)?))
}

fn find(home: &Path) -> Option<Span> {
    static SEEN: Mutex<Option<Seen>> = Mutex::new(None);
    let paths = SETTINGS.map(|name| home.join(name));
    let stamp: Stamp = [0, 1].map(|n: usize| fs::metadata(&paths[n]).ok().and_then(|about| Some((about.modified().ok()?, about.len()))));
    let mut seen = SEEN.lock().unwrap_or_else(|broken| broken.into_inner());
    if let Some((_, _, found)) = seen.as_ref().filter(|old| old.0 == home && old.1 == stamp) {
        return *found;
    }
    let found = paths.into_iter().find_map(|path| chosen(&read(path)?));
    *seen = Some((home.into(), stamp, found));
    found
}

#[no_mangle]
pub unsafe extern "C" fn nu_tempo_rekordbox(home: *const u8, length: usize, out: *mut i64) -> bool {
    if home.is_null() || out.is_null() {
        return false;
    }
    let Ok(home) = std::str::from_utf8(std::slice::from_raw_parts(home, length)) else { return false };
    let Some(span) = catch_unwind(|| find(Path::new(home))).ok().flatten() else { return false };
    *out = span.low as i64;
    *out.add(1) = span.high as i64;
    true
}

#[no_mangle]
pub unsafe extern "C" fn nu_tempo_repair(limits: *mut i64) {
    if !limits.is_null() {
        let span = Span::from([*limits as f64, *limits.add(1) as f64]);
        *limits = span.low as i64;
        *limits.add(1) = span.high as i64;
    }
}

#[no_mangle]
pub extern "C" fn nu_tempo_counted(bpm: f64, low: i64, high: i64) -> f64 {
    Span::from([low as f64, high as f64]).counted(bpm)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Room(PathBuf);
    impl Room {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nu-range-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn put(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fn asked(&self) -> Option<(i64, i64)> {
            let (home, mut out) = (self.0.to_str().unwrap(), [0; 2]);
            unsafe { nu_tempo_rekordbox(home.as_ptr(), home.len(), out.as_mut_ptr()) }.then_some((out[0], out[1]))
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn says(value: &str) -> String {
        format!("<?xml version=\"1.0\"?>\n<PROPERTIES>\n  <VALUE name=\"other\" val=\"3\"/>\n  <VALUE name=\"trackAnalysisBpmRange\" val=\"{value}\"/>\n</PROPERTIES>")
    }

    #[test]
    fn follows_each_choice_of_rekordbox() {
        let room = Room::new("ten");
        assert_eq!(room.asked(), None);
        for (n, range) in RANGES.iter().enumerate() {
            room.put(SETTINGS[1], &(says(&(n + 1).to_string()) + &" ".repeat(n)));
            assert_eq!(room.asked(), Some((range[0] as i64, range[1] as i64)));
        }
    }

    #[test]
    fn a_damaged_file_gives_no_range() {
        let room = Room::new("damaged");
        for (n, text) in ["", "<PROPERTIES><VALUE name=\"trackAnalysisBpmRange\"", "<VALUE name=\"trackAnalysisBpmRange\"/>", &says(""), &says("0"), &says("11"), &says("-7"), &says("x"), "\u{0}\u{1}<<<\"'"].iter().enumerate() {
            room.put(SETTINGS[1], &(text.to_string() + &" ".repeat(n * 200)));
            assert_eq!(room.asked(), None, "{text}");
        }
        let path = room.0.join(SETTINGS[1]);
        fs::write(&path, [&[0xff, 0xfe, 0x00][..], says("7").as_bytes(), &[0xff]].concat()).unwrap();
        assert_eq!(room.asked(), Some((98, 195)));
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        assert_eq!(room.asked(), None);
    }

    #[test]
    fn the_newer_program_leads_when_it_says_something() {
        let room = Room::new("both");
        room.put(SETTINGS[1], &says("7"));
        room.put(SETTINGS[0], "<PROPERTIES></PROPERTIES>");
        assert_eq!(room.asked(), Some((98, 195)));
        room.put(SETTINGS[0], &says("1"));
        assert_eq!(room.asked(), Some((70, 180)));
    }

    #[test]
    fn numbers_from_outside_are_repaired() {
        let mut limits = [195, 98];
        unsafe { nu_tempo_repair(limits.as_mut_ptr()) };
        assert_eq!(limits, [98, 195]);
        limits = [i64::MIN, i64::MAX];
        unsafe { nu_tempo_repair(limits.as_mut_ptr()) };
        assert_eq!(limits, [48, 255]);
        assert_eq!(nu_tempo_counted(85., 98, 195), 170.);
        assert_eq!(nu_tempo_counted(140., 120, 130), 140.);
    }
}
