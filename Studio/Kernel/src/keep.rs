use crate::journal::{exclusive, hand, shared, settled, BARRIER};
use crate::upkeep::store;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

#[cfg(test)]
mod tests;

const VERSION: u64 = 1;
const HOME: &str = "Backups";
const NOTE: &str = "backup.json";
const SETTINGS: &str = "settings.plist";
const ORDER: &str = ".restore.json";
const DRAFT: &str = ".draft-";
const GONE: &str = ".gone-";
const JOURNAL: &str = "changes.json";
const DAYS: usize = 7;
const WEEKS: usize = 4;

const REMADE: [&str; 17] = [
    "catalog", "catalog.source", "catalog.next", "intervals", "sets", "smart", "tags", "history", "device", "order", "loudness",
    "library-check-cache", "feedback", "resume", "kin", "backup", "settings",
];
const ROOMS: [&str; 3] = ["covers", "added", "controllers"];
const SINGLE: [&str; 3] = ["filetags/pending.json", "analysis/results.json", "analysis/lessons.json"];
const CHOICE: &str = "choice.json";

#[derive(Serialize, Deserialize, Default)]
struct Note {
    version: u64,
    auto: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    files: Option<BTreeMap<String, u64>>,
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Order {
    version: u64,
    name: String,
    #[serde(default)]
    kept: Option<String>,
}

fn own(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |n| n.0);
    let stem = stem.split_once(".damaged-").map_or(stem, |s| s.0);
    !name.starts_with('.') && !REMADE.contains(&stem)
}

fn entries(folder: &Path) -> io::Result<Vec<(String, fs::FileType)>> {
    let mut all = Vec::new();
    let found = match fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(all),
        found => found?,
    };
    for item in found {
        let item = item?;
        if let Some(name) = item.file_name().to_str().filter(|name| !name.starts_with('.')) {
            all.push((name.to_owned(), item.file_type()?));
        }
    }
    Ok(all)
}

fn walk(root: &Path, inner: &str, all: &mut BTreeSet<String>) -> io::Result<()> {
    for (name, kind) in entries(&root.join(inner))? {
        let path = format!("{inner}/{name}");
        if kind.is_dir() {
            walk(root, &path, all)?;
        } else if kind.is_file() {
            all.insert(path);
        }
    }
    Ok(())
}

fn list(root: &Path) -> io::Result<BTreeSet<String>> {
    let mut all: BTreeSet<String> = entries(root)?.into_iter().filter(|(name, kind)| kind.is_file() && own(name)).map(|e| e.0).collect();
    for room in ROOMS {
        walk(root, room, &mut all)?;
    }
    let sticks = entries(&root.join("usb"))?.into_iter().filter(|e| e.1.is_dir()).map(|(name, _)| format!("usb/{name}/{CHOICE}"));
    all.extend(sticks.chain(SINGLE.map(str::to_owned)).filter(|path| fs::symlink_metadata(root.join(path)).is_ok_and(|m| m.is_file())));
    Ok(all)
}

fn clone(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::copy(from, to).map(|_| ())
}

fn alike(a: &Path, b: &Path) -> bool {
    let (Ok(mut a), Ok(mut b)) = (File::open(a), File::open(b)) else { return false };
    let (Ok(one), Ok(two)) = (a.metadata(), b.metadata()) else { return false };
    if one.len() != two.len() {
        return false;
    }
    if (one.mtime(), one.mtime_nsec()) == (two.mtime(), two.mtime_nsec()) {
        return true;
    }
    let (mut left, mut right) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let Ok(count) = a.read(&mut left) else { return false };
        if count == 0 {
            return true;
        }
        if b.read_exact(&mut right[..count]).is_err() || left[..count] != right[..count] {
            return false;
        }
    }
}

fn digits(name: &str) -> Option<[i64; 6]> {
    let shape = name.len() == 19 && name.bytes().enumerate().all(|(n, c)| match n {
        4 | 7 => c == b'-',
        10 => c == b' ',
        13 | 16 => c == b'.',
        _ => c.is_ascii_digit(),
    });
    let part = |from: usize, to: usize| name[from..to].parse::<i64>().ok();
    if !shape {
        return None;
    }
    Some([part(0, 4)?, part(5, 7)?, part(8, 10)?, part(11, 13)?, part(14, 16)?, part(17, 19)?])
}

fn day(name: &str) -> Option<i64> {
    let [y, m, d, ..] = digits(name)?;
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    Some(365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * m + 2) / 5 + d)
}

fn all(home: &Path) -> io::Result<Vec<String>> {
    let mut all: Vec<String> = entries(home)?.into_iter().filter(|(name, kind)| kind.is_dir() && digits(name).is_some()).map(|e| e.0).collect();
    all.sort_by(|a, b| b.cmp(a));
    Ok(all)
}

fn note(folder: &Path) -> Option<Note> {
    serde_json::from_slice::<Note>(&fs::read(folder.join(NOTE)).ok()?).ok().filter(|n| n.version == VERSION)
}

fn spare(automatic: &[String]) -> Vec<&String> {
    let (mut days, mut weeks, mut out) = (Vec::new(), Vec::new(), Vec::new());
    for name in automatic {
        let Some(day) = day(name) else { continue };
        if days.last() == Some(&day) {
            out.push(name);
        } else if days.len() < DAYS {
            days.push(day);
        } else {
            let week = (day + 1).div_euclid(7);
            if weeks.last() == Some(&week) || weeks.len() == WEEKS {
                out.push(name);
            } else {
                weeks.push(week);
            }
        }
    }
    out
}

fn tidy(home: &Path) {
    for item in fs::read_dir(home).into_iter().flatten().flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with(DRAFT) || name.starts_with(GONE) {
            let _ = fs::remove_dir_all(item.path());
        }
    }
}

fn thin(home: &Path) -> io::Result<usize> {
    let automatic: Vec<String> = all(home)?.into_iter().filter(|name| note(&home.join(name)).is_some_and(|n| n.auto)).collect();
    let old = spare(&automatic);
    for name in &old {
        let gone = home.join(format!("{GONE}{name}"));
        fs::rename(home.join(name), &gone)?;
        let _ = fs::remove_dir_all(gone);
    }
    Ok(old.len())
}

fn same(data: &Path, folder: &Path, settings: &str) -> bool {
    let (Ok(mine), Ok(theirs)) = (list(data), list(folder)) else { return false };
    note(folder).is_some() && fs::read_to_string(folder.join(SETTINGS)).unwrap_or_default() == settings
        && mine == theirs && mine.iter().all(|path| alike(&data.join(path), &folder.join(path)))
}

fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(bytes)?;
    settled(&file, BARRIER)
}

fn make(data: &Path, name: &str, settings: &str, auto: bool) -> io::Result<()> {
    let home = data.join(HOME);
    fs::create_dir_all(&home)?;
    fs::set_permissions(&home, Permissions::from_mode(0o700))?;
    tidy(&home);
    let (draft, place) = (home.join(format!("{DRAFT}{}", std::process::id())), home.join(name));
    if digits(name).is_none() || place.exists() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let _lock = shared(&data.join(JOURNAL))?;
    let made = fs::create_dir(&draft)
        .and_then(|()| fs::set_permissions(&draft, Permissions::from_mode(0o700)))
        .and_then(|()| if settings.is_empty() { Ok(()) } else { put(&draft.join(SETTINGS), settings.as_bytes()) })
        .and_then(|()| list(data)?.into_iter().map(|path| {
            clone(&data.join(&path), &draft.join(&path))?;
            let size = fs::metadata(draft.join(&path))?.len();
            Ok((path, size))
        }).collect::<io::Result<_>>())
        .and_then(|files| put(&draft.join(NOTE), &serde_json::to_vec(&Note { version: VERSION, auto, files: Some(files) })?))
        .and_then(|()| fs::rename(&draft, &place));
    if made.is_err() {
        let _ = fs::remove_dir_all(&draft);
    }
    made
}

fn daily(data: &Path, name: &str, settings: &str) -> io::Result<bool> {
    let home = data.join(HOME);
    let all = all(&home)?;
    if all.first().is_some_and(|last| same(data, &home.join(last), settings)) {
        return Ok(false);
    }
    make(data, name, settings, true)?;
    let _ = thin(&home);
    Ok(true)
}

fn free(home: &Path, name: &str) -> String {
    let base = digits(name).map_or(0, |d| d[5]);
    (base..60).map(|s| format!("{}{s:02}", &name[..name.len().min(17)])).find(|name| !home.join(name).exists()).unwrap_or_else(|| name.to_owned())
}

fn bring(folder: &Path, data: &Path) -> io::Result<()> {
    let held = match fs::symlink_metadata(folder.join(NOTE)) {
        Ok(info) if info.is_file() => Some(note(folder).ok_or(ErrorKind::InvalidData)?),
        Err(error) if error.kind() == ErrorKind::NotFound => None,
        _ => return Err(ErrorKind::InvalidData.into()),
    };
    let whole = held.is_some();
    let _lock = exclusive(&data.join(JOURNAL))?;
    let theirs = list(folder)?;
    let lost = held.and_then(|n| n.files).is_some_and(|files| {
        files.iter().any(|(path, size)| !theirs.contains(path) || fs::metadata(folder.join(path)).map_or(true, |m| m.len() != *size))
    });
    if lost || !whole && theirs.is_empty() {
        return Err(ErrorKind::InvalidData.into());
    }
    for path in &theirs {
        let place = data.join(path);
        let draft = place.with_file_name(format!(".{}-back", place.file_name().unwrap_or_default().to_string_lossy()));
        let _ = fs::remove_file(&draft);
        clone(&folder.join(path), &draft)?;
        fs::rename(&draft, &place)?;
    }
    for path in list(data)?.difference(&theirs).filter(|path| whole || !path.contains('/')) {
        fs::remove_file(data.join(path))?;
    }
    Ok(())
}

fn begin(data: &Path, name: &str) -> io::Result<()> {
    let home = data.join(HOME);
    if digits(name).is_none() || !home.join(name).is_dir() {
        return Err(ErrorKind::NotFound.into());
    }
    store::save(&home.join(ORDER), &Order { version: VERSION, name: name.to_owned(), kept: None })
}

fn finish(data: &Path, now: &str, settings: &str) -> io::Result<Option<(String, String)>> {
    let home = data.join(HOME);
    let place = home.join(ORDER);
    let Some(mut order) = store::load::<Order>(&place, VERSION)? else { return Ok(None) };
    let mut torn = false;
    let done = (|| {
        let folder = home.join(&order.name);
        if digits(&order.name).is_none() || !folder.is_dir() {
            return Err(ErrorKind::NotFound.into());
        }
        let kept = match order.kept.clone() {
            Some(kept) => kept,
            None => {
                let kept = free(&home, now);
                make(data, &kept, settings, false)?;
                order.kept = Some(kept.clone());
                store::save(&place, &order)?;
                kept
            }
        };
        if let Err(error) = bring(&folder, data) {
            torn = bring(&home.join(kept), data).is_err();
            return Err(error);
        }
        Ok(fs::read_to_string(folder.join(SETTINGS)).unwrap_or_default())
    })();
    match done {
        Ok(settings) => Ok(Some((order.name, settings))),
        Err(error) => {
            if !torn {
                let _ = fs::remove_file(&place);
            }
            Err(error)
        }
    }
}

#[derive(Deserialize)]
struct Request {
    #[serde(rename = "do")]
    act: String,
    data: PathBuf,
    #[serde(default)]
    name: String,
    #[serde(default)]
    settings: String,
}

fn answer(ask: &Request) -> io::Result<Value> {
    Ok(match ask.act.as_str() {
        "make" => json!({ "made": make(&ask.data, &ask.name, &ask.settings, false).map(|()| true)? }),
        "daily" => json!({ "made": daily(&ask.data, &ask.name, &ask.settings)? }),
        "begin" => json!({ "made": begin(&ask.data, &ask.name).map(|()| true)? }),
        "finish" => finish(&ask.data, &ask.name, &ask.settings)?.map_or(json!({}), |(name, settings)| json!({ "name": name, "settings": settings })),
        "done" => json!({ "made": fs::remove_file(ask.data.join(HOME).join(ORDER)).is_ok() }),
        _ => return Err(ErrorKind::Unsupported.into()),
    })
}

fn reason(error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "The disk is full.".into(),
        ErrorKind::PermissionDenied => "The data folder is locked.".into(),
        ErrorKind::NotFound => "The backup is not there anymore.".into(),
        ErrorKind::InvalidData => "The backup is damaged or uses a different format.".into(),
        _ => String::new(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_keep(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<Request>(std::slice::from_raw_parts(input, length)) else { return null_mut() };
    let found = catch_unwind(AssertUnwindSafe(|| answer(&ask).unwrap_or_else(|error| json!({ "error": reason(&error) }))));
    found.map_or(null_mut(), |found| hand(found.to_string().into_bytes(), size))
}
