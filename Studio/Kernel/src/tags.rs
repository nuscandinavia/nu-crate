use crate::journal::{exclusive, settled, BARRIER};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::{c_int, OsStr};
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::{ffi::OsStrExt, fs::{MetadataExt, OpenOptionsExt}};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

const STEPS: usize = 64;
const DAMAGED: c_int = -1;
const FAILED: c_int = 5;

type Id = Arc<str>;
type Mark = (u64, u64, i64, i64);

#[derive(Serialize, Deserialize)]
struct Saved<'a> {
    version: u32,
    #[serde(borrow)]
    tracks: Vec<Cow<'a, str>>,
}

#[derive(Clone, Copy)]
enum Edit<'a> {
    Add,
    Remove,
    Move(Option<&'a str>),
    Clear,
    Undo,
    Order,
    Redo,
}

#[derive(Default)]
pub struct Tags {
    ids: Vec<Id>,
    past: Vec<Vec<Id>>,
    future: Vec<Vec<Id>>,
    path: Option<PathBuf>,
    mark: Option<Mark>,
    unsaved: bool,
    text: String,
}

fn mark(path: &Path) -> Option<Mark> {
    let info = std::fs::metadata(path).ok()?;
    Some((info.ino(), info.len(), info.mtime(), info.mtime_nsec()))
}

fn number(error: &io::Error) -> c_int {
    error.raw_os_error().unwrap_or(FAILED)
}

fn usable(id: &str) -> bool {
    !id.is_empty() && !id.contains(char::is_control)
}

fn once<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    ids.filter(|id| usable(id) && seen.insert(*id)).collect()
}

pub(crate) fn aside(path: &Path) -> io::Result<()> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let free = (0..1000)
        .map(|n| if n == 0 { format!("{stem}.damaged-{seconds}.json") } else { format!("{stem}.damaged-{seconds}-{n}.json") })
        .map(|name| path.with_file_name(name))
        .find(|kept| !kept.exists())
        .ok_or(ErrorKind::AlreadyExists)?;
    std::fs::rename(path, free)
}

impl Tags {
    fn open(path: Option<PathBuf>) -> (Self, c_int) {
        let mut tags = Self { path, ..Self::default() };
        let state = tags.refresh().unwrap_or_else(|error| number(&error));
        (tags, state)
    }

    fn refresh(&mut self) -> io::Result<c_int> {
        let Some(path) = &self.path else { return Ok(0) };
        let now = mark(path);
        if now.is_none() || now == self.mark || self.unsaved {
            return Ok(0);
        }
        let bytes = std::fs::read(path)?;
        match serde_json::from_slice::<Saved>(&bytes) {
            Ok(saved) => {
                self.future.clear();
                self.ids = once(saved.tracks.iter().map(|id| &**id)).into_iter().map(Id::from).collect();
                self.mark = now;
                Ok(0)
            }
            Err(_) => {
                aside(path)?;
                self.mark = None;
                Ok(DAMAGED)
            }
        }
    }

    fn save(&mut self) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let tracks = self.ids.iter().map(|id| Cow::Borrowed(&**id)).collect();
        let bytes = serde_json::to_vec(&Saved { version: 1, tracks })?;
        let draft = path.with_file_name(format!(".tag-list-{}", std::process::id()));
        let written = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                settled(&file, BARRIER)
            })
            .and_then(|()| std::fs::rename(&draft, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&draft);
        }
        self.unsaved = written.is_err();
        written?;
        self.mark = mark(path);
        Ok(())
    }

    fn change(&mut self, edit: Edit, ids: &[&str]) -> usize {
        let before = self.ids.clone();
        let named: HashSet<&str> = ids.iter().copied().collect();
        let count = match edit {
            Edit::Add => {
                let present: HashSet<&str> = before.iter().map(|id| &**id).collect();
                self.ids.extend(once(ids.iter().copied()).into_iter().filter(|id| !present.contains(id)).map(Id::from));
                self.ids.len() - before.len()
            }
            Edit::Remove => {
                self.ids.retain(|id| !named.contains(&**id));
                before.len() - self.ids.len()
            }
            Edit::Move(target) => {
                let end = target.and_then(|t| before.iter().position(|id| &**id == t)).unwrap_or(before.len());
                let at = before[..end].iter().filter(|id| !named.contains(&***id)).count();
                let (block, mut rest): (Vec<Id>, Vec<Id>) = before.iter().cloned().partition(|id| named.contains(&**id));
                let count = block.len();
                rest.splice(at..at, block);
                self.ids = rest;
                if self.ids == before { 0 } else { count }
            }
            Edit::Clear => {
                self.ids.clear();
                before.len()
            }
            Edit::Order => {
                let mut left: HashSet<&str> = before.iter().map(|id| &**id).collect();
                let mut next: Vec<Id> = ids.iter().filter(|id| left.remove(**id)).map(|id| Id::from(*id)).collect();
                next.extend(before.iter().filter(|id| left.contains(&***id)).cloned());
                self.ids = next;
                if self.ids == before { 0 } else { before.len() }
            }
            Edit::Undo => {
                let Some(mut next) = self.past.pop() else { return 0 };
                let known: HashSet<Id> = next.iter().cloned().collect();
                next.extend(before.iter().filter(|id| !known.contains(*id)).cloned());
                self.ids = next;
                if self.ids == before { return 0; }
                let count = self.ids.len().abs_diff(before.len()).max(1);
                self.future.push(before);
                return count;
            }
            Edit::Redo => {
                let Some(next) = self.future.pop() else { return 0 };
                self.ids = next;
                self.ids.len().abs_diff(before.len()).max(1)
            }
        };
        if count > 0 && !matches!(edit, Edit::Redo) {
            self.future.clear();
        }
        if count > 0 && !matches!(edit, Edit::Add) {
            if self.past.len() == STEPS {
                self.past.remove(0);
            }
            self.past.push(before);
        }
        count
    }

    fn apply(&mut self, edit: Edit, ids: &[&str]) -> (usize, io::Result<()>) {
        let _lock = match self.path.as_deref().map(exclusive).transpose() {
            Ok(lock) => lock,
            Err(error) => return (0, Err(error)),
        };
        let readable = self.refresh();
        let count = self.change(edit, ids);
        if let Err(error) = readable {
            return (count, Err(error));
        }
        let saved = if count > 0 || self.unsaved { self.save() } else { Ok(()) };
        (count, saved)
    }
}

unsafe fn text<'a>(from: *const u8, length: usize) -> &'a str {
    if from.is_null() || length == 0 {
        return "";
    }
    std::str::from_utf8(std::slice::from_raw_parts(from, length)).unwrap_or("")
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_tags_open(path: *const u8, length: usize, state: *mut c_int) -> *mut Tags {
    let path = (!path.is_null()).then(|| PathBuf::from(OsStr::from_bytes(std::slice::from_raw_parts(path, length))));
    let (tags, found) = Tags::open(path);
    if !state.is_null() {
        *state = found;
    }
    Box::into_raw(Box::new(tags))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_tags_read(tags: *mut Tags, size: *mut usize) -> *const u8 {
    let (Some(tags), false) = (tags.as_mut(), size.is_null()) else { return std::ptr::null() };
    tags.text = tags.ids.join("\n");
    *size = tags.text.len();
    tags.text.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_tags_edit(
    tags: *mut Tags, edit: c_int, ids: *const u8, length: usize, target: *const u8, size: usize, error: *mut c_int,
) -> usize {
    let Some(tags) = tags.as_mut() else { return 0 };
    let ids: Vec<&str> = text(ids, length).split('\n').collect();
    let target = Some(text(target, size)).filter(|t| !t.is_empty());
    let edit = match edit {
        0 => Edit::Add,
        1 => Edit::Remove,
        2 => Edit::Move(target),
        3 => Edit::Clear,
        4 => Edit::Undo,
        5 => Edit::Order,
        6 => Edit::Redo,
        _ => return 0,
    };
    let (count, saved) = tags.apply(edit, &ids);
    if !error.is_null() {
        *error = saved.err().map_or(0, |e| number(&e));
    }
    count
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_tags_close(tags: *mut Tags) {
    if !tags.is_null() {
        drop(Box::from_raw(tags));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("nu-tags-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }
        fn file(&self) -> PathBuf {
            self.0.join("tag-list.json")
        }
        fn open(&self) -> (Tags, c_int) {
            Tags::open(Some(self.file()))
        }
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            names.sort();
            names
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn list(tags: &Tags) -> String {
        tags.ids.join(" ")
    }
    fn act(tags: &mut Tags, edit: Edit, ids: &[&str]) -> usize {
        let (count, saved) = tags.apply(edit, ids);
        saved.unwrap();
        count
    }

    #[test]
    fn tracks_keep_the_order_they_were_tagged() {
        let mut tags = Tags::default();
        assert_eq!(act(&mut tags, Edit::Add, &["3", "1", "3", "", "a\tb"]), 2);
        assert_eq!(act(&mut tags, Edit::Add, &["1", "2"]), 1);
        assert_eq!(list(&tags), "3 1 2");
        assert_eq!(act(&mut tags, Edit::Add, &["2"]), 0);
        assert_eq!(act(&mut tags, Edit::Remove, &["1", "9"]), 1);
        assert_eq!(list(&tags), "3 2");
        assert_eq!(act(&mut tags, Edit::Clear, &[]), 2);
        assert_eq!(act(&mut tags, Edit::Clear, &[]), 0);
    }

    #[test]
    fn a_block_moves_in_list_order() {
        let mut tags = Tags::default();
        let start = |tags: &mut Tags| {
            act(tags, Edit::Clear, &[]);
            act(tags, Edit::Add, &["1", "2", "3", "4", "5"]);
        };
        for (ids, target, want, count) in [
            (vec!["4"], Some("1"), "4 1 2 3 5", 1),
            (vec!["1"], Some("4"), "2 3 1 4 5", 1),
            (vec!["5", "2"], Some("4"), "1 3 2 5 4", 2),
            (vec!["2", "3"], Some("3"), "1 2 3 4 5", 0),
            (vec!["2", "4"], Some("4"), "1 3 2 4 5", 2),
            (vec!["1"], None, "2 3 4 5 1", 1),
            (vec!["1"], Some("gone"), "2 3 4 5 1", 1),
            (vec!["gone"], Some("2"), "1 2 3 4 5", 0),
        ] {
            start(&mut tags);
            assert_eq!(act(&mut tags, Edit::Move(target), &ids), count, "{ids:?} {target:?}");
            assert_eq!(list(&tags), want, "{ids:?} {target:?}");
        }
    }

    #[test]
    fn a_new_order_keeps_every_song_and_can_be_undone() {
        let mut tags = Tags::default();
        act(&mut tags, Edit::Add, &["1", "2", "3", "4"]);
        assert_eq!(act(&mut tags, Edit::Order, &["3", "1", "9", "3"]), 4);
        assert_eq!(list(&tags), "3 1 2 4");
        assert_eq!(act(&mut tags, Edit::Order, &["3", "1", "2", "4"]), 0);
        assert_eq!(act(&mut tags, Edit::Undo, &[]), 1);
        assert_eq!(list(&tags), "1 2 3 4");
        assert_eq!(act(&mut tags, Edit::Redo, &[]), 1);
        assert_eq!(list(&tags), "3 1 2 4");
        assert_eq!(act(&mut tags, Edit::Undo, &[]), 1);
        act(&mut tags, Edit::Add, &["5"]);
        assert_eq!(act(&mut tags, Edit::Redo, &[]), 0);
        assert_eq!(list(&tags), "1 2 3 4 5");
    }

    #[test]
    fn undo_brings_back_what_left_and_keeps_what_came() {
        let mut tags = Tags::default();
        act(&mut tags, Edit::Add, &["1", "2", "3"]);
        act(&mut tags, Edit::Move(Some("1")), &["3"]);
        act(&mut tags, Edit::Remove, &["1"]);
        act(&mut tags, Edit::Clear, &[]);
        act(&mut tags, Edit::Add, &["7", "2"]);
        assert_eq!(act(&mut tags, Edit::Undo, &[]), 1);
        assert_eq!(list(&tags), "3 2 7");
        assert_eq!(act(&mut tags, Edit::Undo, &[]), 1);
        assert_eq!(list(&tags), "3 1 2 7");
        assert_eq!(act(&mut tags, Edit::Undo, &[]), 1);
        assert_eq!(list(&tags), "1 2 3 7");
        assert_eq!(act(&mut tags, Edit::Undo, &[]), 0);
        for _ in 0..STEPS + 9 {
            act(&mut tags, Edit::Clear, &[]);
            act(&mut tags, Edit::Add, &["1"]);
        }
        assert_eq!(tags.past.len(), STEPS);
    }

    #[test]
    fn the_list_survives_a_restart() {
        let folder = Folder::new("restart");
        let (mut tags, state) = folder.open();
        assert_eq!((state, folder.names().len()), (0, 0));
        act(&mut tags, Edit::Add, &["12", "é \"q\"", "7"]);
        act(&mut tags, Edit::Move(None), &["12"]);
        let (again, state) = folder.open();
        assert_eq!((state, list(&again)), (0, list(&tags)));
        assert_eq!(folder.names(), [".tag-list.json.lock", "tag-list.json"]);
        assert_eq!(std::fs::metadata(folder.file()).unwrap().permissions().mode() & 0o777, 0o600);
        let mut empty = tags;
        act(&mut empty, Edit::Clear, &[]);
        assert_eq!(std::fs::read_to_string(folder.file()).unwrap(), r#"{"version":1,"tracks":[]}"#);
    }

    #[test]
    fn a_damaged_file_is_moved_aside() {
        for (n, bytes) in [&b"{\"version\":1,\"tracks\":[\"1\",\"2"[..], b"", b"[\"1\"]", b"{\"version\":1,\"tracks\":[1]}", b"\xff\xfe"].into_iter().enumerate() {
            let folder = Folder::new(&format!("damaged-{n}"));
            std::fs::write(folder.file(), bytes).unwrap();
            let (mut tags, state) = folder.open();
            assert_eq!((state, tags.ids.len()), (DAMAGED, 0));
            let names = folder.names();
            assert!(names.len() == 1 && names[0].starts_with("tag-list.damaged-"), "{names:?}");
            assert_eq!(std::fs::read(folder.0.join(&names[0])).unwrap(), bytes);
            act(&mut tags, Edit::Add, &["5"]);
            assert_eq!((list(&folder.open().0), folder.open().1), ("5".into(), 0));
        }
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_left_alone() {
        let folder = Folder::new("closed");
        let (mut tags, _) = folder.open();
        act(&mut tags, Edit::Add, &["1"]);
        std::fs::set_permissions(folder.file(), std::fs::Permissions::from_mode(0)).unwrap();
        let (mut tags, state) = folder.open();
        assert_eq!(state, 13);
        let (count, saved) = tags.apply(Edit::Add, &["2"]);
        assert_eq!((count, saved.unwrap_err().raw_os_error(), list(&tags)), (1, Some(13), "2".into()));
        std::fs::set_permissions(folder.file(), std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(list(&folder.open().0), "1");
    }

    #[test]
    fn a_failed_save_is_written_with_the_next_change() {
        let folder = Folder::new("full");
        let (mut tags, _) = folder.open();
        act(&mut tags, Edit::Add, &["1"]);
        std::fs::set_permissions(&folder.0, std::fs::Permissions::from_mode(0o500)).unwrap();
        let (count, saved) = tags.apply(Edit::Add, &["2"]);
        std::fs::set_permissions(&folder.0, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(count == 1 && saved.is_err() && list(&tags) == "1 2" && list(&folder.open().0) == "1");
        act(&mut tags, Edit::Add, &["3"]);
        assert_eq!(list(&folder.open().0), "1 2 3");
    }

    #[test]
    fn two_copies_keep_each_others_tracks() {
        let folder = Folder::new("copies");
        let (mut a, _) = folder.open();
        let (mut b, _) = folder.open();
        act(&mut a, Edit::Add, &["1", "2"]);
        act(&mut b, Edit::Add, &["3"]);
        act(&mut a, Edit::Remove, &["1"]);
        assert_eq!((list(&a), list(&folder.open().0)), ("2 3".into(), "2 3".into()));
    }

    #[test]
    fn the_bridge_reads_and_edits() {
        let folder = Folder::new("bridge");
        let path = folder.file();
        let path = path.as_os_str().as_bytes();
        unsafe {
            let (mut state, mut error, mut size) = (9, 9, 0);
            let tags = nu_studio_tags_open(path.as_ptr(), path.len(), &mut state);
            let edit = |edit, ids: &str, target: &str, error: &mut c_int| {
                nu_studio_tags_edit(tags, edit, ids.as_ptr(), ids.len(), target.as_ptr(), target.len(), error)
            };
            assert_eq!((state, edit(0, "4\n5\n6", "", &mut error), error), (0, 3, 0));
            assert_eq!(edit(2, "6", "4", &mut error), 1);
            assert_eq!(edit(9, "6", "4", &mut error), 0);
            let bytes = nu_studio_tags_read(tags, &mut size);
            assert_eq!(std::slice::from_raw_parts(bytes, size), b"6\n4\n5");
            assert_eq!((edit(3, "", "", &mut error), edit(4, "", "", &mut error)), (3, 3));
            nu_studio_tags_close(tags);
            nu_studio_tags_close(std::ptr::null_mut());
            assert_eq!(nu_studio_tags_edit(std::ptr::null_mut(), 0, std::ptr::null(), 0, std::ptr::null(), 0, std::ptr::null_mut()), 0);
            let loose = nu_studio_tags_open(std::ptr::null(), 0, std::ptr::null_mut());
            assert_eq!(nu_studio_tags_edit(loose, 0, b"1".as_ptr(), 1, std::ptr::null(), 0, std::ptr::null_mut()), 1);
            nu_studio_tags_close(loose);
        }
        assert_eq!(folder.names().len(), 2);
    }

    #[test]
    fn a_whole_library_tags_quickly() {
        let folder = Folder::new("whole");
        let ids: Vec<String> = (0..12_400).map(|n| (100_000_000 + n * 17).to_string()).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let (mut tags, _) = folder.open();
        let start = std::time::Instant::now();
        assert_eq!(act(&mut tags, Edit::Add, &ids), 12_400);
        let all = start.elapsed();
        let start = std::time::Instant::now();
        act(&mut tags, Edit::Add, &["1"]);
        println!("12400 tracks in {all:?}, one more in {:?}", start.elapsed());
        assert!(start.elapsed().as_millis() < 200);
    }
}
