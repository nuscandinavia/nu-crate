use super::phrase::{GIVEN, MISSING, PHRASE};
use crate::model::{broken, Result};
use rusqlite::{Connection, OpenFlags};
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::{Mutex, Once},
    time::Duration,
};

const ROUNDS: u32 = 256_000;
const PBKDF2: u32 = 2;
const HMAC_SHA512: u32 = 5;

extern "C" {
    fn CCRandomGenerateBytes(bytes: *mut u8, size: usize) -> i32;
    fn CCKeyDerivationPBKDF(way: u32, phrase: *const u8, long: usize, salt: *const u8, wide: usize, hash: u32, rounds: u32, key: *mut u8, size: usize) -> i32;
}

type Salt = [u8; 16];

static KEYS: Mutex<Vec<(Salt, [u8; 32])>> = Mutex::new(vec![]);
static READY: Once = Once::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Read,
    Change,
    New(Salt),
}

fn key(salt: &Salt) -> [u8; 32] {
    let mut keys = KEYS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((_, key)) = keys.iter().find(|(known, _)| known == salt) {
        return *key;
    }
    let mut key = [0; 32];
    let done = unsafe { CCKeyDerivationPBKDF(PBKDF2, PHRASE.as_ptr(), PHRASE.len(), salt.as_ptr(), salt.len(), HMAC_SHA512, ROUNDS, key.as_mut_ptr(), key.len()) };
    assert_eq!(done, 0, "macOS refused to make a key");
    keys.push((*salt, key));
    key
}

pub fn warm(salt: &Salt) {
    key(salt);
}

pub fn fresh() -> Result<Salt> {
    let mut salt = [0; 16];
    if unsafe { CCRandomGenerateBytes(salt.as_mut_ptr(), salt.len()) } != 0 {
        return broken("macOS gave no random numbers");
    }
    Ok(salt)
}

pub fn salt(path: &Path) -> Result<Salt> {
    let mut salt = [0; 16];
    File::open(path)?.read_exact(&mut salt)?;
    Ok(salt)
}

fn unlock(db: &Connection, key: &[u8; 32], salt: &Salt) -> rusqlite::Result<()> {
    let hex: String = key.iter().chain(salt).map(|byte| format!("{byte:02x}")).collect();
    db.pragma_update(None, "key", format!("x'{hex}'"))
}

fn ready() {
    READY.call_once(|| {
        for _ in 0..200 {
            if Connection::open_in_memory().and_then(|db| unlock(&db, &[1; 32], &[1; 16]).and_then(|()| db.execute_batch("CREATE TABLE one(a)"))).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    });
}

pub fn settle(path: &Path) -> Result<()> {
    let db = open(path, Mode::Change)?;
    let kind: String = db.query_row("PRAGMA journal_mode", [], |row| row.get(0))?;
    let left: (i64, i64, i64) = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    if kind != "wal" || left != (0, 0, 0) {
        return broken("The newer library has changes that cannot be read. Eject the USB on the player and plug it in again");
    }
    db.close().map_err(|(_, error)| error)?;
    Ok(())
}

pub fn open(path: &Path, mode: Mode) -> Result<Connection> {
    if !GIVEN {
        return broken(MISSING);
    }
    let (flags, own) = match mode {
        Mode::Read => (OpenFlags::SQLITE_OPEN_READ_ONLY, salt(path)?),
        Mode::Change => (OpenFlags::SQLITE_OPEN_READ_WRITE, salt(path)?),
        Mode::New(own) => (OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE, own),
    };
    if &own == b"SQLite format 3\0" {
        return broken("The newer library is not encrypted");
    }
    ready();
    let db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    unlock(&db, &key(&own), &own)?;
    if db.query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| row.get::<_, i64>(0)).is_err() {
        return broken("The newer library cannot be opened");
    }
    db.set_prepared_statement_cache_capacity(64);
    Ok(db)
}
