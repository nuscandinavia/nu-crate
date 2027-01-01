use super::sound::Facts;
use crate::watch::{fewest, plain};
use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const KINDS: [&str; 9] = ["aiff", "aif", "aifc", "mp3", "wav", "m4a", "aac", "mp4", "flac"];
const PACKED: [&str; 7] = ["app", "photoslibrary", "musiclibrary", "tvlibrary", "pkg", "bundle", "logicx"];
const MOST: usize = 500_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub at: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Look {
    Here(Stamp),
    Away(String),
    Gone,
    Shut,
}

pub fn local(path: &str) -> bool {
    path.starts_with('/') && !path.starts_with("/v4/catalog/")
}

fn volume(path: &str) -> Option<&str> {
    path.strip_prefix("/Volumes/")?.split('/').next().filter(|n| !n.is_empty())
}

fn mounted(name: &str) -> bool {
    let device = |p: &Path| std::fs::metadata(p).ok().map(|i| i.dev());
    let there = device(&Path::new("/Volumes").join(name));
    let started = std::fs::symlink_metadata(Path::new("/Volumes").join(name)).is_ok_and(|i| i.file_type().is_symlink());
    there.is_some() && (started || there != device(Path::new("/Volumes")))
}

pub fn look(path: &str) -> Look {
    match std::fs::metadata(path) {
        Ok(info) if info.is_file() && info.size() > 0 => Look::Here(Stamp { size: info.size(), at: info.mtime() * 1_000_000_000 + info.mtime_nsec() }),
        Ok(info) if info.is_file() => Look::Shut,
        Ok(_) => Look::Gone,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            match volume(path).filter(|name| !mounted(name)) {
                Some(name) => Look::Away(name.to_owned()),
                None => Look::Gone,
            }
        }
        Err(_) => Look::Shut,
    }
}

pub fn mark(path: &str, stamp: Stamp) -> u64 {
    let mut all = 0xcbf2_9ce4_8422_2325u64;
    let numbers = [stamp.size.to_le_bytes(), stamp.at.to_le_bytes()].concat();
    for byte in path.as_bytes().iter().chain(&numbers) {
        all = (all ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    }
    all
}

pub fn homes<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<PathBuf> {
    let parents: BTreeSet<&Path> = paths.filter_map(|p| Path::new(p).parent()).collect();
    let mut near = BTreeMap::new();
    let found: BTreeSet<String> = parents
        .into_iter()
        .filter_map(|parent| {
            let least = if parent.starts_with("/Volumes") { 3 } else { 4 };
            let held = parent.ancestors().take_while(|p| p.components().count() >= least)
                .find(|p| *near.entry(p.to_path_buf()).or_insert_with(|| p.is_dir()))?;
            let above = held.parent().filter(|p| held == parent && p.components().count() >= least && !p.ends_with("Library"));
            above.unwrap_or(held).to_str().map(str::to_owned)
        })
        .collect();
    fewest(found).into_iter().map(PathBuf::from).filter(|p| p.components().count() >= 3).collect()
}

pub struct File {
    pub path: String,
    pub name: String,
    pub stem: String,
    pub words: String,
    pub stamp: Stamp,
}

pub fn stem(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |n| n.0)
}

pub fn words(text: &str) -> Vec<String> {
    let text = plain(text);
    let mut all: Vec<String> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect();
    if all.len() > 2 && all[0].len() <= 3 && all[0].chars().all(|c| c.is_ascii_digit()) {
        all.remove(0);
    }
    if all.len() > 2 && all.last().is_some_and(|w| w == "copy" || w.len() == 1 && w.chars().all(|c| c.is_ascii_digit())) {
        all.pop();
    }
    all
}

pub fn walk(homes: &[PathBuf], used: &BTreeSet<String>, on: impl Fn(usize) -> bool) -> Option<Vec<File>> {
    let mut open: Vec<PathBuf> = homes.to_vec();
    let mut seen = BTreeSet::new();
    let mut all = Vec::new();
    while let Some(folder) = open.pop() {
        if !on(all.len()) {
            return None;
        }
        if !std::fs::metadata(&folder).is_ok_and(|i| seen.insert((i.dev(), i.ino()))) {
            continue;
        }
        let Ok(items) = std::fs::read_dir(&folder) else { continue };
        for item in items.flatten() {
            let Ok(name) = item.file_name().into_string() else { continue };
            let Ok(kind) = item.file_type() else { continue };
            let ending = name.rsplit_once('.').map(|n| n.1.to_ascii_lowercase()).unwrap_or_default();
            if name.starts_with('.') {
                continue;
            }
            if kind.is_dir() {
                if !PACKED.contains(&&*ending) {
                    open.push(item.path());
                }
                continue;
            }
            if !kind.is_file() || !KINDS.contains(&&*ending) {
                continue;
            }
            let Some(path) = item.path().to_str().map(str::to_owned) else { continue };
            let Look::Here(stamp) = look(&path) else { continue };
            if used.contains(&plain(&path)) || all.len() >= MOST {
                continue;
            }
            let name = plain(&name);
            all.push(File { path, stem: stem(&name).to_owned(), words: words(stem(&name)).join(" "), name, stamp });
        }
    }
    all.sort_by(|a, b| a.path.cmp(&b.path));
    Some(all)
}

pub fn kind(path: &str) -> u32 {
    match path.rsplit_once('.').map(|n| n.1.to_ascii_lowercase()).as_deref() {
        Some("aif" | "aiff" | "aifc") => 12,
        Some("wav") => 11,
        Some("mp3") => 1,
        Some("m4a" | "aac" | "mp4") => 4,
        Some("flac") => 5,
        _ => 0,
    }
}

pub fn lossless(kind: u32) -> bool {
    matches!(kind, 5 | 11 | 12)
}

pub fn steady(before: u32, now: &Facts) -> bool {
    before == now.kind || lossless(before) && lossless(now.kind)
}
