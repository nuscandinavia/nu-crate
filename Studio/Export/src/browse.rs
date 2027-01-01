//! This command reads two player catalogs and checks SyncCore file metadata.
use crate::{
    device,
    lists::{self, Catalog},
    Result,
};
use ::stick::{hand, library, one};
use rustix::fs::{self as at, Mode, OFlags};
use serde_json::{json, Value};
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
};

const MAX_CATALOG: u64 = 512 * 1024 * 1024;
const LEGACY: &str = "export.pdb";
const ONE: &str = "exportLibrary.db";
const CORE: &str = "exportSyncCore.db";
const CORE_SIDECARS: [&str; 3] = [
    "exportSyncCore.db-wal",
    "exportSyncCore.db-shm",
    "exportSyncCore.db-journal",
];

pub(crate) fn catalog(dir: &File, name: &str) -> Result<Option<File>> {
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let file = match at::openat(dir, name, flags, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(rustix::io::Errno::NOENT) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let m = file.metadata()?;
    if !m.is_file() || m.dev() != dir.metadata()?.dev() || m.len() > MAX_CATALOG {
        return Err(format!("Invalid or oversized {name}").into());
    }
    Ok(Some(file))
}

fn stamp(file: &File) -> Result<(u64, u64, u64, i64, i64)> {
    let m = file.metadata()?;
    Ok((m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec()))
}

fn legacy(file: &File) -> Result<Catalog> {
    let mut data = Vec::new();
    file.take(MAX_CATALOG + 1).read_to_end(&mut data)?;
    if data.len() as u64 > MAX_CATALOG {
        return Err("Device Library exceeds 512 MiB".into());
    }
    lists::catalog(&library::read(&data)?)
}

fn quiescent(dir: &File) -> Result<()> {
    for sidecar in ["exportLibrary.db-wal", "exportLibrary.db-journal"] {
        if let Some(file) = catalog(dir, sidecar)? {
            if file.metadata()?.len() != 0 {
                return Err(
                    "OneLibrary has a pending journal. Close its writer and scan again".into(),
                );
            }
        }
    }
    Ok(())
}

fn newer(file: &File, dir: &File) -> Result<Catalog> {
    // Opening SQLite directly on removable media could create transient
    // sidecars. Inspect a private, non-shared local snapshot instead.
    quiescent(dir)?;
    let private = crate::private_folder(&crate::scratch()?, "nu-crate-inspect-")?;
    let path = private.path().join(ONE);
    let count = io::copy(
        &mut file.take(MAX_CATALOG + 1),
        &mut hand::create(&path)?,
    )?;
    if count == 0 || count != file.metadata()?.len() || count > MAX_CATALOG {
        return Err("Unreadable OneLibrary snapshot".into());
    }
    quiescent(dir)?;
    lists::catalog(&one::read(&path)?.library)
}

fn open_catalog_dir(root: &File) -> Result<File> {
    let pioneer = device::open_folder(root, OsStr::new("PIONEER"))?;
    device::open_folder(&pioneer, OsStr::new("rekordbox"))
}

pub fn list(path: &Path) -> Result<Value> {
    if !path.is_absolute() || path.canonicalize()? != path || path.parent().is_none() {
        return Err("Choose an absolute catalog root without links".into());
    }
    let usb = path.starts_with("/Volumes");
    if usb && path.parent() != Some(Path::new("/Volumes")) {
        return Err("Choose the root of the volume".into());
    }
    let root = File::from(at::open(path, device::dir_flags(), Mode::empty())?);
    let original = stamp(&root)?;
    let name = path
        .file_name()
        .ok_or("Missing folder name")?
        .to_string_lossy();
    if device::empty_except(&root, &[]).is_ok() {
        // Empty is a display state, never a write token. A fresh probe is
        // mandatory when the user actually confirms a device export.
        if !usb {
            crate::empty_local_folder(path)?;
        }
        return Ok(json!({"name":name, "format":"Empty", "tracks":0, "lists":[], "warnings":[]}));
    }
    let dir = open_catalog_dir(&root)
        .map_err(|_| "Choose a blank destination or a folder containing PIONEER/rekordbox")?;
    // Include SyncCore in both identity checks, even if only a sidecar is
    // present. Never parse it, open it with SQLite or treat it as a player DB.
    let names = [LEGACY, ONE, CORE].into_iter().chain(CORE_SIDECARS);
    let files = names
        .clone()
        .map(|name| catalog(&dir, name))
        .collect::<Result<Vec<_>>>()?;
    let before = files
        .iter()
        .map(|f| f.as_ref().map(stamp).transpose())
        .collect::<Result<Vec<_>>>()?;
    let old = files[0].as_ref().map(legacy).transpose();
    let new = files[1].as_ref().map(|f| newer(f, &dir)).transpose();
    let mut warnings = vec![];
    let core = files[2].is_some();
    let sidecars = files[3..].iter().any(Option::is_some);
    match (core, sidecars) {
        (true, false) => warnings.push("SyncCore detected. Its contents are unverified."),
        (true, true) => warnings.push("SyncCore sidecars detected. Recent changes may be missing."),
        (false, true) => warnings
            .push("SyncCore sidecars found without their database. The copy may be incomplete."),
        (false, false) => {}
    }
    let (format, library) = match (old, new) {
        (Ok(Some(a)), Ok(Some(b))) if a == b => ("Device Library + OneLibrary", b),
        (Ok(Some(_)), Ok(Some(b))) => {
            warnings.push("The two catalogs differ. Showing OneLibrary.");
            ("OneLibrary", b)
        }
        (Err(_), Ok(Some(b))) => {
            warnings.push("Device Library could not be read. Showing OneLibrary.");
            ("OneLibrary", b)
        }
        (Ok(Some(a)), Err(_)) => {
            warnings.push("OneLibrary could not be read. Showing Device Library.");
            ("Device Library", a)
        }
        (Ok(Some(a)), Ok(None)) => ("Device Library", a),
        (Ok(None), Ok(Some(b))) => ("OneLibrary", b),
        (Err(e), _) | (_, Err(e)) => return Err(e),
        _ if core || sidecars => {
            return Err(
                "Only SyncCore files found. Browsing requires export.pdb or exportLibrary.db."
                    .into(),
            )
        }
        _ => return Err("Missing device catalogs".into()),
    };
    // A device replacement or catalog update while reading invalidates the
    // complete result, including the fallback if only one catalog parsed.
    let current = File::from(at::open(path, device::dir_flags(), Mode::empty())?);
    let after = open_catalog_dir(&current)?;
    if stamp(&current)? != original || stamp(&after)? != stamp(&dir)? {
        return Err("Volume changed during scan. Refresh to retry".into());
    }
    for (i, leaf) in names.enumerate() {
        if catalog(&after, leaf)?.as_ref().map(stamp).transpose()? != before[i] {
            return Err("Catalog changed during scan. Refresh to retry".into());
        }
    }
    if library.unknown != 0 {
        warnings.push("Some tracks have no unique desktop ID.");
    }
    Ok(
        json!({"name":name, "format":format, "tracks":library.tracks,
        "lists":library.lists, "warnings":warnings}),
    )
}
