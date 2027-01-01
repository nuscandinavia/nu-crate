use crate::db;
use crate::trouble::{refused, Res};
use serde_json::Value;
use std::ffi::{c_int, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

static COPY: AtomicBool = AtomicBool::new(false);

pub fn user() -> PathBuf {
    std::env::var_os("HOME").filter(|h| !h.is_empty()).map(PathBuf::from).unwrap_or_else(|| "/".into())
}

pub fn home() -> PathBuf {
    user().join("Library/Pioneer/rekordbox")
}

pub fn backups() -> PathBuf {
    std::env::var_os("NU_BACKUPS").filter(|h| !h.is_empty()).map(PathBuf::from).unwrap_or_else(|| user().join("Library/Application Support/NU CRATE/Backups"))
}

pub fn real(path: &Path) -> PathBuf {
    if let Ok(path) = path.canonicalize() {
        return path;
    }
    match (path.parent(), path.file_name()) {
        (Some(up), Some(name)) if !up.as_os_str().is_empty() => real(up).join(name),
        _ => std::env::current_dir().unwrap_or_default().join(path),
    }
}

pub fn copied() -> bool {
    COPY.load(Ordering::Relaxed)
}

pub fn as_copy(library: &Path) -> Res<()> {
    let library = real(library);
    if [home(), self::library()].iter().any(|own| real(own) == library) {
        return refused("This is the library Rekordbox uses, not a copy.");
    }
    COPY.store(true, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
pub fn stand_in() {
    COPY.store(true, Ordering::Relaxed);
}

fn plain(folder: PathBuf) -> Option<PathBuf> {
    let folder = if folder.extension().is_some_and(|e| e == "db") { folder.parent()?.to_path_buf() } else { folder };
    (folder.is_absolute() && !folder.components().any(|c| c == Component::ParentDir)).then_some(folder)
}

fn chosen() -> Option<PathBuf> {
    let all: Vec<PathBuf> = ["rekordbox7", "rekordbox6"].iter().filter_map(|version| named(version)).collect();
    all.iter().find(|folder| folder.join("master.db").is_file()).or(all.first()).cloned()
}

fn named(version: &str) -> Option<PathBuf> {
    let text = std::fs::read(user().join("Library/Application Support/Pioneer").join(version).join("rekordbox3.settings")).ok()?;
    let text = String::from_utf8_lossy(&text);
    let tag = text.split('<').filter(|t| t.starts_with("VALUE ") && t.contains(r#"name="masterDbDirectory""#)).last()?;
    let found = tag.split_once(r#" val=""#)?.1.split_once('"')?.0;
    plain(crate::xml::plain(found).ok()?.trim().into())
}

fn setting(name: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(user().join("Library/Application Support/Pioneer/rekordboxAgent/storage/options.json")).ok()?;
    let all: Value = serde_json::from_str(&text).ok()?;
    let found = all.get("options")?.as_array()?.iter().find(|o| o.get(0).and_then(Value::as_str) == Some(name))?.get(1)?.as_str().filter(|p| p.starts_with('/'))?.to_string();
    Some(PathBuf::from(found))
}

#[derive(Clone, Debug)]
pub enum Found {
    Here(PathBuf),
    Away(PathBuf),
    Lost(PathBuf),
    Old,
    None,
}

impl Found {
    pub fn trouble(&self) -> Option<String> {
        Some(match self {
            Found::Here(_) => return None,
            Found::Away(folder) => format!("The drive with your Rekordbox library is not connected. Connect it and try again. The library is in {}.", folder.display()),
            Found::Lost(folder) => format!("Your Rekordbox library is not in {} any more. Open Rekordbox once, quit it and try again.", folder.display()),
            Found::Old => OLD.into(),
            Found::None => NONE.into(),
        })
    }
}

fn judged(folder: PathBuf) -> Found {
    if folder.join("master.db").is_file() {
        Found::Here(folder)
    } else if unplugged(&folder) {
        Found::Away(folder)
    } else if folder.join("datafile.edb").is_file() {
        Found::Old
    } else if real(&folder) != real(&home()) {
        Found::Lost(folder)
    } else {
        Found::None
    }
}

pub fn library() -> PathBuf {
    chosen().or_else(|| setting("db-path").and_then(plain)).unwrap_or_else(home)
}

pub fn find(library: Option<PathBuf>) -> Found {
    judged(library.unwrap_or_else(self::library))
}

pub fn share(library: &Path) -> PathBuf {
    let own = library.join("share");
    if own.is_dir() || copied() {
        return own;
    }
    if let Some(root) = setting("analysis-data-root-path").filter(|p| p.is_dir()) {
        return root;
    }
    db::look(&library.join("master.db")).ok().and_then(|con| kept(&con).ok().flatten()).filter(|p| p.is_dir()).unwrap_or(own)
}

pub fn kept(con: &rusqlite::Connection) -> Res<Option<PathBuf>> {
    let mut seen = std::collections::BTreeMap::<String, usize>::new();
    for row in db::rows(con, "select Path, rb_local_path from contentFile where not rb_local_deleted and rb_local_path<>'' and Path<>'' order by rowid desc limit 500", &[])? {
        let (path, whole) = (row.text("Path"), row.text("rb_local_path"));
        if let Some(root) = whole.strip_suffix(&path).filter(|r| r.starts_with('/')) {
            *seen.entry(root.to_string()).or_default() += 1;
        }
    }
    Ok(seen.into_iter().max_by_key(|(_, n)| *n).map(|(root, _)| root.into()))
}

pub fn direct(library: &Path) -> Res<()> {
    if ["master.db", "master.db-wal", "master.db-shm", "master.db-journal", crate::xml::TREE].iter().any(|name| library.join(name).is_symlink()) {
        return refused("The Rekordbox library is made of links to files elsewhere. NU CRATE can read it, but not change it.");
    }
    wanted(library)
}

pub fn wanted(library: &Path) -> Res<()> {
    match std::fs::metadata(library.join("master.db-journal")) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Ok(m) if m.len() == 0 => {}
        _ => return refused("Rekordbox has an unfinished transaction. Open Rekordbox, quit it and try again."),
    }
    match judged(library.into()).trouble() {
        Some(why) => refused(why),
        None => Ok(()),
    }
}

fn unplugged(folder: &Path) -> bool {
    let mut parts = folder.components().skip(1);
    parts.next().is_some_and(|p| p.as_os_str() == "Volumes") && parts.next().is_some_and(|name| !Path::new("/Volumes").join(name).is_dir())
}

pub const NONE: &str = "No Rekordbox library was found. Open Rekordbox 6 or 7 once, then try again.";
pub const OLD: &str = "This library is from Rekordbox 5. Open Rekordbox 6 or 7 once, let it take over your library, then try again.";

extern "C" {
    fn proc_listallpids(buffer: *mut c_void, size: c_int) -> c_int;
    fn proc_name(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
    fn proc_listpidspath(kind: u32, info: u32, path: *const libc::c_char, flags: u32, buffer: *mut c_void, size: c_int) -> c_int;
}

fn name(pid: c_int) -> String {
    let mut text = [0u8; 256];
    let n = unsafe { proc_name(pid, text.as_mut_ptr().cast(), 256) };
    String::from_utf8_lossy(&text[..n.max(0) as usize]).into_owned()
}

fn everyone() -> Vec<c_int> {
    let mut all = vec![0; 16384];
    let n = unsafe { proc_listallpids(all.as_mut_ptr().cast(), (all.len() * 4) as c_int) };
    all.truncate(n.max(0) as usize);
    all
}

fn wanted_name() -> String {
    #[cfg(feature = "faults")]
    if let Ok(name) = std::env::var("NU_REKORDBOX") {
        return name.to_lowercase();
    }
    "rekordbox".into()
}

pub fn running() -> Option<bool> {
    let word = wanted_name();
    let own = unsafe { libc::getpid() };
    let names: Vec<String> = everyone().into_iter().filter(|p| *p != own).map(|p| name(p).to_lowercase()).filter(|n| n.contains(&word)).collect();
    if names.is_empty() {
        None
    } else {
        Some(names.iter().any(|n| !n.contains("agent")))
    }
}

pub fn holder(path: &Path) -> Option<String> {
    let text = CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut pids = vec![0 as c_int; 256];
    let n = unsafe { proc_listpidspath(1, 0, text.as_ptr(), 2, pids.as_mut_ptr().cast(), (pids.len() * 4) as c_int) };
    let own = unsafe { libc::getpid() };
    pids.truncate((n.max(0) as usize / 4).min(256));
    pids.into_iter().find(|p| *p > 0 && *p != own).map(name)
}

pub fn closed() -> Res<()> {
    shut("publish")
}

pub fn shut(then: &str) -> Res<()> {
    if copied() {
        return Ok(());
    }
    match running() {
        Some(true) => return refused(format!("Quit Rekordbox first, then {then}.")),
        Some(false) => return refused(format!("A part of Rekordbox still runs in the background. Quit “rekordboxAgent” in Activity Monitor, then {then}.")),
        None => {}
    }
    Ok(())
}

pub fn free(library: &Path) -> Res<()> {
    let path = library.join("master.db");
    for wait in [0, 150, 350, 700] {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        if holder(&path).is_none() {
            return Ok(());
        }
    }
    match holder(&path) {
        Some(who) if !who.is_empty() => refused(format!("“{who}” is using the Rekordbox library. Quit it and try again.")),
        Some(_) => refused("Another program is using the Rekordbox library. Quit it and try again."),
        None => Ok(()),
    }
}
