use crate::journal::{settled, BARRIER};
use serde::{Deserialize, Serialize};
use std::ffi::{c_char, c_int, c_void, CString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::macos::fs::MetadataExt as Flags;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const HIDDEN: &str = ".nu-crate-arrival-";
const CLOUD: u32 = 0x4000_0000;
const MARGIN: u64 = 300 << 20;

#[repr(C)]
struct Volume {
    sizes: [u32; 2],
    counts: [u64; 5],
    id: [i32; 2],
    owner: u32,
    kind: u32,
    flags: u32,
    sub: u32,
    name: [c_char; 16],
    on: [c_char; 1024],
    from: [c_char; 1024],
    more: [u32; 8],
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
    #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
    fn statfs(path: *const c_char, out: *mut Volume) -> c_int;
    fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> c_int;
    fn getattrlist(path: *const c_char, ask: *const Ask, out: *mut c_void, size: usize, options: u32) -> c_int;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mark(pub u64, pub i64);

pub struct Seen {
    pub mark: Mark,
    pub size: u64,
    pub changed: f64,
    pub touched: f64,
    pub cloud: bool,
}

fn line(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

pub fn seen(path: &Path) -> io::Result<Seen> {
    let info = fs::symlink_metadata(path)?;
    if !info.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    Ok(Seen {
        mark: Mark(info.ino(), info.st_birthtime() * 1000 + info.st_birthtime_nsec() / 1_000_000),
        size: info.size(),
        changed: info.mtime() as f64 + info.mtime_nsec() as f64 / 1e9,
        touched: info.ctime() as f64 + info.ctime_nsec() as f64 / 1e9,
        cloud: info.st_flags() & CLOUD != 0,
    })
}

pub fn mark(path: &Path) -> Option<Mark> {
    seen(path).ok().map(|s| s.mark)
}

pub fn came(path: &Path, seen: &Seen) -> f64 {
    let ask = Ask { count: 5, spare: 0, common: 0x1000_0000, rest: [0; 4] };
    let mut found = Answer::default();
    let size = std::mem::size_of::<Answer>();
    let done = line(path).is_some_and(|name| unsafe { getattrlist(name.as_ptr(), &ask, (&raw mut found).cast(), size, 1) } == 0);
    let time = found.time;
    if done && time[0] > 0 {
        time[0] as f64 + time[1] as f64 / 1e9
    } else {
        seen.touched.max(seen.mark.1 as f64 / 1000.0)
    }
}

fn volume(path: &Path) -> Option<Volume> {
    let name = line(path)?;
    let mut out = std::mem::MaybeUninit::<Volume>::zeroed();
    unsafe { (statfs(name.as_ptr(), out.as_mut_ptr()) == 0).then(|| out.assume_init()) }
}

fn near(path: &Path) -> &Path {
    path.ancestors().find(|p| p.exists()).unwrap_or(Path::new("/"))
}

pub fn room(path: &Path, need: u64) -> bool {
    #[cfg(test)]
    if let Some(left) = super::tests::left() {
        return left >= need;
    }
    volume(near(path)).is_none_or(|v| v.counts[2].saturating_mul(u64::from(v.sizes[0])) >= need.saturating_add(MARGIN))
}

pub fn strict(path: &Path) -> bool {
    volume(near(path)).is_none_or(|v| {
        let name: Vec<u8> = v.name.iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
        name != b"apfs" && name != b"hfs"
    })
}

pub fn together(a: &Path, b: &Path) -> bool {
    #[cfg(test)]
    if std::env::var("NU_ARRIVE_APART").is_ok() {
        return false;
    }
    match (fs::metadata(near(a)), fs::metadata(near(b))) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => false,
    }
}

pub fn away(path: &Path) -> Option<String> {
    let name = path.to_str()?.strip_prefix("/Volumes/")?.split('/').next().filter(|n| !n.is_empty())?;
    let root = Path::new("/Volumes").join(name);
    let mounted = fs::metadata(&root).ok().map(|i| i.dev()) != fs::metadata("/Volumes").ok().map(|i| i.dev()) && root.exists();
    (!mounted).then(|| name.to_owned())
}

pub fn free(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|e| e.kind() == ErrorKind::NotFound)
}

pub fn shift(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    if !free(to) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let (a, b) = (line(from).ok_or(ErrorKind::InvalidInput)?, line(to).ok_or(ErrorKind::InvalidInput)?);
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 4) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if matches!(error.raw_os_error(), Some(45 | 102)) { fs::rename(from, to) } else { Err(error) }
}

pub fn safe(file: &File) -> io::Result<()> {
    settled(file, BARRIER)
}

pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut source = File::open(from)?;
    let info = source.metadata()?;
    let mut target = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(to)?;
    let mut block = vec![0; 1 << 20];
    let mut whole = 0;
    loop {
        let n = source.read(&mut block)?;
        if n == 0 {
            break;
        }
        target.write_all(&block[..n])?;
        whole += n as u64;
        super::engine::stop("half");
    }
    if let Ok(date) = info.modified() {
        let _ = target.set_modified(date);
    }
    target.sync_all()?;
    drop(target);
    if whole != info.size() || !equal(from, to)? {
        return Err(io::Error::other("changed"));
    }
    Ok(())
}

fn equal(a: &Path, b: &Path) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut x, mut y) = (vec![0; 1 << 20], vec![0; 1 << 20]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(b.read(&mut y)? == 0);
        }
        match b.read_exact(&mut y[..n]) {
            Ok(()) if x[..n] == y[..n] => {}
            Ok(()) => return Ok(false),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e),
        }
    }
}

pub fn hidden(folder: &Path, key: u64, ending: &str) -> PathBuf {
    folder.join(format!("{HIDDEN}{key:x}{}{ending}", if ending.is_empty() { "" } else { "." }))
}

pub fn drop_hidden(path: &Path) {
    if path.file_name().is_some_and(|n| n.as_bytes().starts_with(HIDDEN.as_bytes())) {
        let _ = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    }
}

pub fn full(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(28 | 69))
}
