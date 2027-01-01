use rustix::{
    fd::OwnedFd,
    fs::{self as at, AtFlags, FileType, Mode, OFlags, RenameFlags, CWD},
    io::Errno,
};
use std::{
    cell::{Cell, RefCell},
    ffi::{CStr, OsStr, OsString},
    fs::{File, FileTimes},
    hash::{BuildHasher, Hasher},
    io::{self, Read, Seek, Write},
    os::{darwin::fs::FileTimesExt, unix::ffi::OsStrExt},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

mod mac;
mod pair;

pub use mac::{adopt, append, aside, cloned, create, flushed, folder, folders, gone, gone_folder, home, land_folder, list, look, side_file, moved, opened, read, renamed, replace, store, there, undo, unlocked, write, Draft, Room};
pub use pair::clear as clear_pair;
use pair::common;

const NO_LINKS: OFlags = OFlags::from_bits_retain(0x2000_0000);
const SECOND: i64 = 1_000_000_000;

macro_rules! callers {
    ($($name:ident)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Who { $($name),* }
        pub const CALLERS: &[Who] = &[$(Who::$name),*];
    };
}

callers! {
    Gone Wipe Late Park Renew Place Parked New Slot Journal Next Last Holder Spare Return Folder NewFolder Pair Aside Stage Check
    Record Pending Damaged Marker Trail Note Fresh Backup OldBackup Part Sheet Copy Room Export
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Moment {
    Seen,
    Reserved,
    Taken,
    Done,
}

pub type Hook = Box<dyn FnMut(Who, Moment, &Path) -> io::Result<()>>;

thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
    static PLAIN: Cell<bool> = const { Cell::new(false) };
    static PACE: Cell<Option<fn(&Path) -> io::Result<()>>> = const { Cell::new(None) };
}

pub fn trial(hook: Option<Hook>) {
    HOOK.set(hook);
}

pub fn plain(on: bool) {
    PLAIN.set(on);
}

pub fn pace(step: Option<fn(&Path) -> io::Result<()>>) {
    PACE.set(step);
}

fn moment(who: Who, moment: Moment, at: &Place) -> io::Result<()> {
    if let Some(step) = PACE.get() {
        step(&at.path)?;
    }
    let hook = HOOK.take();
    let Some(mut hook) = hook else { return Ok(()) };
    let said = hook(who, moment, &at.path);
    HOOK.with_borrow_mut(|own| {
        own.get_or_insert(hook);
    });
    said
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub kind: Kind,
    pub node: (u64, u64),
    pub size: u64,
    pub time: i64,
    pub born: i64,
}

impl From<at::Stat> for Look {
    fn from(stat: at::Stat) -> Self {
        let kind = match FileType::from_raw_mode(stat.st_mode) {
            FileType::RegularFile => Kind::File,
            FileType::Directory => Kind::Folder,
            _ => Kind::Other,
        };
        Self {
            kind,
            node: (stat.st_dev as u64, stat.st_ino),
            size: stat.st_size as u64,
            time: stat.st_mtime * SECOND + stat.st_mtime_nsec,
            born: stat.st_birthtime * SECOND + stat.st_birthtime_nsec,
        }
    }
}

impl Look {
    pub fn of(file: &File) -> io::Result<Self> {
        Ok(at::fstat(file)?.into())
    }

    pub fn still(&self, now: &Self) -> bool {
        self.one(now) && (self.size, self.time) == (now.size, now.time)
    }

    pub fn one(&self, now: &Self) -> bool {
        let bare = self.kind == Kind::File && (self.size == 0 || now.size == 0);
        (self.kind, self.born) == (now.kind, now.born) && (bare || self.node == now.node)
    }
}

pub fn sign(key: &str) -> i64 {
    let hash = blake3::hash(key.as_bytes());
    let part = hash.as_bytes()[..4].iter().fold(0_i64, |sum, byte| sum << 8 | i64::from(*byte));
    946_771_200 + 2 * (part % (1 << 28))
}

pub fn signed(file: &File, key: &str) -> io::Result<()> {
    dated(file, sign(key))
}

pub fn dated(file: &File, seconds: i64) -> io::Result<()> {
    let time = UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64);
    file.set_times(FileTimes::new().set_created(time).set_modified(time))
}

pub struct Seen {
    pub file: File,
    pub look: Look,
}

impl Seen {
    pub fn signed(&self, key: &str) -> bool {
        self.look.born == sign(key) * SECOND
    }

    pub fn untouched(&self, key: &str) -> bool {
        self.look.size == 0 && self.signed(key) && self.look.time == self.look.born
    }

    pub fn text(&mut self, most: u64) -> io::Result<Option<Vec<u8>>> {
        if self.look.size > most {
            return Ok(None);
        }
        self.file.rewind()?;
        let mut data = Vec::with_capacity(self.look.size as usize);
        (&self.file).take(most + 1).read_to_end(&mut data)?;
        Ok((data.len() as u64 <= most).then_some(data))
    }

    pub fn is(&mut self, text: &[u8]) -> io::Result<bool> {
        Ok(self.look.size == text.len() as u64 && self.text(self.look.size)?.as_deref() == Some(text))
    }

    pub fn made(&self, file: &File) -> io::Result<bool> {
        Ok(Look::of(file)?.still(&self.look))
    }
}

pub type Proof<'a, E> = &'a mut dyn FnMut(&mut Seen, bool) -> Result<bool, E>;

pub struct Place {
    folder: OwnedFd,
    name: OsString,
    path: PathBuf,
    pairs: bool,
}

fn absent<T>(found: rustix::io::Result<T>) -> io::Result<Option<T>> {
    match found {
        Ok(value) => Ok(Some(value)),
        Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn format(folder: &OwnedFd) -> Option<Vec<u8>> {
    let info = at::fstatfs(folder).ok()?;
    Some(unsafe { CStr::from_ptr(info.f_fstypename.as_ptr()) }.to_bytes().to_vec())
}

fn paired(folder: &OwnedFd) -> bool {
    matches!(format(folder).as_deref(), Some(b"msdos" | b"exfat"))
}

impl Place {
    fn new(root: impl rustix::fd::AsFd, path: &Path, links: OFlags, pairs: Option<bool>) -> io::Result<Option<Self>> {
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_owned();
        let up = path.parent().filter(|up| !up.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let Some(folder) = absent(at::openat(root, up, OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC | links, Mode::empty()))? else { return Ok(None) };
        let pairs = pairs.unwrap_or_else(|| paired(&folder));
        Ok(Some(Self { folder, name, path: path.to_owned(), pairs }))
    }

    pub fn on(root: &File, path: &str, pairs: bool) -> io::Result<Option<Self>> {
        Self::new(root, Path::new(path), NO_LINKS, Some(pairs))
    }

    pub fn mac(path: &Path) -> io::Result<Self> {
        Self::new(CWD, path, NO_LINKS, None)?.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    pub fn beside(&self, name: impl AsRef<OsStr>) -> io::Result<Self> {
        let name = name.as_ref();
        Ok(Self { folder: self.folder.try_clone()?, name: name.to_owned(), path: self.path.with_file_name(name), pairs: self.pairs })
    }

    pub fn pair(&self) -> io::Result<Self> {
        let mut name = OsString::from("._");
        name.push(&self.name);
        self.beside(name)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn look(&self) -> io::Result<Option<Look>> {
        Ok(absent(at::statat(&self.folder, &self.name, AtFlags::SYMLINK_NOFOLLOW))?.map(Look::from))
    }

    pub fn above(&self) -> io::Result<Look> {
        Ok(at::fstat(&self.folder)?.into())
    }

    pub fn open(&self) -> io::Result<Option<Seen>> {
        if self.look()?.is_none_or(|look| look.kind != Kind::File) {
            return Ok(None);
        }
        let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let Some(file) = absent(at::openat(&self.folder, &self.name, flags, Mode::empty()))?.map(File::from) else { return Ok(None) };
        let look = Look::of(&file)?;
        Ok((look.kind == Kind::File).then_some(Seen { file, look }))
    }

    pub fn fresh(&self) -> io::Result<Option<File>> {
        if self.strange_pair()? {
            return Ok(None);
        }
        let flags = OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        match at::openat(&self.folder, &self.name, flags, Mode::RUSR | Mode::WUSR) {
            Ok(file) => Ok(Some(file.into())),
            Err(Errno::EXIST) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn new_folder(&self) -> io::Result<Shift> {
        self.folder(Mode::RWXU)
    }

    fn folder(&self, mode: Mode) -> io::Result<Shift> {
        if self.strange_pair()? {
            return Ok(Shift::Taken);
        }
        match at::mkdirat(&self.folder, &self.name, mode) {
            Ok(()) => Ok(Shift::Done),
            Err(Errno::EXIST) => Ok(Shift::Taken),
            Err(error) => Err(error.into()),
        }
    }

    pub fn strange_pair(&self) -> io::Result<bool> {
        if !self.pairs || self.name.as_bytes().starts_with(b"._") {
            return Ok(false);
        }
        let pair = self.pair()?;
        Ok(pair.look()?.is_some() && !pair.open()?.map_or(Ok(false), |mut seen| common(&mut seen))?)
    }

    fn unlink(&self) -> io::Result<()> {
        absent(at::unlinkat(&self.folder, &self.name, AtFlags::empty())).map(|_| ())
    }
}

pub struct Holder<'a> {
    pub text: &'a str,
    pub key: &'a str,
}

impl Holder<'_> {
    pub fn ours(&self, seen: &mut Seen) -> io::Result<bool> {
        Ok(seen.is(self.text.as_bytes())? || seen.untouched(self.key))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shift {
    Done,
    Taken,
    Missing,
}

fn missing(from: &Place) -> io::Result<Shift> {
    if from.look()?.is_none() { Ok(Shift::Missing) } else { Err(io::ErrorKind::NotFound.into()) }
}

fn reserve(who: Who, to: &Place, holder: &Holder) -> io::Result<bool> {
    let Some(mut file) = to.fresh()? else { return Ok(false) };
    signed(&file, holder.key)?;
    file.write_all(holder.text.as_bytes())?;
    drop(file);
    moment(who, Moment::Reserved, to)?;
    Ok(to.open()?.map_or(Ok(false), |mut seen| seen.is(holder.text.as_bytes()))?)
}

fn release(to: &Place, holder: Option<&Holder>) -> io::Result<()> {
    let Some(holder) = holder else { return Ok(()) };
    if to.strange_pair()? {
        return Ok(());
    }
    if to.open()?.map_or(Ok(false), |mut seen| holder.ours(&mut seen))? { to.unlink() } else { Ok(()) }
}

pub fn shift(who: Who, from: &Place, to: &Place, holder: Option<&Holder>) -> io::Result<Shift> {
    if to.strange_pair()? {
        return Ok(Shift::Taken);
    }
    if !PLAIN.get() {
        match at::renameat_with(&from.folder, &from.name, &to.folder, &to.name, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(Shift::Done),
            Err(Errno::EXIST) => return Ok(Shift::Taken),
            Err(Errno::NOENT) => return missing(from),
            Err(Errno::NOTSUP | Errno::OPNOTSUPP | Errno::INVAL | Errno::NOSYS) => {}
            Err(error) => return Err(error.into()),
        }
    }
    let Some(look) = from.look()? else { return Ok(Shift::Missing) };
    let holder = holder.filter(|_| look.kind != Kind::Folder);
    let free = match holder {
        Some(holder) => reserve(who, to, holder)?,
        None => to.look()?.is_none(),
    };
    if !free {
        return Ok(Shift::Taken);
    }
    if to.strange_pair()? {
        return release(to, holder).map(|()| Shift::Taken);
    }
    match at::renameat(&from.folder, &from.name, &to.folder, &to.name) {
        Ok(()) => Ok(Shift::Done),
        Err(Errno::NOENT) => release(to, holder).and_then(|()| missing(from)),
        Err(Errno::EXIST | Errno::NOTEMPTY | Errno::ISDIR | Errno::NOTDIR) => release(to, holder).map(|()| Shift::Taken),
        Err(error) => release(to, holder).and(Err(error.into())),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Nothing,
    Done,
    Kept,
    Moved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Out,
    Back,
}

pub struct Hands<'a, E> {
    pub spot: &'a mut dyn FnMut() -> Result<Place, E>,
    pub told: &'a mut dyn FnMut(Turn) -> Result<(), E>,
    pub holder: Holder<'a>,
}

fn proven<E: From<io::Error>>(at: &Place, proof: Proof<E>, last: bool) -> Result<Option<Seen>, E> {
    let Some(mut seen) = at.open()? else { return Ok(None) };
    Ok(if proof(&mut seen, last)? { Some(seen) } else { None })
}

fn holds<E: From<io::Error>>(at: &Place, proof: Proof<E>) -> Result<Option<Look>, E> {
    Ok(proven(at, proof, true)?.map(|seen| seen.look))
}

pub fn take<E: From<io::Error>>(who: Who, from: &Place, to: Option<&Place>, hands: &mut Hands<E>, proof: Proof<E>) -> Result<(Answer, Option<(Place, Look)>), E> {
    if proven(from, proof, false)?.is_none() {
        return Ok((if from.look()?.is_some() { Answer::Kept } else { Answer::Nothing }, None));
    }
    let hold = match to {
        Some(to) => to.beside(&to.name)?,
        None => (hands.spot)()?,
    };
    moment(who, Moment::Seen, from)?;
    match shift(who, from, &hold, None) {
        Ok(Shift::Done) => {}
        Ok(Shift::Missing) => return Ok((Answer::Nothing, None)),
        Ok(Shift::Taken) => return Err(io::Error::from(io::ErrorKind::AlreadyExists).into()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Ok((Answer::Kept, None)),
        Err(error) => return Err(error.into()),
    }
    (hands.told)(Turn::Out)?;
    moment(who, Moment::Taken, from)?;
    if let Some(look) = holds(&hold, proof)? {
        return Ok((Answer::Done, Some((hold, look))));
    }
    Ok((back(who, &hold, from, hands)?, None))
}

pub fn back<E: From<io::Error>>(who: Who, hold: &Place, from: &Place, hands: &mut Hands<E>) -> Result<Answer, E> {
    Ok(match shift(who, hold, from, Some(&hands.holder))? {
        Shift::Done => {
            (hands.told)(Turn::Back)?;
            Answer::Kept
        }
        Shift::Taken => Answer::Moved,
        Shift::Missing => Answer::Nothing,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub answer: Answer,
    pub pair: Answer,
}

impl Out {
    pub fn done(self) -> bool {
        matches!(self.answer, Answer::Done | Answer::Nothing)
    }
}

fn part<E: From<io::Error>>(who: Who, hold: &Place, from: &Place, hands: &Hands<E>) -> io::Result<Answer> {
    if !hold.strange_pair()? {
        return Ok(Answer::Nothing);
    }
    Ok(match shift(who, &hold.pair()?, &from.pair()?, Some(&hands.holder))? {
        Shift::Done => Answer::Kept,
        Shift::Taken => Answer::Moved,
        Shift::Missing => Answer::Nothing,
    })
}

pub fn remove<E: From<io::Error>>(who: Who, from: &Place, hands: &mut Hands<E>, proof: Proof<E>) -> Result<Out, E> {
    let (answer, held) = take(who, from, None, hands, proof)?;
    let mut out = Out { answer, pair: Answer::Nothing };
    let Some((hold, look)) = held else { return Ok(out) };
    out.pair = part(who, &hold, from, hands)?;
    if out.pair != Answer::Moved {
        if !hold.look()?.is_some_and(|now| look.still(&now)) {
            out.answer = back(who, &hold, from, hands)?;
            return Ok(out);
        }
        match hold.unlink() {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => out.answer = back(who, &hold, from, hands)?,
            other => other?,
        }
    }
    moment(who, Moment::Done, from)?;
    Ok(out)
}

pub fn place(who: Who, from: &Place, to: &Place, holder: &Holder) -> io::Result<Shift> {
    moment(who, Moment::Seen, to)?;
    let done = shift(who, from, to, Some(holder))?;
    if done == Shift::Done {
        moment(who, Moment::Done, to)?;
    }
    Ok(done)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trade {
    Held,
    Over,
    Kept,
}

fn exchange(from: &Place, to: &Place) -> io::Result<Option<bool>> {
    if PLAIN.get() || format(&to.folder).as_deref() != Some(b"apfs") {
        return Ok(None);
    }
    match at::renameat_with(&from.folder, &from.name, &to.folder, &to.name, RenameFlags::EXCHANGE) {
        Ok(()) => Ok(Some(true)),
        Err(Errno::NOENT) => Ok(Some(false)),
        Err(Errno::NOTSUP | Errno::OPNOTSUPP | Errno::INVAL | Errno::NOSYS) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub fn trade<E: From<io::Error>>(who: Who, from: &Place, to: &Place, old: Proof<E>) -> Result<Trade, E> {
    if to.strange_pair()? || proven(to, old, false)?.is_none() {
        return Ok(Trade::Kept);
    }
    moment(who, Moment::Seen, to)?;
    let done = match exchange(from, to)? {
        Some(true) => Trade::Held,
        Some(false) => return Ok(Trade::Kept),
        None => {
            let Some(look) = holds(to, old)? else { return Ok(Trade::Kept) };
            moment(who, Moment::Reserved, to)?;
            if to.strange_pair()? || !to.look()?.is_some_and(|now| look.still(&now)) {
                return Ok(Trade::Kept);
            }
            at::renameat(&from.folder, &from.name, &to.folder, &to.name).map_err(io::Error::from)?;
            Trade::Over
        }
    };
    moment(who, Moment::Done, to)?;
    Ok(done)
}

pub fn discard<E: From<io::Error>>(who: Who, at: &Place, proof: Proof<E>) -> Result<Answer, E> {
    let Some(look) = holds(at, proof)? else {
        return Ok(if at.look()?.is_some() { Answer::Kept } else { Answer::Nothing });
    };
    moment(who, Moment::Seen, at)?;
    if at.strange_pair()? || !at.look()?.is_some_and(|now| look.still(&now)) {
        return Ok(Answer::Kept);
    }
    match at.unlink() {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Ok(Answer::Kept),
        other => other?,
    }
    moment(who, Moment::Done, at)?;
    Ok(Answer::Done)
}

fn filled(at: &Place) -> io::Result<bool> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let Some(folder) = absent(at::openat(&at.folder, &at.name, flags, Mode::empty()))? else { return Ok(true) };
    for entry in at::Dir::read_from(&folder)? {
        if !matches!(entry?.file_name().to_bytes(), b"." | b"..") {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn remove_folder<E: From<io::Error>>(who: Who, at: &Place, known: Option<&Look>, hands: &mut Hands<E>) -> Result<Out, E> {
    let mut out = Out { answer: Answer::Nothing, pair: Answer::Nothing };
    let Some(look) = at.look()? else { return Ok(out) };
    let empty = |at: &Place| -> io::Result<bool> { Ok(at.look()?.is_some_and(|now| now.kind == Kind::Folder && look.one(&now)) && !filled(at)?) };
    out.answer = Answer::Kept;
    if !known.is_none_or(|known| known.one(&look)) || !empty(at)? {
        return Ok(out);
    }
    let hold = (hands.spot)()?;
    moment(who, Moment::Seen, at)?;
    match shift(who, at, &hold, None) {
        Ok(Shift::Done) => {}
        Ok(Shift::Missing) => return Ok(Out { answer: Answer::Nothing, ..out }),
        Ok(Shift::Taken) => return Err(io::Error::from(io::ErrorKind::AlreadyExists).into()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Ok(out),
        Err(error) => return Err(error.into()),
    }
    (hands.told)(Turn::Out)?;
    moment(who, Moment::Taken, at)?;
    out.pair = part(who, &hold, at, hands)?;
    if out.pair != Answer::Moved && empty(&hold)? {
        match at::unlinkat(&hold.folder, &hold.name, AtFlags::REMOVEDIR) {
            Ok(()) => {
                moment(who, Moment::Done, at)?;
                return Ok(Out { answer: Answer::Done, ..out });
            }
            Err(Errno::NOTEMPTY | Errno::EXIST | Errno::NOTDIR | Errno::ACCESS | Errno::PERM | Errno::BUSY | Errno::INVAL) => {}
            Err(error) => return Err(io::Error::from(error).into()),
        }
    }
    out.answer = back(who, &hold, at, hands)?;
    Ok(out)
}

pub fn make_folder(who: Who, at: &Place) -> io::Result<Shift> {
    moment(who, Moment::Seen, at)?;
    let made = at.new_folder()?;
    if made == Shift::Done {
        clear_pair(at)?;
    }
    Ok(made)
}

pub fn chance() -> String {
    format!("{:016x}", std::hash::RandomState::new().build_hasher().finish())
}
