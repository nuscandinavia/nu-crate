use crate::model::{Fault, Result};
use objc2_core_foundation::CFTimeZone;
use rustix::fs as at;
use std::{
    fs::File,
    io,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Preparing,
    Copying,
    Converting,
    Verifying,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub phase: Phase,
    pub song: usize,
    pub done: u64,
    pub total: u64,
}

pub trait Watch: Sync {
    fn stopped(&self) -> bool {
        false
    }

    fn step(&self, _step: Step) {}

    fn check(&self) -> Result<()> {
        if self.stopped() { Err(Fault::Stopped) } else { Ok(()) }
    }
}

pub struct Unwatched;

impl Watch for Unwatched {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv {
    pub fn of(bytes: &[u8]) -> u64 {
        let mut sum = Self::default();
        sum.add(bytes);
        sum.value()
    }

    pub fn add(&mut self, bytes: &[u8]) {
        self.0 = bytes.iter().fold(self.0, |sum, byte| (sum ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3));
    }

    pub fn value(self) -> u64 {
        self.0
    }
}

pub fn millis() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_millis() as i64
}

fn date(days: i64) -> String {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let part = (5 * rest + 2) / 153;
    let month = if part < 10 { part + 3 } else { part - 9 };
    let year = year + era * 400 + i64::from(month < 3);
    format!("{year:04}-{month:02}-{:02}", rest - (153 * part + 2) / 5 + 1)
}

pub fn instant(millis: i64) -> String {
    let seconds = millis.div_euclid(1000);
    let clock = seconds.rem_euclid(86_400);
    format!("{} {:02}:{:02}:{:02}.{:03} +00:00", date(seconds.div_euclid(86_400)), clock / 3600, clock / 60 % 60, clock % 60, millis.rem_euclid(1000))
}

pub fn now() -> String {
    instant(millis())
}

fn local(seconds: i64) -> i64 {
    const APPLE_EPOCH: i64 = 978_307_200;
    let away = CFTimeZone::system().map_or(0., |zone| zone.seconds_from_gmt((seconds - APPLE_EPOCH) as f64));
    seconds + away as i64
}

pub fn today() -> String {
    date(local(millis().div_euclid(1000)).div_euclid(86_400))
}

pub fn minute(seconds: i64) -> String {
    let here = local(seconds);
    let clock = here.rem_euclid(86_400);
    format!("{} {:02}.{:02}", date(here.div_euclid(86_400)), clock / 3600, clock / 60 % 60)
}

fn full(file: &File) -> io::Result<()> {
    loop {
        match at::fsync(file) {
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
            Ok(()) => break,
        }
    }
    match at::fcntl_fullfsync(file).map_err(|error| error.raw_os_error()) {
        Ok(()) => Ok(()),
        Err(5 | 25 | 45 | 102) => Ok(at::fsync(file)?),
        Err(other) => Err(io::Error::from_raw_os_error(other)),
    }
}

pub fn settle(file: &File) -> Result<()> {
    Ok(full(file)?)
}

pub fn settle_folder(folder: &Path) -> Result<()> {
    settle_held(&File::open(folder)?)
}

pub fn settle_held(folder: &File) -> Result<()> {
    match full(folder) {
        Err(error) if matches!(error.raw_os_error(), Some(45 | 102)) => Ok(()),
        other => Ok(other?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_written_as_text() {
        assert_eq!(instant(0), "1970-01-01 00:00:00.000 +00:00");
        assert_eq!(instant(951_782_399_999), "2000-02-28 23:59:59.999 +00:00");
        assert_eq!(instant(951_782_400_000), "2000-02-29 00:00:00.000 +00:00");
        assert_eq!(instant(1_798_224_305_042), "2026-12-25 18:45:05.042 +00:00");
        assert_eq!(instant(-1), "1969-12-31 23:59:59.999 +00:00");
        assert_eq!((now().len(), today().len()), (30, 10));
        let (summer, winter) = (minute(1_782_900_000), minute(1_798_224_305));
        assert_eq!((summer.len(), &summer[..8], &winter[..8]), (16, "2026-07-", "2026-12-"));
        assert_eq!(minute(1_798_224_305 + 60 * 60 * 24).split_once(' ').unwrap().1, winter.split_once(' ').unwrap().1);
    }

    #[test]
    fn the_old_sum_of_a_file() {
        assert_eq!(Fnv::of(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(Fnv::of(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(Fnv::of(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn a_file_is_flushed_for_good() {
        let room = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let path = room.path().join("a/b/c");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"x").unwrap();
        settle(&File::open(&path).unwrap()).unwrap();
        settle_folder(room.path()).unwrap();
    }
}
