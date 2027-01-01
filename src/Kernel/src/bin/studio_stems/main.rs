use cue_kernel::stems::{lay::SEGMENT, song::Song};
use serde::Deserialize;
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    process::exit,
    sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender},
    thread,
    time::{Duration, Instant},
};

#[allow(dead_code)]
#[path = "../studio_analyse/engine.rs"]
mod engine;
mod job;
mod others;
mod shelf;
mod worker;

use engine::Engine;
use job::Job;
use shelf::Shelf;
use worker::Worker;

pub enum Message {
    Closed,
    Ask(Ask),
    Up(u32),
    Part(u32, Vec<f32>),
    Driver(#[allow(dead_code)] u32, #[allow(dead_code)] serde_json::Value),
    Ended(u32),
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Ask {
    Song { path: PathBuf, rank: u8, at: Option<f64>, #[serde(default)] cues: Vec<f64> },
    Drop { path: PathBuf },
    Held { paths: Vec<PathBuf> },
    Mend { path: PathBuf },
    Take,
    Limit { bytes: u64 },
    Delete,
    Used,
}

const DECK: u8 = 0;
const AHEAD: u8 = 2;
const OPEN: usize = 2;
const FLIGHT: usize = 2;
const TRIES: u32 = 3;
const LOOK: Duration = Duration::from_secs(1);
const WARM: Duration = Duration::from_secs(150);
const SILENT: Duration = Duration::from_secs(180);

pub fn tell(event: serde_json::Value) {
    let mut out = io::stdout().lock();
    if writeln!(out, "{event}").and_then(|_| out.flush()).is_err() {
        exit(0);
    }
}

struct Desk {
    work: PathBuf,
    keep: PathBuf,
    engine: Engine,
    shelf: Shelf,
    jobs: Vec<Job>,
    held: HashSet<PathBuf>,
    worker: Option<Worker>,
    flight: Vec<(PathBuf, usize)>,
    starts: u32,
    fails: HashMap<PathBuf, u32>,
    rested: Instant,
    looked: Option<Instant>,
    others: others::Others,
    serial: u64,
    sender: Sender<Message>,
}

impl Desk {
    fn ask(&mut self, ask: Ask) {
        match ask {
            Ask::Song { path, rank, at, cues } => {
                self.serial += 1;
                let serial = self.serial;
                if let Some(job) = self.jobs.iter_mut().find(|job| job.path == path) {
                    (job.rank, job.at) = (job.rank.min(rank), at.or(job.at));
                    if !cues.is_empty() {
                        job.cues = cues;
                    }
                    return;
                }
                if let Some(book) = self.shelf.known(&path, rank < AHEAD) {
                    let (done, all) = (book.count(), book.head.chunks());
                    tell(json!({"song": path, "book": book.path, "done": done, "all": all}));
                    if done == all {
                        return;
                    }
                }
                self.fails.remove(&path);
                self.jobs.push(Job { cues, ..Job::new(path, rank, at, serial) });
            }
            Ask::Drop { path } => self.jobs.retain(|job| job.path != path),
            Ask::Held { paths } => {
                self.held = paths.into_iter().collect();
                for job in &mut self.jobs {
                    if job.rank == DECK && !self.held.contains(&job.path) {
                        job.rank = AHEAD;
                    }
                }
            }
            Ask::Mend { path } => {
                if let Some(book) = self.shelf.known(&path, true) {
                    let _ = book.mend();
                }
                self.jobs.retain(|job| job.path != path);
                self.ask(Ask::Song { path, rank: DECK, at: None, cues: vec![] });
            }
            Ask::Take => {
                for (path, from) in job::kept(&self.keep) {
                    if self.jobs.iter().any(|job| job.kept.as_ref() == Some(&from)) {
                        continue;
                    }
                    self.serial += 1;
                    let old = self.jobs.iter().position(|job| job.path == path).map(|at| self.jobs.remove(at));
                    let (rank, at, cues) = old.map_or((AHEAD, None, vec![]), |job| (job.rank, job.at, job.cues));
                    let mut job = Job { cues, ..Job::new(path, rank, at, self.serial) };
                    job.kept = Some(from);
                    self.jobs.push(job);
                }
            }
            Ask::Limit { bytes } => {
                self.shelf.limit = bytes;
                self.tidy();
            }
            Ask::Delete => {
                self.jobs.clear();
                self.shelf.delete();
                self.used();
            }
            Ask::Used => self.used(),
        }
    }

    fn used(&self) {
        let (bytes, songs) = self.shelf.used();
        tell(json!({"used": bytes, "songs": songs}));
    }

    fn tidy(&mut self) {
        let busy: HashSet<PathBuf> = self.jobs.iter().filter(|job| job.open.is_some()).map(|job| job.path.clone()).collect();
        let kept = self.held.union(&busy).cloned().collect();
        for path in self.shelf.tidy(&kept) {
            tell(json!({"song": path, "gone": true}));
        }
        self.used();
    }

    fn look(&mut self) {
        if !self.flight.is_empty() && self.rested.elapsed() >= SILENT {
            if let Some(worker) = &self.worker {
                self.ended(worker.number);
            }
        }
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK) && self.jobs.iter().any(|job| job.rank > DECK && job.kept.is_none() && job.left()) {
            self.looked = Some(Instant::now());
            let now = others::Others::look();
            if now != self.others {
                self.others = now;
            }
        }
    }

    fn best(&self) -> Option<usize> {
        let busy = |job: &Job| self.others.analysis && job.rank > DECK;
        let may = |job: &Job| !busy(job) || job.kept.is_some();
        (0..self.jobs.len()).filter(|i| may(&self.jobs[*i]) && self.jobs[*i].left()).min_by_key(|i| {
            let job = &self.jobs[*i];
            (job.rank, job.rank != DECK && job.open.is_none(), job.serial)
        })
    }

    fn open(&mut self, at: usize) -> bool {
        if self.jobs[at].open.is_some() {
            return true;
        }
        while self.jobs.iter().filter(|job| job.open.is_some()).count() >= OPEN {
            let flown = |job: &Job| self.flight.iter().any(|(path, _)| *path == job.path);
            let last = (0..self.jobs.len()).filter(|i| self.jobs[*i].open.is_some()).max_by_key(|i| {
                let job = &self.jobs[*i];
                (!flown(job), job.rank, job.serial)
            });
            self.jobs[last.unwrap()].open = None;
        }
        let path = self.jobs[at].path.clone();
        if self.jobs[at].rank == AHEAD && self.jobs[at].kept.is_none() && self.shelf.full() {
            tell(json!({"song": path, "failed": "full"}));
            self.jobs.remove(at);
            return false;
        }
        let song = if path.is_file() { Song::read(&path) } else { Err("unreadable") };
        let opened = song.and_then(|song| {
            let book = self.shelf.take(&path, &song, self.jobs[at].rank < AHEAD).map_err(|_| "disk")?;
            tell(json!({"song": path, "book": book.path, "done": book.count(), "all": book.head.chunks()}));
            Ok((song, book))
        });
        match opened {
            Ok((song, book)) if book.count() < book.head.chunks() => {
                self.jobs[at].begin(song, book);
                true
            }
            Ok(_) => {
                self.jobs[at].clean();
                self.jobs.remove(at);
                false
            }
            Err(why) => {
                self.jobs[at].clean();
                self.jobs.remove(at);
                tell(json!({"song": path, "failed": why}));
                false
            }
        }
    }

    fn feed(&mut self) -> bool {
        let Some(at) = self.best() else { return false };
        if !self.open(at) {
            return true;
        }
        let job = &mut self.jobs[at];
        if let Some((step, parts)) = job.easy() {
            self.finish(at, step, parts.as_deref());
            return true;
        }
        if self.flight.len() >= FLIGHT {
            return false;
        }
        let Some(step) = self.jobs[at].next() else { return false };
        if self.worker.is_none() {
            self.starts += 1;
            match Worker::start(&self.engine, &self.work, self.starts, &self.sender) {
                Ok(worker) => self.worker = Some(worker),
                Err(why) => {
                    eprintln!("{why}");
                    let path = self.jobs.remove(at).path;
                    tell(json!({"song": path, "failed": "engine"}));
                    return true;
                }
            }
        }
        let job = &mut self.jobs[at];
        let mut input = vec![0.; 2 * SEGMENT];
        job.input(step, &mut input);
        if self.flight.is_empty() {
            self.rested = Instant::now();
        }
        self.flight.push((job.path.clone(), step));
        self.worker.as_ref().unwrap().send(input);
        true
    }

    fn finish(&mut self, at: usize, step: usize, parts: Option<&[f32]>) {
        let job = &mut self.jobs[at];
        match job.add(step, parts) {
            Ok(done) => {
                if let Some(open) = &job.open {
                    let (count, all) = (open.book.count(), open.book.head.chunks());
                    if done > 0 {
                        tell(json!({"song": job.path, "book": open.book.path, "done": count, "all": all}));
                    }
                    if count == all {
                        job.clean();
                        self.jobs.remove(at);
                        self.tidy();
                    }
                }
            }
            Err(_) => {
                let job = self.jobs.remove(at);
                job.clean();
                tell(json!({"song": job.path, "failed": "disk"}));
            }
        }
    }

    fn part(&mut self, number: u32, parts: Vec<f32>) {
        if self.worker.as_ref().is_none_or(|worker| worker.number != number) || self.flight.is_empty() {
            return;
        }
        self.rested = Instant::now();
        let (path, step) = self.flight.remove(0);
        self.feed();
        if let Some(at) = self.jobs.iter().position(|job| job.path == path && job.open.is_some()) {
            self.finish(at, step, Some(&parts));
        }
    }

    fn ended(&mut self, number: u32) {
        if self.worker.as_ref().is_none_or(|worker| worker.number != number) {
            return;
        }
        self.worker = None;
        let lost: HashSet<PathBuf> = self.flight.drain(..).map(|(path, _)| path).collect();
        for path in lost {
            let fails = self.fails.entry(path.clone()).or_default();
            *fails += 1;
            if *fails >= TRIES {
                self.jobs.retain(|job| job.path != path);
                tell(json!({"song": path, "failed": "engine"}));
            } else if let Some(job) = self.jobs.iter_mut().find(|job| job.path == path) {
                job.again();
            }
        }
    }

    fn run(&mut self, inbox: Receiver<Message>) {
        loop {
            self.look();
            while self.feed() {
                if let Ok(message) = inbox.try_recv() {
                    if !self.hear(message) {
                        return;
                    }
                }
                self.look();
            }
            if self.flight.is_empty() && self.rested.elapsed() >= WARM {
                self.worker = None;
            }
            let next = if !self.jobs.is_empty() || !self.flight.is_empty() {
                inbox.recv_timeout(LOOK)
            } else if self.worker.is_some() {
                inbox.recv_timeout(WARM.saturating_sub(self.rested.elapsed()))
            } else {
                inbox.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(message) => {
                    if !self.hear(message) {
                        return;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn hear(&mut self, message: Message) -> bool {
        match message {
            Message::Closed => return false,
            Message::Ask(ask) => self.ask(ask),
            Message::Part(number, parts) => self.part(number, parts),
            Message::Ended(number) => self.ended(number),
            Message::Up(number) if self.worker.as_ref().is_some_and(|w| w.number == number) => self.rested = Instant::now(),
            Message::Up(_) | Message::Driver(..) => {}
        }
        true
    }
}

fn main() {
    let names: Vec<_> = std::env::args_os().skip(1).collect();
    let [engine, folder, keep] = &names[..] else {
        eprintln!("studio_stems <engine.json> <folder> <kept folder>");
        exit(2);
    };
    let folder = Path::new(folder);
    let engine = match Engine::read(Path::new(engine)) {
        Ok(engine) => engine,
        Err(why) => {
            tell(json!({"stopped": why}));
            exit(1);
        }
    };
    if let Some(why) = engine.missing("demucs") {
        tell(json!({"stopped": why}));
        exit(1);
    }
    let shelf = match Shelf::open(folder) {
        Ok(shelf) => shelf,
        Err(why) => {
            tell(json!({"stopped": why}));
            exit(1);
        }
    };
    let (sender, inbox) = channel();
    let control = sender.clone();
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            match serde_json::from_str(&line) {
                Ok(ask) => drop(control.send(Message::Ask(ask))),
                Err(why) => eprintln!("{why}"),
            }
        }
        let _ = control.send(Message::Closed);
    });
    let mut desk = Desk {
        work: folder.join("work"),
        keep: keep.into(),
        engine,
        shelf,
        jobs: vec![],
        held: HashSet::new(),
        worker: None,
        flight: vec![],
        starts: 0,
        fails: HashMap::new(),
        rested: Instant::now(),
        looked: None,
        others: Default::default(),
        serial: 0,
        sender,
    };
    desk.used();
    desk.ask(Ask::Take);
    desk.run(inbox);
}
