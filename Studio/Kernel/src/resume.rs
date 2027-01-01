use crate::journal::hand;
use crate::upkeep::store;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_void, OsStr};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

const VERSION: u64 = 1;
const LASTS: f64 = 6. * 3600.;
const PAUSE: f64 = 10_800.;
const RECENT: usize = 8;
const TAIL: u64 = 4096;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default, rename_all = "camelCase")]
struct Deck {
    id: String,
    seconds: f64,
    bpm: f64,
    at: f64,
    cue: f64,
    rate: f64,
    shift: f64,
    key_lock: bool,
    key_synced: bool,
    formants: bool,
    quantize: bool,
    beats: f64,
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    repeat: Option<[f64; 3]>,
    master: bool,
    synced: bool,
    follows: bool,
    trim: f64,
    high: f64,
    mid: f64,
    low: f64,
    filter: f64,
    volume: f64,
    phones: bool,
}

impl Default for Deck {
    fn default() -> Self {
        Deck {
            id: String::new(), seconds: 0., bpm: 0., at: 0., cue: 0., rate: 1., shift: 0., key_lock: true, key_synced: false, formants: true, quantize: true,
            beats: 16., repeat: None, master: false, synced: false, follows: true, trim: 0., high: 0., mid: 0., low: 0., filter: 0., volume: 1., phones: false,
        }
    }
}

impl Deck {
    fn sound(mut self) -> Self {
        let end = self.seconds.max(0.);
        self.at = self.at.clamp(0., end);
        self.cue = self.cue.clamp(0., end);
        self.rate = self.rate.clamp(0.5, 2.);
        self.shift = self.shift.clamp(-12., 12.);
        self.beats = self.beats.clamp(0.125, 128.);
        self.repeat = self.repeat.filter(|r| r[0] >= 0. && r[1] > r[0] && r[1] <= end + 0.001 && (0. ..=128.).contains(&r[2]));
        self.trim = self.trim.clamp(-12., 12.);
        for band in [&mut self.high, &mut self.mid, &mut self.low] {
            *band = band.clamp(-24., 6.);
        }
        self.filter = self.filter.clamp(-1., 1.);
        self.volume = self.volume.clamp(0., 1.);
        self
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
struct Saved {
    version: u64,
    at: f64,
    crossfader: f64,
    decks: Vec<Deck>,
}

#[derive(Serialize, Default, Debug, PartialEq)]
struct Answer {
    ids: Vec<String>,
    crossfader: f64,
    decks: Vec<Option<Deck>>,
}

fn sweep(path: &Path) {
    let (Some(home), Some(name)) = (path.parent(), path.file_name()) else { return };
    let draft = format!(".{}-", name.to_string_lossy());
    for item in std::fs::read_dir(home).into_iter().flatten().flatten() {
        if item.file_name().to_string_lossy().starts_with(&draft) {
            let _ = std::fs::remove_file(item.path());
        }
    }
}

fn open(path: &Path, loaded: Option<Vec<String>>, now: f64, boot: f64) -> Answer {
    sweep(path);
    let Some(saved) = store::load::<Saved>(path, VERSION).ok().flatten() else {
        return Answer { ids: loaded.unwrap_or_default(), ..Answer::default() };
    };
    let fresh = (-60. ..LASTS).contains(&(now - saved.at));
    let own = || saved.decks.iter().map(|d| d.id.clone()).collect::<Vec<_>>();
    let ids = match loaded {
        Some(loaded) if !(fresh && saved.at < boot) => loaded,
        _ => own(),
    };
    if !fresh {
        return Answer { ids, ..Answer::default() };
    }
    let known = |n: usize| ids.get(n).map_or("", String::as_str);
    let decks = saved.decks.into_iter().enumerate().map(|(n, d)| Some(d).filter(|d| d.id == known(n)).map(Deck::sound)).collect();
    Answer { ids, crossfader: saved.crossfader.clamp(-1., 1.), decks }
}

fn tail(path: &Path, now: f64) -> Option<(Vec<String>, f64)> {
    let mut file = File::open(path).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<(f64, &str)> = text.lines().skip(usize::from(from > 0)).filter_map(|line| {
        let (at, id) = line.split_once(' ')?;
        Some((at.parse::<f64>().ok().filter(|t| t.is_finite() && *t > 0.)?, id.trim())).filter(|p| !p.1.is_empty())
    }).collect();
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    let last = lines.last().map(|l| l.0).filter(|t| (-60. ..=PAUSE).contains(&(now - t)))?;
    let (mut ids, mut next) = (VecDeque::new(), last);
    for (at, id) in lines.into_iter().rev() {
        if next - at > PAUSE || ids.len() == RECENT {
            break;
        }
        ids.push_front(id.to_owned());
        next = at;
    }
    Some((ids.into(), last))
}

extern "C" {
    fn sysctlbyname(name: *const c_char, old: *mut c_void, size: *mut usize, new: *mut c_void, length: usize) -> c_int;
}

fn boot() -> f64 {
    let (mut time, mut size) = ([0i64; 2], 16);
    let done = unsafe { sysctlbyname(c"kern.boottime".as_ptr(), time.as_mut_ptr().cast(), &mut size, null_mut(), 0) };
    if done == 0 { time[0] as f64 } else { 0. }
}

#[derive(Deserialize)]
struct Request {
    path: PathBuf,
    now: f64,
    #[serde(default)]
    loaded: Option<Vec<String>>,
}

#[no_mangle]
pub unsafe extern "C" fn nu_resume_open(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<Request>(std::slice::from_raw_parts(input, length)) else { return null_mut() };
    let found = catch_unwind(AssertUnwindSafe(|| serde_json::to_vec(&open(&ask.path, ask.loaded, ask.now, boot()))));
    match found {
        Ok(Ok(found)) => hand(found, size),
        _ => null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_resume_save(path: *const u8, count: usize, input: *const u8, length: usize) -> bool {
    if path.is_null() || input.is_null() {
        return false;
    }
    let path = Path::new(OsStr::from_bytes(std::slice::from_raw_parts(path, count)));
    let Ok(saved) = serde_json::from_slice::<Saved>(std::slice::from_raw_parts(input, length)) else { return false };
    catch_unwind(AssertUnwindSafe(|| store::save(path, &Saved { version: VERSION, ..saved }).is_ok())).unwrap_or(false)
}

#[no_mangle]
pub unsafe extern "C" fn nu_resume_plays(path: *const u8, count: usize, now: f64, size: *mut usize) -> *mut u8 {
    if path.is_null() || size.is_null() {
        return null_mut();
    }
    let path = Path::new(OsStr::from_bytes(std::slice::from_raw_parts(path, count)));
    match catch_unwind(AssertUnwindSafe(|| tail(path, now).and_then(|t| serde_json::to_vec(&t).ok()))) {
        Ok(Some(found)) => hand(found, size),
        _ => null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Room(PathBuf);
    impl Room {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nu-resume-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self) -> PathBuf {
            self.0.join("resume.json")
        }
        fn save(&self, at: f64, decks: Vec<Deck>) {
            store::save(&self.file(), &Saved { version: VERSION, at, crossfader: 0.25, decks }).unwrap();
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn deck(id: &str, at: f64) -> Deck {
        Deck { id: id.into(), seconds: 300., bpm: 128., at, volume: 0.5, repeat: Some([64., 72., 16.]), ..Deck::default() }
    }
    fn ids(list: &[&str]) -> Option<Vec<String>> {
        Some(list.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn decks_come_back_for_six_hours() {
        let room = Room::new("hours");
        room.save(1000., vec![deck("a", 90.), deck("", 0.), deck("b", 12.)]);
        let found = open(&room.file(), ids(&["a", "", "other", "c"]), 1000. + 3600., 0.);
        assert_eq!(found.ids, ["a", "", "other", "c"]);
        assert_eq!((found.crossfader, found.decks[0].clone().unwrap(), found.decks[1].is_some(), found.decks[2].is_some()), (0.25, deck("a", 90.), true, false));
        for now in [1000. + LASTS, 10.] {
            let late = open(&room.file(), ids(&["a"]), now, 0.);
            assert_eq!((late.ids, late.decks.len(), late.crossfader), (vec!["a".to_owned()], 0, 0.));
        }
    }

    #[test]
    fn after_a_power_cut_the_file_knows_the_songs() {
        let room = Room::new("power");
        room.save(1000., vec![deck("a", 90.), deck("b", 12.)]);
        assert_eq!(open(&room.file(), ids(&["a", "old"]), 1400., 1200.).ids, ["a", "b"]);
        assert_eq!(open(&room.file(), None, 1400., 0.).ids, ["a", "b"]);
        assert_eq!(open(&room.file(), None, 1e9, 0.).ids, ["a", "b"]);
        assert_eq!(open(&room.file(), ids(&["a", "new"]), 1400., 900.).ids, ["a", "new"]);
    }

    #[test]
    fn a_damaged_file_starts_as_before_and_stays_beside() {
        let room = Room::new("damaged");
        assert_eq!(open(&room.file(), ids(&["a"]), 5., 0.).ids, ["a"]);
        for text in ["", "{\"version\":1,\"at\":5,\"decks\":[{\"id\":", "{\"version\":2,\"at\":5}", "{\"version\":1,\"at\":\"x\"}"] {
            std::fs::write(room.file(), text).unwrap();
            assert_eq!(open(&room.file(), ids(&["a"]), 5., 0.), Answer { ids: vec!["a".into()], ..Answer::default() });
            assert!(!room.file().exists());
        }
        assert_eq!(std::fs::read_dir(&room.0).unwrap().count(), 4);
        std::fs::write(room.file(), "{\"version\":1,\"at\":5,\"decks\":[{\"id\":\"a\",\"seconds\":100,\"at\":900,\"rate\":9,\"volume\":-3,\"low\":-99,\"loop\":[50,40,4],\"next\":1}]}").unwrap();
        let found = open(&room.file(), ids(&["a"]), 6., 0.).decks[0].clone().unwrap();
        assert_eq!((found.at, found.rate, found.volume, found.low, found.repeat, found.quantize), (100., 2., 0., -24., None, true));
    }

    #[test]
    fn what_is_saved_comes_back_the_same() {
        let room = Room::new("same");
        let text = serde_json::to_string(&Saved { version: 0, at: 50., crossfader: -1., decks: vec![deck("a", 1.5)] }).unwrap();
        let path = room.file();
        let path = path.to_str().unwrap();
        assert!(unsafe { nu_resume_save(path.as_ptr(), path.len(), text.as_ptr(), text.len()) });
        assert!(!unsafe { nu_resume_save(path.as_ptr(), path.len(), "{".as_ptr(), 1) });
        std::fs::write(room.0.join(".resume.json-77"), "{\"ver").unwrap();
        assert_eq!(open(&room.file(), ids(&["a"]), 51., 0.).decks, [Some(deck("a", 1.5))]);
        assert_eq!(std::fs::read_dir(&room.0).unwrap().count(), 1);
        assert!(boot() > 1e9);
    }

    #[test]
    fn a_set_goes_on_after_a_restart() {
        let room = Room::new("set");
        let log = room.0.join("plays.log");
        assert!(tail(&log, 1.).is_none());
        std::fs::write(&log, "1000 x\n50000 a\n50000 b\nbroken\n50300 c\n").unwrap();
        assert_eq!(tail(&log, 50400.).unwrap(), (vec!["a".into(), "b".into(), "c".into()], 50300.));
        assert!(tail(&log, 50300. + PAUSE + 1.).is_none());
        let many: String = (0..900).map(|n| format!("{} {n}\n", 60000 + n)).collect();
        std::fs::write(&log, many).unwrap();
        let found = tail(&log, 61000.).unwrap();
        assert_eq!((found.0.len(), found.0[7].as_str(), found.1), (8, "899", 60899.));
    }
}
