use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, CStr, OsStr};
use std::io::{Read, Seek, Write};
use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
use std::path::Path;

const NEAR: usize = 3;
const WIDE: usize = 8;
const FADE: f32 = 20.;
const PAUSE: f64 = 10_800.;
const SHORTEST: usize = 5;

#[repr(C)]
#[derive(Default)]
pub struct PlayClock {
    elapsed: f64,
    since: f64,
}

impl PlayClock {
    fn update(&mut self, now: f64, playing: bool, gain: f64, fader_only: bool, delay: f64) -> f64 {
        if self.since > 0. {
            self.elapsed += (now - self.since).max(0.);
        }
        self.since = if playing && (!fader_only || gain > 0.) { now } else { 0. };
        if self.elapsed >= delay {
            0.
        } else if self.since == 0. {
            -1.
        } else {
            delay - self.elapsed
        }
    }
}

/// # Safety
/// The caller must supply an exclusively held, initialized clock.
#[no_mangle]
pub unsafe extern "C" fn nu_play_clock(clock: *mut PlayClock, now: f64, playing: bool, gain: f64, fader_only: bool, delay: f64) -> f64 {
    (*clock).update(now, playing, gain, fader_only, delay)
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    pub next: u32,
    pub near: u32,
    pub together: u32,
    pub sets: u32,
    last: usize,
}

#[derive(Default)]
pub struct Past {
    plays: Vec<u32>,
    ends: Vec<usize>,
}

impl Past {
    pub fn new(plays: &[u32], ends: &[u32]) -> Option<Self> {
        let ends: Vec<usize> = ends.iter().map(|e| *e as usize).collect();
        let whole = ends.windows(2).all(|w| w[0] <= w[1]) && ends.last().is_none_or(|e| *e <= plays.len());
        whole.then(|| Self { plays: plays.to_vec(), ends })
    }

    fn sets(&self) -> impl Iterator<Item = &[u32]> {
        let from = std::iter::once(0).chain(self.ends.iter().copied());
        from.zip(&self.ends).map(|(a, b)| &self.plays[a..*b])
    }

    pub fn around(&self, track: u32) -> HashMap<u32, Seen> {
        let mut found = HashMap::<u32, Seen>::new();
        for (n, set) in self.sets().enumerate() {
            for (at, _) in set.iter().enumerate().filter(|(_, id)| **id == track) {
                for (other, &id) in set.iter().enumerate().take(at + WIDE + 1).skip(at.saturating_sub(WIDE)) {
                    if id == track {
                        continue;
                    }
                    let seen = found.entry(id).or_default();
                    seen.together += 1;
                    seen.near += u32::from(other.abs_diff(at) <= NEAR);
                    seen.next += u32::from(other == at + 1);
                    if seen.sets == 0 || seen.last != n {
                        seen.sets += 1;
                    }
                    seen.last = n;
                }
            }
        }
        found
    }

    pub fn lately(&self, total: usize) -> Vec<f32> {
        let mut out = vec![0.; total];
        for (n, set) in self.sets().enumerate() {
            let fresh = (-((self.ends.len() - n) as f32) / FADE).exp();
            set.iter().for_each(|&id| if let Some(o) = out.get_mut(id as usize) { *o = fresh });
        }
        out
    }
}

pub fn clean(all: Vec<Vec<&str>>) -> Vec<Vec<&str>> {
    let mut kept = Vec::new();
    let mut steps = Vec::<HashSet<(&str, &str)>>::new();
    for mut set in all {
        set.dedup();
        let own: HashSet<_> = set.windows(2).map(|w| (w[0], w[1])).collect();
        let copy = steps.iter().any(|s| {
            let least = s.len().min(own.len());
            least > 0 && s.intersection(&own).count() * 2 > least
        });
        if set.len() >= SHORTEST && !copy {
            kept.push(set);
        }
        steps.push(own);
    }
    kept
}

fn logged(log: &str) -> Vec<Vec<&str>> {
    let mut sets = Vec::<Vec<&str>>::new();
    let mut last = f64::NEG_INFINITY;
    for line in log.lines() {
        let Some((at, id)) = line.split_once(' ') else { continue };
        let Some(at) = at.parse::<f64>().ok().filter(|a| a.is_finite()) else { continue };
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        if at - last > PAUSE || sets.is_empty() {
            sets.push(Vec::new());
        }
        last = at;
        sets.last_mut().unwrap().push(id);
    }
    sets
}

fn read(history: &str, log: &str) -> String {
    #[derive(serde::Deserialize)]
    struct File<'a> {
        #[serde(borrow)]
        sets: Vec<Vec<&'a str>>,
    }
    let mut all = serde_json::from_str::<File>(history).map(|f| f.sets).unwrap_or_default();
    all.extend(logged(log));
    clean(all).into_iter().map(|s| s.join("\t") + "\n").collect()
}

unsafe fn file<'a>(path: *const c_char) -> Option<&'a Path> {
    (!path.is_null()).then(|| CStr::from_ptr(path)).map(|p| Path::new(OsStr::from_bytes(p.to_bytes())))
}

/// # Safety
/// Both paths must be null or C strings, and dst writable for cap bytes.
/// Writes one line of tab separated track numbers per set, oldest first. Returns the bytes needed, which can exceed cap.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_sets_read(history: *const c_char, log: *const c_char, dst: *mut u8, cap: usize) -> usize {
    let text = |path| file(path).and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let found = read(&text(history), &text(log));
    if found.len() <= cap && !dst.is_null() {
        std::ptr::copy_nonoverlapping(found.as_ptr(), dst, found.len());
    }
    found.len()
}

/// # Safety
/// Both arguments must be C strings.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_sets_add(log: *const c_char, seconds: f64, id: *const c_char) -> bool {
    let (Some(path), false) = (file(log), id.is_null()) else { return false };
    let Ok(id) = CStr::from_ptr(id).to_str() else { return false };
    if id.is_empty() || !seconds.is_finite() || id.contains(char::is_whitespace) {
        return false;
    }
    let add = || {
        let mut out = std::fs::OpenOptions::new().create(true).append(true).read(true).mode(0o600).open(path)?;
        let mut line = format!("{seconds:+.3} {id}\n");
        if out.seek(std::io::SeekFrom::End(0))? > 0 {
            let mut end = [0];
            out.seek(std::io::SeekFrom::End(-1))?;
            out.read_exact(&mut end)?;
            if end != *b"\n" {
                line.insert(0, '\n');
            }
        }
        out.write_all(line.as_bytes())
    };
    add().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_seconds_in_the_mix_count_until_the_limit() {
        let mut clock = PlayClock::default();
        assert_eq!(clock.update(1., true, 0., true, 20.), -1.);
        assert_eq!(clock.update(40., true, 1., true, 20.), 20.);
        assert_eq!(clock.update(47., true, 0., true, 20.), -1.);
        assert_eq!(clock.update(90., true, 0.01, true, 20.), 13.);
        assert_eq!(clock.update(99., false, 1., true, 20.), -1.);
        assert_eq!(clock.update(130., true, 1., true, 20.), 4.);
        assert_eq!(clock.update(134., true, 1., true, 20.), 0.);
        let mut free = PlayClock::default();
        assert_eq!(free.update(2., false, 1., false, 20.), -1.);
        assert_eq!(free.update(40., true, 0., false, 20.), 20.);
        assert_eq!(free.update(43., true, 0., false, 12.), 9.);
        assert_eq!(free.update(52., true, 0., false, 12.), 0.);
    }

    fn past(sets: &[&[u32]]) -> Past {
        let ends: Vec<u32> = sets.iter().scan(0, |n, s| { *n += s.len() as u32; Some(*n) }).collect();
        Past::new(&sets.concat(), &ends).unwrap()
    }

    #[test]
    fn counts_what_was_played_around_a_song() {
        let past = past(&[&[9, 0, 4, 8, 7], &[8, 0, 4, 6, 9], &[6, 3, 7, 8, 0, 9]]);
        let seen = past.around(0);
        let four = seen[&4];
        assert_eq!((four.next, four.near, four.together, four.sets), (2, 2, 2, 2));
        assert_eq!((seen[&9].next, seen[&9].sets), (1, 3));
        assert!(!seen.contains_key(&0) && !seen.contains_key(&5));
        let lately = past.lately(12);
        assert!(lately[9] > lately[4] && lately[4] > 0. && lately[5] == 0. && lately[11] == 0.);
        assert!((lately[9] - (-1f32 / 20.).exp()).abs() < 1e-6);
    }

    #[test]
    fn refuses_sets_that_do_not_fit() {
        assert!(Past::new(&[1, 2], &[3]).is_none());
        assert!(Past::new(&[1, 2, 3], &[2, 1]).is_none());
        assert!(Past::new(&[], &[]).unwrap().around(1).is_empty());
        assert_eq!(unsafe { nu_studio_sets_read(std::ptr::null(), std::ptr::null(), std::ptr::null_mut(), 0) }, 0);
    }

    #[test]
    fn copies_repeats_and_short_sets_do_not_count() {
        let file = r#"{"version":1,"sets":[["1","2","2","3","4","5"],["1","2","3","4","5","6"],["7","8"],["9","8","7","6","5"]]}"#;
        assert_eq!(read(file, ""), "1\t2\t3\t4\t5\n9\t8\t7\t6\t5\n");
        assert_eq!(read("{", ""), "");
    }

    #[test]
    fn plays_in_the_app_become_sets() {
        let folder = std::env::temp_dir().join(format!("nu-sets-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("plays.log");
        let c = |s: &str| std::ffi::CString::new(s).unwrap();
        let name = c(path.to_str().unwrap());
        let add = |at: f64, id: &str| unsafe { nu_studio_sets_add(name.as_ptr(), at, c(id).as_ptr()) };
        for n in 0..5 {
            assert!(add(1000. + f64::from(n) * 200., &format!("1{n}")));
        }
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"broken").unwrap();
        for n in 0..6 {
            assert!(add(40_000. + f64::from(n) * 200., &format!("2{n}")));
        }
        assert!(!add(1., "a b") && !add(f64::NAN, "1") && !add(1., ""));
        let need = unsafe { nu_studio_sets_read(std::ptr::null(), name.as_ptr(), std::ptr::null_mut(), 0) };
        let mut out = vec![0; need];
        assert_eq!(unsafe { nu_studio_sets_read(std::ptr::null(), name.as_ptr(), out.as_mut_ptr(), need) }, need);
        assert_eq!(String::from_utf8(out).unwrap(), "10\t11\t12\t13\t14\n20\t21\t22\t23\t24\t25\n");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
