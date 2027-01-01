use crate::fault;
use crate::hash;
use crate::trouble::{failed, refused, Res, Trouble, GONE};
use crate::xml::{Playlists, TREE};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

pub const REHEARSED: &str = "The library did not take the changes as rehearsed.";

pub type Stamp = (u64, u64, i128);

pub fn stamp(path: &Path) -> Option<Stamp> {
    let m = fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((m.ino(), m.size(), m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128))
}

pub fn beside(path: &Path, tail: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(tail);
    path.with_file_name(name)
}

pub fn settle(file: &File) -> Res<()> {
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_FULLFSYNC) } != 0 {
        file.sync_all()?;
    }
    Ok(())
}

pub fn settle_folder(path: &Path) {
    if let Ok(folder) = File::open(path) {
        let _ = soft(&folder);
    }
}

pub fn grown(path: &Path, library: &Path, share: &Path) -> Res<()> {
    let base = if share.starts_with(library) { library } else { share };
    match path.parent() {
        Some(folder) if !folder.is_dir() && base.is_dir() => Ok(fs::create_dir_all(folder)?),
        Some(folder) if !folder.is_dir() => refused(GONE),
        _ => Ok(()),
    }
}

pub fn put(path: &Path, data: &[u8]) -> Res<()> {
    lay(path, data)?;
    settle(&File::open(path)?)
}

fn soft(file: &File) -> Res<()> {
    if unsafe { libc::fsync(file.as_raw_fd()) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

fn lay(path: &Path, data: &[u8]) -> Res<()> {
    fault::at("put start")?;
    let draft = beside(path, ".nu");
    if draft.symlink_metadata().is_ok_and(|m| m.is_file()) {
        fs::remove_file(&draft)?;
    }
    let mut file = File::options().create_new(true).write(true).open(&draft)?;
    let done = (|| {
        fault::at("put half")?;
        file.write_all(data)?;
        soft(&file)?;
        if let Ok(old) = fs::metadata(path) {
            let _ = fs::set_permissions(&draft, old.permissions());
        }
        fault::at("put ready")?;
        fs::rename(&draft, path)?;
        fault::at("put done")
    })();
    if done.is_err() {
        let _ = fs::remove_file(&draft);
    }
    done
}

#[derive(Clone, Debug, PartialEq)]
pub struct Staged {
    pub rel: String,
    pub sum: String,
    pub size: u64,
}

pub const OUTSIDE: &str = "The analysis files are outside of the Rekordbox folder.";
const HELD: &str = "The analysis files are write-protected.";

fn writable(path: &Path) -> Res<()> {
    use std::os::macos::fs::MetadataExt as _;
    if fs::symlink_metadata(path).is_ok_and(|m| m.st_flags() & (libc::UF_IMMUTABLE | libc::SF_IMMUTABLE) != 0) {
        return refused(HELD);
    }
    let Some(folder) = path.ancestors().skip(1).find(|folder| folder.is_dir()) else { return Ok(()) };
    let text = std::ffi::CString::new(folder.as_os_str().as_encoded_bytes()).unwrap_or_default();
    if unsafe { libc::access(text.as_ptr(), libc::W_OK) } == 0 {
        return Ok(());
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(libc::EROFS) => refused(crate::trouble::SEALED),
        _ => refused(HELD),
    }
}

pub fn owned(share: &Path, anlz: &str) -> Res<()> {
    if anlz.is_empty() || crate::place::real(Path::new(anlz)).starts_with(crate::place::real(share)) {
        return Ok(());
    }
    refused(OUTSIDE)
}

pub struct Area {
    pub root: PathBuf,
    pub share: PathBuf,
    pub under: Option<PathBuf>,
    pub drafts: PathBuf,
    pub live: bool,
    pub staged: Vec<Staged>,
    pub reads: BTreeMap<PathBuf, Stamp>,
    places: HashMap<String, usize>,
    laid: HashSet<String>,
    lists: Option<Playlists>,
    trail: Option<Vec<Turn>>,
}

enum Turn {
    Laid(String),
    Staged(String, Option<Staged>),
}

impl Area {
    pub fn new(root: &Path, share: &Path, under: Option<&Path>, drafts: &Path) -> Self {
        Area { root: root.into(), share: share.into(), live: under.is_none(), under: under.map(Into::into), drafts: drafts.into(), staged: vec![], reads: BTreeMap::new(), places: HashMap::new(), laid: HashSet::new(), lists: None, trail: None }
    }
    pub fn begin(&mut self) {
        self.trail = Some(vec![]);
    }
    pub fn end(&mut self, keep: bool) {
        for turn in self.trail.take().filter(|_| !keep).into_iter().flatten().rev() {
            match turn {
                Turn::Laid(rel) => {
                    self.laid.remove(&rel);
                }
                Turn::Staged(rel, Some(old)) => {
                    let at = self.places[&rel];
                    self.staged[at] = old;
                }
                Turn::Staged(rel, None) => {
                    self.places.remove(&rel);
                    self.staged.pop();
                }
            }
        }
    }
    pub fn base(&self) -> &Path {
        self.under.as_deref().unwrap_or(&self.share)
    }
    pub fn staged(&self, rel: &str) -> Option<&Staged> {
        self.places.get(rel).map(|n| &self.staged[*n])
    }
    pub fn place(root: &Path, share: &Path, rel: &str) -> Option<PathBuf> {
        if Path::new(rel).components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        Some(match rel.strip_prefix("share/") {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => return None,
            Some(rest) => share.join(rest),
            None => root.join(rel),
        })
    }
    pub fn path(&self, rel: &str) -> Option<PathBuf> {
        Self::place(&self.root, &self.share, rel)
    }
    pub fn check_analysis(&self, planned: &str, actual: &str) -> Res<()> {
        if actual.is_empty() && planned.is_empty() {
            return Ok(());
        }
        let rel = format!("share/{}", actual.trim_start_matches('/'));
        if self.staged(&rel).is_some() || self.laid.contains(&rel) {
            return Ok(());
        }
        let share = self.under.as_ref().unwrap_or(&self.share);
        let Some(path) = Self::place(&self.root, share, &rel) else { return refused(OUTSIDE) };
        if actual.is_empty() || planned.is_empty() || crate::place::real(&path) != crate::place::real(Path::new(planned)) {
            return refused(crate::book::AGAIN);
        }
        owned(share, planned)
    }
    pub fn read(&mut self, rel: &str) -> Res<Option<Vec<u8>>> {
        if let Some(own) = self.staged(rel) {
            return Ok(Some(fs::read(self.drafts.join(&own.sum))?));
        }
        let mut places: Vec<PathBuf> = self.path(rel).into_iter().collect();
        if let (Some(under), Some(rest)) = (&self.under, rel.strip_prefix("share/")) {
            places.extend(Self::place(&self.root, under, &format!("share/{rest}")));
        }
        for path in places {
            if let Some(now) = stamp(&path) {
                let data = fs::read(&path)?;
                self.reads.entry(path).or_insert(now);
                return Ok(Some(data));
            }
        }
        Ok(None)
    }
    pub fn stage(&mut self, rel: &str, data: Vec<u8>) -> Res<()> {
        let share = self.under.as_ref().unwrap_or(&self.share);
        let Some(path) = Self::place(&self.root, share, rel) else { return refused(OUTSIDE) };
        if rel != TREE && (!rel.starts_with("share/") || !crate::place::real(&path).starts_with(crate::place::real(share))) || path.is_symlink() {
            return refused(OUTSIDE);
        }
        if rel != TREE && !self.live {
            writable(&path)?;
        }
        let own = Staged { rel: rel.into(), sum: hash::hex(&hash::sha256(&data)), size: data.len() as u64 };
        let draft = self.drafts.join(&own.sum);
        if !draft.is_file() {
            if self.live {
                return failed(REHEARSED);
            }
            fault::at("draft")?;
            fs::create_dir_all(&self.drafts)?;
            fs::write(&draft, &data)?;
        }
        if let Some(trail) = self.trail.as_mut() {
            trail.push(Turn::Staged(rel.into(), self.places.get(rel).map(|n| self.staged[*n].clone())));
        }
        match self.places.get(rel) {
            Some(n) => self.staged[*n] = own,
            None => {
                self.places.insert(rel.into(), self.staged.len());
                self.staged.push(own);
            }
        }
        Ok(())
    }
    pub fn lay(&mut self, rel: &str, data: Vec<u8>) -> Res<bool> {
        if self.read(rel)?.is_some_and(|old| old == data) {
            if self.laid.insert(rel.into()) {
                self.trail.iter_mut().for_each(|trail| trail.push(Turn::Laid(rel.into())));
            }
            return Ok(false);
        }
        self.stage(rel, data).map(|_| true)
    }
    pub fn tree(&mut self) -> Res<String> {
        match self.read(TREE)? {
            Some(data) => String::from_utf8(data).map_err(|_| Trouble::Refused("The playlist file of Rekordbox cannot be read. Nothing was written.".into())),
            None => refused("The playlist file of Rekordbox is missing. Open Rekordbox once, quit it and try again."),
        }
    }
    pub fn has_tree(&mut self) -> Res<bool> {
        Ok(self.read(TREE)?.is_some())
    }
    pub fn lists(&mut self) -> Res<&mut Playlists> {
        if self.lists.is_none() {
            let text = self.tree()?;
            self.lists = Some(Playlists::read(&text)?);
        }
        Ok(self.lists.as_mut().unwrap())
    }
    pub fn save_lists(&mut self) -> Res<()> {
        if let Some(lists) = self.lists.as_mut().filter(|l| l.changed) {
            lists.changed = false;
            let text = lists.root.pretty();
            self.stage(TREE, text.into_bytes())?;
        }
        Ok(())
    }
    pub fn retext(&mut self, text: String) -> Res<()> {
        self.lists = None;
        self.stage(TREE, text.into_bytes())
    }
    pub fn flush(&self) -> Res<()> {
        let mut last = None;
        for own in &self.staged {
            let data = fs::read(self.drafts.join(&own.sum))?;
            if hash::hex(&hash::sha256(&data)) != own.sum {
                return failed(REHEARSED);
            }
            let path = self.path(&own.rel).unwrap_or_default();
            grown(&path, &self.root, &self.share)?;
            lay(&path, &data)?;
            last = Some(path);
        }
        let mut folders: Vec<_> = self.staged.iter().filter_map(|own| self.path(&own.rel)?.parent().map(Path::to_path_buf)).collect();
        folders.sort();
        folders.dedup();
        folders.iter().for_each(|f| settle_folder(f));
        match last {
            Some(path) => settle(&File::open(path)?),
            None => Ok(()),
        }
    }
    pub fn landed(&self) -> Res<()> {
        for own in &self.staged {
            if hash::sha256_file(&self.path(&own.rel).unwrap_or_default())? != own.sum {
                return failed("A file was not written as planned.");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn analysis_paths_must_stay_relative_after_stripping_the_prefix() {
    let root = Path::new("/example");
    let share = root.join("share");
    assert_eq!(Area::place(root, &share, "share/a"), Some(share.join("a")));
    assert!(Area::place(root, &share, "share//a").is_none());
}
