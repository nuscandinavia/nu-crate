use crate::{carry::{self, Open, Target}, device, grip, proof::{self, Seal}, Result};
use ::stick::hand::{self, Place, Shift, Who};
use rustix::{
    fs::{self as at, AtFlags, FileType, FlockOperation, Mode, OFlags},
    io::Errno,
};
use std::{
    collections::BTreeSet,
    ffi::CStr,
    fs::File,
    io::{self, Read, Seek, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub const HOLD: u64 = 64 * 1024 * 1024;
pub const WHOLE: u64 = 1024 * 1024 * 1024;
const NOFOLLOW_ANY: OFlags = OFlags::from_bits_retain(0x2000_0000);
const BLOCK: usize = carry::BLOCK;
const WAIT: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(5) };

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Mark {
    pub size: u64,
    pub time: i64,
}

pub const SECOND: i64 = 1_000_000_000;
pub const GRAIN: i64 = 2 * SECOND;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub time: i64,
}

impl Stamp {
    pub fn mark(self) -> Mark {
        Mark { size: self.size, time: even(self.time.div_euclid(SECOND)) }
    }

    pub fn late(self, start: i64) -> bool {
        self.time.saturating_add(GRAIN) > start
    }
}

pub struct Stick {
    pub root: PathBuf,
    pub key: String,
    pub name: String,
    pub paired: bool,
    pub mounted: bool,
    pub start: i64,
    identity: Option<String>,
    dir: File,
    pub pairs: bool,
    still: bool,
    pub quick: bool,
}

pub fn seal(folder: &File, whole: bool) -> Result<()> {
    let start = Instant::now();
    let wanted = if whole { FlockOperation::NonBlockingLockExclusive } else { FlockOperation::NonBlockingLockShared };
    loop {
        match at::flock(folder, wanted) {
            Ok(()) => return Ok(()),
            Err(Errno::WOULDBLOCK | Errno::INTR) if start.elapsed() < WAIT => {
                crate::progress::check()?;
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(Errno::WOULDBLOCK | Errno::INTR) => {
                return Err(crate::update::Asked("busy", "NU CRATE is already writing to this USB. Wait until it is done, then try again".into()).into());
            }
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(test)]
thread_local! {
    pub static FUSE: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
    static ERROR: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
    static SLOW: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

#[cfg(test)]
static HUB: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub struct Trial {
    fuse: Option<u64>,
    error: Option<i32>,
    slow: u64,
    hub: u64,
    plain: bool,
}

#[cfg(test)]
impl Trial {
    pub fn set(trial: Option<&Self>) {
        let Some(trial) = trial else { return };
        if trial.fuse.is_some() {
            FUSE.set(trial.fuse);
        }
        ERROR.set(trial.error);
        SLOW.set((trial.slow, trial.hub));
        hand::plain(trial.plain);
    }

    fn pace(bytes: usize) {
        let (slow, hub) = SLOW.get();
        let time = |per: u64| std::time::Duration::from_micros(per * bytes as u64 / BLOCK as u64);
        if hub > 0 {
            let _turn = HUB.lock().unwrap_or_else(|held| held.into_inner());
            std::thread::sleep(time(hub));
        }
        if slow > hub {
            std::thread::sleep(time(slow - hub));
        }
    }
}

#[cfg(test)]
fn fuse(path: &Path) -> io::Result<()> {
    if path.is_absolute() && ERROR.get().is_some() {
        return Ok(());
    }
    if let Some(left) = FUSE.get() {
        if left == 0 {
            if let Some(error) = ERROR.take() {
                assert!(error > 0, "trial");
                FUSE.set(None);
                return Err(io::Error::from_raw_os_error(error));
            }
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        FUSE.set(Some(left - 1));
    }
    Ok(())
}

pub fn folder_key(path: &Path) -> String {
    format!("folder-{}", blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex()[..16].to_ascii_uppercase())
}

pub fn pairs(folder: &File) -> Result<bool> {
    let info = at::fstatfs(folder)?;
    Ok(matches!(unsafe { CStr::from_ptr(info.f_fstypename.as_ptr()) }.to_bytes(), b"msdos" | b"exfat"))
}

pub fn clean(path: &str) -> Result<&str> {
    let path = path.trim_start_matches('/');
    if path.is_empty() || path.split('/').any(|part| part.is_empty() || part == "." || part == ".." || part.contains('\0')) {
        return Err("Unsupported path on the USB".into());
    }
    Ok(path)
}

fn even(time: i64) -> i64 {
    time & !1
}

fn absent<T>(found: rustix::io::Result<T>) -> io::Result<Option<T>> {
    match found {
        Ok(value) => Ok(Some(value)),
        Err(Errno::NOENT | Errno::NOTDIR) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn held(file: &File) -> io::Result<Stamp> {
    let meta = file.metadata()?;
    Ok(Stamp { size: meta.len(), time: meta.mtime() * SECOND + meta.mtime_nsec() })
}

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_nanos() as i64)
}

pub fn birth(start: i64) -> i64 {
    start.div_euclid(GRAIN) * GRAIN - GRAIN
}

pub enum Step {
    Next,
    Taken,
    Done(Seal),
}

struct Coming<'a> {
    stick: &'a Stick,
    update: &'a str,
    paths: &'a [&'a str],
    wrote: &'a mut dyn FnMut(usize, u64) -> Result<()>,
    trail: &'a mut dyn FnMut(usize, Step) -> Result<()>,
    there: Vec<(String, Stamp)>,
}

impl Target for Coming<'_> {
    fn begin(&mut self, at: usize) -> Result<File> {
        crate::progress::check()?;
        if let Some((folder, _)) = self.paths[at].rsplit_once('/') {
            self.stick.folder(folder)?;
        }
        (self.trail)(at, Step::Next)?;
        let file = self.stick.fresh(self.paths[at], self.update);
        if file.is_err() {
            (self.trail)(at, Step::Taken)?;
        }
        file
    }

    fn block(&mut self, at: usize, file: &mut File, data: &[u8]) -> Result<()> {
        self.stick.block(file, data)?;
        crate::progress::check()?;
        (self.wrote)(at, data.len() as u64)
    }

    fn last(&mut self, file: &File) {
        carry::dated(file, birth(self.stick.start));
    }

    fn done(&mut self, at: usize, file: &File, hash: &str) -> Result<()> {
        if let Some(place) = self.stick.at(self.paths[at])? {
            hand::clear_pair(&place)?;
        }
        let stamp = held(file)?;
        self.there.push((hash.to_owned(), stamp));
        (self.trail)(at, Step::Done(Seal { mark: Some(stamp.mark()), sum: proof::sum(hash) }))
    }

    fn broke(&mut self, at: usize, file: &File) {
        if self.stick.step().is_ok() {
            self.last(file);
            if let Ok(stamp) = held(file) {
                let _ = (self.trail)(at, Step::Done(Seal { mark: Some(stamp.mark()), sum: 0 }));
            }
        }
    }
}

impl Stick {
    pub fn open(path: &Path, expected: Option<&str>, permit: bool) -> Result<Self> {
        Self::admit(path, false, &|| device::Device::update(path, expected, permit))
    }

    pub fn still(path: &Path, expected: Option<&str>) -> Result<Self> {
        Self::admit(path, true, &|| device::Device::still(path, expected))
    }

    fn admit(path: &Path, still: bool, device: &dyn Fn() -> Result<device::Device>) -> Result<Self> {
        #[cfg(test)]
        hand::pace(Some(fuse));
        if path.starts_with("/Volumes") {
            let found = device()?;
            return Ok(Self {
                root: path.to_owned(),
                paired: device::paired(&found.volume, &found.name),
                mounted: true,
                start: now(),
                key: found.volume.to_ascii_uppercase(),
                name: found.name,
                identity: Some(found.identity),
                pairs: pairs(&found.root)?,
                dir: found.root,
                still,
                quick: false,
            });
        }
        if !path.is_absolute() || path.canonicalize()? != path || path.parent().is_none() {
            return Err("Choose a folder without links".into());
        }
        let dir = File::from(at::open(path, device::dir_flags(), Mode::empty())?);
        let info = at::fstatfs(&dir)?;
        let format = unsafe { CStr::from_ptr(info.f_fstypename.as_ptr()) }.to_string_lossy().into_owned();
        let disk = match format.as_str() {
            "msdos" | "exfat" => false,
            "apfs" | "hfs" => true,
            _ => return Err("This USB is not FAT32 or exFAT. Format it first".into()),
        };
        let top = path.parent().map(std::fs::metadata).transpose()?.is_none_or(|up| up.dev() != dir.metadata().map_or(0, |m| m.dev()));
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let volume = if top { device::volume(path) } else { None };
        if top && !disk && volume.is_none() {
            return Err("This USB could not be identified. Plug it in again".into());
        }
        let paired = volume.as_ref().is_some_and(|(uuid, name)| device::paired(uuid, name));
        let (key, name) = volume.unwrap_or_else(|| (folder_key(path), name));
        Ok(Self {
            root: path.to_owned(),
            paired,
            mounted: top,
            start: now(),
            key: if key.starts_with("folder-") { key } else { key.to_ascii_uppercase() },
            name,
            identity: None,
            dir,
            pairs: !disk,
            still,
            quick: false,
        })
    }

    pub fn seal(&self, whole: bool) -> Result<()> {
        if whole {
            at::flock(&self.dir, FlockOperation::Unlock)?;
        }
        seal(&self.dir, whole)?;
        self.recheck()
    }

    pub fn recheck(&self) -> Result<()> {
        if let Some(identity) = &self.identity {
            if self.still { device::Device::still(&self.root, Some(identity)) } else { device::Device::update(&self.root, Some(identity), true) }?;
        }
        let now = File::from(at::open(&self.root, device::dir_flags(), Mode::empty())?).metadata()?;
        let held = self.dir.metadata()?;
        if (now.dev(), now.ino()) != (held.dev(), held.ino()) {
            return Err("The USB changed. Plug it in again".into());
        }
        Ok(())
    }

    fn step(&self) -> io::Result<()> {
        #[cfg(test)]
        fuse(Path::new(""))?;
        Ok(())
    }

    pub fn room(&self) -> Result<(u64, u64)> {
        let stats = at::fstatvfs(&self.dir)?;
        if stats.f_flag.contains(at::StatVfsMountFlags::RDONLY) || stats.f_frsize == 0 {
            return Err("This USB is read only".into());
        }
        Ok((stats.f_bavail.saturating_mul(stats.f_frsize), stats.f_frsize))
    }

    fn file(&self, path: &str, flags: OFlags) -> io::Result<Option<File>> {
        let path = clean(path).map_err(|error| io::Error::other(error.to_string()))?;
        let flags = flags | NOFOLLOW_ANY | OFlags::CLOEXEC;
        Ok(absent(at::openat(&self.dir, path, flags, Mode::RUSR | Mode::WUSR))?.map(File::from))
    }

    pub fn stamp(&self, path: &str) -> Result<Option<Stamp>> {
        let Some(found) = absent(at::statat(&self.dir, clean(path)?, AtFlags::SYMLINK_NOFOLLOW))? else { return Ok(None) };
        let time = found.st_mtime as i64 * SECOND + found.st_mtime_nsec as i64;
        Ok((FileType::from_raw_mode(found.st_mode) == FileType::RegularFile).then_some(Stamp { size: found.st_size as u64, time }))
    }

    pub fn mark(&self, path: &str) -> Result<Option<Mark>> {
        Ok(self.stamp(path)?.map(Stamp::mark))
    }

    pub fn same(&self, path: &str, was: Option<Stamp>, hash: &str) -> Result<bool> {
        let Some(now) = self.stamp(path)? else { return Ok(false) };
        Ok(was == Some(now) && !now.late(self.start) || self.hash(path)?.as_deref() == Some(hash))
    }

    pub fn sealed(&self, path: &str, seal: Seal, start: i64) -> Result<bool> {
        let Some(now) = self.stamp(path)? else { return Ok(false) };
        if seal.dated(now.size, now.time, start) {
            return Ok(true);
        }
        Ok(seal.sum != 0 && self.hash(path)?.is_some_and(|hash| proof::sum(&hash) == seal.sum))
    }

    pub fn holds(&self, path: &str) -> Result<bool> {
        Ok(absent(at::statat(&self.dir, clean(path)?, AtFlags::SYMLINK_NOFOLLOW))?.is_some())
    }

    pub fn open_file(&self, path: &str) -> Result<Option<File>> {
        let Some(file) = self.file(path, OFlags::RDONLY | OFlags::NONBLOCK)? else { return Ok(None) };
        if !file.metadata()?.is_file() {
            return Err(format!("{path} is not a file").into());
        }
        Ok(Some(file))
    }

    pub fn read(&self, path: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        let Some(file) = self.open_file(path)? else { return Ok(None) };
        let _ = at::fcntl_nocache(&file, true);
        let mut data = Vec::with_capacity(file.metadata()?.len().min(limit) as usize);
        file.take(limit + 1).read_to_end(&mut data)?;
        if data.len() as u64 > limit {
            return Err(format!("{path} is too large").into());
        }
        Ok(Some(data))
    }

    pub fn hash(&self, path: &str) -> Result<Option<String>> {
        self.digest(path, &mut |_| Ok(()))
    }

    pub fn digest(&self, path: &str, step: &mut dyn FnMut(usize) -> Result<()>) -> Result<Option<String>> {
        let Some(mut file) = self.open_file(path)? else { return Ok(None) };
        let _ = at::fcntl_nocache(&file, true);
        Ok(Some(digest(&mut file, step)?.0))
    }

    pub fn at(&self, path: &str) -> Result<Option<Place>> {
        Ok(Place::on(&self.dir, clean(path)?, self.pairs)?)
    }

    fn fresh(&self, path: &str, update: &str) -> Result<File> {
        self.step()?;
        let at = self.at(path)?.ok_or("A folder on the USB is missing")?;
        let file = at.fresh()?.ok_or(io::Error::from(io::ErrorKind::AlreadyExists))?;
        hand::signed(&file, &grip::key(update, path))?;
        Ok(file)
    }

    fn block(&self, output: &mut File, data: &[u8]) -> Result<()> {
        #[cfg(test)]
        Trial::pace(data.len());
        #[cfg(test)]
        if FUSE.get().is_some() {
            let (first, second) = data.split_at(data.len() / 2 / 4096 * 4096);
            output.write_all(first)?;
            self.step()?;
            return Ok(output.write_all(second)?);
        }
        Ok(output.write_all(data)?)
    }

    pub fn carry(&self, paths: &[&str], update: &str, open: Open, wrote: &mut dyn FnMut(usize, u64) -> Result<()>, trail: &mut dyn FnMut(usize, Step) -> Result<()>) -> Result<Vec<(String, Stamp)>> {
        let mut coming = Coming { stick: self, update, paths, wrote, trail, there: Vec::with_capacity(paths.len()) };
        carry::carry(0..paths.len(), open, &mut coming)?;
        Ok(coming.there)
    }

    pub fn write(&self, path: &str, data: &[u8], update: &str) -> Result<()> {
        let mut output = self.fresh(path, update)?;
        let _ = at::fcntl_nocache(&output, true);
        for part in data.chunks(BLOCK) {
            self.block(&mut output, part)?;
        }
        carry::dated(&output, birth(self.start));
        at::fsync(&output)?;
        output.rewind()?;
        if digest(&mut output, &mut |_| Ok(()))?.0 != blake3::hash(data).to_hex().as_str() {
            return Err("The USB gave back something else than was written".into());
        }
        if let Some(place) = self.at(path)? {
            hand::clear_pair(&place)?;
        }
        Ok(())
    }

    pub fn folder(&self, path: &str) -> Result<()> {
        let path = clean(path)?;
        for end in path.match_indices('/').map(|(at, _)| at).chain([path.len()]) {
            match at::statat(&self.dir, &path[..end], AtFlags::SYMLINK_NOFOLLOW) {
                Ok(found) if FileType::from_raw_mode(found.st_mode) == FileType::Directory => {}
                Ok(_) => return Err(format!("{} is not a folder", &path[..end]).into()),
                Err(Errno::NOENT) => {
                    let at = self.at(&path[..end])?.ok_or("A folder on the USB is missing")?;
                    let made = hand::make_folder(Who::NewFolder, &at)? == Shift::Done;
                    if !made && !self.solid(&path[..end])? {
                        return Err(format!("A file that is not from NU CRATE is in the way of {}", &path[..end]).into());
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }

    pub fn solid(&self, path: &str) -> Result<bool> {
        let found = absent(at::statat(&self.dir, path, AtFlags::SYMLINK_NOFOLLOW))?;
        Ok(found.is_some_and(|found| FileType::from_raw_mode(found.st_mode) == FileType::Directory))
    }

    pub fn missing<'a>(&self, folders: impl Iterator<Item = &'a str>) -> Result<Vec<String>> {
        let ends = |path: &'a str| path.match_indices('/').map(move |(at, _)| &path[..at]).chain([path]);
        let all = folders.collect::<BTreeSet<_>>().into_iter().flat_map(ends).filter(|path| !path.is_empty()).collect::<BTreeSet<_>>();
        let mut out = vec![];
        for path in all {
            if !self.holds(path)? {
                out.push(path.to_owned());
            }
        }
        Ok(out)
    }

    pub fn list(&self, path: &str) -> Result<Vec<(String, bool)>> {
        let folder = if path.is_empty() {
            self.dir.try_clone()?
        } else {
            match self.file(path, OFlags::RDONLY | OFlags::DIRECTORY)? {
                Some(folder) => folder,
                None => return Ok(vec![]),
            }
        };
        let mut out = vec![];
        for entry in at::Dir::read_from(&folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != "." && name != ".." {
                out.push((name, entry.file_type() == FileType::Directory));
            }
        }
        out.sort();
        Ok(out)
    }

    pub fn flush(&self, path: &str) -> Result<()> {
        let folder = path.rsplit_once('/').map(|(up, _)| up);
        for item in [Some(path), folder].into_iter().flatten() {
            if let Some(file) = self.file(item, OFlags::RDONLY)? {
                at::fsync(&file)?;
            }
        }
        Ok(())
    }

    pub fn settle(&self, path: &str) -> Result<()> {
        self.flush(path)?;
        if at::fcntl_fullfsync(&self.dir).is_err() {
            at::fsync(&self.dir)?;
        }
        Ok(())
    }
}

pub fn digest(file: &mut dyn Read, step: &mut dyn FnMut(usize) -> Result<()>) -> Result<(String, u64)> {
    let mut hash = blake3::Hasher::new();
    let mut buffer = vec![0_u8; BLOCK];
    let mut size = 0;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok((hash.finalize().to_hex().to_string(), size));
        }
        size += n as u64;
        hash.update(&buffer[..n]);
        step(n)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn one_holds_the_drive_and_a_reader_waits() {
        let room = tempfile::tempdir_in("target").unwrap();
        let root = room.path().canonicalize().unwrap();
        let open = || Stick::open(&root, None, true).unwrap();
        let (one, two, three) = (open(), open(), open());
        one.seal(false).unwrap();
        two.seal(false).unwrap();
        assert!(three.seal(true).is_err());
        drop(two);
        assert!(three.seal(true).is_err());
        one.seal(true).unwrap();
        for whole in [true, false] {
            assert!(three.seal(whole).unwrap_err().is::<crate::update::Asked>());
        }
        drop(one);
        three.seal(true).unwrap();
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }
}
