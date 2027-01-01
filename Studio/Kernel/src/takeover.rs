mod find;
mod read;
mod swap;
pub mod xml;
use crate::journal::hand;
use serde::Deserialize;
use serde_json::{json, Map, Value as V};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Ask {
    Find { home: PathBuf, #[serde(default = "programs")] programs: PathBuf },
    Look(Look),
    Lock { home: PathBuf },
    Take { sets: Map<String, V>, now: Map<String, V>, usual: Map<String, V> },
    Undo { set: Map<String, V>, kept: Map<String, V>, now: Map<String, V> },
}

#[derive(Deserialize)]
struct Look {
    home: PathBuf,
    #[serde(default = "programs")]
    programs: PathBuf,
    menus: Option<PathBuf>,
}

fn programs() -> PathBuf {
    "/Applications".into()
}

fn slurp(path: &Path, limit: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    if !std::fs::metadata(path).ok().filter(|found| found.is_file())?.len().le(&limit) {
        return None;
    }
    let mut out = vec![];
    std::fs::File::open(path).ok()?.take(limit).read_to_end(&mut out).ok()?;
    Some(out)
}

pub(crate) fn notation(home: &Path) -> Option<i64> {
    read::notation(&find::settings(home))
}

fn answer(ask: &[u8]) -> Option<Vec<u8>> {
    let reply = match serde_json::from_slice(ask).ok()? {
        Ask::Find { home, programs } => json!(find::library(&home, &programs)),
        Ask::Look(ask) => {
            let library = find::library(&ask.home, &ask.programs);
            let mut found = read::settings(&find::settings(&ask.home), ask.menus.as_deref());
            found["library"] = json!(library);
            found
        }
        Ask::Lock { home } => json!(read::lock(&find::settings(&home)) == Some(true)),
        Ask::Take { sets, now, usual } => swap::take(sets, &now, &usual),
        Ask::Undo { set, kept, now } => swap::undo(&set, kept, &now),
    };
    serde_json::to_vec(&reply).ok()
}

/// # Safety
/// ask points to length readable bytes and size is writable. The result is null
/// or belongs to the caller, who releases it with nu_journal_release.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_takeover(ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if ask.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let ask = std::slice::from_raw_parts(ask, length);
    catch_unwind(AssertUnwindSafe(|| answer(ask))).ok().flatten().map_or(std::ptr::null_mut(), |reply| hand(reply, size))
}

#[cfg(test)]
mod tests;
