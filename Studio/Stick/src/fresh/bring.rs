use crate::{
    files::Watch,
    hand::{self, Who},
    model::{broken, Fault, Result},
};
use rustix::fs::{self as at, Mode, OFlags};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::{darwin::fs::MetadataExt as _, unix::fs::{MetadataExt as _, PermissionsExt as _}},
    path::Path,
};

const BLOCK: usize = 1 << 20;

pub(super) fn unread(path: &Path) -> impl Fn(io::Error) -> Fault + '_ {
    |error| Fault::Source(path.to_owned(), error)
}

fn cloned(from: &Path, input: &File, to: &Path) -> io::Result<()> {
    let before = input.metadata()?;
    if before.st_flags() != 0 {
        return Err(io::ErrorKind::Unsupported.into());
    }
    let made = hand::cloned(input, to)?;
    let bare = || -> io::Result<()> {
        let after = input.metadata()?;
        if (after.ctime(), after.ctime_nsec(), after.len()) != (before.ctime(), before.ctime_nsec(), before.len()) {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, format!("{} changed", from.display())));
        }
        made.set_permissions(fs::Permissions::from_mode(0o600))?;
        let mut names = vec![0_u8; 64 * 1024];
        let size = at::flistxattr(&made, &mut names[..])?;
        for name in names[..size].split(|byte| *byte == 0).filter(|name| !name.is_empty()) {
            let _ = at::fremovexattr(&made, name);
        }
        Ok(())
    };
    bare().or_else(|error| hand::undo(Who::Copy, to, &made).and(Err(error)))
}

pub(super) fn created(path: &Path) -> io::Result<File> {
    hand::create(path)
}

fn copied(from: &Path, mut input: File, to: &Path, watch: &dyn Watch, told: &dyn Fn(u64)) -> Result<()> {
    let mut output = created(to)?;
    let mut block = vec![0; BLOCK];
    let mut done = 0;
    let mut whole = || -> Result<()> {
        loop {
            watch.check()?;
            let size = match input.read(&mut block) {
                Ok(0) => return Ok(()),
                Ok(size) => size,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(unread(from)(error)),
            };
            output.write_all(&block[..size])?;
            done += size as u64;
            told(done);
        }
    };
    let done = whole();
    if done.is_err() {
        let _ = hand::undo(Who::Copy, to, &output);
    }
    done
}

pub fn bring(from: &Path, to: &Path, watch: &dyn Watch, told: &dyn Fn(u64)) -> Result<u64> {
    let input = File::from(at::open(from, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty()).map_err(|error| unread(from)(error.into()))?);
    let size = input.metadata().map_err(unread(from))?.len();
    match cloned(from, &input, to) {
        Ok(()) => told(size),
        Err(_) => copied(from, input, to, watch, told)?,
    }
    let brought = fs::metadata(to)?.len();
    if brought != size {
        return broken(format!("{} changed while it was copied", from.display()));
    }
    Ok(size)
}
