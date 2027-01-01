#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    Refused(String),
    Failed(String),
    Settled,
}

pub type Res<T> = Result<T, Trouble>;

pub const DAMAGED: &str = "The library file is damaged or not from Rekordbox. Restore a backup in Rekordbox, then try again.";
pub const FULL: &str = "The disk is full. Free some space and try again.";
pub const GONE: &str = "The drive with your Rekordbox library does not answer. Connect it again and try again.";
pub const SEALED: &str = "The drive with your Rekordbox library is read only. Unlock it or move the library, then try again.";
const BARRED: &str = "macOS does not let this app use the Rekordbox library. Allow it under Privacy & Security in System Settings and try again.";
const SHARED: &str = "Another program is using the Rekordbox library. Close it and try again.";

impl Trouble {
    pub fn everywhere(&self) -> bool {
        match self {
            Trouble::Refused(why) | Trouble::Failed(why) => [DAMAGED, FULL, GONE, SEALED, BARRED, SHARED, crate::book::VERSION, crate::fault::MADE, crate::phrase::MISSING].contains(&why.as_str()),
            Trouble::Settled => true,
        }
    }
    pub fn why(self) -> String {
        match self {
            Trouble::Refused(why) | Trouble::Failed(why) => why,
            Trouble::Settled => String::new(),
        }
    }
}

pub fn refused<T>(why: impl Into<String>) -> Res<T> {
    Err(Trouble::Refused(why.into()))
}

pub fn failed<T>(why: impl Into<String>) -> Res<T> {
    Err(Trouble::Failed(why.into()))
}

pub fn need(ok: bool, why: &str) -> Res<()> {
    if ok {
        Ok(())
    } else {
        failed(why)
    }
}

impl From<std::io::Error> for Trouble {
    fn from(why: std::io::Error) -> Self {
        match why.raw_os_error() {
            Some(libc::ENOSPC) | Some(libc::EDQUOT) => Trouble::Refused(FULL.into()),
            Some(libc::EROFS) => Trouble::Refused(SEALED.into()),
            Some(libc::EACCES) | Some(libc::EPERM) => Trouble::Refused(BARRED.into()),
            Some(libc::EIO) | Some(libc::ENXIO) | Some(libc::ENODEV) | Some(libc::ESTALE) => Trouble::Refused(GONE.into()),
            _ => Trouble::Failed(why.to_string()),
        }
    }
}

impl From<rusqlite::Error> for Trouble {
    fn from(why: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        match why.sqlite_error_code() {
            Some(DiskFull) => Trouble::Refused(FULL.into()),
            Some(ReadOnly) => Trouble::Refused(SEALED.into()),
            Some(SystemIoFailure) => Trouble::Refused(GONE.into()),
            Some(DatabaseBusy) | Some(DatabaseLocked) => Trouble::Refused(SHARED.into()),
            Some(NotADatabase) | Some(DatabaseCorrupt) => Trouble::Failed(DAMAGED.into()),
            _ => Trouble::Failed(why.to_string()),
        }
    }
}

impl From<serde_json::Error> for Trouble {
    fn from(why: serde_json::Error) -> Self {
        Trouble::Failed(why.to_string())
    }
}
