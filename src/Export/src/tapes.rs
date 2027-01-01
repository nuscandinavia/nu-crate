use crate::{
    carry::{self, Target},
    device::{self, open_folder},
    finger, ledger,
    memory::{Memory, Tape},
    progress::{self, Progress},
    returns::zoned,
    stick::{Stick, HOLD},
    update::{self, Asked},
    whole::{self, State},
    Result,
};
use ::stick::{files, hand::{self, Draft, Kind, Seen, Who}, names::clean, sound};
use rustix::{
    fs::{self as at, AtFlags, FileType, FlockOperation, Mode, Stat},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    ffi::OsStr,
    fs::{self, File, FileTimes, Permissions},
    io::{self, Read, Seek, Write},
    os::{darwin::fs::{FileTimesExt, MetadataExt as _}, unix::fs::{MetadataExt, PermissionsExt}},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const FOLDERS: [&str; 4] = ["PIONEER REC", "PIONEER-REC", "PIONEER_REC", "Sessions"];
const KINDS: [&str; 8] = ["wav", "aif", "aiff", "flac", "mp3", "m4a", "aac", "ogg"];
const LEVELS: usize = 4;
const FIRST: i64 = 1_262_304_000;
const AHEAD: i64 = 300;
const RECENT: i64 = 120;
const STILL: Duration = Duration::from_secs(2);
const PART: &str = ".nu-tape-";
const NOTE: &str = "note";
const LONG: u64 = 1 << 24;
const WIDE: usize = 16;
const AWAY: u32 = 0x4000_0000;
const TWICE: &str = "The same recording is on this USB twice";
const COPIED: &str = "This recording was already copied";
const GROWING: &str = "Still being recorded";
const BROKEN: &str = "Not a finished recording";
const CUT: &str = "This recording was cut off";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Order {
    destination: PathBuf,
    usb_identity: Option<String>,
    folder: PathBuf,
    record: PathBuf,
    #[serde(default)]
    pub go: bool,
}

#[derive(Serialize)]
struct Made {
    path: PathBuf,
    at: Option<i64>,
    seconds: Option<f64>,
    bytes: u64,
}

#[derive(Serialize)]
struct Left {
    name: String,
    why: String,
}

#[derive(Default)]
struct Answer {
    made: Vec<Made>,
    left: Vec<Left>,
}

impl Answer {
    fn leave(&mut self, name: &str, why: impl Into<String>) {
        self.left.push(Left { name: name.to_owned(), why: why.into() });
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Look {
    node: u64,
    size: u64,
    time: (i64, i64),
    change: (i64, i64),
    born: i64,
}

impl From<&Stat> for Look {
    fn from(stat: &Stat) -> Self {
        Self { node: stat.st_ino, size: stat.st_size as u64, time: (stat.st_mtime, stat.st_mtime_nsec), change: (stat.st_ctime, stat.st_ctime_nsec), born: stat.st_birthtime }
    }
}

struct Found {
    path: String,
    kind: String,
    look: Look,
    at: Option<i64>,
    print: u64,
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

fn believable(time: i64) -> bool {
    (FIRST..=now() + AHEAD).contains(&time)
}

fn walk(folder: &File, above: &str, depth: usize, out: &mut Vec<Found>) -> Result<()> {
    let device = folder.metadata()?.dev();
    for entry in at::Dir::read_from(folder)? {
        progress::check()?;
        let entry = entry?;
        let Ok(name) = entry.file_name().to_str() else { continue };
        if name.starts_with('.') {
            continue;
        }
        let stat = match at::statat(folder, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) => stat,
            Err(Errno::NOENT) => continue,
            Err(error) => return Err(error.into()),
        };
        if stat.st_dev as u64 != device {
            continue;
        }
        let path = if above.is_empty() { name.to_owned() } else { format!("{above}/{name}") };
        match FileType::from_raw_mode(stat.st_mode) {
            FileType::Directory if depth < LEVELS && (depth > 0 || FOLDERS.iter().any(|own| own.eq_ignore_ascii_case(name))) => {
                walk(&open_folder(folder, OsStr::new(name))?, &path, depth + 1, out)?;
            }
            FileType::RegularFile if depth > 0 => {
                let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_ascii_lowercase()).unwrap_or_default();
                if KINDS.contains(&kind.as_str()) {
                    let look = Look::from(&stat);
                    out.push(Found { path, kind, look, at: [look.born, look.time.0].into_iter().find(|time| believable(*time)), print: 0 });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn seconds(path: &Path) -> Option<f64> {
    let facts = sound::look(path).ok()?;
    let frames = facts.frames.filter(|_| facts.rate > 0)?;
    Some((frames as f64 / f64::from(facts.rate) * 1000.).round() / 1000.)
}

fn opened(stick: &Stick, found: &Found) -> Result<File> {
    let file = stick.open_file(&found.path)?.ok_or("The recording is gone")?;
    if Look::from(&at::fstat(&file)?) != found.look {
        return Err(GROWING.into());
    }
    let _ = at::fcntl_nocache(&file, true);
    Ok(file)
}

fn known(stick: &Stick, found: &mut Found, memory: &Memory) -> Result<bool> {
    let place = crate::memory::place(&stick.key, &found.path);
    if believable(found.look.time.0) && memory.has(|tape| (tape.place, tape.size, tape.time) == (place, found.look.size, found.look.time.0)) {
        return Ok(true);
    }
    let mut file = opened(stick, found)?;
    let size = found.look.size;
    match whole::look(&found.kind, &file, size)? {
        State::Whole => {}
        State::Cut => return Err(CUT.into()),
        State::Broken => return Err(BROKEN.into()),
    }
    found.print = u64::from_str_radix(&finger::print(&mut file)?.hash[..16], 16)?;
    Ok(memory.has(|tape| (tape.print, tape.size) == (found.print, size) && zoned(tape.time - found.look.time.0)))
}

struct Copy<'a> {
    file: Option<File>,
    part: &'a mut Draft,
    room: u64,
    sum: String,
    wrote: &'a mut dyn FnMut(u64) -> Result<()>,
}

impl Target for Copy<'_> {
    fn begin(&mut self, _: usize) -> Result<File> {
        Ok(self.file.take().ok_or("The recording was already copied")?)
    }

    fn block(&mut self, _: usize, file: &mut File, data: &[u8]) -> Result<()> {
        progress::check()?;
        self.room = self.room.checked_sub(data.len() as u64).ok_or(GROWING)?;
        self.part.log(format!("{}\n", sum(data)).as_bytes())?;
        file.write_all(data)?;
        (self.wrote)(data.len() as u64)
    }

    fn done(&mut self, _: usize, _: &File, hash: &str) -> Result<()> {
        hash.clone_into(&mut self.sum);
        if self.room == 0 { Ok(()) } else { Err(GROWING.into()) }
    }
}

struct Home {
    folder: PathBuf,
    stage: PathBuf,
    record: File,
}

#[derive(Serialize, Deserialize)]
struct Note {
    node: (u64, u64),
    born: i64,
}

impl Note {
    fn line(file: &File) -> Result<Vec<u8>> {
        let look = hand::Look::of(file)?;
        let mut line = serde_json::to_vec(&Self { node: look.node, born: look.born })?;
        line.push(b'\n');
        Ok(line)
    }
}

fn sum(block: &[u8]) -> String {
    blake3::hash(block).to_hex()[..WIDE].to_owned()
}

fn unfinished(seen: &mut Seen, text: &str) -> Result<bool> {
    let known = text.lines().filter_map(|line| serde_json::from_str::<Note>(line).ok()).any(|note| (note.node, note.born) == (seen.look.node, seen.look.born));
    if !known || !hand::unlocked(seen) {
        return Ok(false);
    }
    seen.file.rewind()?;
    let mut sums = text.lines().filter(|line| line.len() == WIDE);
    loop {
        let mut block = Vec::with_capacity(carry::BLOCK);
        if (&seen.file).take(carry::BLOCK as u64).read_to_end(&mut block)? == 0 {
            return Ok(true);
        }
        if sums.next() != Some(sum(&block).as_str()) {
            return Ok(false);
        }
    }
}

fn sweep(folder: &Path) -> Result<()> {
    for (name, look) in hand::list(folder)? {
        let path = folder.join(&name);
        let named = name.to_string_lossy().starts_with(PART) && path.extension().is_some_and(|ext| ext == NOTE);
        if !named || look.kind != Kind::File || look.size > LONG {
            continue;
        }
        let Some(text) = hand::read(&path)?.and_then(|data| String::from_utf8(data).ok()) else { continue };
        let noted = text.lines().next().is_some_and(|line| serde_json::from_str::<Note>(line).is_ok());
        if noted && hand::gone(Who::Part, &path.with_extension("part"), &mut |seen, _| unfinished(seen, &text))? != hand::Answer::Kept {
            hand::gone(Who::Part, &path, &mut |seen, _| -> Result<bool> { Ok(seen.is(text.as_bytes())?) })?;
        }
    }
    Ok(())
}

impl Home {
    fn new(order: &Order, stick: &Stick, record: &Path) -> Result<Self> {
        let missing = || Asked("folder", "The folder for recordings was not found".into());
        let above = order.folder.parent().filter(|above| order.folder.is_absolute() && above.is_dir()).ok_or_else(missing)?;
        let name = order.folder.file_name().ok_or_else(missing)?;
        let there = order.folder.exists();
        let folder = if there { order.folder.canonicalize()? } else { above.canonicalize()?.join(name) };
        let near = if there { folder.as_path() } else { above };
        if !near.is_dir() || !there && above == Path::new("/Volumes") {
            return Err(missing().into());
        }
        let device = fs::metadata(near)?.dev();
        if device == fs::metadata(&stick.root)?.dev() && (stick.mounted || folder.starts_with(&stick.root)) {
            return Err("Choose a folder for recordings that is not on this USB".into());
        }
        if !there {
            hand::folder(&folder)?;
        }
        hand::folders(record)?;
        let own = hand::opened(record)?;
        let stage = if own.metadata()?.dev() == device { record.to_owned() } else { folder.clone() };
        sweep(&stage)?;
        Ok(Self { folder, stage, record: own })
    }

    fn lock(&self) -> Result<File> {
        let own = File::from(at::openat(&self.record, ".", device::dir_flags(), Mode::empty())?);
        while let Err(error) = at::flock(&own, FlockOperation::NonBlockingLockExclusive) {
            if !matches!(error, Errno::WOULDBLOCK | Errno::INTR) {
                return Err(error.into());
            }
            progress::check()?;
            std::thread::sleep(Duration::from_millis(25));
        }
        Ok(own)
    }

    fn free(&self) -> Result<u64> {
        let stats = at::statvfs(&self.folder)?;
        Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
    }

    fn there(&self, size: u64, sum: &str, stamp: &str) -> Result<bool> {
        for entry in fs::read_dir(&self.folder)? {
            let entry = entry?;
            let meta = entry.metadata()?;
            if !meta.is_file() || meta.len() != size || entry.file_name().to_string_lossy().starts_with(PART) {
                continue;
            }
            if meta.st_flags() & AWAY != 0 {
                if !stamp.is_empty() && entry.file_name().to_string_lossy().contains(stamp) {
                    return Ok(true);
                }
                continue;
            }
            let (mut file, mut hash, mut block) = (File::open(entry.path())?, blake3::Hasher::new(), vec![0; carry::BLOCK]);
            loop {
                progress::check()?;
                match file.read(&mut block)? {
                    0 => break,
                    n => hash.update(&block[..n]),
                };
            }
            if hash.finalize().to_hex().as_str() == sum {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

struct Taker<'a> {
    stick: &'a Stick,
    home: &'a Home,
    record: &'a Path,
    fresh: Vec<String>,
}

enum Took {
    Made(Made),
    Same(&'static str),
}

impl Taker<'_> {
    fn title(&self, found: &Found) -> (String, String) {
        let stamp = found.at.map(files::minute).unwrap_or_default();
        let name = if self.stick.name.trim().is_empty() { "USB".to_owned() } else { clean(&self.stick.name) };
        let file = found.path.rsplit('/').next().and_then(|file| file.rsplit_once('.')).map_or("Recording", |(stem, _)| stem);
        let title = if stamp.is_empty() { format!("{name} {}", clean(file)) } else { format!("{name} {stamp}") };
        (title, stamp)
    }

    fn take(&mut self, found: &Found, wrote: &mut dyn FnMut(u64) -> Result<()>) -> Result<Took> {
        self.stick.recheck()?;
        let source = opened(self.stick, found)?;
        let mut part = Draft::new(Who::Part, &self.home.stage, PART)?;
        part.log(&Note::line(&part.file)?)?;
        let mut copy = Copy { file: Some(part.file.try_clone()?), part: &mut part, room: found.look.size, sum: String::new(), wrote };
        carry::carry(0..1, &|_| Ok(Box::new(source.try_clone()?)), &mut copy)?;
        let sum = copy.sum;
        opened(self.stick, found)?;
        let (title, stamp) = self.title(found);
        let there = self.home.there(found.look.size, &sum, &stamp)?;
        let _lock = self.home.lock()?;
        let mut memory = Memory::read(self.record)?;
        let tape = Tape::new(&sum, &self.stick.key, &found.path, found.look.size, found.look.time.0, found.print)?;
        let same = if self.fresh.contains(&sum) {
            Some(TWICE)
        } else if there || memory.has(|own| own.sum == tape.sum) {
            Some(COPIED)
        } else {
            None
        };
        memory.add(tape);
        if let Some(why) = same {
            memory.store(self.record)?;
            return Ok(Took::Same(why));
        }
        part.file.set_permissions(Permissions::from_mode(0o644))?;
        let time = |seconds: i64| UNIX_EPOCH + Duration::from_secs(seconds as u64);
        if let Some(born) = found.at {
            let last = if believable(found.look.time.0) { found.look.time.0 } else { born };
            part.file.set_times(FileTimes::new().set_created(time(born)).set_modified(time(last)))?;
            part.log(&Note::line(&part.file)?)?;
        }
        part.file.sync_all()?;
        let path = self.publish(part, &title, &found.kind)?;
        self.fresh.push(sum);
        memory.store(self.record)?;
        Ok(Took::Made(Made { seconds: seconds(&path), path, at: found.at, bytes: found.look.size }))
    }

    fn publish(&self, mut part: Draft, title: &str, kind: &str) -> Result<PathBuf> {
        for n in 1..10_000 {
            let path = self.home.folder.join(if n == 1 { format!("{title}.{kind}") } else { format!("{title} ({n}).{kind}") });
            part = match part.place(&path)? {
                Ok(()) => {
                    File::open(&self.home.folder)?.sync_all()?;
                    return Ok(path);
                }
                Err(part) => part,
            };
        }
        Err("No free name for the recording".into())
    }
}

fn settled(stick: &Stick, new: Vec<Found>, start: Instant, answer: &mut Answer) -> Result<Vec<Found>> {
    if new.iter().any(|found| (found.look.time.0 - now()).abs() < RECENT || (found.look.change.0 - now()).abs() < RECENT) {
        while start.elapsed() < STILL {
            progress::check()?;
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let mut out = vec![];
    for found in new {
        match opened(stick, &found) {
            Ok(_) => out.push(found),
            Err(error) => answer.leave(&found.path, why(stick, error)?),
        }
    }
    Ok(out)
}

fn why(stick: &Stick, error: Box<dyn std::error::Error>) -> Result<String> {
    progress::check()?;
    let code = error.downcast_ref::<io::Error>().and_then(io::Error::raw_os_error).or_else(|| error.downcast_ref::<Errno>().map(|error| error.raw_os_error()));
    if fs::metadata(&stick.root).is_err() || stick.recheck().is_err() || matches!(code, Some(6 | 19)) {
        return Err(Asked("unplugged", "The USB was unplugged. Plug it in again to get the rest".into()).into());
    }
    match code {
        Some(28 | 69) => Err(Asked("room", "This Mac has no space left for recordings".into()).into()),
        Some(5) => Ok("This recording could not be read".into()),
        _ => Ok(error.to_string()),
    }
}

fn work(order: &Order, live: bool, answer: &mut Answer) -> Result<Value> {
    let record = ledger::real(&order.record)?;
    let start = Instant::now();
    let mut progress = Progress::new(live && order.go);
    let stick = Stick::still(&order.destination, order.usb_identity.as_deref())?;
    ledger::apart(&record, &stick.key)?;
    progress.send("reading", 0, 0, "", 0.);
    let root = File::from(at::open(&stick.root, device::dir_flags(), Mode::empty())?);
    let (mut all, mut new) = (vec![], Vec::<Found>::new());
    walk(&root, "", 0, &mut all)?;
    all.sort_by(|a, b| (a.at, &a.path).cmp(&(b.at, &b.path)));
    let memory = Memory::read(&record)?;
    for mut found in all {
        progress::check()?;
        match known(&stick, &mut found, &memory) {
            Ok(true) => {}
            Ok(false) if new.iter().any(|own| (own.print, own.look.size) == (found.print, found.look.size)) && !order.go => answer.leave(&found.path, TWICE),
            Ok(false) => new.push(found),
            Err(error) => answer.leave(&found.path, why(&stick, error)?),
        }
    }
    let list = |new: &[Found]| new.iter().map(|found| json!({"name": found.path, "at": found.at, "seconds": seconds(&stick.root.join(&found.path)), "bytes": found.look.size})).collect::<Vec<_>>();
    if !order.go {
        return Ok(json!({"key": stick.key, "name": stick.name, "new": list(&new)}));
    }
    if new.is_empty() {
        return Ok(json!({"key": stick.key, "name": stick.name}));
    }
    let home = Home::new(order, &stick, &record)?;
    let new = settled(&stick, new, start, answer)?;
    let total = new.iter().map(|found| found.look.size).sum::<u64>();
    let short = (total + HOLD).saturating_sub(home.free()?);
    if short > 0 {
        return Err(Asked("room", format!("Not enough room for the recordings on this Mac. {:.1} GB more is needed", (short as f64 / 1e9).max(0.1))).into());
    }
    let count = new.len();
    let mut taker = Taker { stick: &stick, home: &home, record: &record, fresh: vec![] };
    let mut before = 0;
    for (done, found) in new.iter().enumerate() {
        progress::check()?;
        let title = found.path.rsplit('/').next().unwrap_or_default();
        let part = |bytes: u64| (before + bytes) as f64 / total.max(1) as f64;
        progress.send("writing", done, count, title, part(0));
        let mut bytes = 0;
        let took = taker.take(found, &mut |more| {
            bytes += more;
            progress.send("writing", done, count, title, part(bytes));
            Ok(())
        });
        match took {
            Ok(Took::Made(made)) => answer.made.push(made),
            Ok(Took::Same(reason)) => answer.leave(&found.path, reason),
            Err(error) => answer.leave(&found.path, why(&stick, error)?),
        }
        before += found.look.size;
    }
    Ok(json!({"key": stick.key, "name": stick.name}))
}

pub fn run(order: &Order, live: bool) -> Value {
    let mut answer = Answer::default();
    let done = work(order, live, &mut answer).map_err(|error| {
        if error.is::<Asked>() || progress::canceled() || fs::metadata(&order.destination).is_ok() {
            return error;
        }
        Asked("unplugged", "The USB was unplugged. Plug it in again to get the rest".into()).into()
    });
    let mut out = update::reply(done);
    out["made"] = json!(answer.made);
    out["left"] = json!(answer.left);
    out
}
