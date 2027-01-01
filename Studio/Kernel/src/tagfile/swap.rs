use std::ffi::{c_void, CString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::os::macos::fs::MetadataExt as _;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const BLOCK: usize = 1 << 20;
const LOCKED: u32 = 0x0002_0002;

pub(crate) static TURN: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    Missing = 1,
    Kind = 2,
    Tag = 3,
    Denied = 4,
    Changed = 5,
    Image = 6,
    Disk = 7,
    History = 8,
    Conflict = 9,
}

impl From<io::Error> for Fault {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Fault::Missing,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Fault::Denied,
            io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => Fault::Tag,
            _ => Fault::Disk,
        }
    }
}

pub(crate) type Stamp = (u64, i64, i64);
pub(crate) fn stamp(path: &Path) -> io::Result<Stamp> {
    let m = fs::metadata(path)?;
    Ok((m.len(), m.mtime(), m.mtime_nsec()))
}

pub(crate) type Trace = [i64; 5];
pub(crate) fn trace(path: &Path) -> io::Result<Trace> {
    let m = fs::symlink_metadata(path)?;
    Ok([m.dev() as i64, m.ino() as i64, m.len() as i64, m.mtime() * 1_000_000_000 + m.mtime_nsec(), m.ctime() * 1_000_000_000 + m.ctime_nsec()])
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Piece {
    Source(u64, u64),
    Bytes(Vec<u8>),
}

impl Piece {
    pub fn size(&self) -> u64 {
        match self {
            Piece::Source(_, n) => *n,
            Piece::Bytes(b) => b.len() as u64,
        }
    }
}

pub(crate) fn size(pieces: &[Piece]) -> u64 {
    pieces.iter().map(Piece::size).sum()
}

pub(crate) struct Stream<'a> {
    file: &'a File,
    pieces: &'a [Piece],
    at: u64,
}

impl<'a> Stream<'a> {
    pub fn new(file: &'a File, pieces: &'a [Piece]) -> Self {
        Stream { file, pieces, at: 0 }
    }
}

impl Read for Stream<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while let Some((first, rest)) = self.pieces.split_first() {
            let size = first.size();
            if self.at == size {
                (self.pieces, self.at) = (rest, 0);
                continue;
            }
            let n = out.len().min((size - self.at) as usize);
            match first {
                Piece::Source(start, _) => self.file.read_exact_at(&mut out[..n], start + self.at)?,
                Piece::Bytes(b) => out[..n].copy_from_slice(&b[self.at as usize..][..n]),
            }
            self.at += n as u64;
            return Ok(n);
        }
        Ok(0)
    }
}

pub(crate) fn same(a: (&File, &[Piece]), b: (&File, &[Piece])) -> io::Result<bool> {
    let mut left = size(a.1);
    if left != size(b.1) {
        return Ok(false);
    }
    let open = |(file, pieces)| BufReader::with_capacity(BLOCK, Stream::new(file, pieces));
    let (mut a, mut b) = (open(a), open(b));
    let (mut x, mut y) = (vec![0; BLOCK], vec![0; BLOCK]);
    while left > 0 {
        let n = left.min(BLOCK as u64) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}

#[repr(C)]
struct Ask {
    count: u16,
    spare: u16,
    common: u32,
    rest: [u32; 4],
}
#[repr(C, packed(4))]
#[derive(Default)]
struct Answer {
    size: u32,
    time: [i64; 2],
}

extern "C" {
    fn fsync(file: i32) -> i32;
    fn fcopyfile(from: i32, to: i32, state: *mut c_void, flags: u32) -> i32;
    fn clonefile(from: *const i8, to: *const i8, flags: u32) -> i32;
    fn fgetattrlist(file: i32, ask: *const Ask, out: *mut c_void, size: usize, options: u32) -> i32;
    fn fsetattrlist(file: i32, ask: *const Ask, data: *const c_void, size: usize, options: u32) -> i32;
}

const ADDED: Ask = Ask { count: 5, spare: 0, common: 0x1000_0000, rest: [0; 4] };

fn added(from: &File, to: &File) {
    let mut found = Answer::default();
    unsafe {
        if fgetattrlist(from.as_raw_fd(), &ADDED, (&raw mut found).cast(), size_of::<Answer>(), 0) == 0 {
            let time = found.time;
            fsetattrlist(to.as_raw_fd(), &ADDED, time.as_ptr().cast(), size_of_val(&time), 0);
        }
    }
}

struct Spare(PathBuf);
impl Drop for Spare {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn spare(path: &Path, mark: &str, inode: u64) -> PathBuf {
    path.with_file_name(format!(".nu-crate-{mark}-{inode}"))
}

pub(crate) fn sweep(path: &Path, mark: &str) {
    if let Ok((path, info)) = fs::canonicalize(path).and_then(|path| fs::metadata(&path).map(|info| (path, info))) {
        let _ = fs::remove_file(spare(&path, mark, info.ino()));
    }
}

#[cfg(test)]
pub(crate) fn step(name: &str) -> Result<(), Fault> {
    if std::env::var("NU_TAGFILE_STOP").is_ok_and(|stop| stop == name) {
        std::process::exit(9);
    }
    if tests::FAIL.with(|fail| *fail.borrow() == name) { Err(Fault::Disk) } else { Ok(()) }
}
#[cfg(not(test))]
pub(crate) fn step(_: &str) -> Result<(), Fault> {
    Ok(())
}

fn lay(source: &File, target: &mut File, pieces: &[Piece], cloned: bool) -> Result<(), Fault> {
    let (mut at, mut block) = (0, vec![0; BLOCK]);
    for piece in pieces {
        let n = piece.size();
        if !(cloned && matches!(piece, Piece::Source(from, _) if *from == at)) {
            target.seek(SeekFrom::Start(at))?;
            let one = std::slice::from_ref(piece);
            let mut stream = Stream::new(source, one);
            loop {
                let n = stream.read(&mut block)?;
                if n == 0 {
                    break;
                }
                target.write_all(&block[..n])?;
                step("half")?;
            }
        }
        at += n;
    }
    Ok(target.set_len(at)?)
}

pub(crate) struct Job<'a> {
    pub mark: &'a str,
    pub date: Option<(i64, i64)>,
}

pub(crate) fn replace<T>(
    path: &Path,
    job: Job,
    plan: impl FnOnce(&File, u64) -> Result<(Vec<Piece>, T), Fault>,
    check: impl FnOnce(&File, &File, u64, &T) -> Result<(), Fault>,
    last: impl FnOnce(Stamp, Stamp, T) -> Result<(), Fault>,
) -> Result<(Stamp, Stamp), Fault> {
    let path = &fs::canonicalize(path)?;
    let before = stamp(path)?;
    let source = File::open(path)?;
    let info = source.metadata()?;
    if !info.is_file() {
        return Err(Fault::Missing);
    }
    if info.permissions().readonly() || info.st_flags() & LOCKED != 0 {
        return Err(Fault::Denied);
    }
    let (pieces, extra) = plan(&source, before.0)?;
    let spare = Spare(spare(path, job.mark, info.ino()));
    if fs::symlink_metadata(&spare.0).is_ok() {
        fs::remove_file(&spare.0)?;
    }
    step("plan")?;
    let names = [path.as_path(), &spare.0].map(|p| CString::new(p.as_os_str().as_bytes()));
    let cloned = match &names {
        [Ok(from), Ok(to)] => unsafe { clonefile(from.as_ptr().cast(), to.as_ptr().cast(), 0) == 0 },
        _ => false,
    };
    let mut target = OpenOptions::new().read(true).write(true).create_new(!cloned).open(&spare.0)?;
    step("made")?;
    lay(&source, &mut target, &pieces, cloned)?;
    if !cloned && unsafe { fcopyfile(source.as_raw_fd(), target.as_raw_fd(), std::ptr::null_mut(), 7) } != 0 {
        return Err(io::Error::last_os_error().into());
    }
    let date = match job.date {
        Some((seconds, nanos)) if seconds >= 0 => UNIX_EPOCH + Duration::new(seconds as u64, nanos as u32),
        _ => SystemTime::now(),
    };
    target.set_modified(date)?;
    added(&source, &target);
    step("written")?;
    let len = target.metadata()?.len();
    if len != size(&pieces) {
        return Err(Fault::Disk);
    }
    check(&source, &target, len, &extra)?;
    if target.sync_all().is_err() && unsafe { fsync(target.as_raw_fd()) } != 0 {
        return Err(Fault::Disk);
    }
    step("safe")?;
    let after = stamp(&spare.0)?;
    let now = fs::metadata(path)?;
    if stamp(path)? != before || now.ino() != info.ino() {
        return Err(Fault::Changed);
    }
    last(before, after, extra)?;
    step("last")?;
    fs::rename(&spare.0, path)?;
    step("done")?;
    Ok((before, after))
}

pub(crate) fn put(path: &Path, data: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!("{}.part", std::process::id()));
    let _ = fs::remove_file(&temp);
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
    let _spare = Spare(temp.clone());
    file.write_all(data)?;
    crate::journal::settled(&file, crate::journal::BARRIER)?;
    fs::rename(temp, path)
}

pub(crate) fn carry(proof: &Path, old: Stamp, new: Stamp) {
    let text = |s: Stamp| format!("\"file\":[{},{},{}]", s.0, s.1, s.2);
    let Ok(now) = fs::read_to_string(proof) else { return };
    if now.matches(&text(old)).count() == 1 {
        let _ = put(proof, now.replace(&text(old), &text(new)).as_bytes());
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::RefCell;
    thread_local!(pub(crate) static FAIL: RefCell<String> = const { RefCell::new(String::new()) });
}
