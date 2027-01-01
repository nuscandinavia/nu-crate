use super::{baseline, front, write, Fault};
use crate::art::image;
use crate::tagfile::swap::{carry, put, TURN};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
struct Held {
    path: String,
    original: String,
    now: String,
    was: String,
    open: bool,
}
type Book = BTreeMap<String, Held>;

#[derive(Deserialize)]
struct Wish {
    uuid: String,
    path: String,
    #[serde(default)]
    want: String,
    #[serde(default)]
    proof: String,
}

#[derive(Deserialize)]
struct Request {
    songs: Vec<Wish>,
    #[serde(default)]
    resume: bool,
}

#[path = "sent.rs"]
mod sent;

pub(super) fn keep(folder: &Path, data: &[u8]) -> io::Result<String> {
    let mark = data.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    let ending = match data { [0x89, ..] => "png", [b'G', ..] => "gif", [b'R', ..] => "webp", _ => "jpg" };
    fs::create_dir_all(folder)?;
    for turn in 0.. {
        let name = format!("{mark:016x}-{:x}{}.{ending}", data.len(), if turn == 0 { String::new() } else { format!("-{turn}") });
        match fs::read(folder.join(&name)) {
            Ok(old) if old == data => return Ok(name),
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return put(&folder.join(&name), data).map(|_| name),
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

struct Store<'a> {
    folder: &'a Path,
    book: Book,
}

impl Store<'_> {
    fn save(&self) -> Result<(), Fault> {
        Ok(put(&self.folder.join("covers.json"), &serde_json::to_vec(&self.book).map_err(io::Error::other)?)?)
    }
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        if name.is_empty() || name.contains('/') { None } else { fs::read(self.folder.join(name)).ok() }
    }
    fn settle(&mut self, wish: &Wish, resume: bool) -> Result<bool, Fault> {
        let (path, held) = (Path::new(&wish.path), self.book.get(&wish.uuid).cloned());
        if let Some(old) = held.as_ref().filter(|_| resume) {
            if old.path != wish.path || wish.want.is_empty() {
                return Err(Fault::Conflict);
            }
            if !old.open && old.now == wish.want {
                return Ok(false);
            }
        }
        if wish.want.is_empty() {
            let Some(held) = held else { return Ok(false) };
            let now = front(path)?;
            let ours = now.is_some() && [&held.now, &held.was].iter().any(|name| self.read(name) == now);
            if ours && held.original != held.now {
                let old = self.read(&held.original);
                if old.is_none() && !held.original.is_empty() {
                    return Err(Fault::Disk);
                }
                let (a, b) = write(path, old.as_deref())?;
                carry(Path::new(&wish.proof), a, b);
            }
            self.book.remove(&wish.uuid);
            self.save()?;
            return Ok(ours);
        }
        let want = self.read(&wish.want).ok_or(Fault::Image)?;
        if baseline(&want).is_none() {
            return Err(Fault::Image);
        }
        let now = front(path)?;
        let mut next = held.clone().unwrap_or_default();
        let ours = held.is_some() && now.is_some() && [&next.now, &next.was].iter().any(|name| self.read(name) == now);
        if resume && held.is_some() && !ours {
            let original = if next.original.is_empty() { now.is_none() } else { now.is_some() && self.read(&next.original) == now };
            if !next.open || !next.was.is_empty() || !original {
                return Err(Fault::Conflict);
            }
        }
        if !ours && !(held.is_some() && next.open && now == self.read(&next.original)) {
            next.original = match &now { Some(data) => keep(self.folder, data)?, None => String::new() };
        }
        next.was = if now.as_ref() == Some(&want) { String::new() } else { std::mem::take(&mut next.now) };
        next.path = wish.path.clone();
        next.now = wish.want.clone();
        next.open = now.as_ref() != Some(&want);
        let changes = next.open;
        self.book.insert(wish.uuid.clone(), next);
        self.save()?;
        if changes {
            match super::write_checked(path, Some(&want), Some(&now)) {
                Ok((a, b)) => carry(Path::new(&wish.proof), a, b),
                Err(fault) => {
                    match held {
                        Some(old) => self.book.insert(wish.uuid.clone(), old),
                        None => self.book.remove(&wish.uuid),
                    };
                    self.save()?;
                    return Err(fault);
                }
            }
            if let Some(held) = self.book.get_mut(&wish.uuid) {
                (held.open, held.was) = (false, String::new());
            }
            self.save()?;
        }
        Ok(changes)
    }
}

fn run(folder: &Path, request: &[u8]) -> io::Result<Vec<u8>> {
    let request: Request = serde_json::from_slice(request)?;
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(folder)?;
    let gate = File::options().create(true).append(true).open(folder.join(".lock"))?;
    gate.lock()?;
    let book = match fs::read(folder.join("covers.json")) {
        Ok(data) => serde_json::from_slice(&data)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Book::new(),
        Err(e) => return Err(e),
    };
    let mut store = Store { folder, book };
    let (mut failed, mut changed) = (vec![], vec![]);
    let loose: Vec<_> = match request.resume {
        true => {
            let requested: HashSet<_> = request.songs.iter().map(|wish| wish.uuid.as_str()).collect();
            store.book.keys().filter(|uuid| !requested.contains(uuid.as_str())).cloned().collect()
        }
        false => vec![],
    };
    for wish in &request.songs {
        match store.settle(wish, request.resume) {
            Ok(true) => changed.push(&wish.path),
            Ok(false) => {}
            Err(fault) => failed.push(json!({"path": wish.path, "fault": fault as i32})),
        }
    }
    Ok(serde_json::to_vec(&json!({"failed": failed, "changed": changed, "loose": loose}))?)
}

#[test]
fn resume_lists_absent_covers_in_book_order_and_preserves_duplicate_requests() {
    let root = std::env::temp_dir().join(format!("cover-resume-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let mut book = Book::new();
    for uuid in ["z", "b", "a"] { book.insert(uuid.into(), Held::default()); }
    fs::write(root.join("covers.json"), serde_json::to_vec(&book).unwrap()).unwrap();
    let wish = json!({"uuid":"b","path":"unmatched"});
    let request = json!({"resume":true, "songs":[wish, wish]});
    let response: serde_json::Value = serde_json::from_slice(&run(&root, &serde_json::to_vec(&request).unwrap()).unwrap()).unwrap();
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(response["loose"], json!(["a", "z"]));
    assert_eq!(response["failed"].as_array().unwrap().len(), 2);
}

pub(super) fn arrived(folder: &Path, uuid: &str, path: &str, data: Option<&[u8]>) -> io::Result<bool> {
    let want = data.map_or(Ok(String::new()), |data| keep(folder, data))?;
    let request = json!({"songs": [{"uuid": uuid, "path": path, "want": want}]});
    let done: serde_json::Value = serde_json::from_slice(&run(folder, request.to_string().as_bytes())?)?;
    Ok(done["failed"].as_array().is_some_and(Vec::is_empty))
}

unsafe fn bytes<'a>(data: *const u8, count: usize) -> &'a [u8] {
    if data.is_null() { &[] } else { std::slice::from_raw_parts(data, count) }
}
unsafe fn give(data: Option<Vec<u8>>, size: *mut usize) -> *mut u8 {
    let Some(data) = data else { return std::ptr::null_mut() };
    size.write(data.len());
    Box::into_raw(data.into_boxed_slice()) as *mut u8
}

#[no_mangle]
unsafe extern "C" fn nu_studio_covers(folder: *const u8, count: usize, request: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let reply = std::panic::catch_unwind(|| {
        let folder = std::str::from_utf8(bytes(folder, count)).ok().filter(|f| f.starts_with('/'))?;
        run(Path::new(folder), bytes(request, length)).ok()
    });
    give(reply.ok().flatten(), size)
}

#[no_mangle]
unsafe extern "C" fn nu_studio_cover_sent(folder: *const u8, count: usize, request: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let reply = std::panic::catch_unwind(|| {
        let folder = std::str::from_utf8(bytes(folder, count)).ok().filter(|f| f.starts_with('/'))?;
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        sent::act(Path::new(folder), bytes(request, length)).ok()
    });
    give(reply.ok().flatten(), size)
}

#[no_mangle]
unsafe extern "C" fn nu_studio_cover_keep(folder: *const u8, count: usize, data: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let name = std::panic::catch_unwind(|| {
        let folder = std::str::from_utf8(bytes(folder, count)).ok().filter(|f| f.starts_with('/'))?;
        let data = bytes(data, length);
        baseline(data).filter(|_| image(data))?;
        keep(Path::new(folder), data).ok().map(String::into_bytes)
    });
    give(name.ok().flatten(), size)
}

#[no_mangle]
unsafe extern "C" fn nu_studio_cover_shape(data: *const u8, length: usize) -> u64 {
    baseline(bytes(data, length)).map_or(0, |(w, h, parts)| u64::from(w) << 32 | u64::from(h) << 8 | u64::from(parts))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
