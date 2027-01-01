use crate::smart::split;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void, CString, OsStr};
use std::fs::Metadata;
use std::io::{self, ErrorKind};
use std::os::macos::fs::MetadataExt as Flags;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::{Component, Path, PathBuf};
use std::ptr::{null, null_mut};

const LOCKED: u32 = 0x0002_0002 | 0x0004_0004;
const PICTURES: [&str; 11] = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "tif", "tiff", "heic", "heif", "avif"];
const COVERS: [&str; 6] = ["cover", "folder", "front", "back", "artwork", "album"];
const CAMERA: [&str; 9] = ["img_", "img-", "dsc", "dji_", "gopr", "pxl_", "screenshot", "screen shot", "skjermbilde"];
const SYSTEM: [&str; 3] = [".ds_store", "thumbs.db", "desktop.ini"];
const HOME: [&str; 11] = ["Desktop", "Downloads", "Documents", "Music", "Movies", "Pictures", "Library", "Public", "Applications", "Sites", ".Trash"];
const LIBRARY: [&str; 8] = ["Music/Contents", "Music/Contents/IMPORT", "Music/Contents/COLLECTION", "Music/rekordbox", "Music/PioneerDJ",
                            "Music/Music", "Music/iTunes", "Music/Music/Media.localized"];
const SHELVES: [&str; 3] = ["Music/Contents/COLLECTION", "Library/CloudStorage", "Library/Mobile Documents"];
const CLOUDS: [&str; 6] = ["dropbox", "google drive", "onedrive", "icloud drive", "box", "nextcloud"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
const PACKAGES: [&str; 9] = ["app", "bundle", "band", "logicx", "photoslibrary", "musiclibrary", "sparsebundle", "theater", "pkg"];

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

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFURLIsPackageKey: *const c_void;
    static kCFBooleanTrue: *const c_void;
    fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, path: *const u8, size: isize, folder: u8) -> *const c_void;
    fn CFURLCopyResourcePropertyForKey(url: *const c_void, key: *const c_void, value: *mut *const c_void, error: *mut *const c_void) -> u8;
    fn CFRelease(item: *const c_void);
}
extern "C" {
    fn access(path: *const c_char, how: c_int) -> c_int;
    #[cfg_attr(target_arch = "x86_64", link_name = "statfs$INODE64")]
    fn statfs(path: *const c_char, out: *mut Volume) -> c_int;
    fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> c_int;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stay {
    Shared,
    Missing,
    Locked,
    Volume,
    Other,
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Piece {
    pub path: String,
    pub folder: bool,
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    #[serde(default, skip_serializing_if = "HashSet::is_empty")]
    pub covers: HashSet<String>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub files: Vec<Piece>,
    pub folders: Vec<Piece>,
    pub stays: Vec<(String, Stay)>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Ask {
    pub songs: Vec<String>,
    pub albums: HashMap<String, String>,
    pub others: Vec<String>,
    pub ground: Ground,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ground {
    pub home: PathBuf,
    pub app: Vec<PathBuf>,
    pub shut: Vec<PathBuf>,
}

pub fn plain(text: &str) -> String {
    if text.is_ascii() { text.to_ascii_lowercase() } else { split(text).to_lowercase() }
}

fn face(path: &Path) -> String {
    plain(&path.to_string_lossy())
}

fn line(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

fn writable(folder: &Path) -> bool {
    line(folder).is_some_and(|path| unsafe { access(path.as_ptr(), 3) } == 0)
}

fn mount(path: &Path) -> Option<PathBuf> {
    let path = line(path)?;
    let mut found = std::mem::MaybeUninit::<Volume>::zeroed();
    if unsafe { statfs(path.as_ptr(), found.as_mut_ptr()) } != 0 {
        return None;
    }
    let found = unsafe { found.assume_init() };
    let name: Vec<u8> = found.on.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    Some(PathBuf::from(OsStr::from_bytes(&name)))
}

fn package(folder: &Path) -> bool {
    if folder.extension().is_some_and(|end| PACKAGES.contains(&plain(&end.to_string_lossy()).as_str())) {
        return true;
    }
    let bytes = folder.as_os_str().as_bytes();
    unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(null(), bytes.as_ptr(), bytes.len() as isize, 1);
        if url.is_null() {
            return true;
        }
        let mut value = null();
        let known = CFURLCopyResourcePropertyForKey(url, kCFURLIsPackageKey, &mut value, null_mut()) != 0;
        let yes = known && value == kCFBooleanTrue;
        if !value.is_null() {
            CFRelease(value);
        }
        CFRelease(url);
        yes
    }
}

fn sound(path: &Path) -> bool {
    path.is_absolute() && path.components().all(|part| matches!(part, Component::RootDir | Component::Normal(_)))
        && !path.as_os_str().as_bytes().contains(&0) && !path.as_os_str().as_bytes().ends_with(b"/")
}

fn depth(path: &Path) -> usize {
    path.components().filter(|part| matches!(part, Component::Normal(_))).count()
}

pub fn month(name: &str) -> bool {
    let name = plain(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    let year = |word: &str| matches!(word.len(), 2 | 4) && word.bytes().all(|b| b.is_ascii_digit());
    let word = |word: &str| word.chars().all(char::is_alphabetic) && MONTHS.iter().any(|m| word.starts_with(m));
    matches!(words[..], [a, b] if word(a) && year(b) || year(a) && word(b)) || {
        let parts: Vec<&str> = name.split(['-', '_', '.', ' ']).collect();
        matches!(parts[..], [a, b] if a.len() == 4 && b.len() == 2 && year(a) && year(b))
    }
}

fn identity(info: &Metadata) -> (u64, u64) {
    (info.dev(), info.ino())
}

fn piece(path: &Path, info: &Metadata) -> Piece {
    Piece { path: path.to_string_lossy().into_owned(), folder: info.is_dir(), dev: info.dev(), ino: info.ino(), size: if info.is_dir() { 0 } else { info.len() }, covers: HashSet::new() }
}

pub fn still(piece: &Piece) -> bool {
    std::fs::symlink_metadata(&piece.path).is_ok_and(|info| {
        !(info.is_dir() ^ piece.folder) && identity(&info) == (piece.dev, piece.ino) && (piece.folder || info.len() == piece.size)
    })
}

pub fn seen(path: &str) -> Option<Piece> {
    std::fs::symlink_metadata(path).ok().map(|info| piece(Path::new(path), &info))
}

impl Ground {
    pub fn kept(&self, folder: &Path) -> bool {
        let Ok(real) = folder.canonicalize() else { return true };
        if depth(folder) < 3 || depth(&real) < 3 || !self.home.is_absolute() {
            return true;
        }
        let home = self.home.canonicalize().unwrap_or_else(|_| self.home.clone());
        let at = |part: &str| home.join(part);
        let mut forts: Vec<PathBuf> = vec![home.clone(), at("Library/Mobile Documents/com~apple~CloudDocs")];
        forts.extend(HOME.iter().chain(&LIBRARY).map(|part| at(part)));
        forts.extend(["Desktop", "Documents"].map(|part| at("Library/Mobile Documents/com~apple~CloudDocs").join(part)));
        forts.extend(self.app.iter().cloned());
        let own = std::fs::metadata(&real).ok().map(|info| identity(&info));
        let name = face(&real);
        if forts.into_iter().any(|fort| {
            let same = own.is_some() && std::fs::metadata(&fort).ok().map(|info| identity(&info)) == own;
            let fort = fort.canonicalize().unwrap_or(fort);
            same || Path::new(&face(&fort)).starts_with(&name)
        }) {
            return true;
        }
        let shelves: Vec<String> = SHELVES.iter().map(|part| face(&at(part))).collect();
        let (parent, last) = (real.parent().map(face).unwrap_or_default(), plain(&real.file_name().unwrap_or_default().to_string_lossy()));
        if shelves.contains(&parent) || month(&last) {
            return true;
        }
        let above = real.parent().and_then(Path::parent).map(face).unwrap_or_default();
        if last == "documents" && above == shelves[2] {
            return true;
        }
        let library = face(&at("Library"));
        if Path::new(&name).starts_with(&library) && !shelves[1..].iter().any(|cloud| Path::new(&name).starts_with(cloud)) {
            return true;
        }
        if parent == face(&home) && CLOUDS.iter().any(|cloud| last.starts_with(cloud)) {
            return true;
        }
        let parts: Vec<String> = real.components().filter_map(|part| if let Component::Normal(name) = part { Some(plain(&name.to_string_lossy())) } else { None }).collect();
        if parts.len() == 3 && parts[0] == "users" && HOME.iter().any(|part| plain(part) == parts[2]) {
            return true;
        }
        let Some(root) = mount(&real) else { return true };
        if face(&root) == name || real.parent().is_some_and(|up| face(up) == face(&root)) && matches!(last.as_str(), "contents" | "pioneer" | "music") {
            return true;
        }
        real.ancestors().any(package)
    }

    fn shut(&self, path: &Path) -> bool {
        self.shut.iter().any(|volume| path.starts_with(volume))
    }
}

fn leftover(name: &str) -> bool {
    SYSTEM.contains(&plain(name).as_str()) || name.starts_with("._")
}

fn cover(path: &Path, songs: &HashSet<String>) -> Option<String> {
    let end = plain(&path.extension()?.to_string_lossy());
    let name = plain(&path.file_stem().unwrap_or_default().to_string_lossy());
    let taken = !songs.contains(&name) && CAMERA.iter().any(|start| name.starts_with(start));
    let folder = plain(&path.parent()?.file_name()?.to_string_lossy());
    let art = matches!(name.as_str(), "albumart" | "albumartsmall" | "albumartlarge") || name.starts_with("albumart_{");
    (PICTURES.contains(&end.as_str()) && !taken && (COVERS.contains(&name.as_str()) || art || songs.contains(&name) || name == folder)).then_some(name)
}

pub fn spare(folder: &Path, going: &HashSet<(u64, u64)>, songs: &HashSet<String>, ground: &Ground) -> Option<Piece> {
    let info = std::fs::symlink_metadata(folder).ok()?;
    if !info.is_dir() || Flags::st_flags(&info) & LOCKED != 0 || !writable(folder) || !folder.parent().is_some_and(writable) || ground.shut(folder) || ground.kept(folder) {
        return None;
    }
    let mut found = piece(folder, &info);
    for entry in std::fs::read_dir(folder).ok()? {
        let path = entry.ok()?.path();
        let info = std::fs::symlink_metadata(&path).ok()?;
        if going.contains(&identity(&info)) {
            continue;
        }
        if !info.is_file() {
            return None;
        }
        if path.file_name().is_some_and(|name| leftover(&name.to_string_lossy())) {
            continue;
        }
        let name = cover(&path, songs)?;
        if songs.contains(&name) {
            found.covers.insert(name);
        }
    }
    Some(found)
}

fn spot(path: &Path) -> Option<PathBuf> {
    Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?))
}

pub fn plan(ask: &Ask) -> Plan {
    let mut plan = Plan::default();
    let mut seen = HashSet::new();
    let mut found: Vec<(PathBuf, Metadata)> = Vec::new();
    for song in &ask.songs {
        let path = PathBuf::from(song);
        if !seen.insert(plain(song)) {
            continue;
        }
        let stay = if !sound(&path) { Some(Stay::Other) } else {
            match std::fs::symlink_metadata(&path) {
                Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Some(Stay::Missing),
                Err(_) => Some(Stay::Locked),
                Ok(info) if !info.is_file() && !info.file_type().is_symlink() => Some(Stay::Other),
                Ok(info) if Flags::st_flags(&info) & LOCKED != 0 || !path.parent().is_some_and(writable) => Some(Stay::Locked),
                Ok(_) if ask.ground.shut(&path) => Some(Stay::Volume),
                Ok(info) => {
                    found.push((path, info));
                    None
                }
            }
        };
        if let Some(stay) = stay {
            plan.stays.push((song.clone(), stay));
        }
    }
    let mut shared = HashSet::new();
    if !found.is_empty() {
        let mut known: HashMap<(u64, u64), Vec<usize>> = HashMap::new();
        let mut named: HashMap<String, Vec<usize>> = HashMap::new();
        let mut spots = Vec::new();
        for (n, (path, info)) in found.iter().enumerate() {
            known.entry(identity(info)).or_default().push(n);
            named.entry(plain(&path.file_name().unwrap_or_default().to_string_lossy())).or_default().push(n);
            spots.push(spot(path).map(|spot| face(&spot)));
        }
        for other in &ask.others {
            let other = Path::new(other);
            let same = |n: &usize| face(&found[*n].0) == face(other) || spots[*n].is_some() && spots[*n] == spot(other).map(|spot| face(&spot));
            let name = plain(&other.file_name().unwrap_or_default().to_string_lossy());
            shared.extend(named.get(&name).into_iter().flatten().filter(|n| same(n)));
            let Ok(info) = std::fs::metadata(other) else { continue };
            for &n in known.get(&identity(&info)).into_iter().flatten() {
                let real = other.canonicalize().ok().map(|path| face(&path));
                if found[n].1.nlink() == 1 || real.is_some() && real == spots[n] {
                    shared.insert(n);
                }
            }
        }
    }
    let mut folders: Vec<(PathBuf, HashSet<(u64, u64)>, HashSet<String>)> = Vec::new();
    for (n, (path, info)) in found.iter().enumerate() {
        let text = path.to_string_lossy().into_owned();
        if shared.contains(&n) {
            plan.stays.push((text, Stay::Shared));
            continue;
        }
        if plan.files.iter().any(|file| (file.dev, file.ino) == identity(info)) && info.nlink() == 1 {
            continue;
        }
        plan.files.push(piece(path, info));
        let Some(folder) = path.parent() else { continue };
        let at = folders.iter().position(|(known, ..)| face(known) == face(folder)).unwrap_or_else(|| {
            folders.push((folder.to_owned(), HashSet::new(), HashSet::new()));
            folders.len() - 1
        });
        folders[at].1.insert(identity(info));
        if let Some(stem) = path.file_stem() {
            folders[at].2.insert(plain(&stem.to_string_lossy()));
        }
        if let Some(album) = ask.albums.get(&text) {
            folders[at].2.insert(plain(album));
        }
    }
    plan.folders = folders.iter().filter_map(|(folder, going, songs)| spare(folder, going, songs, &ask.ground)).collect();
    plan
}

pub fn back(from: &Path, to: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    let (a, b) = (line(from).ok_or(ErrorKind::InvalidInput)?, line(to).ok_or(ErrorKind::InvalidInput)?);
    if unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 4) } == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    if matches!(error.raw_os_error(), Some(45 | 102)) { std::fs::rename(from, to) } else { Err(error) }
}
