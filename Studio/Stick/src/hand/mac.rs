use super::{chance, discard, exchange, moment, place, proven, remove, remove_folder, shift, Answer, Hands, Holder, Kind, Look, Moment, Place, Proof, Seen, Shift, Who, NO_LINKS};
use rustix::{
    fs::{self as at, AtFlags, CloneFlags, FlockOperation, Mode, OFlags, CWD},
    io::Errno,
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::File,
    io::{self, Read, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

const TRIES: usize = 8;
const MANY: usize = 64;
const HOLD: Holder = Holder { text: "NU CRATE puts a file back here", key: "nu-crate-back" };
const SIDES: [(&str, &[&[u8]]); 3] = [
    ("-journal", &[&[0xd9, 0xd5, 0x05, 0xf9, 0x20, 0xa1, 0x63, 0xd7]]),
    ("-wal", &[&[0x37, 0x7f, 0x06, 0x82], &[0x37, 0x7f, 0x06, 0x83]]),
    ("-shm", &[&[0x18, 0xe2, 0x2d, 0x00], &[0x00, 0x2d, 0xe2, 0x18], &[0; 8]]),
];

thread_local! {
    static RENAMED: RefCell<Vec<PathBuf>> = const { RefCell::new(vec![]) };
}

static ROOMS: Mutex<BTreeMap<PathBuf, BTreeMap<PathBuf, Look>>> = Mutex::new(BTreeMap::new());

fn rooms() -> MutexGuard<'static, BTreeMap<PathBuf, BTreeMap<PathBuf, Look>>> {
    ROOMS.lock().unwrap_or_else(|held| held.into_inner())
}

fn here<T, E: From<io::Error>>(at: &Place, work: impl FnOnce(&mut Hands<E>) -> Result<T, E>) -> Result<T, E> {
    let mut spot = || Ok(at.beside(format!(".nu-out-{}-{}", chance(), at.name.to_string_lossy()))?);
    work(&mut Hands { spot: &mut spot, told: &mut |_| Ok(()), holder: HOLD })
}

fn found(path: &Path) -> io::Result<Option<Place>> {
    match Place::mac(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        at => at.map(Some),
    }
}

pub fn there(path: &Path) -> io::Result<bool> {
    Ok(found(path)?.map_or(Ok(None), |at| at.look())?.is_some())
}

pub fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let Some(mut seen) = found(path)?.map_or(Ok(None), |at| at.open())? else { return Ok(None) };
    let mut data = Vec::with_capacity(seen.look.size as usize);
    seen.file.read_to_end(&mut data)?;
    Ok(Some(data))
}

pub fn opened(path: &Path) -> io::Result<File> {
    Ok(at::open(path, OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC | NO_LINKS, Mode::empty())?.into())
}

pub fn list(path: &Path) -> io::Result<Vec<(OsString, Look)>> {
    let folder = opened(path)?;
    let mut out = vec![];
    for entry in at::Dir::read_from(&folder)? {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if ![".", ".."].contains(&name.to_str().unwrap_or_default()) {
            out.push((name.to_owned(), at::statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW)?.into()));
        }
    }
    Ok(out)
}

pub fn gone<E: From<io::Error>>(who: Who, path: &Path, ours: Proof<E>) -> Result<Answer, E> {
    let Some(at) = found(path)? else { return Ok(Answer::Nothing) };
    here(&at, |hands| remove(who, &at, hands, ours)).map(|out| out.answer)
}

fn empty_folder(who: Who, at: &Place, known: Option<&Look>) -> io::Result<Answer> {
    here(at, |hands| remove_folder(who, at, known, hands)).map(|out| out.answer)
}

pub fn gone_folder(who: Who, path: &Path) -> io::Result<Answer> {
    found(path)?.map_or(Ok(Answer::Nothing), |at| empty_folder(who, &at, None))
}

pub fn aside(who: Who, path: &Path, word: &str) -> io::Result<Option<PathBuf>> {
    let from = Place::mac(path)?;
    set_aside(who, &from, &from, word)
}

pub fn renamed() -> Vec<PathBuf> {
    RENAMED.take()
}

fn set_aside(who: Who, from: &Place, home: &Place, word: &str) -> io::Result<Option<PathBuf>> {
    let (stem, ext) = (home.path.file_stem().unwrap_or_default(), home.path.extension());
    for n in 1.. {
        let mut name = OsString::from(stem);
        name.push(format!(".{word}-{n}"));
        if let Some(ext) = ext {
            name.push(".");
            name.push(ext);
        }
        let to = home.beside(name)?;
        moment(who, Moment::Seen, from)?;
        match shift(who, from, &to, None)? {
            Shift::Done => {
                RENAMED.with_borrow_mut(|all| all.push(to.path.clone()));
                return Ok(Some(to.path));
            }
            Shift::Missing => return Ok(None),
            Shift::Taken => {}
        }
    }
    Ok(None)
}

fn yielded(who: Who, at: &Place) -> io::Result<Option<PathBuf>> {
    if at.look()?.is_none() && at.strange_pair()? {
        let pair = at.pair()?;
        return set_aside(who, &pair, &pair, "other");
    }
    set_aside(who, at, at, "other")
}

pub struct Draft {
    pub file: File,
    who: Who,
    at: Place,
    note: Option<(Place, File, Vec<u8>)>,
    landed: bool,
}

impl Draft {
    pub fn new(who: Who, folder: &Path, start: &str) -> io::Result<Self> {
        loop {
            let at = Place::mac(&folder.join(format!("{start}{}.part", chance())))?;
            let Some(file) = at.fresh()? else { continue };
            at::flock(&file, FlockOperation::NonBlockingLockExclusive)?;
            return Ok(Self { file, who, at, note: None, landed: false });
        }
    }

    pub fn log(&mut self, text: &[u8]) -> io::Result<()> {
        if self.note.is_none() {
            let place = self.at.beside(self.at.path.with_extension("note").file_name().unwrap_or_default())?;
            let file = place.fresh()?.ok_or(io::ErrorKind::AlreadyExists)?;
            self.note = Some((place, file, vec![]));
        }
        if let Some((_, file, all)) = &mut self.note {
            file.write_all(text)?;
            all.extend(text);
        }
        Ok(())
    }

    pub fn path(&self) -> &Path {
        self.at.path()
    }

    pub fn place(mut self, to: &Path) -> io::Result<std::result::Result<(), Self>> {
        if !self.at.look()?.is_some_and(|now| Look::of(&self.file).is_ok_and(|own| own.still(&now))) {
            return Err(io::Error::other("A file that NU CRATE was writing was replaced by another program"));
        }
        match place(self.who, &self.at, &Place::mac(to)?, &HOLD)? {
            Shift::Done => {
                self.landed = true;
                Ok(Ok(()))
            }
            Shift::Taken => Ok(Err(self)),
            Shift::Missing => Err(io::ErrorKind::NotFound.into()),
        }
    }

    pub fn land<E: From<io::Error>>(mut self, to: &Path, ours: Proof<E>) -> Result<Option<PathBuf>, E> {
        let other = over(self.who, &self.at, &Place::mac(to)?, &mut |seen, _| Ok(seen.made(&self.file)?), ours)?;
        self.landed = true;
        Ok(other)
    }
}

fn over<E: From<io::Error>>(who: Who, from: &Place, to: &Place, new: Proof<E>, old: Proof<E>) -> Result<Option<PathBuf>, E> {
    let mut other = None;
    for _ in 0..MANY {
        if proven(from, new, false)?.is_none() {
            return Err(io::Error::other("A file that NU CRATE was writing was replaced by another program").into());
        }
        match place(who, from, to, &HOLD)? {
            Shift::Done => return Ok(other),
            Shift::Missing => return Err(io::Error::from(io::ErrorKind::NotFound).into()),
            Shift::Taken => {}
        }
        if proven(to, old, false)?.is_none() {
            other = yielded(who, to)?.or(other);
            continue;
        }
        moment(who, Moment::Seen, to)?;
        match exchange(from, to)? {
            Some(true) => {}
            Some(false) => continue,
            None => {
                gone(who, &to.path, old)?;
                continue;
            }
        }
        moment(who, Moment::Taken, to)?;
        if discard(who, from, old)? == Answer::Kept {
            other = set_aside(who, from, to, "other")?.or(other);
        }
        moment(who, Moment::Done, to)?;
        return Ok(other);
    }
    Err(io::Error::other(format!("Another program keeps writing to {}", to.path.display())).into())
}

pub fn replace<E: From<io::Error>>(who: Who, from: &Path, to: &Path, new: Proof<E>, old: Proof<E>) -> Result<Option<PathBuf>, E> {
    over(who, &Place::mac(from)?, &Place::mac(to)?, new, old)
}

impl Drop for Draft {
    fn drop(&mut self) {
        if !self.landed {
            let _ = undo(self.who, self.at.path(), &self.file);
        }
        if let Some((place, _, text)) = &self.note {
            let _ = gone::<io::Error>(self.who, place.path(), &mut |seen, _| seen.is(text));
        }
    }
}

pub fn store<E: From<io::Error>>(who: Who, path: &Path, data: &[u8], firm: bool, ours: Proof<E>) -> Result<Option<PathBuf>, E> {
    let folder = path.parent().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    home(who, folder)?;
    let mut draft = Draft::new(who, folder, ".nu-")?;
    draft.file.write_all(data)?;
    if firm {
        draft.file.sync_all()?;
    } else {
        flushed(&draft.file)?;
    }
    let other = draft.land(path, ours)?;
    if firm {
        opened(folder)?.sync_all()?;
    } else {
        flushed(&opened(folder)?)?;
    }
    Ok(other)
}

pub fn flushed(file: &File) -> io::Result<()> {
    Ok(at::fsync(file)?)
}

pub fn undo(who: Who, path: &Path, file: &File) -> io::Result<Answer> {
    gone(who, path, &mut |seen, _| seen.made(file))
}

pub fn land_folder(who: Who, from: &Path, to: &Path, known: &Look) -> io::Result<()> {
    let [from, to] = [from, to].map(Place::mac);
    let (from, to) = (from?, to?);
    moment(who, Moment::Seen, &to)?;
    if !to.look()?.is_some_and(|now| known.one(&now)) || to.strange_pair()? {
        return Err(io::Error::other("The folder for the export was replaced by another program"));
    }
    at::renameat(&from.folder, &from.name, &to.folder, &to.name)?;
    moment(who, Moment::Done, &to)
}

pub fn moved(who: Who, from: &Path, to: &Path) -> io::Result<bool> {
    match place(who, &Place::mac(from)?, &Place::mac(to)?, &HOLD)? {
        Shift::Done => Ok(true),
        Shift::Taken => Ok(false),
        Shift::Missing => Err(io::ErrorKind::NotFound.into()),
    }
}

pub fn append(path: &Path, fresh: bool) -> io::Result<File> {
    let flags = OFlags::RDWR | OFlags::APPEND | OFlags::CLOEXEC | NO_LINKS;
    let make = if fresh { OFlags::CREATE } else { OFlags::empty() };
    Ok(at::open(path, flags | make, Mode::RUSR | Mode::WUSR)?.into())
}

pub fn look(path: &Path) -> io::Result<Look> {
    Place::mac(path)?.look()?.ok_or_else(|| io::ErrorKind::NotFound.into())
}

fn note(path: &Path, look: Look) {
    if let Some((_, files)) = rooms().range_mut(..=path.to_owned()).rev().find(|(room, _)| path.starts_with(room)) {
        files.insert(path.to_owned(), look);
    }
}

pub fn create(path: &Path) -> io::Result<File> {
    let file = Place::mac(path)?.fresh()?.ok_or(io::ErrorKind::AlreadyExists)?;
    note(path, Look::of(&file)?);
    Ok(file)
}

pub fn cloned(input: &File, path: &Path) -> io::Result<File> {
    let place = Place::mac(path)?;
    at::fclonefileat(input, &place.folder, &place.name, CloneFlags::NOFOLLOW)?;
    let made = place.open()?.ok_or(io::ErrorKind::NotFound)?;
    note(path, made.look);
    Ok(made.file)
}

pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    create(path)?.write_all(data)
}

pub fn adopt(path: &Path) -> io::Result<()> {
    let look = Place::mac(path)?.look()?.ok_or(io::ErrorKind::NotFound)?;
    note(path, look);
    Ok(())
}

fn under(path: &Path) -> io::Result<Place> {
    if let Some(at) = found(path)? {
        return Ok(at);
    }
    folders(path.parent().ok_or(io::ErrorKind::NotFound)?)?;
    Place::mac(path)
}

fn stands(at: &Place) -> io::Result<bool> {
    Ok(at.look()?.is_some_and(|now| now.kind == Kind::Folder))
}

pub fn folder(path: &Path) -> io::Result<bool> {
    Ok(under(path)?.folder(Mode::from_raw_mode(0o777))? == Shift::Done)
}

pub fn folders(path: &Path) -> io::Result<()> {
    let at = under(path)?;
    if stands(&at)? {
        return Ok(());
    }
    if folder(path)? {
        return adopt(path);
    }
    if stands(&at)? { Ok(()) } else { Err(io::ErrorKind::AlreadyExists.into()) }
}

pub fn home(who: Who, path: &Path) -> io::Result<()> {
    let at = under(path)?;
    for _ in 0..TRIES {
        if stands(&at)? {
            return Ok(());
        }
        moment(who, Moment::Seen, &at)?;
        if folder(path)? {
            return Ok(());
        }
        if !stands(&at)? {
            yielded(who, &at)?;
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub fn side_file(path: &str, data: &[u8]) -> bool {
    let heads = SIDES.iter().find(|(end, _)| path.ends_with(end)).map(|(_, heads)| heads);
    data.is_empty() || heads.is_none_or(|heads| heads.iter().any(|known| data.starts_with(known)))
}

fn made_by_sqlite(seen: &mut Seen, heads: &[&[u8]]) -> io::Result<bool> {
    let mut head = vec![];
    (&seen.file).take(8).read_to_end(&mut head)?;
    Ok(head.is_empty() || heads.iter().any(|known| head.starts_with(known)))
}

pub struct Room {
    path: PathBuf,
    look: Look,
}

impl Room {
    pub fn new(parent: &Path, start: &str) -> io::Result<Self> {
        let parent = parent.canonicalize()?;
        loop {
            let path = parent.join(format!("{start}{}", chance()));
            match at::mkdirat(CWD, &path, Mode::RWXU) {
                Ok(()) => {}
                Err(Errno::EXIST) => continue,
                Err(error) => return Err(error.into()),
            }
            let look = Place::mac(&path)?.look()?.ok_or(io::ErrorKind::NotFound)?;
            rooms().insert(path.clone(), BTreeMap::new());
            return Ok(Self { path, look });
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn forget(self) {
        rooms().remove(&self.path);
    }

    fn clear(&self, files: &BTreeMap<PathBuf, Look>) -> io::Result<()> {
        let own = |place: &Place| Ok::<_, io::Error>(place.look()?.is_some_and(|now| self.look.one(&now)));
        if !own(&Place::mac(&self.path)?)? {
            return Ok(());
        }
        for (path, look) in files.iter().rev() {
            let Ok(place) = Place::mac(path) else { continue };
            if look.kind == Kind::Folder {
                empty_folder(Who::Room, &place, Some(look))?;
                continue;
            }
            let ours = || Ok::<_, io::Error>(place.look()?.is_some_and(|now| now.kind == Kind::File && look.node == now.node && now.born <= look.born));
            if ours()? {
                moment(Who::Room, Moment::Seen, &place)?;
                if ours()? {
                    place.unlink()?;
                }
            }
            if path.extension().is_some_and(|ext| ext == "db") {
                for (end, heads) in SIDES {
                    let mut name = place.name.clone();
                    name.push(end);
                    discard::<io::Error>(Who::Room, &place.beside(name)?, &mut |seen, _| Ok(seen.look.born >= look.born && made_by_sqlite(seen, heads)?))?;
                }
            }
        }
        empty_folder(Who::Room, &Place::mac(&self.path)?, Some(&self.look)).map(|_| ())
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let files = rooms().remove(&self.path);
        if let Some(files) = files {
            let _ = self.clear(&files);
        }
    }
}

pub fn unlocked(seen: &Seen) -> bool {
    at::flock(&seen.file, FlockOperation::NonBlockingLockExclusive).is_ok()
}
