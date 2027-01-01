use cue_kernel::guide::{Answer, Grid, Guide, Hot, Step};
use cue_kernel::keyfind::ear;
use cue_kernel::kin::shelf::Row;
use cue_kernel::letters::{spoken, Letters};
use cue_kernel::rest::Power;
use cue_kernel::returns;
use cue_kernel::second::shape::{Shape, RATE};
use cue_kernel::span::Span;
use cue_kernel::stems::song;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap, VecDeque},
    fs::{self, File, OpenOptions},
    hash::{Hash, Hasher},
    io::{self, BufRead, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

mod engine;
mod kin;
mod layout;
mod profile;

use engine::{Driver, Engine};
use layout::{Anchors, Evidence, Forest, Plan};
use profile::Profile;

pub enum Message {
    Closed,
    More(Join),
    Hold(bool),
    Power(Power),
    Driver(u32, Value),
    Ended(u32),
}

#[derive(Deserialize)]
struct Job {
    schema: u32,
    work: PathBuf,
    engine: PathBuf,
    profile: PathBuf,
    stems: String,
    parts: Parts,
    tracks: Vec<Track>,
}

#[derive(Deserialize, Serialize, Clone, Copy)]
struct Parts {
    grid: bool,
    hot: bool,
    memory: bool,
}

#[derive(Deserialize, Clone)]
struct Track {
    id: String,
    uuid: String,
    path: String,
    artist: String,
    title: String,
    genre: String,
    bpm: f64,
    first: f64,
    #[serde(default)]
    hot: Hot,
    #[serde(default)]
    memory: Vec<f64>,
    #[serde(default)]
    story: Vec<Step>,
    #[serde(default)]
    gridless: bool,
    #[serde(default)]
    locked: bool,
    #[serde(default)]
    range: Option<Span>,
    #[serde(skip)]
    count: Option<f64>,
    #[serde(skip)]
    letters: Letters,
}

impl Track {
    fn grid(&self) -> Grid {
        Grid { bpm: self.bpm, first: self.first, hot: self.hot.clone() }
    }

    fn roles(mut self, chosen: Letters) -> Self {
        let mut now = self.grid();
        self.letters = Letters::story(&mut self.story, &mut now, chosen);
        self.hot = now.hot;
        self
    }

    fn span(&self, parts: Parts) -> Option<Span> {
        self.range.filter(|_| parts.grid && !self.locked && !(self.gridded() && Guide::read(&self.story, &self.grid()).grid))
    }

    fn gridded(&self) -> bool {
        !self.gridless && self.bpm.is_finite() && self.first.is_finite() && self.bpm >= 40.
    }
}

#[derive(Deserialize)]
pub struct Join {
    tracks: Vec<Track>,
    #[serde(default)]
    next: bool,
}

#[derive(Deserialize)]
struct Hold {
    hold: bool,
}

#[derive(Default)]
struct Rest {
    playing: bool,
    power: Option<&'static str>,
}

impl Rest {
    fn why(&self) -> Option<&'static str> {
        self.power
    }
    fn lanes(&self) -> usize {
        if self.playing { 1 } else { 2 }
    }
}

#[derive(Serialize, Deserialize)]
struct Kept {
    key: String,
    evidence: Evidence,
    #[serde(default)]
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    original: Option<Anchors>,
}

const VERSION: u32 = 1;

fn measure(e: &mut Evidence, path: &Path) -> Option<Anchors> {
    let a = e.anchors.as_ref()?;
    let second = a.drop2?;
    if !e.tempo.is_empty() || e.notes.iter().any(|n| n == "inconsistent pulse windows") {
        return None;
    }
    let sound = ear::hear(path)?;
    if (sound.len() as f64 / RATE - e.seconds).abs() > 1. {
        return None;
    }
    let shape = Shape::new(&sound, e.bpm, e.downbeat(), "", false)?;
    let start = e.downbeat().div_euclid(4. * (60. / e.bpm)) as usize * 4;
    let beat = |bar: i64| start + bar as usize * 4;
    let found = returns::find(&shape, beat(a.drop1), Some(beat(second)), a.outro.map(beat));
    e.flat = found.flat;
    let last = ((found.last? - start) / 4) as i64;
    let a = e.anchors.as_mut()?;
    let original = a.clone();
    a.drop2 = Some(last);
    a.extra2 = 0;
    a.outro = a.outro.filter(|h| *h > last + 8);
    Some(original)
}

impl Kept {
    fn update(mut self, path: Option<&Path>, t: &Track, profile: &Profile) -> Evidence {
        if self.version < VERSION {
            self.original = measure(&mut self.evidence, Path::new(&t.path));
            self.version = VERSION;
            if let Some(path) = path {
                if let Ok(data) = serde_json::to_vec(&self) {
                    let _ = atomic(path, &data);
                }
            }
        }
        let mut e = self.evidence;
        if !t.story.is_empty() && (e.flat || self.original.is_some()) {
            let measured = e.anchors.clone();
            if let Some(a) = self.original {
                e.anchors = Some(a);
            }
            if guided(&e, t, profile).is_some_and(|lead| lead.led() || lead.guide.holds('E') || lead.guide.holds('F')) {
                e.flat = false;
            } else {
                e.anchors = measured;
            }
        }
        e
    }
}

struct Flight {
    index: usize,
    path: String,
    copy: Option<PathBuf>,
    progress: f64,
    alone: bool,
}

const ALONE: f64 = 1200.;
const LONG: Duration = Duration::from_secs(30);
const FIRST: Duration = Duration::from_secs(900);
const SILENT: Duration = Duration::from_secs(180);

fn say(event: Value) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{event}").and_then(|_| out.flush());
}

fn stage(t: &Track, name: &str, progress: f64) {
    say(json!({"event": "stage", "id": t.id, "stage": name, "progress": progress}));
}

fn failed(t: &Track, reason: &str) {
    say(json!({"event": "failed", "id": t.id, "reason": reason}));
}

fn plain(note: &str) -> String {
    let known = [
        ("tempo or phase", "Check the tempo and the first beat."),
        ("drop disagreement", "Two methods disagree about the drops."),
        ("weak transition", "The drops are hard to tell from the rest."),
        ("bar alignment", "The drops may be off the bar."),
        ("accent", "The downbeat may be off."),
        ("inconsistent pulse windows", "The tempo may change along the way."),
        ("check extra bars against phrase count", "Count the extra bars before the drop."),
    ];
    if let Some(k) = known.iter().find(|k| k.0 == note) {
        return k.1.into();
    }
    let slot = note.split(' ').next().unwrap_or("");
    if note.ends_with("may be a return within an earlier drop") {
        format!("{slot} may be a return inside an earlier drop.")
    } else if note.ends_with("possible delayed drums") {
        format!("The drums at {slot} may come in late.")
    } else {
        "Listen through the cues.".into()
    }
}

fn reason(failure: &str) -> &'static str {
    match failure {
        f if f.contains("Short audio") || f.contains("Too short") => "Shorter than 45 seconds.",
        f if f.contains("No periodic transients") => "No steady beat found.",
        f if f.contains("44.1") => "This file cannot be read.",
        f if f.contains("changed") => "The file changed during the analysis.",
        f if f.contains("FileNotFound") => "The file is missing.",
        _ => "The analysis stopped on this track.",
    }
}

fn agrees(own: f64, known: f64) -> bool {
    let octave = |k: f64| (own * k / known - 1.).abs() < 0.04;
    !(50.0..=250.0).contains(&known) || !(octave(0.5) || octave(2.))
}

fn sound(plan: &Plan, seconds: f64, limit: usize) -> bool {
    let inside = |t: &f64| t.is_finite() && (0.0..seconds).contains(t);
    layout::TEMPI.contains(&plan.bpm)
        && plan.first.is_finite()
        && (0.0..960. / plan.bpm).contains(&plan.first)
        && plan.memory.len() <= limit
        && plan.memory.iter().chain(plan.hot.values()).all(inside)
        && plan.memory.windows(2).all(|w| w[0] < w[1])
        && plan.pink_hot.iter().all(|s| plan.hot.contains_key(s))
}

struct Lead {
    evidence: Evidence,
    guide: Guide,
    answer: Option<Answer>,
}

fn usual(p: &Profile) -> bool {
    [("C", "drop1"), ("E", "drop2"), ("H", "outro")]
        .iter()
        .all(|(slot, anchor)| p.hot.iter().any(|h| h.slot == *slot && h.anchor.as_deref() == Some(anchor)))
}

fn guided(e: &Evidence, t: &Track, p: &Profile) -> Option<Lead> {
    if !t.gridded() {
        return None;
    }
    let mut guide = Guide::read(&t.story, &t.grid());
    if !usual(p) {
        guide.sets.clear();
    }
    if !guide.any() {
        return None;
    }
    let bpm = t.count.unwrap_or(t.bpm);
    let weak = e.notes.iter().any(|n| n == "accent" || n == "tempo or phase");
    let c = t.hot.get(&'C').zip(e.anchors.as_ref());
    let same = c.is_some_and(|(c, a)| (e.downbeat() + a.drop1 as f64 * 240. / e.bpm - c).abs() * bpm < 90.);
    let on = c.is_some_and(|(c, _)| {
        let bars = (c - t.first) * bpm / 240.;
        (bars - bars.round()).abs() < 0.05
    });
    let base = e.onto(bpm, t.first, weak || same && on)?;
    let now = Grid { bpm, first: base.first / 1000., hot: t.hot.clone() };
    let answer = guide.reason(&now, &t.memory, base.phase, base.drops(), base.beats / 4);
    let evidence = answer.as_ref().and_then(|a| base.led(a));
    let answer = answer.filter(|_| evidence.is_some());
    Some(Lead { evidence: evidence.unwrap_or(base), guide, answer })
}

impl Lead {
    fn settles(&self, note: &str) -> bool {
        let held = |names: &str| names.chars().any(|name| self.guide.holds(name));
        let (one, two) = (held("ABC"), held("DEF"));
        let even = self.answer.as_ref().is_some_and(|a| {
            let d = &a.drops;
            d.second.is_none_or(|e| [0, d.lead, d.again, d.again - d.lead].iter().any(|r| (e - r - d.first).rem_euclid(16) == 0))
        });
        match note {
            "tempo or phase" | "inconsistent pulse windows" => true,
            "accent" | "bar alignment" => one || two || held("H"),
            "drop disagreement" | "weak transition" => one && two || (one || two) && even,
            "check extra bars against phrase count" => one,
            _ if note.starts_with("C ") => one,
            _ if note.starts_with("E ") => two,
            _ => false,
        }
    }

    fn follow(&self, plan: &mut Plan, hot: &Hot) {
        let near = 30. / plan.bpm;
        for name in self.guide.names() {
            if let (Some(at), Some(own)) = (plan.hot.get_mut(&name.to_string()), hot.get(&name)) {
                if (0.002..near).contains(&(*at - own).abs()) {
                    *at = *own;
                }
            }
        }
        if !hot.is_empty() {
            for name in &self.guide.cleared {
                let name = name.to_string();
                plan.hot.remove(&name);
                plan.pink_hot.retain(|slot| *slot != name);
            }
        }
    }

    fn led(&self) -> bool {
        self.answer.is_some() && self.guide.sets.iter().any(|set| set.live)
    }

    fn basis(&self) -> Option<String> {
        let mut names: Vec<String> = self.guide.grid.then(|| "grid".into()).into_iter().collect();
        if self.led() {
            names.extend(self.guide.names().iter().map(char::to_string));
        }
        let (last, rest) = names.split_last()?;
        Some(if rest.is_empty() { format!("your {last}") } else { format!("your {} and {last}", rest.join(", ")) })
    }

    fn why(&self) -> Vec<String> {
        let mut why: Vec<String> = self.basis().map(|basis| format!("Follows {basis}.")).into_iter().collect();
        why.extend(self.answer.iter().flat_map(|a| a.why.clone()));
        why
    }

    fn told(&self) -> Option<String> {
        let fakes = self.answer.iter().flat_map(|a| [('C', a.drops.lead), ('E', a.drops.again)].map(|(slot, bars)| (slot, bars, a)));
        let fakes = fakes
            .filter(|(slot, bars, a)| a.why.iter().any(|w| w.starts_with(&format!("{bars} bars before {slot} are a fake-out"))))
            .map(|(slot, bars, _)| format!(", {bars}-bar fake-out before {slot}"));
        self.basis().map(|basis| format!("from {basis}{}", fakes.collect::<String>()))
    }
}

fn propose(e: &Evidence, t: &Track, p: &Profile, parts: Parts, forest: Option<&Forest>) -> Result<Value, String> {
    let parts = Parts { grid: parts.grid && !t.locked, ..parts };
    let said = Letters::ZK.turn(if parts.hot { p.letters } else { t.letters });
    let tell = |list: Vec<String>| list.iter().map(|text| spoken(text, said)).collect::<Vec<_>>();
    if !(parts.grid || parts.hot || parts.memory) {
        return Err("The beatgrid is locked in Rekordbox.".into());
    }
    if e.tempo.is_empty() && e.notes.iter().any(|n| n == "inconsistent pulse windows") {
        return Err("The tempo changes. The beats were unclear, so the grid and cues stayed as they were.".into());
    }
    if let Some(plan) = e.bent() {
        if !parts.grid {
            return Err("The tempo changes during this track, so no cues were placed.".into());
        }
        let mut notes = vec!["The tempo changes. This grid stays in NU CRATE. Cues stay as they are.".to_owned()];
        notes.extend(e.notes.iter().map(|n| plain(n)));
        let parts = Parts { grid: true, hot: false, memory: false };
        return Ok(json!({"plan": plan, "parts": parts, "notes": tell(notes), "personal": p.personal(), "why": [], "told": null, "sure": false}));
    }
    let lead = guided(e, t, p);
    let mut notes: Vec<String> = Vec::new();
    e.notes.iter().filter(|n| !lead.as_ref().is_some_and(|l| l.settles(n))).map(|n| plain(n)).for_each(|n| {
        if !notes.contains(&n) {
            notes.push(n)
        }
    });
    let mut grid = e.clone();
    if let Some(lead) = &lead {
        grid = lead.evidence.clone();
    } else if !parts.grid {
        if !t.gridded() {
            return Err("This track has no beatgrid to place cues on.".into());
        }
        let off = "The drops do not fit this beatgrid.";
        let (moved, clean) = e.moved(t.bpm, t.first).ok_or(off)?;
        if !clean {
            notes.push(off.into());
        }
        grid = moved;
    }
    let mut parts = parts;
    let plan = match layout::place(p, &grid, forest) {
        Some(mut plan) => {
            if let Some(lead) = &lead {
                lead.follow(&mut plan, &t.hot);
                if e.anchors.is_none() {
                    notes.push("The vocals were not measured, so every cue is blue.".into());
                }
            }
            plan
        }
        None if parts.grid => {
            notes = vec!["No clear drops found. This is only a beatgrid.".into()];
            parts = Parts { grid: true, hot: false, memory: false };
            Plan {
                bpm: grid.bpm,
                first: grid.downbeat(),
                hot: BTreeMap::new(),
                memory: vec![],
                pink_hot: vec![],
                pink_memory: vec![],
                beats: vec![],
            }
        }
        None => return Err("No clear drops found.".into()),
    };
    if !sound(&plan, grid.seconds, p.memory.limit) {
        return Err("The analysis gave an unusable result.".into());
    }
    let sure = notes.is_empty();
    if parts.memory && plan.memory.len() < p.memory.limit {
        notes.push(format!("Only {} memory cues fit.", plan.memory.len()));
    }
    let led = lead.as_ref().is_some_and(Lead::led);
    let told = lead.as_ref().and_then(Lead::told).map(|text| spoken(&text, said));
    let why = lead.map_or(vec![], |lead| lead.why());
    Ok(json!({"plan": plan.written(p.letters), "parts": parts, "notes": tell(notes), "personal": p.personal(), "why": tell(why), "told": told, "sure": led || sure}))
}

fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let part = path.with_extension("part");
    fs::write(&part, data)?;
    fs::rename(part, path)
}

fn proof(e: &Evidence, t: &Track, p: &Profile, forest: Option<&Forest>, range: Option<Span>) -> Option<Value> {
    let m = fs::metadata(&t.path).ok().filter(|_| e.tempo.is_empty())?;
    let mut cues: Vec<Value> = vec![];
    let lead = guided(e, t, p);
    let laid = lead.as_ref().map_or(e, |lead| &lead.evidence);
    let plan = layout::place(p, laid, forest).map(|mut plan| {
        if let Some(lead) = &lead {
            lead.follow(&mut plan, &t.hot);
        }
        plan
    });
    let open: Vec<_> = e.notes.iter().filter(|n| !lead.as_ref().is_some_and(|l| l.settles(n))).cloned().collect();
    if let Some(plan) = plan.filter(|plan| sound(plan, e.seconds, p.memory.limit)) {
        let near = |a: f64, b: f64| (a - b).abs() < 0.002;
        let (plan, personal) = (plan.written(p.letters), p.personal());
        let hot = plan.hot.iter().filter(|(slot, _)| !personal.contains(slot));
        cues.extend(hot.map(|(slot, at)| json!({"slot": slot, "ms": at * 1000., "pink": plan.pink_hot.contains(slot)})));
        cues.extend(plan.memory.iter().map(|at| json!({"slot": "M", "ms": at * 1000., "pink": plan.pink_memory.iter().any(|pink| near(*pink, *at))})));
    }
    let mut tempo = json!({"fit": e.proof["fit"], "alternatives": e.proof["options"]});
    if let Some(range) = range {
        tempo["range"] = json!([range.low, range.high]);
    }
    let mut proof = json!({
        "id": t.id, "uuid": t.uuid, "file": [m.len(), m.mtime(), m.mtime_nsec()],
        "plan": {
            "first": [1, e.bpm * 100., e.downbeat() * 1000.], "beats": e.beats,
            "tempo_decision": tempo,
            "mode": {"hits": e.proof["hits"], "mad": e.proof["spread"]},
            "accent": {"margin": e.proof["accent"]},
            "eligible": !cues.is_empty(), "review": spoken(&open.join(", "), Letters::ZK.turn(p.letters)), "cues": cues,
        }
    });
    if !p.letters.plain() {
        proof["plan"]["letters"] = json!(p.letters.to_string());
    }
    Some(proof)
}

struct Run {
    job: Job,
    profile: Profile,
    token: u64,
    forest: Option<Forest>,
    clock: Instant,
    ready: bool,
    crashes: u32,
}

impl Run {
    fn key(&self, t: &Track) -> Option<(PathBuf, String)> {
        let m = fs::metadata(&t.path).ok()?;
        let key = json!([
            self.token, self.job.stems, t.path, m.len(), m.mtime(), m.mtime_nsec(), t.uuid, t.artist, t.title, t.genre
        ])
        .to_string();
        let mut h = DefaultHasher::new();
        key.hash(&mut h);
        Some((self.job.work.join(format!("evidence/{:016x}.json", h.finish())), key))
    }

    fn known(&self, t: &Track) -> Option<Evidence> {
        let (path, key) = self.key(t)?;
        let kept: Kept = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        let e = &kept.evidence;
        if kept.key != key || !e.sane() || e.notes.iter().any(|n| n == "inconsistent pulse windows") {
            return None;
        }
        let corrected = || e.tempo.is_empty() && guided(e, t, &self.profile).is_some_and(|lead| lead.guide.grid && lead.evidence.bpm == t.bpm);
        let turned = || t.span(self.job.parts).is_some_and(|span| agrees(e.counted(span).bpm, t.bpm));
        (agrees(e.bpm, t.bpm) || turned() || corrected()).then(|| kept.update(Some(&path), t, &self.profile))
    }

    fn join(&mut self, join: Join, queue: &mut VecDeque<usize>) {
        let mut new = vec![];
        for t in join.tracks {
            let t = t.roles(self.profile.letters);
            match self.known(&t) {
                Some(e) => self.answer(&t, &e, None),
                None => {
                    new.push(self.job.tracks.len());
                    self.job.tracks.push(t);
                }
            }
        }
        if join.next {
            new.into_iter().rev().for_each(|i| queue.push_front(i));
        } else {
            queue.extend(new);
        }
    }

    fn answer(&mut self, t: &Track, e: &Evidence, seconds: Option<f64>) {
        if self.forest.is_none() && self.profile.memory.learned.contains(&e.family) {
            self.forest = Forest::open(&self.job.work);
            if self.forest.is_none() {
                return failed(t, "The analysis gave an unusable result.");
            }
        }
        let span = t.span(self.job.parts);
        let counted = span.map(|span| (e.counted(span), e.bpm));
        let range = span.filter(|_| counted.as_ref().is_some_and(|(next, bpm)| next.bpm != *bpm));
        let e = counted.as_ref().map_or(e, |both| &both.0);
        let t = &Track { count: span.and_then(|span| span.beside(t.bpm, e.bpm)), ..t.clone() };
        match propose(e, t, &self.profile, self.job.parts, self.forest.as_ref()) {
            Ok(mut done) => {
                if !t.id.is_empty() && t.id.bytes().all(|b| b.is_ascii_digit()) {
                    if let Some(data) = proof(e, t, &self.profile, self.forest.as_ref(), range) {
                        let _ = atomic(&self.job.work.join(format!("proof/{}.json", t.id)), data.to_string().as_bytes());
                    }
                }
                done["event"] = json!("result");
                done["id"] = json!(t.id);
                done["seconds"] = json!(seconds);
                say(done);
            }
            Err(why) => failed(t, &why),
        }
    }

    fn event(&mut self, event: Value, flight: &mut VecDeque<Flight>) {
        let place = event["path"].as_str().and_then(|p| flight.iter().position(|f| f.path == p));
        let Some(place) = place else {
            if event["stage"] == "ready" {
                self.ready = true;
                self.clock = Instant::now();
            }
            return;
        };
        let t = self.job.tracks[flight[place].index].clone();
        if let Some(name) = event["stage"].as_str() {
            let f = &mut flight[place];
            let value = event["value"].as_f64().filter(|v| (0.0..=1.0).contains(v)).unwrap_or(0.);
            f.progress = f.progress.max(0.05 + 0.9 * value);
            return stage(&t, name, f.progress);
        }
        if event["evidence"].is_null() && event["failure"].is_null() {
            return;
        }
        let f = flight.remove(place).unwrap();
        self.crashes = 0;
        if let Some(copy) = &f.copy {
            let _ = fs::remove_file(copy);
        }
        let seconds = self.clock.elapsed().as_secs_f64();
        self.clock = Instant::now();
        if let Some(why) = event["failure"].as_str() {
            return failed(&t, reason(why));
        }
        match serde_json::from_value::<Evidence>(event["evidence"].clone()) {
            Ok(e) if e.sane() => {
                kin::heard(&self.job.work, &f.path, Row::new(&t.uuid, &t.path), e.bpm, &event["heard"]);
                let (path, key) = self.key(&t).unzip();
                let kept = Kept { key: key.unwrap_or_default(), evidence: e, version: 0, original: None };
                let e = kept.update(path.as_deref(), &t, &self.profile);
                self.answer(&t, &e, Some(seconds));
            }
            _ => failed(&t, "The analysis gave an unusable result."),
        }
    }
}

fn prepare(job: Job) -> Result<(Run, Engine, File), String> {
    if job.schema != 1 {
        return Err("This analysis needs a newer NU CRATE.".into());
    }
    let text = fs::read_to_string(&job.profile).map_err(|_| "The cue profile is missing.")?;
    let profile = Profile::read(&text)?.roles();
    if !(job.parts.grid || job.parts.hot || job.parts.memory) {
        return Err("Turn on beatgrid, hot cues or memory cues first.".into());
    }
    let engine = Engine::read(&job.engine)?;
    let folder = |e: io::Error| format!("The analysis folder cannot be used. {e}");
    for name in ["evidence", "proof"] {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(job.work.join(name)).map_err(folder)?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(job.work.join("lock"))
        .map_err(folder)?;
    lock.try_lock().map_err(|_| "Another analysis is running.")?;
    let store = job.work.join("measurements.sqlite");
    if fs::metadata(&store).is_ok_and(|m| m.len() > 1 << 30) {
        for end in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{end}", store.display()));
        }
    }
    let token = engine.token(&job.stems);
    Ok((Run { job, profile, token, forest: None, clock: Instant::now(), ready: false, crashes: 0 }, engine, lock))
}

fn work(mut run: Run, engine: Engine) -> Result<(), String> {
    let (tell, inbox) = channel();
    let control = tell.clone();
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if let Ok(join) = serde_json::from_str(&line) {
                let _ = control.send(Message::More(join));
            } else if let Ok(ask) = serde_json::from_str::<Hold>(&line) {
                let _ = control.send(Message::Hold(ask.hold));
            }
        }
        let _ = control.send(Message::Closed);
    });
    let mut queue = VecDeque::new();
    let asked = std::mem::take(&mut run.job.tracks);
    run.join(Join { tracks: asked, next: false }, &mut queue);
    let Some(&first) = queue.front() else { return Ok(()) };
    if let Some(why) = engine.missing(&run.job.stems) {
        return Err(why);
    }
    if engine.hints() {
        engine.command(&run.job.stems, &run.job.work)?;
    }
    let mut rest = Rest::default();
    if engine.hints() {
        rest.power = Power::look().wait();
        let tell = tell.clone();
        thread::spawn(move || {
            while tell.send(Message::Power(Power::look())).is_ok() {
                thread::sleep(Duration::from_secs(60));
            }
        });
    }
    let mut resting = None;
    stage(&run.job.tracks[first], "load", 0.02);
    let mut driver: Option<Driver> = None;
    let mut flight: VecDeque<Flight> = VecDeque::new();
    let mut flushed = true;
    let mut starts = 0;
    let mut heard = Instant::now();
    let mut front = (usize::MAX, 0.);
    while !(queue.is_empty() && flight.is_empty()) {
        if rest.why() != resting {
            resting = rest.why();
            if let Some(d) = driver.as_mut().filter(|_| engine.hints()) {
                d.send(json!({"hold": resting.is_some()}));
            }
            say(json!({"event": if resting.is_some() { "held" } else { "resumed" }, "reason": resting}));
            run.clock = Instant::now();
        }
        while resting.is_none() && flight.len() < rest.lanes() && !queue.is_empty() {
            let index = queue[0];
            if front.0 != index {
                front = (index, song::seconds(Path::new(&run.job.tracks[index].path)).unwrap_or(0.));
            }
            if front.1 >= song::LONGEST as f64 {
                queue.pop_front();
                failed(&run.job.tracks[index], "2 hours or longer.");
                continue;
            }
            let alone = front.1 > ALONE || front.1 <= 0.;
            if !flight.is_empty() && (alone || flight[0].alone) {
                break;
            }
            if driver.is_none() {
                driver = Some(engine.start(&run.job.stems, &run.job.work, starts, &tell)?);
                starts += 1;
                heard = Instant::now();
            }
            queue.pop_front();
            let t = &run.job.tracks[index];
            let audio = match engine::readable(Path::new(&t.path), &run.job.work, engine.hints()) {
                Ok(audio) => audio,
                Err(why) => {
                    failed(t, &why);
                    continue;
                }
            };
            let path = audio.path.to_string_lossy().into_owned();
            if flight.iter().any(|f| f.path == path) {
                queue.push_front(index);
                break;
            }
            stage(t, "read", 0.03);
            let mut row = json!({"track": {"path": path, "uuid": t.uuid, "artist": t.artist, "title": t.title, "genre": t.genre}});
            if engine.hints() {
                row["track"]["bpm"] = json!(t.bpm);
            }
            flight.push_back(Flight { index, path, copy: audio.copy.then_some(audio.path), progress: 0.03, alone });
            driver.as_mut().unwrap().send(row);
            flushed = false;
        }
        if !flushed && (flight.len() < 2 || queue.is_empty()) {
            flushed = true;
            if let Some(d) = &mut driver {
                d.send(engine::flush());
            }
        }
        if queue.is_empty() && flight.is_empty() {
            break;
        }
        let mut stopped = false;
        match inbox.recv_timeout(Duration::from_millis(500)) {
            Ok(Message::Closed) => return Ok(()),
            Ok(Message::More(join)) => run.join(join, &mut queue),
            Ok(Message::Hold(asked)) => rest.playing = asked,
            Ok(Message::Power(power)) => rest.power = power.wait(),
            Ok(Message::Driver(n, event)) if driver.as_ref().is_some_and(|d| d.number == n) => {
                heard = Instant::now();
                run.event(event, &mut flight);
            }
            Ok(Message::Ended(n)) => stopped = driver.as_ref().is_some_and(|d| d.number == n),
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
        if resting.is_some() {
            heard = Instant::now();
            if engine.hints() && driver.is_some() && run.clock.elapsed() > LONG {
                driver = None;
                flight.drain(..).rev().for_each(|f| queue.push_front(f.index));
            }
        }
        let patience = if engine.hints() && !run.ready || flight.iter().any(|f| f.alone) { FIRST } else { SILENT };
        if stopped || (!flight.is_empty() && heard.elapsed() > patience) {
            driver = None;
            if !run.ready {
                return Err("The analysis could not start. Try again.".into());
            }
            run.crashes += 1;
            let Some(first) = flight.pop_front() else { continue };
            failed(&run.job.tracks[first.index], "The analysis stopped on this track.");
            flight.drain(..).rev().for_each(|f| queue.push_front(f.index));
            if run.crashes > 2 {
                return Err("The analysis engine keeps stopping.".into());
            }
        }
    }
    Ok(())
}

fn main() {
    let mut line = String::new();
    let read = io::stdin().read_line(&mut line);
    let job = match (read, serde_json::from_str::<Job>(&line)) {
        (Ok(_), Ok(job)) => prepare(job),
        _ => Err("The analysis request is damaged.".into()),
    };
    match job {
        Ok((run, engine, _lock)) => match work(run, engine) {
            Ok(()) => say(json!({"event": "done"})),
            Err(why) => say(json!({"event": "refused", "reason": why})),
        },
        Err(why) => say(json!({"event": "refused", "reason": why})),
    }
}
