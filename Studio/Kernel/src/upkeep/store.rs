use crate::journal::{exclusive, settled, BARRIER};
use crate::tags::aside;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub fn load<T: DeserializeOwned>(path: &Path, version: u64) -> io::Result<Option<T>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let found = serde_json::from_slice::<Value>(&bytes).ok().filter(|v| v["version"].as_u64() == Some(version));
    match found.and_then(|v| serde_json::from_value(v).ok()) {
        Some(value) => Ok(Some(value)),
        None => {
            aside(path)?;
            Ok(None)
        }
    }
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let draft = path.with_file_name(format!(".{name}-{}", std::process::id()));
    let written = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
        .and_then(|mut file| {
            file.write_all(&serde_json::to_vec(value)?)?;
            settled(&file, BARRIER)
        })
        .and_then(|()| std::fs::rename(&draft, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    written
}

pub fn change<T: DeserializeOwned + Serialize + Default>(path: &Path, version: u64, edit: impl FnOnce(&mut T) -> bool) -> io::Result<T> {
    let _lock = exclusive(path)?;
    let mut value: T = load(path, version)?.unwrap_or_default();
    if edit(&mut value) {
        save(path, &value)?;
    }
    Ok(value)
}
