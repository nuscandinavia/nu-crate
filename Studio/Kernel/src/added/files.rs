use crate::smart::split;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::raw::{c_char, c_int, c_long};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const SONGS: [&str; 10] = ["aif", "aiff", "aifc", "wav", "wave", "mp3", "flac", "m4a", "aac", "alac"];
const LISTS: [&str; 3] = ["m3u", "m3u8", "pls"];
const BESIDE: [&str; 21] = ["jpg", "jpeg", "png", "gif", "webp", "tif", "tiff", "bmp", "txt", "pdf", "nfo", "log", "cue", "m3u", "m3u8", "pls", "html", "url", "webloc", "sfv", "md5"];
const DEPTH: usize = 32;

#[derive(Debug, PartialEq)]
pub struct Refused {
    pub name: String,
    pub why: &'static str,
}

#[derive(Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub list: bool,
    pub items: Vec<usize>,
}

#[derive(Default)]
pub struct Found {
    pub paths: Vec<PathBuf>,
    pub groups: Vec<Group>,
    pub refused: Vec<Refused>,
    seen: Paths,
}

pub const KIND: &str = "kind";
pub const MISSING: &str = "missing";

pub fn ending(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

pub fn stem(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().trim().to_owned()
}

pub fn key(path: &str) -> String {
    split(path).to_lowercase()
}

#[derive(Default)]
pub(super) struct Paths(HashMap<String, Vec<usize>>);

impl Paths {
    pub fn put(&mut self, path: &str, at: usize) {
        self.0.entry(key(path)).or_default().push(at);
    }

    pub fn get<'a>(&self, path: &str, name: impl Fn(usize) -> &'a str) -> Option<usize> {
        let near = self.0.get(&key(path))?;
        near.iter().copied().find(|&i| name(i) == path).or_else(|| {
            let file = std::fs::metadata(path).ok()?;
            near.iter().copied().find(|&i| std::fs::metadata(name(i)).is_ok_and(|other| (file.dev(), file.ino()) == (other.dev(), other.ino())))
        })
    }
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.as_bytes().first() == Some(&b'.'))
}

fn natural(text: &str) -> Vec<(String, u64)> {
    let mut parts = vec![(String::new(), 0u64)];
    let mut digits = false;
    for c in crate::smart::fold(text).chars() {
        let at = parts.len() - 1;
        match c.to_digit(10) {
            Some(n) => {
                digits = true;
                parts[at].1 = parts[at].1.saturating_mul(10).saturating_add(u64::from(n));
            }
            None => {
                if std::mem::take(&mut digits) {
                    parts.push((String::new(), 0));
                }
                let at = parts.len() - 1;
                parts[at].0.push(c);
            }
        }
    }
    parts
}

impl Found {
    fn song(&mut self, path: &Path) -> usize {
        let name = path.to_string_lossy();
        if let Some(at) = self.seen.get(&name, |i| self.paths[i].to_str().unwrap_or_default()) {
            return at;
        }
        let at = self.paths.len();
        self.seen.put(&name, at);
        self.paths.push(path.to_owned());
        at
    }

    fn walk(&mut self, folder: &Path, depth: usize, items: &mut Vec<usize>) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            self.refused.push(Refused { name: name(folder), why: MISSING });
            return;
        };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| !hidden(p)).collect();
        entries.sort_by_cached_key(|p| natural(&name(p)));
        for path in entries {
            let Ok(info) = std::fs::symlink_metadata(&path) else { continue };
            if info.is_dir() {
                if depth < DEPTH {
                    self.walk(&path, depth + 1, items);
                }
            } else if path.is_file() {
                let end = ending(&path);
                if SONGS.contains(&end.as_str()) {
                    items.push(self.song(&path));
                } else if !BESIDE.contains(&end.as_str()) {
                    self.refused.push(Refused { name: name(&path), why: KIND });
                }
            }
        }
    }

    fn list(&mut self, path: &Path) {
        let Ok(bytes) = std::fs::read(path) else {
            self.refused.push(Refused { name: name(path), why: MISSING });
            return;
        };
        let text = String::from_utf8(bytes).unwrap_or_else(|e| e.into_bytes().iter().map(|&b| char::from(b)).collect());
        let pls = ending(path) == "pls";
        let folder = path.parent().unwrap_or(Path::new("/"));
        let mut items = Vec::new();
        for line in text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty()) {
            let line = if pls {
                match line.split_once('=') {
                    Some((left, right)) if left.trim().to_ascii_lowercase().starts_with("file") => right.trim(),
                    _ => continue,
                }
            } else if line.starts_with('#') {
                continue;
            } else {
                line
            };
            let song = match line.strip_prefix("file://") {
                Some(rest) => PathBuf::from(std::ffi::OsString::from_vec(plain(rest.trim_start_matches("localhost")))),
                None => folder.join(OsStr::new(line)),
            };
            if !song.is_file() {
                self.refused.push(Refused { name: name(&song), why: MISSING });
            } else if SONGS.contains(&ending(&song).as_str()) {
                items.push(self.song(&song));
            } else {
                self.refused.push(Refused { name: name(&song), why: KIND });
            }
        }
        if !items.is_empty() {
            self.groups.push(Group { name: stem(path), list: true, items });
        }
    }
}

fn plain(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let (mut out, mut at) = (Vec::with_capacity(bytes.len()), 0);
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| bytes.get(at + 1..at + 3)).flatten()
            .and_then(|pair| std::str::from_utf8(pair).ok()).and_then(|pair| u8::from_str_radix(pair, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    out
}

pub fn find(files: &[String]) -> Found {
    let mut found = Found::default();
    let mut once = Paths::default();
    for (at, file) in files.iter().enumerate() {
        let path = Path::new(file);
        if once.get(file, |i| &files[i]).is_some() {
            continue;
        }
        once.put(file, at);
        let end = ending(path);
        if path.is_dir() {
            let mut items = Vec::new();
            found.walk(path, 0, &mut items);
            if !items.is_empty() {
                found.groups.push(Group { name: name(path), list: false, items });
            }
        } else if !path.is_file() {
            found.refused.push(Refused { name: name(path), why: MISSING });
        } else if LISTS.contains(&end.as_str()) {
            found.list(path);
        } else if SONGS.contains(&end.as_str()) {
            found.song(path);
        } else {
            found.refused.push(Refused { name: name(path), why: KIND });
        }
    }
    found
}

#[repr(C)]
struct Clock {
    sec: c_int,
    min: c_int,
    hour: c_int,
    day: c_int,
    month: c_int,
    year: c_int,
    week: c_int,
    of_year: c_int,
    summer: c_int,
    offset: c_long,
    zone: *mut c_char,
}

extern "C" {
    fn localtime_r(time: *const i64, out: *mut Clock) -> *mut Clock;
    fn arc4random_buf(out: *mut u8, count: usize);
}

pub fn day(seconds: i64) -> String {
    let mut clock = Clock { sec: 0, min: 0, hour: 0, day: 1, month: 0, year: 70, week: 0, of_year: 0, summer: 0, offset: 0, zone: std::ptr::null_mut() };
    unsafe { localtime_r(&seconds, &mut clock) };
    format!("{:04}-{:02}-{:02}", clock.year + 1900, clock.month + 1, clock.day)
}

pub fn chance<const N: usize>() -> [u8; N] {
    let mut out = [0; N];
    unsafe { arc4random_buf(out.as_mut_ptr(), N) };
    out
}

pub fn number(taken: impl Fn(&str) -> bool) -> String {
    loop {
        let id = u32::from_ne_bytes(chance()) & 0x0fff_ffff;
        let text = id.to_string();
        if id >= 100_000 && !taken(&text) {
            return text;
        }
    }
}

pub fn unique() -> String {
    let mut b: [u8; 16] = chance();
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}
