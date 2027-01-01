use crate::{proof, audio::Facts, device, finger::Print, known::Open, stick::Mark, trail, Result};
use ::stick::{hand::{self, Kind, Seen, Who}, model::Cue};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{ErrorKind, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub const SCHEMA: u32 = 1;
const STATE: &str = "state.json";
const PENDING: &str = "pending.json";
const BACKUP: &str = "backup";
const OPEN: &str = "open";
const WORD: &[u8] = b"NU CRATE";
const PART: &str = ".part";
const LIST: &str = ".list";
const HEAD: &str = "NU CRATE backup ";
const AWAY: &str = "Keep the record on this Mac";
const MOST: u64 = 1 << 30;
const KEPT: usize = 5;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Entry {
    pub id: u32,
    pub audio: String,
    pub recipe: String,
    pub facts: Facts,
    pub cues: Option<Vec<Cue>>,
    pub grid: String,
    pub rating: u8,
    pub color: u8,
    pub print: Print,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrote: Option<Print>,
    pub source: (PathBuf, u64, i64),
    pub sound: Option<Mark>,
    pub anlz: BTreeMap<String, Mark>,
    #[serde(skip_serializing_if = "Open::none")]
    pub open: Open,
    #[serde(skip)]
    pub apart: Option<(u32, u32)>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Shelf {
    pub id: u32,
    pub entries: Vec<String>,
    pub rows: Vec<u32>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Ledger {
    pub schema: u32,
    pub update: String,
    pub written: String,
    pub settings: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<String>,
    pub tracks: BTreeMap<String, Entry>,
    pub lists: BTreeMap<String, Shelf>,
}

pub fn real(record: &Path) -> Result<PathBuf> {
    if !record.is_absolute() || record.starts_with("/Volumes") {
        return Err(AWAY.into());
    }
    direct(record)
}

pub fn direct(path: &Path) -> Result<PathBuf> {
    let mut rest = vec![];
    for up in path.ancestors() {
        match up.canonicalize() {
            Ok(there) => return Ok(rest.iter().rev().fold(there, |at, name| at.join(name))),
            Err(error) if error.kind() == ErrorKind::NotFound => rest.push(up.file_name().ok_or(AWAY)?),
            Err(error) => return Err(error.into()),
        }
    }
    Err(AWAY.into())
}

pub fn apart(record: &Path, key: &str) -> Result<()> {
    for path in [record.to_owned(), record.join(key), record.join(key).join(BACKUP)] {
        let Some(there) = path.ancestors().find_map(|path| path.canonicalize().ok()) else { continue };
        let mount = device::mount(&there)?;
        let inside = there.ancestors().any(|above| crate::stick::folder_key(above) == key);
        let same = mount.parent().is_some_and(|_| !mount.starts_with("/System")) && device::volume(&mount).is_some_and(|(volume, _)| volume.eq_ignore_ascii_case(key));
        if there.starts_with("/Volumes") || inside || same {
            return Err(AWAY.into());
        }
    }
    Ok(())
}

pub fn store(who: Who, path: &Path, data: &[u8], ours: &dyn Fn(&[u8]) -> bool) -> Result<()> {
    hand::store(who, path, data, true, &mut |seen, _| read(seen, ours))?;
    Ok(())
}

fn read(seen: &mut Seen, ours: &dyn Fn(&[u8]) -> bool) -> Result<bool> {
    Ok(seen.text(MOST)?.is_some_and(|data| ours(&data)))
}

fn own(data: &[u8]) -> Option<Ledger> {
    serde_json::from_slice::<Ledger>(data).ok().filter(|found| found.schema != 0)
}

pub fn data(path: &Path) -> Result<Option<Vec<u8>>> {
    let found = hand::read(path)?;
    if found.is_none() && hand::there(path)? {
        beside(path)?;
    }
    Ok(found)
}

fn load(path: &Path) -> Result<Option<Ledger>> {
    let Some(data) = data(path)? else { return Ok(None) };
    match serde_json::from_slice::<Ledger>(&data) {
        Ok(found) if found.schema == SCHEMA => Ok(Some(found)),
        Ok(found) if found.schema > SCHEMA => Err("This USB was updated by a newer NU CRATE".into()),
        _ => {
            beside(path)?;
            Ok(None)
        }
    }
}

pub fn beside(path: &Path) -> Result<()> {
    hand::aside(Who::Damaged, path, "damaged")?;
    Ok(())
}

pub fn open(folder: &Path) -> Result<()> {
    hand::store(Who::Marker, &folder.join(OPEN), WORD, true, &mut |seen, _| seen.is(WORD))?;
    Ok(())
}

pub fn close(folder: &Path, recovered: bool) -> Result<()> {
    let path = folder.join(OPEN);
    let mut possible_legacy = false;
    let answer = hand::gone(Who::Marker, &path, &mut |seen, _| {
        possible_legacy = recovered && seen.look.size == 0 && seen.file.metadata()?.mode() & 0o777 == 0o600;
        seen.is(WORD)
    })?;
    // With umask 077 any empty file can look like an old marker. Clear the
    // recovery trigger but preserve the file and report its new name.
    if possible_legacy && answer == hand::Answer::Kept {
        hand::aside(Who::Marker, &path, "other")?;
    }
    Ok(())
}

impl Ledger {
    pub fn read(folder: &Path) -> Result<Self> {
        Ok(load(&folder.join(STATE))?.unwrap_or_default())
    }
    pub fn proposed(folder: &Path, update: &str) -> Result<Option<Self>> {
        Ok(load(&folder.join(PENDING))?.filter(|found| found.update == update))
    }
    pub fn propose(&self, folder: &Path) -> Result<()> {
        store(Who::Pending, &folder.join(PENDING), &serde_json::to_vec(self)?, &|data| own(data).is_some())
    }
    pub fn commit(folder: &Path, update: &str) -> Result<()> {
        let pending = folder.join(PENDING);
        if load(&pending)?.is_some_and(|found| found.update == update) {
            let new = |data: &[u8]| own(data).is_some_and(|found| found.update == update);
            hand::replace(Who::Record, &pending, &folder.join(STATE), &mut |seen, _| read(seen, &new), &mut |seen, _| read(seen, &|data| own(data).is_some()))?;
            hand::opened(folder)?.sync_all()?;
        }
        trail::forget(folder, Some(update))
    }
    pub fn withdraw(folder: &Path, update: Option<&str>) -> Result<()> {
        let ours = |data: &[u8]| own(data).is_some_and(|found| update.is_none_or(|update| found.update == update));
        hand::gone(Who::Pending, &folder.join(PENDING), &mut |seen, _| read(seen, &ours))?;
        trail::forget(folder, update)
    }
}

pub struct Backup {
    part: PathBuf,
    done: PathBuf,
    list: RefCell<File>,
}

#[cfg(test)]
thread_local! {
    static SAFE: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn flushed(path: &Path) -> Result<()> {
    rustix::fs::fsync(hand::opened(path)?)?;
    #[cfg(test)]
    SAFE.with_borrow_mut(|all| all.push(path.to_owned()));
    Ok(())
}

fn flush_folders(folder: &Path) -> Result<()> {
    for (name, look) in hand::list(folder)? {
        if look.kind == Kind::Folder {
            flush_folders(&folder.join(name))?;
        }
    }
    flushed(folder)
}

fn listed(folder: &Path) -> Option<(Vec<u8>, Vec<(String, String)>)> {
    let data = hand::read(&folder.join(LIST)).ok()??;
    let mut lines = std::str::from_utf8(&data).ok()?.lines();
    let name = folder.file_name()?.to_str()?;
    if lines.next()?.strip_prefix(HEAD)? != name.strip_suffix(PART).unwrap_or(name) {
        return None;
    }
    let files = lines.map(|line| line.split_once(' ').map(|(hash, path)| (path.to_owned(), hash.to_owned()))).collect::<Option<Vec<_>>>()?;
    files.iter().all(|(path, _)| crate::stick::clean(path).is_ok_and(|clean| clean == path)).then_some((data, files))
}

fn clear(folder: &Path) -> Result<()> {
    let Some((list, files)) = listed(folder) else { return Ok(()) };
    let mut folders = BTreeSet::new();
    for (path, hash) in &files {
        hand::gone(Who::OldBackup, &folder.join(path), &mut |seen: &mut Seen, _| -> Result<bool> { Ok(proof::read(seen)? == proof::sum(hash)) })?;
        folders.extend(path.match_indices('/').map(|(at, _)| &path[..at]));
    }
    for path in folders.into_iter().rev() {
        hand::gone_folder(Who::OldBackup, &folder.join(path))?;
    }
    if hand::list(folder)?.len() == 1 {
        hand::gone(Who::OldBackup, &folder.join(LIST), &mut |seen: &mut Seen, _| -> Result<bool> { Ok(seen.is(&list)?) })?;
        hand::gone_folder(Who::OldBackup, folder)?;
    }
    Ok(())
}

impl Backup {
    pub fn start(folder: &Path) -> Result<Self> {
        let root = folder.join(BACKUP);
        hand::home(Who::Backup, folder)?;
        hand::home(Who::Backup, &root)?;
        for (name, look) in hand::list(&root)? {
            if name.to_string_lossy().ends_with(PART) && look.kind == Kind::Folder {
                clear(&root.join(name))?;
            }
        }
        let now = ::stick::files::now().chars().take(19).map(|c| if c.is_ascii_digit() { c } else { '-' }).collect::<String>();
        let (mut name, mut n) = (now.clone(), 0);
        while hand::there(&root.join(&name))? || !hand::folder(&root.join(format!("{name}{PART}")))? {
            n += 1;
            name = format!("{now}-{n}");
        }
        let part = root.join(format!("{name}{PART}"));
        let mut list = hand::create(&part.join(LIST))?;
        list.write_all(format!("{HEAD}{name}\n").as_bytes())?;
        Ok(Self { part, done: root.join(name), list: RefCell::new(list) })
    }
    pub fn add(&self, path: &str, data: &[u8]) -> Result<()> {
        let path = crate::stick::clean(path)?;
        let target = self.part.join(path);
        hand::folders(target.parent().ok_or("Missing folder")?)?;
        let mut file = match hand::create(&target) {
            Err(error) if error.kind() == ErrorKind::AlreadyExists && hand::read(&target)?.as_deref() == Some(data) => return Ok(()),
            file => file?,
        };
        self.list.borrow_mut().write_all(format!("{} {path}\n", blake3::hash(data).to_hex()).as_bytes())?;
        file.write_all(data)?;
        flushed(&target)
    }
    pub fn name(&self) -> String {
        self.done.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    pub fn read(folder: &Path, name: &str, path: &str) -> Result<Option<Vec<u8>>> {
        crate::stick::clean(name)?;
        data(&folder.join(BACKUP).join(name).join(crate::stick::clean(path)?))
    }
    pub fn finish(self) -> Result<PathBuf> {
        flushed(&self.part.join(LIST))?;
        flush_folders(&self.part)?;
        hand::opened(&self.part)?.sync_all()?;
        if !hand::moved(Who::Backup, &self.part, &self.done)? {
            return Err("Another program uses the name of the backup. Update again".into());
        }
        let root = self.done.parent().ok_or("Missing folder")?;
        hand::opened(root)?.sync_all()?;
        let mut all = hand::list(root)?;
        all.retain(|(name, look)| look.kind == Kind::Folder && !name.to_string_lossy().ends_with(PART) && listed(&root.join(name)).is_some());
        all.sort_by_key(|(name, look)| (look.born, name.clone()));
        let extra = all.len().saturating_sub(KEPT);
        for (name, _) in &all[..extra] {
            clear(&root.join(name))?;
        }
        Ok(self.done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_backup_is_on_the_disk_before_it_gets_its_name() {
        let room = tempfile::tempdir_in("target").unwrap();
        let backup = Backup::start(room.path()).unwrap();
        let part = backup.part.clone();
        let files = ["PIONEER/rekordbox/export.pdb", "PIONEER/USBANLZ/P001/00000001/ANLZ0000.DAT", "one"];
        SAFE.with_borrow_mut(Vec::clear);
        for file in files {
            backup.add(file, file.as_bytes()).unwrap();
        }
        let done = backup.finish().unwrap();
        let safe = SAFE.take();
        let at = |path: &str| safe.iter().position(|there| *there == part.join(path)).unwrap_or_else(|| panic!("{path} was not flushed"));
        for file in files {
            assert_eq!(fs::read(done.join(file)).unwrap(), file.as_bytes());
            let (mut inner, mut path) = (at(file), Path::new(file));
            while let Some(up) = path.parent() {
                let outer = if up.as_os_str().is_empty() { safe.iter().position(|there| *there == part).unwrap() } else { at(&up.to_string_lossy()) };
                assert!(inner < outer, "{}", up.display());
                (inner, path) = (outer, up);
            }
        }
        assert!(!part.exists());
    }
}
