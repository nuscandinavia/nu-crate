use super::{Kernel, Rack, KERNEL};
use serde_json::{json, Value};
use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::ffi::{c_char, CStr, CString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::unix::{ffi::OsStrExt, fs::FileExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const SIZE: usize = 1 << 19;
const NOTES: usize = 1 << 10;
const LANES: usize = super::DECKS;
const HEAD: u64 = 54;
const FULL: u64 = 6;
const LIMIT: u64 = 4_200_000_000;
const SPARE: u64 = 96 << 20;

type Pair = [f32; 2];

#[derive(Clone, Copy, Default)]
struct Note {
    at: u64,
    skip: u64,
    rate: f64,
    frames: u32,
    lanes: [(u32, f32); LANES],
}

#[derive(Default)]
struct Window {
    frames: u32,
    skip: u64,
    lanes: [(u32, f64); LANES],
}

pub(super) struct Tape {
    data: Vec<UnsafeCell<Pair>>,
    written: AtomicU64,
    read: AtomicU64,
    on: AtomicBool,
    rate: AtomicU64,
    lost: AtomicU64,
    notes: Vec<UnsafeCell<Note>>,
    noted: AtomicU64,
    seen: AtomicU64,
    window: UnsafeCell<Window>,
    session: Mutex<Option<Arc<Session>>>,
}

unsafe impl Sync for Tape {}
unsafe impl Send for Tape {}

impl Tape {
    pub(super) fn new(rate: f64) -> Self {
        Tape {
            data: (0..SIZE).map(|_| UnsafeCell::new([0.; 2])).collect(),
            written: AtomicU64::new(0),
            read: AtomicU64::new(0),
            on: AtomicBool::new(false),
            rate: AtomicU64::new(rate.to_bits()),
            lost: AtomicU64::new(0),
            notes: (0..NOTES).map(|_| UnsafeCell::new(Note::default())).collect(),
            noted: AtomicU64::new(0),
            seen: AtomicU64::new(0),
            window: UnsafeCell::new(Window::default()),
            session: Mutex::new(None),
        }
    }

    fn rate(&self) -> f64 {
        f64::from_bits(self.rate.load(Acquire))
    }

    fn state(&self) -> (u64, u64, f64) {
        loop {
            let (written, noted, rate) = (self.written.load(Acquire), self.noted.load(Acquire), self.rate());
            if self.noted.load(Acquire) == noted {
                return (written, noted, rate);
            }
        }
    }

    pub(super) fn turn(&self, rate: f64) {
        if self.on.load(Relaxed) && rate != self.rate() {
            self.note();
        }
        self.rate.store(rate.to_bits(), Release);
    }

    fn note(&self) {
        let window = unsafe { &mut *self.window.get() };
        let noted = self.noted.load(Relaxed);
        if noted - self.seen.load(Acquire) < NOTES as u64 {
            let frames = window.frames;
            let share = 1. / (2 * frames.max(1)) as f64;
            let note = Note {
                at: self.written.load(Relaxed),
                skip: window.skip,
                rate: self.rate(),
                frames,
                lanes: window.lanes.map(|(tag, power)| (tag, (power * share) as f32)),
            };
            unsafe { *self.notes[noted as usize % NOTES].get() = note };
            self.noted.store(noted + 1, Release);
            window.skip = 0;
        }
        window.frames = 0;
        window.lanes = [(0, 0.); LANES];
    }

    pub(super) fn push(&self, left: &[f32], right: &[f32], lanes: [(u32, f64); LANES]) {
        if !self.on.load(Acquire) {
            return;
        }
        let at = self.written.load(Relaxed);
        let window = unsafe { &mut *self.window.get() };
        if at + left.len() as u64 - self.read.load(Acquire) > SIZE as u64 {
            self.lost.fetch_add(left.len() as u64, Relaxed);
            window.skip += left.len() as u64;
            return;
        }
        if window.skip > 0 {
            self.note();
            if window.skip > 0 {
                self.lost.fetch_add(left.len() as u64, Relaxed);
                window.skip += left.len() as u64;
                return;
            }
        }
        for (i, (l, r)) in left.iter().zip(right).enumerate() {
            unsafe { *self.data[(at as usize + i) % SIZE].get() = [*l, *r] };
        }
        self.written.store(at + left.len() as u64, Release);
        window.frames += left.len() as u32;
        for (own, (tag, power)) in window.lanes.iter_mut().zip(lanes) {
            if own.0 != tag {
                *own = (tag, 0.);
            }
            own.1 += power;
        }
        if window.frames as f64 >= 0.1 * self.rate() {
            self.note();
        }
    }
}

struct Session {
    phase: AtomicU32,
    cause: AtomicU32,
    stop: AtomicBool,
    frames: AtomicU64,
    rate: f64,
    levels: [AtomicU32; 2],
    peak: AtomicU32,
    room: AtomicU64,
    tracks: AtomicU32,
    report: Mutex<Value>,
}

const RUNNING: u32 = 1;
const DONE: u32 = 2;
const DISK: u32 = 1;
const FAILED: u32 = 2;

type Names = HashMap<u32, [String; 3]>;

fn names() -> &'static Mutex<Names> {
    static NAMES: OnceLock<Mutex<Names>> = OnceLock::new();
    NAMES.get_or_init(Default::default)
}

#[repr(C)]
#[derive(Default)]
struct Volume {
    size: u64,
    unit: u64,
    blocks: u32,
    free: u32,
    left: u32,
    files: [u32; 3],
    id: u64,
    flags: u64,
    name: u64,
}

extern "C" {
    fn statvfs(path: *const c_char, out: *mut Volume) -> i32;
    fn renamex_np(from: *const c_char, to: *const c_char, flags: u32) -> i32;
}

fn room(folder: &Path) -> Option<u64> {
    let path = CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut volume = Volume::default();
    (unsafe { statvfs(path.as_ptr(), &mut volume) } == 0).then(|| volume.left as u64 * volume.unit)
}

fn header(frames: u64, rate: f64) -> [u8; HEAD as usize] {
    let bytes = (frames * FULL) as u32;
    let mut out = [0; HEAD as usize];
    let mut put = |at: usize, data: &[u8]| out[at..at + data.len()].copy_from_slice(data);
    put(0, b"FORM");
    put(4, &(bytes + HEAD as u32 - 8).to_be_bytes());
    put(8, b"AIFFCOMM");
    put(16, &18u32.to_be_bytes());
    put(20, &2u16.to_be_bytes());
    put(22, &(frames as u32).to_be_bytes());
    put(26, &24u16.to_be_bytes());
    let power = rate.log2().floor() as i32;
    put(28, &((16383 + power) as u16).to_be_bytes());
    put(30, &((rate / 2f64.powi(power) * 2f64.powi(63)) as u64).to_be_bytes());
    put(38, b"SSND");
    put(42, &(bytes + 8).to_be_bytes());
    out
}

struct Reel {
    file: File,
    pending: Option<File>,
    path: PathBuf,
    rate: f64,
    frames: u64,
    marked: u64,
    synced: u64,
    confirmed: Arc<AtomicU64>,
    from: u64,
    bytes: Vec<u8>,
    busy: Arc<AtomicBool>,
}

impl Reel {
    fn new(path: PathBuf, rate: f64, from: u64) -> io::Result<Self> {
        let file = OpenOptions::new().write(true).read(true).create_new(true).open(&path)?;
        let pending = file.write_all_at(&header(0, rate), 0)
            .and_then(|_| (from == 0).then(|| crate::history::pending(&path)).transpose())
            .inspect_err(|_| { let _ = fs::remove_file(&path); })?;
        Ok(Reel {
            file, pending, path, rate, frames: 0, marked: 0, synced: 0, confirmed: Arc::default(), from,
            bytes: vec![], busy: Arc::default(),
        })
    }

    fn write(&mut self, pairs: &[Pair]) -> io::Result<()> {
        self.bytes.clear();
        for x in pairs.iter().flatten() {
            let value = (*x as f64 * 8388608.).round().clamp(-8388608., 8388607.) as i32;
            self.bytes.extend_from_slice(&value.to_be_bytes()[1..]);
        }
        self.file.write_all_at(&self.bytes, HEAD + self.frames * FULL)?;
        self.frames += pairs.len() as u64;
        if self.marked == 0 || self.frames - self.marked >= self.rate as u64 {
            self.mark()?;
        }
        if self.frames - self.synced >= 5 * self.rate as u64 {
            self.synced = self.frames;
            self.sync();
        }
        Ok(())
    }

    fn mark(&mut self) -> io::Result<()> {
        self.file.write_all_at(&header(self.frames, self.rate), 0)?;
        self.marked = self.frames;
        Ok(())
    }

    fn close(&mut self) -> io::Result<()> {
        self.mark()?;
        self.file.set_len(HEAD + self.frames * FULL)?;
        self.file.sync_all()?;
        self.confirmed.store(self.frames, Release);
        Ok(())
    }

    fn sync(&self) {
        if self.busy.swap(true, AcqRel) {
            return;
        }
        let (busy, file) = (self.busy.clone(), self.file.try_clone());
        let (confirmed, frames) = (self.confirmed.clone(), self.marked);
        let job = move || {
            if file.and_then(|file| file.sync_data()).is_ok() {
                confirmed.fetch_max(frames, Release);
            }
            busy.store(false, Release);
        };
        if thread::Builder::new().name("nu.recording.sync".into()).spawn(job).is_err() {
            self.busy.store(false, Release);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Run {
    tag: u32,
    start: u64,
    last: u64,
    live: bool,
    held: u64,
}

#[derive(Clone)]
struct Entry {
    at: u64,
    id: String,
    artist: String,
    title: String,
}

#[derive(Default)]
struct Book {
    runs: [Run; LANES],
    entries: Vec<Entry>,
    heard: HashMap<String, u64>,
    asked: bool,
}

impl Book {
    const QUIET: f32 = 2.5e-5;
    const SHARE: f32 = 4e-3;

    fn hear(&mut self, now: u64, frames: u64, lanes: &[(u32, f32); LANES], rate: f64, names: &Names) -> bool {
        let total: f32 = lanes.iter().map(|lane| lane.1).sum();
        let mut fresh = false;
        for (run, (tag, power)) in self.runs.iter_mut().zip(lanes) {
            if *tag != run.tag {
                *run = Run { tag: *tag, ..Run::default() };
            }
            let loud = *tag != 0 && *power > Self::QUIET && *power > total * Self::SHARE;
            if !loud {
                if run.live && now - run.last > (4. * rate) as u64 {
                    run.live = false;
                }
                continue;
            }
            if !run.live {
                (run.live, run.start, run.held) = (true, now.saturating_sub(frames), 0);
            }
            run.last = now;
            run.held += frames;
            let Some([id, artist, title]) = names.get(tag) else { continue };
            if (run.held as f64) < 8. * rate {
                continue;
            }
            let again = self.heard.insert(id.clone(), now).is_some_and(|last| run.start < last + (600. * rate) as u64);
            if !again {
                self.entries.push(Entry { at: run.start, id: id.clone(), artist: artist.clone(), title: title.clone() });
                self.entries.sort_by_key(|entry| entry.at);
                fresh = true;
            }
        }
        fresh
    }
}

fn swap(path: &Path, text: &str) -> io::Result<()> {
    let mut name = std::ffi::OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    let draft = path.with_file_name(name);
    fs::write(&draft, text)?;
    fs::rename(&draft, path)
}

fn lists(reel: &Reel, book: &Book) -> io::Result<()> {
    let end = reel.from + reel.frames;
    let mut entries: Vec<Entry> = book.entries.iter().filter(|e| (reel.from..end).contains(&e.at)).cloned().collect();
    if let Some(before) = book.entries.iter().rev().find(|e| e.at < reel.from) {
        entries.insert(0, Entry { at: reel.from, ..before.clone() });
    }
    if entries.is_empty() {
        return Ok(());
    }
    let name = reel.path.file_name().unwrap_or_default().to_string_lossy();
    let plain = |text: &str| text.replace('"', "'").replace(['\n', '\r'], " ");
    let mut text = String::new();
    let mut sheet = format!("TITLE \"{}\"\nFILE \"{}\" AIFF\n", plain(&name.replace(".aiff", "")), plain(&name));
    for (i, entry) in entries.iter().enumerate() {
        let at = (entry.at - reel.from) as f64 / reel.rate;
        text += &crate::tracklist::line(at, &entry.artist, &entry.title);
        let ticks = (at * 75.) as u64;
        sheet += &format!("  TRACK {:02} AUDIO\n    TITLE \"{}\"\n", i + 1, plain(&entry.title));
        if !entry.artist.trim().is_empty() {
            sheet += &format!("    PERFORMER \"{}\"\n", plain(&entry.artist));
        }
        if i == 0 && ticks > 0 {
            sheet += "    INDEX 00 00:00:00\n";
        }
        sheet += &format!("    INDEX 01 {:02}:{:02}:{:02}\n", ticks / 4500, ticks / 75 % 60, ticks % 75);
    }
    swap(&reel.path.with_extension("txt"), &text)?;
    swap(&reel.path.with_extension("cue"), &sheet)
}

struct Bend {
    from: f64,
    at: f64,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl Bend {
    fn new(from: f64) -> Self {
        Bend { from, at: Kernel::HALF * 4., left: vec![0.; 64], right: vec![0.; 64] }
    }

    fn run(&mut self, pairs: &[Pair], rate: f64, out: &mut Vec<Pair>) {
        self.left.extend(pairs.iter().map(|x| x[0]));
        self.right.extend(pairs.iter().map(|x| x[1]));
        let step = self.from / rate;
        let cutoff = step.recip().min(1.);
        let edge = Kernel::HALF / cutoff + 6.;
        let kernel = KERNEL.get_or_init(Kernel::new);
        while self.at + edge < self.left.len() as f64 {
            out.push(kernel.sample(&self.left, &self.right, self.at, cutoff));
            self.at += step;
        }
        let gone = (self.at - edge).max(0.) as usize;
        self.left.drain(..gone);
        self.right.drain(..gone);
        self.at -= gone as f64;
    }
}

struct Writer {
    tape: &'static Tape,
    session: Arc<Session>,
    reel: Reel,
    parts: Vec<PathBuf>,
    book: Book,
    rate: f64,
    bend: Option<Bend>,
    total: u64,
    high: f32,
    levels: [f32; 2],
    limit: u64,
    spare: u64,
}

impl Writer {
    fn put(&mut self, pairs: &[Pair]) -> io::Result<()> {
        for side in 0..2 {
            let top = pairs.iter().fold(0f32, |top, x| top.max(x[side].abs()));
            let fall = (-(pairs.len() as f64) / (0.3 * self.session.rate)).exp() as f32;
            self.levels[side] = top.max(self.levels[side] * fall);
            self.high = self.high.max(top);
            self.session.levels[side].store(self.levels[side].to_bits(), Relaxed);
        }
        self.session.peak.store(self.high.to_bits(), Relaxed);
        if HEAD + (self.reel.frames + pairs.len() as u64) * FULL > self.limit {
            self.reel.close()?;
            lists(&self.reel, &self.book)?;
            let path = part(&self.parts[0], self.parts.len() + 1);
            let mut next = Reel::new(path.clone(), self.session.rate, self.total)?;
            next.pending = self.reel.pending.take();
            self.reel = next;
            self.parts.push(path);
        }
        self.reel.write(pairs)?;
        self.total += pairs.len() as u64;
        self.session.frames.store(self.total, Relaxed);
        Ok(())
    }

    fn take(&mut self, pairs: &[Pair]) -> io::Result<()> {
        if self.rate == self.session.rate {
            return self.put(pairs);
        }
        let rate = self.rate;
        let bend = self.bend.get_or_insert_with(|| Bend::new(rate));
        if bend.from != rate {
            *bend = Bend::new(rate);
        }
        let mut out = vec![];
        bend.run(pairs, self.session.rate, &mut out);
        self.put(&out)
    }

    fn until(&mut self, end: u64) -> io::Result<()> {
        let mut at = self.tape.read.load(Relaxed);
        while at < end {
            let count = ((end - at) as usize).min(8192);
            let pairs: Vec<Pair> =
                (0..count).map(|i| unsafe { *self.tape.data[(at as usize + i) % SIZE].get() }).collect();
            at += count as u64;
            self.tape.read.store(at, Release);
            self.take(&pairs)?;
        }
        Ok(())
    }

    fn step(&mut self) -> io::Result<()> {
        let (written, noted, rate) = self.tape.state();
        let mut fresh = false;
        let mut seen = self.tape.seen.load(Relaxed);
        while seen < noted {
            let note = unsafe { *self.tape.notes[seen as usize % NOTES].get() };
            seen += 1;
            self.tape.seen.store(seen, Release);
            if note.rate != self.rate {
                self.rate = note.rate;
            }
            self.until(note.at)?;
            let mut left = (note.skip as f64 * self.session.rate / self.rate).round() as usize;
            while left > 0 {
                let count = left.min(8192);
                self.put(&vec![[0.; 2]; count])?;
                left -= count;
            }
            let frames = (note.frames as f64 * self.session.rate / self.rate) as u64;
            fresh |= self.book.hear(self.total, frames, &note.lanes, self.session.rate, &names().lock().unwrap());
        }
        self.rate = rate;
        self.until(written)?;
        if fresh || self.book.asked {
            self.session.tracks.store(self.book.entries.len() as u32, Relaxed);
            self.book.asked = lists(&self.reel, &self.book).is_err();
        }
        let folder = self.reel.path.parent().unwrap_or(Path::new("/"));
        let room = room(folder).unwrap_or(u64::MAX);
        self.session.room.store(room, Relaxed);
        if room < self.spare {
            return Err(ErrorKind::StorageFull.into());
        }
        Ok(())
    }

    fn run(mut self) {
        let mut cause = 0;
        loop {
            let last = self.session.stop.load(Acquire);
            if last {
                thread::sleep(Duration::from_millis(60));
            }
            if let Err(error) = self.step() {
                cause = if error.kind() == ErrorKind::StorageFull { DISK } else { FAILED };
                self.tape.on.store(false, Release);
                break;
            }
            if last {
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        let audio = self.reel.close().is_ok();
        if !audio && cause == 0 {
            cause = FAILED;
        }
        let lists = lists(&self.reel, &self.book).is_ok();
        drop(self.reel.pending.take());
        self.finish(cause, audio, lists);
    }

    fn finish(self, cause: u32, audio: bool, lists: bool) {
        let text = |path: &PathBuf| path.to_string_lossy().into_owned();
        let report = json!({
            "path": text(&self.parts[0]),
            "parts": self.parts.iter().map(text).collect::<Vec<_>>(),
            "seconds": self.total as f64 / self.session.rate,
            "confirmed": (self.reel.from + self.reel.confirmed.load(Acquire)) as f64 / self.session.rate,
            "audio": audio,
            "lists": lists,
            "peak": 20. * (self.high.max(1e-6) as f64).log10(),
            "tracks": self.book.entries.len(),
            "songs": self.book.entries.iter().map(|e| json!([e.id, e.at as f64 / self.session.rate])).collect::<Vec<_>>(),
            "lost": self.tape.lost.load(Relaxed) as f64 / self.session.rate,
            "cause": cause,
        });
        *self.session.report.lock().unwrap() = report;
        self.session.cause.store(cause, Relaxed);
        self.session.phase.store(DONE, Release);
    }
}

fn part(path: &Path, number: usize) -> PathBuf {
    if number < 2 {
        return path.into();
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem} part {number}.aiff"))
}

fn free(folder: &Path, name: &str) -> PathBuf {
    let taken = |path: &Path| ["aiff", "txt", "cue"].iter().any(|kind| path.with_extension(kind).exists());
    let name = clean(name);
    (1..)
        .map(|n| if n == 1 { folder.join(format!("{name}.aiff")) } else { folder.join(format!("{name} {n}.aiff")) })
        .find(|path| !taken(path))
        .unwrap()
}

fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if matches!(c, '/' | ':' | '\\') { '-' } else { c }).filter(|c| !c.is_control()).collect();
    let name = name.trim().trim_start_matches('.').trim();
    let mut end = name.len().min(180);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name[..end].trim_end().into()
}

pub(super) fn start(tape: &'static Tape, folder: &Path, name: &str, limit: u64, spare: u64) -> io::Result<()> {
    let mut held = tape.session.lock().unwrap();
    if held.as_ref().is_some_and(|session| session.phase.load(Acquire) == RUNNING) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    fs::create_dir_all(folder)?;
    let space = room(folder).unwrap_or(u64::MAX);
    if space < spare.saturating_mul(2) {
        return Err(ErrorKind::StorageFull.into());
    }
    let rate = tape.rate();
    let reel = Reel::new(free(folder, name), rate, 0)?;
    let session = Arc::new(Session {
        phase: AtomicU32::new(RUNNING),
        cause: AtomicU32::new(0),
        stop: AtomicBool::new(false),
        frames: AtomicU64::new(0),
        rate,
        levels: Default::default(),
        peak: AtomicU32::new(0),
        room: AtomicU64::new(space),
        tracks: AtomicU32::new(0),
        report: Mutex::new(Value::Null),
    });
    tape.read.store(tape.written.load(Acquire), Release);
    tape.seen.store(tape.noted.load(Acquire), Release);
    tape.lost.store(0, Relaxed);
    unsafe { *tape.window.get() = Window::default() };
    let writer = Writer {
        tape,
        session: session.clone(),
        parts: vec![reel.path.clone()],
        reel,
        book: Book::default(),
        rate,
        bend: None,
        total: 0,
        high: 0.,
        levels: [0.; 2],
        limit,
        spare,
    };
    thread::Builder::new().name("nu.recording".into()).spawn(move || writer.run())?;
    *held = Some(session);
    tape.on.store(true, Release);
    Ok(())
}

pub(super) fn stop(tape: &Tape) {
    tape.on.store(false, Release);
    if let Some(session) = tape.session.lock().unwrap().as_ref() {
        session.stop.store(true, Release);
    }
}

fn count(path: &Path) -> usize {
    (1..).take_while(|n| *n == 1 || part(path, *n).exists()).last().unwrap_or(1)
}

fn files(path: &Path) -> Vec<PathBuf> {
    (1..=count(path)).flat_map(|n| ["aiff", "txt", "cue"].map(|kind| part(path, n).with_extension(kind))).filter(|path| path.is_file()).collect()
}

pub(super) fn rename(path: &Path, name: &str) -> Result<PathBuf, &'static str> {
    let name = clean(name);
    let name = name.strip_suffix(".aiff").unwrap_or(&name).trim();
    if name.is_empty() {
        return Err("empty");
    }
    let target = path.with_file_name(format!("{name}.aiff"));
    if target == path {
        return Ok(target);
    }
    let count = count(path);
    let same = |a: &Path, b: &Path| {
        use std::os::unix::fs::MetadataExt;
        matches!((a.metadata(), b.metadata()), (Ok(a), Ok(b)) if a.ino() == b.ino() && a.dev() == b.dev())
    };
    for n in 1..=count {
        for kind in ["aiff", "txt", "cue"] {
            let (old, new) = (part(path, n).with_extension(kind), part(&target, n).with_extension(kind));
            if new.exists() && !same(&old, &new) {
                return Err("taken");
            }
        }
    }
    for n in 1..=count {
        for kind in ["txt", "cue", "aiff"] {
            let (old, new) = (part(path, n).with_extension(kind), part(&target, n).with_extension(kind));
            if !old.exists() {
                continue;
            }
            let c = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(|_| "empty");
            let flags = if same(&old, &new) { 0 } else { 4 };
            if unsafe { renamex_np(c(&old)?.as_ptr(), c(&new)?.as_ptr(), flags) } != 0 {
                return Err(if io::Error::last_os_error().kind() == ErrorKind::AlreadyExists { "taken" } else { "failed" });
            }
            if kind == "cue" {
                if let Ok(sheet) = fs::read_to_string(&new) {
                    let file = part(&target, n).file_name().unwrap_or_default().to_string_lossy().replace('"', "'");
                    let title = file.trim_end_matches(".aiff").to_string();
                    let lines: Vec<String> = sheet
                        .lines()
                        .map(|line| match line {
                            _ if line.starts_with("FILE ") => format!("FILE \"{file}\" AIFF"),
                            _ if line.starts_with("TITLE ") => format!("TITLE \"{title}\""),
                            _ => line.into(),
                        })
                        .collect();
                    let _ = swap(&new, &(lines.join("\n") + "\n"));
                }
            }
        }
    }
    Ok(target)
}

unsafe fn text(value: *const c_char) -> String {
    CStr::from_ptr(value).to_string_lossy().into_owned()
}

unsafe fn give(value: &str, out: *mut u8, size: usize) -> usize {
    if value.len() <= size {
        std::ptr::copy_nonoverlapping(value.as_ptr(), out, value.len());
    }
    value.len()
}

#[no_mangle]
unsafe extern "C" fn nu_tape_name(tag: u32, id: *const c_char, artist: *const c_char, title: *const c_char) {
    names().lock().unwrap().insert(tag, [text(id), text(artist), text(title)]);
}

#[no_mangle]
unsafe extern "C" fn nu_tape_start(rack: *const Rack, rate: f64, folder: *const c_char, name: *const c_char) -> i32 {
    let slot = &(*rack).side.tape;
    if slot.load(Acquire).is_null() {
        slot.store(Box::into_raw(Box::new(Tape::new(rate))), Release);
    }
    let tape: &'static Tape = &*slot.load(Acquire);
    if !tape.on.load(Relaxed) {
        tape.rate.store(rate.to_bits(), Relaxed);
    }
    match start(tape, Path::new(&text(folder)), &text(name), LIMIT, SPARE) {
        Ok(()) => 0,
        Err(error) if error.kind() == ErrorKind::StorageFull => 1,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => 2,
        Err(_) => 3,
    }
}

#[no_mangle]
unsafe extern "C" fn nu_tape_stop(rack: *const Rack) {
    if let Some(tape) = (*rack).tape() {
        stop(tape);
    }
}

#[no_mangle]
unsafe extern "C" fn nu_tape_state(rack: *const Rack, out: *mut f64) {
    let mut values = [0f64; 9];
    if let Some(tape) = (*rack).tape() {
        if let Some(session) = tape.session.lock().unwrap().as_ref() {
            let level = |value: &AtomicU32| f32::from_bits(value.load(Relaxed)) as f64;
            values = [
                session.phase.load(Acquire) as f64,
                session.cause.load(Relaxed) as f64,
                session.frames.load(Relaxed) as f64 / session.rate,
                level(&session.levels[0]),
                level(&session.levels[1]),
                level(&session.peak),
                session.room.load(Relaxed) as f64 / (session.rate * FULL as f64),
                session.tracks.load(Relaxed) as f64,
                tape.lost.load(Relaxed) as f64 / session.rate,
            ];
        }
    }
    std::ptr::copy_nonoverlapping(values.as_ptr(), out, values.len());
}

#[no_mangle]
unsafe extern "C" fn nu_tape_report(rack: *const Rack, out: *mut u8, size: usize) -> usize {
    let Some(tape) = (*rack).tape() else { return 0 };
    let held = tape.session.lock().unwrap();
    let Some(session) = held.as_ref() else { return 0 };
    let report = session.report.lock().unwrap().to_string();
    give(&report, out, size)
}

#[no_mangle]
unsafe extern "C" fn nu_tape_rename(path: *const c_char, name: *const c_char, out: *mut u8, size: usize) -> usize {
    let value = match rename(Path::new(&text(path)), &text(name)) {
        Ok(path) => json!({ "path": path.to_string_lossy() }),
        Err(cause) => json!({ "error": cause }),
    };
    give(&value.to_string(), out, size)
}

#[no_mangle]
unsafe extern "C" fn nu_tape_files(path: *const c_char, out: *mut u8, size: usize) -> usize {
    give(&json!(files(Path::new(&text(path)))).to_string(), out, size)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("nu-tape-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    fn state(tape: &Tape) -> (u32, u32, u64, Value) {
        let held = tape.session.lock().unwrap();
        let session = held.as_ref().unwrap();
        let report = session.report.lock().unwrap().clone();
        (session.phase.load(Acquire), session.cause.load(Relaxed), session.frames.load(Relaxed), report)
    }

    fn close(tape: &'static Tape) -> Value {
        stop(tape);
        for _ in 0..500 {
            if state(tape).0 == DONE {
                return state(tape).3;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("never closed");
    }

    fn feed(tape: &Tape, frames: u64, count: &mut u64, lanes: [(u32, f32); 4]) {
        let end = *count + frames;
        while *count < end {
            let size = (end - *count).min(512) as usize;
            let wave: Vec<f32> = (0..size as u64).map(|i| wave(*count + i)).collect();
            let turned: Vec<f32> = wave.iter().map(|x| -x).collect();
            while tape.written.load(Relaxed) - tape.read.load(Relaxed) > SIZE as u64 / 2 {
                thread::sleep(Duration::from_millis(1));
            }
            tape.push(&wave, &turned, lanes.map(|(tag, level)| (tag, (level * level) as f64 * 2. * size as f64)));
            *count += size as u64;
        }
    }

    fn wave(at: u64) -> f32 {
        ((at * 7919 % 65521) as f32 / 65521. - 0.5) * 1.4
    }

    fn read(path: &Path) -> (f64, Vec<[i32; 2]>) {
        let mut data = vec![];
        File::open(path).unwrap().read_to_end(&mut data).unwrap();
        let long = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        assert!(&data[..4] == b"FORM" && &data[8..16] == b"AIFFCOMM" && &data[38..42] == b"SSND");
        let frames = long(22);
        assert_eq!(long(42), frames * 6 + 8);
        assert_eq!(long(4), frames * 6 + 46);
        assert!(data.len() >= 54 + frames * 6);
        let power = u16::from_be_bytes([data[28], data[29]]) as i32 - 16383;
        let rate = u64::from_be_bytes(data[30..38].try_into().unwrap()) as f64 / 2f64.powi(63 - power);
        let value = |at: usize| i32::from_be_bytes([data[at], data[at + 1], data[at + 2], 0]) >> 8;
        (rate, (0..frames).map(|i| [value(54 + i * 6), value(57 + i * 6)]).collect())
    }

    fn whole(x: f32) -> i32 {
        (x as f64 * 8388608.).round() as i32
    }

    fn named(tag: u32, id: &str, artist: &str, title: &str) {
        names().lock().unwrap().insert(tag, [id, artist, title].map(String::from));
    }

    #[test]
    fn a_recording_holds_every_sample_and_the_tracks() {
        let folder = folder("whole");
        let tape: &'static Tape = Box::leak(Box::new(Tape::new(44100.)));
        named(101, "a", "First Artist", "One \"Mix\"");
        named(102, "b", "", "Two");
        named(103, "c", "Third", "Never heard");
        named(104, "a", "First Artist", "One \"Mix\"");
        start(tape, &folder, "Set 21.35", LIMIT, 0).unwrap();
        assert!(start(tape, &folder, "Set 21.35", LIMIT, 0).is_err());
        let mut count = 0;
        let none = (0, 0.);
        feed(tape, 44100 * 30, &mut count, [(101, 0.2), (102, 0.), none, none]);
        feed(tape, 44100 * 20, &mut count, [(101, 0.2), (102, 0.15), (103, 0.003), none]);
        feed(tape, 44100 * 5, &mut count, [(101, 0.), (102, 0.15), (103, 0.2), none]);
        feed(tape, 44100 * 15, &mut count, [(104, 0.2), (102, 0.15), (103, 0.), none]);
        let report = close(tape);
        let path = PathBuf::from(report["path"].as_str().unwrap());
        assert_eq!(path, folder.join("Set 21.35.aiff"));
        assert_eq!((report["seconds"].as_f64(), report["tracks"].as_u64(), report["lost"].as_f64()), (Some(70.), Some(2), Some(0.)));
        assert_eq!(report["songs"][0], json!(["a", 0.]));
        assert!(report["songs"][1][0] == "b" && (report["songs"][1][1].as_f64().unwrap() - 30.).abs() < 0.2);
        let (rate, frames) = read(&path);
        assert_eq!((rate, frames.len()), (44100., 44100 * 70));
        for (i, [l, r]) in frames.iter().enumerate() {
            assert_eq!([*l, *r], [whole(wave(i as u64)), whole(-wave(i as u64))]);
        }
        let list = fs::read_to_string(path.with_extension("txt")).unwrap();
        assert_eq!(list, "00:00 First Artist - One \"Mix\"\n00:30 Two\n");
        let sheet = fs::read_to_string(path.with_extension("cue")).unwrap();
        println!("{sheet}");
        assert!(sheet.contains("FILE \"Set 21.35.aiff\" AIFF\n  TRACK 01 AUDIO\n    TITLE \"One 'Mix'\""));
        assert!(sheet.contains("TRACK 02 AUDIO\n    TITLE \"Two\"\n    INDEX 01 00:29:") || sheet.contains("INDEX 01 00:30:00"));

        start(tape, &folder, "Set 21.35", LIMIT, 0).unwrap();
        feed(tape, 44100, &mut count, [none; 4]);
        let second = PathBuf::from(close(tape)["path"].as_str().unwrap());
        assert_eq!(second, folder.join("Set 21.35 2.aiff"));
        assert_eq!(rename(&path, "Set 21.35 2"), Err("taken"));
        let moved = rename(&path, "Friday/warm up").unwrap();
        assert_eq!(moved, folder.join("Friday-warm up.aiff"));
        assert!(!path.exists() && !path.with_extension("cue").exists() && moved.with_extension("txt").exists());
        assert!(fs::read_to_string(moved.with_extension("cue")).unwrap().contains("FILE \"Friday-warm up.aiff\" AIFF"));
        assert_eq!(rename(&moved, "  "), Err("empty"));
        let own = ["Friday-warm up.aiff", "Friday-warm up.txt", "Friday-warm up.cue"].map(|name| folder.join(name));
        assert_eq!(files(&moved), own);
        fs::write(folder.join("Friday-warm up part 2.aiff"), "").unwrap();
        fs::write(folder.join("Friday-warm up part 4.aiff"), "").unwrap();
        assert_eq!(files(&moved).len(), 4);
        assert_eq!(files(&folder.join("Nothing.aiff")), Vec::<PathBuf>::new());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_stalled_disk_leaves_a_gap_and_says_so() {
        let folder = folder("gap");
        let tape: &'static Tape = Box::leak(Box::new(Tape::new(48000.)));
        start(tape, &folder, "Gap", LIMIT, 0).unwrap();
        thread::sleep(Duration::from_millis(100));
        let block = vec![0.25f32; 512];
        let hold = names().lock().unwrap();
        let clock = std::time::Instant::now();
        for _ in 0..4 * SIZE / 512 {
            tape.push(&block, &block, [(0, 0.); 4]);
        }
        println!("{} blocks without waiting in {:?}", 4 * SIZE / 512, clock.elapsed());
        assert!(clock.elapsed().as_secs_f64() < 0.5);
        drop(hold);
        thread::sleep(Duration::from_millis(400));
        for _ in 0..100 {
            tape.push(&block, &block, [(0, 0.); 4]);
        }
        let report = close(tape);
        let lost = report["lost"].as_f64().unwrap();
        let (_, frames) = read(Path::new(report["path"].as_str().unwrap()));
        println!("lost {lost:.2} s, file {:.2} s", frames.len() as f64 / 48000.);
        assert!(lost > 1. && frames.len() == 4 * SIZE + 51200);
        assert!(frames.iter().filter(|x| x[0] == 0).count() as f64 == (lost * 48000.).round());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_new_rate_goes_on_in_the_same_file() {
        let folder = folder("rate");
        let tape: &'static Tape = Box::leak(Box::new(Tape::new(48000.)));
        start(tape, &folder, "Rate", LIMIT, 0).unwrap();
        for (rate, blocks) in [(48000., 400), (44100., 400), (48000., 200)] {
            tape.turn(rate);
            for n in 0..blocks {
                let tone: Vec<f32> = (0..480).map(|i| (0.5 * ((n * 480 + i) as f64 / rate * 6283.185307).sin()) as f32).collect();
                tape.push(&tone, &tone, [(0, 0.); 4]);
            }
        }
        let report = close(tape);
        let (rate, frames) = read(Path::new(report["path"].as_str().unwrap()));
        assert_eq!(rate, 48000.);
        let want = 192000. + 192000. * 48000. / 44100. + 96000.;
        assert!((frames.len() as f64 - want).abs() < 100., "{} {want}", frames.len());
        let part: Vec<f32> = frames[220000..260000].iter().map(|x| x[0] as f32 / 8388608.).collect();
        let (level, rest) = super::super::trials::residue(&part, 48000., 1000.);
        println!("level {level:.4}, THD+N {rest:.1} dB");
        assert!((level - 0.5).abs() < 1e-3 && rest < -90.);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_killed_recording_opens_up_to_the_last_second() {
        let folder = folder("kill");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Kill.aiff");
        let mut reel = Reel::new(path.clone(), 48000., 0).unwrap();
        for _ in 0..1000 {
            reel.write(&[[0.5, -0.5]; 480]).unwrap();
        }
        reel.write(&[[0.5, -0.5]; 479]).unwrap();
        std::mem::forget(reel);
        let (_, frames) = read(&path);
        assert!(frames.len() >= 480479 - 48000 && frames.iter().all(|x| *x == [4194304, -4194304]));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[ignore]
    fn victim() {
        let Ok(folder) = std::env::var("NU_TAPE_VICTIM") else { return };
        let tape: &'static Tape = Box::leak(Box::new(Tape::new(48000.)));
        named(301, "k", "Artist", "Killed");
        start(tape, Path::new(&folder), "Victim", LIMIT, 0).unwrap();
        let mut count = 0;
        loop {
            feed(tape, 4800, &mut count, [(301, 0.2), (0, 0.), (0, 0.), (0, 0.)]);
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_kill_leaves_a_set_that_opens() {
        let folder = folder("victim");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "mix::record::tests::victim", "--ignored"])
            .env("NU_TAPE_VICTIM", &folder)
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let path = folder.join("Victim.aiff");
        let begun = std::time::Instant::now();
        while (path.metadata().map_or(0, |m| m.len()) < 288000 * 7 || !path.with_extension("txt").exists()) && begun.elapsed() < Duration::from_secs(60) {
            thread::sleep(Duration::from_millis(50));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        let bytes = path.metadata().unwrap().len();
        let (_, frames) = read(&path);
        println!("killed after {:.1} s of audio, {:.2} s opens", (bytes - 54) as f64 / 288000., frames.len() as f64 / 48000.);
        assert!(frames.len() > 48000 * 5 && (bytes - 54) / 6 - frames.len() as u64 <= 48000 + 8192);
        for (i, [l, _]) in frames.iter().enumerate() {
            assert_eq!(*l, whole(wave(i as u64)));
        }
        assert!(fs::read_to_string(path.with_extension("txt")).unwrap().contains("Artist - Killed"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    #[ignore]
    fn a_disk_that_fills_up() {
        let Ok(disk) = std::env::var("NU_SMALL_DISK") else { return };
        for (name, spare) in [("Early", 8 << 20), ("Late", 0)] {
            let tape: &'static Tape = Box::leak(Box::new(Tape::new(44100.)));
            start(tape, Path::new(&disk), name, LIMIT, spare).unwrap();
            let clock = std::time::Instant::now();
            while state(tape).0 == RUNNING && clock.elapsed().as_secs() < 60 {
                if tape.written.load(Relaxed) - tape.read.load(Relaxed) < SIZE as u64 / 2 {
                    tape.push(&[0.3; 512], &[0.3; 512], [(0, 0.); 4]);
                } else {
                    thread::sleep(Duration::from_millis(1));
                }
            }
            let (phase, cause, _, report) = state(tape);
            let path = PathBuf::from(report["path"].as_str().unwrap());
            let (_, frames) = read(&path);
            println!("{name}: phase {phase}, cause {cause}, {} frames open, {} bytes free", frames.len(), room(Path::new(&disk)).unwrap());
            assert!(phase == DONE && cause == DISK && frames.len() > 44100 * 5);
            fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn a_full_file_goes_on_in_a_second_part() {
        let folder = folder("part");
        let tape: &'static Tape = Box::leak(Box::new(Tape::new(44100.)));
        named(201, "p", "Artist", "Long");
        start(tape, &folder, "Long", 6 * 44100 * 20, 0).unwrap();
        let mut count = 0;
        feed(tape, 44100 * 30, &mut count, [(201, 0.2), (0, 0.), (0, 0.), (0, 0.)]);
        let report = close(tape);
        assert_eq!(report["parts"].as_array().unwrap().len(), 2);
        let first = PathBuf::from(report["path"].as_str().unwrap());
        let sizes = [1, 2].map(|n| read(&part(&first, n)).1.len());
        assert_eq!(sizes[0] + sizes[1], 44100 * 30);
        assert!(part(&first, 2).ends_with("Long part 2.aiff"));
        assert!(fs::read_to_string(part(&first, 2).with_extension("txt")).unwrap().starts_with("00:00 Artist - Long"));
        let moved = rename(&first, "Longer").unwrap();
        assert!(part(&moved, 2).ends_with("Longer part 2.aiff") && part(&moved, 2).exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_disk_stop_does_not_hide_final_header_or_list_errors() {
        let folder = folder("final");
        fs::create_dir_all(&folder).unwrap();
        for audio in [true, false] {
            let tape = Box::leak(Box::new(Tape::new(44100.)));
            let mut reel = Reel::new(folder.join(format!("{audio}.aiff")), 44100., 0).unwrap();
            reel.write(&[[0.5; 2]; 44100]).unwrap();
            if audio {
                fs::create_dir(reel.path.with_extension("cue")).unwrap();
            } else {
                reel.file = File::open(&reel.path).unwrap();
            }
            let session = Arc::new(Session {
                phase: AtomicU32::new(RUNNING), cause: Default::default(), stop: Default::default(),
                frames: Default::default(), rate: 44100., levels: Default::default(), peak: Default::default(),
                room: Default::default(), tracks: Default::default(), report: Default::default(),
            });
            let mut book = Book::default();
            book.entries.push(Entry { at: 0, id: "a".into(), artist: "A".into(), title: "One".into() });
            Writer {
                tape, session: session.clone(), parts: vec![reel.path.clone()], reel, book, rate: 44100.,
                bend: None, total: 44100, high: 0., levels: [0.; 2], limit: LIMIT, spare: u64::MAX,
            }.run();
            let report = session.report.lock().unwrap();
            assert_eq!(report["cause"], DISK);
            assert_eq!(report["audio"], audio);
            assert_eq!(report["lists"], !audio);
            assert_eq!(report["confirmed"], if audio { 1. } else { 0. });
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn interrupted_audio_without_a_tracklist_reaches_history_once() {
        let folder = folder("interrupted");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Short.aiff");
        let mut reel = Reel::new(path.clone(), 44100., 0).unwrap();
        reel.write(&[[0.5; 2]; 44100]).unwrap();
        fs::copy(&path, folder.join("Unrelated.aiff")).unwrap();
        let request = json!({
            "history":folder.join("history"), "plays":folder.join("plays"), "names":folder.join("names"),
            "book":folder.join("book"), "recordings":folder.join("recordings"), "folder":folder, "lengths":{"a":120}
        }).to_string();
        let history = || unsafe {
            let mut size = 0;
            let data = crate::history::nu_history_read(request.as_ptr(), request.len(), &mut size);
            assert!(!data.is_null());
            let answer: Value = serde_json::from_slice(std::slice::from_raw_parts(data, size)).unwrap();
            crate::journal::nu_journal_release(data, size);
            answer
        };
        assert_eq!(history()["sets"], json!([]));
        drop(reel);
        for _ in 0..2 {
            let answer = history();
            assert_eq!(answer["sets"].as_array().unwrap().len(), 1);
            let tapes = &answer["sets"][0]["tapes"];
            assert_eq!(tapes.as_array().unwrap().len(), 1);
            assert_eq!(tapes[0]["parts"][0]["path"], json!(path));
        }
        fs::write(folder.join("plays"), format!("{} a\n", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 2)).unwrap();
        let answer = history();
        assert_eq!(answer["sets"].as_array().unwrap().len(), 1);
        assert_eq!(answer["sets"][0]["tapes"][0]["parts"][0]["path"], json!(path));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_full_disk_stops_and_keeps_the_set() {
        let folder = folder("full");
        fs::create_dir_all(&folder).unwrap();
        let tape: &'static Tape = Box::leak(Box::new(Tape::new(44100.)));
        assert!(start(tape, &folder, "Full", LIMIT, u64::MAX / 4).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        assert!(room(&folder).unwrap() > 1 << 20);
        fs::remove_dir_all(folder).unwrap();
    }
}
