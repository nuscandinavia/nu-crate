use super::files::{came, seen, Mark, HIDDEN};
use super::rules::Rules;
use crate::added::files::{ending, key, SONGS};
use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

const PARTS: [&str; 14] = ["crdownload", "download", "part", "partial", "opdownload", "tmp", "temp", "aria2", "!ut", "bc!", "filepart", "dtapart", "inprogress", "incomplete"];
const PACKED: [&str; 14] = ["app", "photoslibrary", "musiclibrary", "tvlibrary", "pkg", "bundle", "logicx", "band", "als", "sparsebundle", "download", "xcodeproj", "theater", "imovielibrary"];
const SKIPPED: [&str; 2] = ["node_modules", "__macosx"];
const DEPTH: usize = 6;
const MOST: usize = 60_000;
pub const HOLD: f64 = 600.0;

pub struct Fresh {
    pub path: PathBuf,
    pub group: String,
    pub mark: Mark,
    pub zip: bool,
    pub size: u64,
    pub changed: f64,
}

#[derive(Default)]
pub struct Look {
    pub fresh: Vec<Fresh>,
    pub pending: usize,
    pub parts: Vec<Mark>,
    pub cloud: Vec<PathBuf>,
    pub away: Vec<String>,
    pub shut: Vec<String>,
}

pub fn hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
}

pub fn part(path: &Path) -> bool {
    PARTS.contains(&ending(path).as_str())
}

pub fn whole(path: &Path, size: u64) -> bool {
    let Ok(file) = std::fs::File::open(path) else { return true };
    let mut head = [0u8; 12];
    if file.read_exact_at(&mut head, 0).is_err() {
        return false;
    }
    let told = match (&head[..4], &head[8..]) {
        (b"FORM", b"AIFF" | b"AIFC") => u32::from_be_bytes([head[4], head[5], head[6], head[7]]),
        (b"RIFF", b"WAVE") => u32::from_le_bytes([head[4], head[5], head[6], head[7]]),
        (b"PK\x03\x04", _) => return zip::ZipArchive::new(std::io::BufReader::new(file)).is_ok(),
        _ => return true,
    };
    told > 0 && (told == u32::MAX || u64::from(told) <= size + 8)
}

struct Walk<'a> {
    look: Look,
    known: &'a dyn Fn(&Path, Mark) -> bool,
    expected: &'a HashSet<Mark>,
    calm: &'a mut HashMap<Mark, (u64, f64, Instant)>,
    skip: &'a [String],
    quiet: f64,
    now: f64,
    since: f64,
    count: usize,
}

impl Walk<'_> {
    fn folder(&mut self, folder: &Path, group: &str, depth: usize) {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                if depth == 0 {
                    let name = folder.to_string_lossy().into_owned();
                    match super::files::away(folder) {
                        Some(name) => self.look.away.push(name),
                        None if error.kind() == ErrorKind::PermissionDenied => self.look.shut.push(name),
                        None => self.look.away.push(crate::added::files::stem(folder)),
                    }
                }
                return;
            }
        };
        let mut all: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        all.sort();
        let halves: HashSet<PathBuf> = all.iter().filter(|p| part(p)).map(|p| p.with_extension("")).collect();
        for path in all {
            self.count += 1;
            if self.count > MOST {
                return;
            }
            let Ok(kind) = std::fs::symlink_metadata(&path).map(|i| i.file_type()) else { continue };
            let end = ending(&path);
            if kind.is_dir() {
                if end == "download" {
                    self.look.pending += 1;
                    continue;
                }
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let ours = self.skip.contains(&key(&path.to_string_lossy()));
                if depth < DEPTH && !hidden(&path) && !ours && !PACKED.contains(&end.as_str()) && !SKIPPED.contains(&name.to_lowercase().as_str()) {
                    let inner = if group.is_empty() { path.to_string_lossy().into_owned() } else { group.to_owned() };
                    self.folder(&path, &inner, depth + 1);
                }
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            self.file(path, &end, group, &halves);
        }
    }

    fn file(&mut self, path: PathBuf, end: &str, group: &str, halves: &HashSet<PathBuf>) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if let Some(real) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".icloud")) {
            let real = path.with_file_name(real);
            if SONGS.contains(&ending(&real).as_str()) && seen(&path).is_ok_and(|s| came(&path, &s) >= self.since) {
                self.look.cloud.push(real);
            }
            return;
        }
        if name.starts_with(HIDDEN) || name.starts_with('.') && !part(&path) {
            return;
        }
        let half = part(&path);
        let zip = end == "zip";
        if !half && !zip && !SONGS.contains(&end) {
            return;
        }
        let Ok(now) = seen(&path) else { return };
        if half {
            if self.now - now.changed < HOLD {
                self.look.pending += 1;
            }
            self.look.parts.push(now.mark);
            return;
        }
        if (self.known)(&path, now.mark) || !self.expected.contains(&now.mark) && came(&path, &now) < self.since {
            return;
        }
        if now.cloud {
            self.look.cloud.push(path);
            return;
        }
        let held = self.calm.entry(now.mark).or_insert((now.size, now.changed, Instant::now()));
        if (held.0, held.1) != (now.size, now.changed) {
            *held = (now.size, now.changed, Instant::now());
        }
        let still = held.2.elapsed().as_secs_f64() >= self.quiet || self.now - now.changed.max(now.touched) > 5.0 + self.quiet;
        let old = self.now - now.changed > HOLD;
        if now.size == 0 || halves.contains(&path) || !still || !old && !whole(&path, now.size) {
            if old && now.size == 0 {
                self.look.parts.push(now.mark);
            } else {
                self.look.pending += 1;
            }
            return;
        }
        self.look.fresh.push(Fresh { path, group: group.to_owned(), mark: now.mark, zip, size: now.size, changed: now.changed });
    }
}

pub struct Asked<'a> {
    pub rules: &'a Rules,
    pub known: &'a dyn Fn(&Path, Mark) -> bool,
    pub expected: &'a HashSet<Mark>,
    pub skip: &'a [String],
    pub quiet: f64,
    pub now: f64,
}

pub fn look(asked: &Asked, calm: &mut HashMap<Mark, (u64, f64, Instant)>) -> Look {
    let mut walk = Walk { look: Look::default(), known: asked.known, expected: asked.expected, calm, skip: asked.skip, quiet: asked.quiet, now: asked.now, since: 0.0, count: 0 };
    for folder in &asked.rules.folders {
        walk.since = folder.since;
        walk.count = 0;
        walk.folder(Path::new(&folder.path), "", 0);
    }
    let mut once = HashSet::new();
    walk.look.fresh.retain(|f| once.insert(f.mark));
    walk.look
}
