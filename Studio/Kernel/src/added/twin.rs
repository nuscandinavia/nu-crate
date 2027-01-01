use super::files::{key, stem};
use super::look::text;
use crate::journal::hand;
use crate::smart::fold;
use crate::upkeep::pair::{compare, Verdict};
use crate::upkeep::sound::Sound;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

const CLOSE: f64 = 1.0;
const DRIFT: i64 = 8;

#[derive(Deserialize)]
pub struct One(pub String, pub String, pub String, pub String, pub f64);

#[derive(Deserialize)]
pub struct Ask {
    pub mine: Vec<One>,
    pub theirs: Vec<One>,
}

type Mark = (u64, i64, i64);
type Heard = HashMap<(String, Mark, String, Mark), bool>;
static HEARD: Mutex<Option<Heard>> = Mutex::new(None);

pub fn plain(path: &str) -> String {
    let name = fold(&stem(Path::new(path)));
    let mut name = name.trim();
    while let Some((front, tail)) = name.rsplit_once(['[', '(']) {
        let inside = tail.strip_suffix([']', ')']).unwrap_or("");
        let short = inside.len() < 3 && !inside.is_empty() && inside.bytes().all(|c| c.is_ascii_digit());
        if front.trim().is_empty() || !short && !(inside.len() == 8 && inside.bytes().all(|c| c.is_ascii_hexdigit())) {
            break;
        }
        name = front.trim();
    }
    name.to_owned()
}

fn named(a: &One, b: &One) -> bool {
    let (title, other) = (fold(a.3.trim()), fold(b.3.trim()));
    if !title.is_empty() && title == other {
        return true;
    }
    let (a, b) = (plain(&a.2), plain(&b.2));
    let ends = |long: &str, short: &str| long.strip_suffix(short).is_some_and(|front| front.is_empty() || front.ends_with(" - "));
    ends(&a, &b) || ends(&b, &a)
}

fn mark(path: &str) -> Option<Mark> {
    use std::os::unix::fs::MetadataExt;
    let info = std::fs::metadata(path).ok().filter(|i| i.is_file())?;
    Some((info.len(), info.mtime(), info.mtime_nsec()))
}

fn same(a: &str, b: &str) -> bool {
    let (Some(left), Some(right)) = (mark(a), mark(b)) else { return false };
    let pair = (a.to_owned(), left, b.to_owned(), right);
    if let Some(known) = HEARD.lock().unwrap().as_ref().and_then(|all| all.get(&pair)) {
        return *known;
    }
    let heard = Sound::read(Path::new(a)).zip(Sound::read(Path::new(b))).and_then(|(a, b)| compare(&a, &b));
    let same = heard.is_some_and(|p| p.verdict() == Verdict::Same && p.offset.abs() <= DRIFT);
    HEARD.lock().unwrap().get_or_insert_default().insert(pair, same);
    same
}

pub fn twins(ask: &Ask) -> Vec<(String, String, String)> {
    ask.mine.iter().filter_map(|mine| {
        let near = |b: &&One| (b.4.floor() - mine.4.floor()).abs() <= CLOSE && b.0 != mine.0 && key(&b.2) != key(&mine.2) && named(mine, b);
        let found = ask.theirs.iter().filter(near).find(|b| same(&mine.2, &b.2))?;
        Some((mine.0.clone(), found.0.clone(), found.1.clone()))
    }).collect()
}

/// # Safety
/// The question holds length bytes and size has room for one number.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_added_twins(ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if size.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(text(ask, length)) else { return std::ptr::null_mut() };
    match std::panic::catch_unwind(|| twins(&ask)) {
        Ok(found) => hand(serde_json::to_vec(&found).unwrap_or_default(), size),
        Err(_) => std::ptr::null_mut(),
    }
}
