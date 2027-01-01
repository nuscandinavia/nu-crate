use std::collections::{BTreeSet, HashSet};
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::slice;

type Tell = extern "C" fn(*mut c_void, u32, *const u8, usize);
type Ref = *const c_void;
type Heard = extern "C" fn(Ref, *mut c_void, usize, *const *const c_char, *const u32, *const u64);

#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: Ref,
    release: Ref,
    describe: Ref,
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn FSEventStreamCreate(a: Ref, call: Heard, context: *const Context, paths: Ref, since: u64, latency: f64, flags: u32) -> *mut c_void;
    fn FSEventStreamSetDispatchQueue(stream: *mut c_void, queue: *mut c_void);
    fn FSEventStreamStart(stream: *mut c_void) -> u8;
    fn FSEventStreamStop(stream: *mut c_void);
    fn FSEventStreamInvalidate(stream: *mut c_void);
    fn FSEventStreamRelease(stream: *mut c_void);
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFArrayCreate(a: Ref, values: *const Ref, count: isize, calls: Ref) -> Ref;
    fn CFStringCreateWithBytes(a: Ref, bytes: *const u8, count: isize, encoding: u32, external: u8) -> Ref;
    fn CFRelease(item: Ref);
    fn CFStringCreateMutableCopy(a: Ref, limit: isize, text: Ref) -> *mut c_void;
    fn CFStringNormalize(text: *mut c_void, form: isize);
    fn CFStringLowercase(text: *mut c_void, locale: Ref);
    fn CFStringGetCString(text: *mut c_void, bytes: *mut c_char, count: isize, encoding: u32) -> u8;
}
extern "C" {
    fn dispatch_queue_create(name: *const c_char, kind: Ref) -> *mut c_void;
    fn dispatch_sync_f(queue: *mut c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(queue: *mut c_void);
}

const LOST: u32 = 0x1 | 0x2 | 0x4;
const TOUCHED: u32 = 0x100 | 0x200 | 0x800 | 0x1000;
const MOVED: u32 = 0x100 | 0x200 | 0x800;
const FOLDER: u32 = 0x20000;
const UTF8: u32 = 0x0800_0100;
const PICTURES: [&str; 3] = ["jpg", "jpeg", "png"];

/// The kinds of change the app hears about.
pub const SONGS: u32 = 1;
pub const PICTURE: u32 = 2;
pub const LIBRARY: u32 = 3;

unsafe fn text(path: &str) -> Ref {
    CFStringCreateWithBytes(null(), path.as_ptr(), path.len() as isize, UTF8, 0)
}

/// One spelling for names that the disk treats as the same.
pub(crate) fn plain(path: &str) -> String {
    if path.is_ascii() {
        return path.to_ascii_lowercase();
    }
    unsafe {
        let given = text(path);
        if given.is_null() {
            return path.to_lowercase();
        }
        let copy = CFStringCreateMutableCopy(null(), 0, given);
        CFRelease(given);
        CFStringNormalize(copy, 2);
        CFStringLowercase(copy, null());
        let mut bytes = vec![0u8; path.len() * 3 + 16];
        let done = CFStringGetCString(copy, bytes.as_mut_ptr().cast(), bytes.len() as isize, UTF8) != 0;
        CFRelease(copy);
        let size = bytes.iter().position(|b| *b == 0).unwrap_or(0);
        bytes.truncate(size);
        String::from_utf8(bytes).ok().filter(|_| done).unwrap_or_else(|| path.to_lowercase())
    }
}

/// The songs in the library, found by the path the disk reports.
pub struct Songs(Vec<(String, String)>);

impl Songs {
    pub fn new<'a>(paths: impl Iterator<Item = &'a str>) -> Self {
        let mut all: Vec<_> = paths.filter(|p| p.starts_with('/')).map(|p| (plain(p), p.to_owned())).collect();
        all.sort_unstable();
        Songs(all)
    }
    fn under(&self, start: &str) -> impl Iterator<Item = &(String, String)> {
        let start = start.to_owned();
        let from = self.0.partition_point(|s| s.0 < start);
        self.0[from..].iter().take_while(move |s| s.0.starts_with(&start))
    }
    /// Songs whose cover may differ after this change, and the picture itself when the change is one.
    pub fn touched(&self, change: &str) -> (Vec<String>, bool) {
        let key = plain(change);
        if key.ends_with('/') {
            return (self.under(&key).map(|s| s.1.clone()).collect(), false);
        }
        let Some((folder, name)) = key.rsplit_once('/') else { return (vec![], false) };
        let Some((stem, kind)) = name.rsplit_once('.') else { return (vec![], false) };
        if !PICTURES.contains(&kind) {
            return (self.under(&key).filter(|s| s.0 == key).map(|s| s.1.clone()).collect(), false);
        }
        let folder = format!("{folder}/");
        let songs = self.under(&folder).filter(|s| {
            let rest = &s.0[folder.len()..];
            !rest.contains('/') && (stem == "cover" || rest.rsplit_once('.').is_some_and(|(own, _)| own == stem))
        });
        (songs.map(|s| s.1.clone()).collect(), true)
    }
}


pub struct Watch {
    stream: *mut c_void,
    queue: *mut c_void,
    tell: Tell,
    context: *mut c_void,
    real: Vec<(String, String)>,
    songs: Songs,
}

/// The fewest folders that hold every path, never as high as a home folder or a volume.
pub fn roots<'a>(paths: impl Iterator<Item = &'a str>) -> Vec<String> {
    let deep = |p: &Path| p.components().count() > 3;
    let all: BTreeSet<String> = paths
        .filter(|p| p.starts_with('/') && !p.starts_with("/Volumes/"))
        .filter_map(|p| Path::new(p).parent().filter(|p| deep(p))?.to_str().map(str::to_owned))
        .collect();
    fewest(all)
}

pub(crate) fn fewest(mut all: BTreeSet<String>) -> Vec<String> {
    loop {
        let mut top = Vec::with_capacity(all.len());
        let mut accepted = HashSet::with_capacity(all.len());
        for path in &all {
            let p = Path::new(path);
            if !p.ancestors().any(|a| accepted.contains(a)) {
                accepted.insert(p);
                top.push(path.clone());
            }
        }
        let depth = top.iter().map(|p| Path::new(p).components().count()).max().unwrap_or(0);
        if top.len() <= 24 || depth <= 4 {
            return top;
        }
        all = top
            .into_iter()
            .map(|p| {
                let path = Path::new(&p);
                if path.components().count() < depth { return p; }
                path.parent().and_then(Path::to_str).map(str::to_owned).unwrap_or(p)
            })
            .collect();
    }
}

/// What the app hears about one event: a file, a folder ending in a slash, "/" when events were lost, or nothing.
pub fn note(path: &str, flags: u32) -> Option<String> {
    if flags & LOST != 0 {
        return Some("/".into());
    }
    if flags & FOLDER != 0 {
        return (flags & MOVED != 0).then(|| format!("{}/", path.trim_end_matches('/')));
    }
    if flags & TOUCHED == 0 {
        return None;
    }
    let name = path.rsplit('/').next()?;
    (name.contains('.') && !name.starts_with('.')).then(|| path.to_owned())
}

extern "C" fn heard(_: Ref, info: *mut c_void, count: usize, paths: *const *const c_char, flags: *const u32, _: *const u64) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        let watch = &*(info as *const Watch);
        let mut found = BTreeSet::new();
        for (path, flags) in slice::from_raw_parts(paths, count).iter().zip(slice::from_raw_parts(flags, count)) {
            let Ok(path) = CStr::from_ptr(*path).to_str() else { continue };
            let shown = watch.real.iter().find_map(|(real, given)| {
                path.strip_prefix(real.as_str()).filter(|rest| rest.is_empty() || rest.starts_with('/')).map(|rest| format!("{given}{rest}"))
            });
            found.extend(note(shown.as_deref().unwrap_or(path), *flags));
        }
        let mut songs = BTreeSet::new();
        let mut pictures = Vec::new();
        let mut library = false;
        for change in found {
            if matches!(change.rsplit('/').next(), Some("master.db" | "master.db-wal")) {
                library = true;
                continue;
            }
            let (changed, picture) = watch.songs.touched(&change);
            songs.extend(changed);
            if picture {
                pictures.push(change);
            } else if change == "/" {
                library = true;
            }
        }
        let tell = |kind: u32, text: String| (watch.tell)(watch.context, kind, text.as_ptr(), text.len());
        if !pictures.is_empty() {
            tell(PICTURE, pictures.join("\0"));
        }
        if !songs.is_empty() {
            tell(SONGS, songs.into_iter().collect::<Vec<_>>().join("\0"));
        }
        if library {
            tell(LIBRARY, String::new());
        }
    }));
}

/// # Safety
/// Songs and folders are count readable UTF-8 bytes, paths apart by zero bytes. Context stays valid until nu_watch_stop returns.
#[no_mangle]
pub unsafe extern "C" fn nu_watch_start(songs: *const u8, count: usize, folders: *const u8, size: usize, latency: f64, tell: Tell, context: *mut c_void) -> *mut Watch {
    catch_unwind(AssertUnwindSafe(|| {
        let list = |at: *const u8, n: usize| if at.is_null() { "" } else { std::str::from_utf8(slice::from_raw_parts(at, n)).unwrap_or("") };
        let songs = list(songs, count);
        let mut wanted = roots(songs.split('\0'));
        wanted.extend(list(folders, size).split('\0').filter(|p| !p.is_empty()).map(str::to_owned));
        let mut real = Vec::new();
        for given in &wanted {
            if let Ok(path) = std::fs::canonicalize(given) {
                if let Some(path) = path.to_str().filter(|p| p != given) {
                    real.push((path.to_owned(), given.clone()));
                }
            }
        }
        if wanted.is_empty() {
            return null_mut();
        }
        let items: Vec<Ref> = wanted
            .iter()
            .map(|p| text(p))
            .filter(|p| !p.is_null())
            .collect();
        let paths = CFArrayCreate(null(), items.as_ptr(), items.len() as isize, &raw const kCFTypeArrayCallBacks as Ref);
        items.iter().for_each(|p| CFRelease(*p));
        let name = CString::new("local.nucrate.files").unwrap_or_default();
        let queue = dispatch_queue_create(name.as_ptr(), null());
        let watch = Box::into_raw(Box::new(Watch { stream: null_mut(), queue, tell, context, real, songs: Songs::new(songs.split('\0')) }));
        let info = Context { version: 0, info: watch.cast(), retain: null(), release: null(), describe: null() };
        let stream = FSEventStreamCreate(null(), heard, &info, paths, u64::MAX, latency, 0x10 | 0x2);
        CFRelease(paths);
        if !stream.is_null() {
            (*watch).stream = stream;
            FSEventStreamSetDispatchQueue(stream, queue);
            if FSEventStreamStart(stream) != 0 {
                return watch;
            }
        }
        nu_watch_stop(watch);
        null_mut()
    }))
    .unwrap_or(null_mut())
}

extern "C" fn end(watch: *mut c_void) {
    unsafe {
        let stream = (*(watch as *mut Watch)).stream;
        if !stream.is_null() {
            FSEventStreamStop(stream);
            FSEventStreamInvalidate(stream);
            FSEventStreamRelease(stream);
        }
    }
}

/// # Safety
/// Pass a pointer from nu_watch_start once, and not from inside its callback.
#[no_mangle]
pub unsafe extern "C" fn nu_watch_stop(watch: *mut Watch) {
    if !watch.is_null() {
        let queue = (*watch).queue;
        dispatch_sync_f(queue, watch.cast(), end);
        dispatch_release(queue);
        drop(Box::from_raw(watch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Sender};
    use std::time::Duration;

    #[test]
    fn songs_share_the_fewest_folders() {
        let list = ["/Users/a/Music/Contents/x.aiff", "/Users/a/Music/Contents/IN/y.aiff", "/Users/a/Downloads/z.wav", "/Volumes/USB/Contents/q.mp3", "/Users/a/home.wav", "bad"];
        assert_eq!(roots(list.into_iter()), ["/Users/a/Downloads", "/Users/a/Music/Contents"]);
        let many: Vec<String> = (0..500).map(|n| format!("/Users/a/Music/Contents/A{}/B{n}/s.aiff", n % 40)).collect();
        assert_eq!(roots(many.iter().map(String::as_str)), ["/Users/a/Music/Contents"]);
        let neighbors = ["/Users/a/Music/Set/x.aiff", "/Users/a/Music/Set 2/x.aiff"];
        assert_eq!(roots(neighbors.into_iter()).len(), 2);
        let nested = ["/Users/a/Music/Set/a.wav", "/Users/a/Music/Set 2/b.wav",
            "/Users/a/Music/Set/深/c.wav", "/Users/a/Music/Set//./deep/d.wav"];
        assert_eq!(roots(nested.into_iter()), ["/Users/a/Music/Set", "/Users/a/Music/Set 2"]);
        let mut mixed: Vec<_> = (0..23).map(|n| format!("/Users/a/Music/Set{n:02}/a.wav")).collect();
        mixed.push("/Users/a/Music/Z/first/a.wav".into());
        assert_eq!(roots(mixed.iter().map(String::as_str)).len(), 24);
        mixed.push("/Users/a/Music/Z/second/a.wav".into());
        let reduced = roots(mixed.iter().map(String::as_str));
        assert_eq!(reduced.len(), 24);
        assert_eq!(reduced.last().unwrap(), "/Users/a/Music/Z");
    }

    #[test]
    fn only_changes_to_songs_and_pictures_are_told() {
        assert_eq!(note("/m/a.AIFF", 0x1000 | 0x10000).as_deref(), Some("/m/a.AIFF"));
        assert_eq!(note("/m/a.aiff", 0x8000 | 0x10000), None);
        assert_eq!(note("/m/a.aiff", 0x400 | 0x2000 | 0x4000 | 0x10000), None);
        assert_eq!(note("/m/._a.aiff", 0x1000), None);
        assert_eq!(note("/m/album", 0x800 | FOLDER).as_deref(), Some("/m/album/"));
        assert_eq!(note("/m/album", 0x4000 | FOLDER), None);
        assert_eq!(note("/m", 0x1).as_deref(), Some("/"));
        assert_eq!(note("/r/master.db-wal", 0x1000).as_deref(), Some("/r/master.db-wal"));
    }

    #[test]
    fn a_change_finds_the_songs_it_belongs_to() {
        let songs = Songs::new(["/m/IN/Søng.AIFF", "/m/IN/b.mp3", "/m/IN/deep/c.wav", "/m/INN/d.wav"].into_iter());
        assert_eq!(songs.touched("/m/in/so\u{338}ng.aiff").0.len(), 0);
        assert_eq!(songs.touched("/M/in/SØNG.aiff"), (vec!["/m/IN/Søng.AIFF".into()], false));
        assert_eq!(songs.touched("/m/IN/b.mp3.part"), (vec![], false));
        assert_eq!(songs.touched("/m/IN/x.asd"), (vec![], false));
        assert_eq!(songs.touched("/m/IN/cover.jpg"), (vec!["/m/IN/b.mp3".into(), "/m/IN/Søng.AIFF".into()], true));
        assert_eq!(songs.touched("/m/IN/B.jpg"), (vec!["/m/IN/b.mp3".into()], true));
        assert_eq!(songs.touched("/m/IN/other.png"), (vec![], true));
        assert_eq!(songs.touched("/m/IN/").0.len(), 3);
        assert_eq!(songs.touched("/").0.len(), 4);
        let split = Songs::new(["/m/Cafe\u{301}.aiff"].into_iter());
        assert_eq!(split.touched("/m/Caf\u{e9}.aiff").0, ["/m/Cafe\u{301}.aiff"]);
    }

    extern "C" fn pass(context: *mut c_void, _: u32, bytes: *const u8, count: usize) {
        let text = unsafe { std::str::from_utf8(slice::from_raw_parts(bytes, count)).unwrap().to_owned() };
        let _ = unsafe { &*(context as *const Sender<String>) }.send(text);
    }

    #[test]
    fn a_changed_file_is_heard_through_the_path_the_app_uses() {
        let base = std::env::temp_dir().join(format!("nu-watch-{}", std::process::id()));
        std::fs::create_dir_all(base.join("deep")).unwrap();
        let file = base.join("deep/Søng.aiff");
        std::fs::write(&file, b"old").unwrap();
        std::thread::sleep(Duration::from_millis(1500));
        let (send, heard) = channel::<String>();
        let context = Box::into_raw(Box::new(send));
        let songs = file.to_str().unwrap().to_owned();
        let watch = unsafe { nu_watch_start(songs.as_ptr(), songs.len(), null(), 0, 0.1, pass, context.cast()) };
        assert!(!watch.is_null());
        std::thread::sleep(Duration::from_millis(300));
        std::fs::write(&file, b"newer").unwrap();
        let mut found = false;
        while let Ok(text) = heard.recv_timeout(Duration::from_secs(4)) {
            found = text.split('\0').any(|p| p == songs);
            if found { break }
        }
        let next = base.join("deep/swap.tmp");
        std::fs::write(&next, b"other").unwrap();
        std::fs::rename(&next, &file).unwrap();
        let mut swapped = false;
        while let Ok(text) = heard.recv_timeout(Duration::from_secs(4)) {
            swapped = text.split('\0').any(|p| p == songs);
            if swapped { break }
        }
        unsafe {
            nu_watch_stop(watch);
            drop(Box::from_raw(context));
        }
        std::fs::remove_dir_all(&base).unwrap();
        assert!(found && swapped, "{found} {swapped}");
    }
}
