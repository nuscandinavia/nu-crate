use crate::{layout::{self, Anchors, Evidence, Forest, Plan}, profile::Profile};
use cue_kernel::{
    guide::{Grid, Guide, Step},
    keyfind::{ear, lessons},
    kin::shelf,
    letters::Letters,
    second::{
        account::{self, Account, Kind},
        answer::Choice, wire,
        budget, find,
        genres::{self, Shelf},
        level::Level,
        models,
        run::{gentle, issue, Count, Issue},
        shape::Shape,
        sheet::{self, Facts, Spots, Timing},
        store::{mark, now, State},
        usage::{Plan as Told, Usage},
    },
    span::Span,
};
use serde::{Deserialize, Deserializer};
use serde_json::{json, value::RawValue, Value as V};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    os::unix::fs::MetadataExt,
    io::BufRead,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, Ordering}, mpsc::channel, Mutex},
    thread,
    time::{Duration, Instant},
};

#[path = "again.rs"]
mod again;
use again::{both, Asked, Asking};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const FEW: usize = 8;
const ALONE: u64 = 6 * 3600;
const LATER: u64 = 1800;
const SIGNED: u64 = 6 * 3600;
const LIMIT: Duration = Duration::from_secs(600);
const CLEAR: &str = "- When doubts is - the local analysis was sure. Change such a track only where the numbers clearly speak against now.\n";

#[derive(Deserialize, Clone, Copy)]
pub struct Parts {
    grid: bool,
    hot: bool,
    memory: bool,
    key: bool,
}

#[derive(Deserialize)]
pub struct Request {
    profile: PathBuf,
    parts: Parts,
    #[serde(default)]
    paid: bool,
    #[serde(default)]
    pending: bool,
    #[serde(default)]
    loaded: Vec<String>,
    #[serde(default)]
    recent: Vec<String>,
    #[serde(default)]
    range: Option<Span>,
    #[serde(default)]
    level: Level,
}

fn empty<'de, D: Deserializer<'de>>(source: D) -> std::result::Result<BTreeMap<String, bool>, D::Error> {
    Ok(Option::deserialize(source)?.unwrap_or_default())
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Song {
    id: String,
    uuid: String,
    path: String,
    genre: String,
    key: String,
    bpm: f64,
    first: f64,
    hot: BTreeMap<String, f64>,
    memory: Vec<f64>,
    protected: bool,
    #[serde(default, deserialize_with = "empty")]
    manual_colors: BTreeMap<String, bool>,
}

impl Song {
    fn grid(&self) -> Grid {
        let hot = self.hot.iter().filter_map(|(name, at)| Some((name.chars().next()?, *at))).collect();
        Grid { bpm: self.bpm, first: self.first, hot }
    }
    fn placed(&self, other: &Song) -> bool {
        self.bpm == other.bpm && self.first == other.first && self.hot == other.hot && self.memory == other.memory
    }
}

#[derive(Deserialize)]
struct Change {
    action: String,
    original: Song,
    proposed: Song,
}

#[derive(Deserialize)]
struct Found {
    original: Song,
    #[serde(default)]
    notes: Vec<String>,
}
#[derive(Deserialize)]
struct Results {
    results: Vec<Found>,
}

#[derive(Deserialize)]
struct Tracks<'a> {
    #[serde(borrow)]
    tracks: Vec<&'a RawValue>,
}
#[derive(Deserialize)]
struct Known {
    id: String,
    #[serde(default)]
    uuid: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    genre: String,
    #[serde(default)]
    bpm: f64,
}

struct Case {
    song: Song,
    cues: Option<Evidence>,
    key: bool,
    genre: bool,
    pending: bool,
    mark: String,
}

pub struct Desk<'a> {
    pub data: &'a Path,
    pub home: PathBuf,
    pub find: &'a dyn Fn(&Path, &[String]) -> Option<PathBuf>,
    pub limit: Duration,
}

fn doubt(note: &str) -> Option<&'static str> {
    Some(match note {
        "tempo or phase" | "inconsistent pulse windows" => "tempo",
        "accent" => "downbeat",
        "bar alignment" => "bar",
        "drop disagreement" => "drops",
        "weak transition" => "weak drop",
        "check extra bars against phrase count" => "extra bars",
        _ if note.ends_with("may be a return within an earlier drop") => "second drop may be a return",
        _ if note.ends_with("possible delayed drums") => "drums come in late",
        _ => return None,
    })
}

fn conventions(profile: &Profile) -> String {
    let phrase = profile.phrase;
    let mut lines = vec![format!("- Phrases are {phrase} bars long. From one drop to the next is usually a whole number of phrases, plus the extra bars.")];
    lines.push("- A drop is where bass and drums return at full strength after a build or a break. The first one counts, unless it is a fake-out of a few bars. With three or more, second is the last one.".into());
    if profile.extensions.is_empty() {
        lines.push("- lead and again are always 0.".into());
    } else {
        let list: Vec<String> = profile.extensions.iter().map(i64::to_string).collect();
        lines.push(format!("- A build can be {} bars longer than its phrase. That number is lead for the first drop and again for the second.", list.join(", ")));
    }
    for (anchor, words) in [("drop1", "the first drop"), ("drop2", "the last drop"), ("outro", "the outro")] {
        let used = profile.hot.iter().any(|hot| hot.anchor.as_deref() == Some(anchor));
        lines.push(if used { format!("- A cue stands on {words}, so it has to be exact.") } else { format!("- No cue stands on {words}. Keep it as it is in now.") });
    }
    lines.push("- One tempo per track. Take the tempo a DJ would count.\n".into());
    lines.join("\n")
}

pub fn letters(profile: &Path) -> Letters {
    fs::read_to_string(profile).ok().and_then(|text| Profile::read(&text).ok()).map(|profile| profile.roles().letters).unwrap_or_default()
}

pub fn roles(profile: &Path) -> Option<String> {
    let profile = Profile::read(&fs::read_to_string(profile).ok()?).ok()?;
    let list: Vec<String> = profile.hot.iter().filter_map(|hot| {
        let slot = &hot.slot;
        Some(match (hot.anchor.as_deref(), &hot.from) {
            (Some("drop1"), _) => format!("{slot} first drop"),
            (Some("drop2"), _) => format!("{slot} last drop"),
            (Some("outro"), _) => format!("{slot} outro"),
            (Some("personal"), _) => format!("{slot} personal"),
            (_, Some(from)) => {
                let bars = hot.bars.unwrap_or(-profile.phrase);
                format!("{slot} {} {} {from}", bars.abs(), if bars < 0 { "before" } else { "after" })
            }
            _ => return None,
        })
    }).collect();
    (!list.is_empty()).then(|| list.join(", "))
}

pub fn rules(profile: &Path) -> Option<String> {
    let profile = Profile::read(&fs::read_to_string(profile).ok()?).ok()?;
    let mut lines = vec![];
    let close = |hot: &crate::profile::Hot| {
        let near = hot.after.as_ref().zip(hot.apart).map(|(other, gap)| format!("it is {gap} bars or less after {other}"));
        let all: Vec<String> = near.into_iter().chain(hot.needs.as_ref().map(|_| "there is no break before the last drop".to_owned())).collect();
        if all.is_empty() { String::new() } else { format!(" It is left out when {}. Its memory stays.", all.join(" or ")) }
    };
    for hot in &profile.hot {
        let slot = &hot.slot;
        lines.push(match (hot.anchor.as_deref(), &hot.from) {
            (Some("drop1"), _) => format!("- {slot} is the first drop."),
            (Some("drop2"), _) => format!("- {slot} is the last drop, when there is more than one."),
            (Some("outro"), _) => format!("- {slot} is the outro{}.{}", hot.tail.map(|bars| format!(", or {bars} bars before the end when there is none")).unwrap_or_default(), close(hot)),
            (_, Some(from)) => {
                let bars = hot.bars.unwrap_or(-profile.phrase);
                let side = |bars: i64| format!("{} bars {}", bars.abs(), if bars < 0 { "before" } else { "after" });
                let near = hot.short.filter(|_| !hot.marker).map(|bars| format!(", or {} when the intro is short", bars.abs())).unwrap_or_default();
                let mark = hot.short.filter(|_| hot.marker).map(|bars| format!(" When the intro is short there is only a memory {} {from}.", side(bars))).unwrap_or_default();
                let list: Vec<String> = profile.extensions.iter().map(i64::to_string).collect();
                let more = if hot.extended && !list.is_empty() { format!(" That build can be {} bars longer.", list.join(", ")) } else { String::new() };
                format!("- {slot} is {} {from}{near}.{more}{mark}{}", side(bars), close(hot))
            }
            _ => format!("- {slot} is personal and is not judged."),
        });
    }
    let steps: Vec<String> = profile.memory.fill.iter().map(i64::to_string).collect();
    lines.push(format!("- Up to {} memories{}, then steps of {} bars. A phrase is {} bars.\n", profile.memory.limit,
        if profile.memory.on_hot_cues { ", one with each hot cue" } else { "" }, steps.join(", "), profile.phrase));
    Some(lines.join("\n"))
}

fn evidences(data: &Path, wanted: &HashSet<(&str, &str)>) -> HashMap<(String, String), (Evidence, String)> {
    if wanted.is_empty() {
        return HashMap::new();
    }
    #[derive(Deserialize)]
    struct Kept {
        key: String,
        evidence: Evidence,
    }
    type Key = (V, V, String, u64, i64, i64, String, V, V, V);
    let mut found: HashMap<(String, String), (i64, Evidence, String)> = HashMap::new();
    for entry in fs::read_dir(data.join("analysis/evidence")).into_iter().flatten().flatten() {
        let Ok(kept) = fs::read(entry.path()).map_err(|_| ()).and_then(|bytes| serde_json::from_slice::<Kept>(&bytes).map_err(|_| ())) else { continue };
        let Ok((_, _, path, len, seconds, parts, uuid, ..)) = serde_json::from_str::<Key>(&kept.key) else { continue };
        if !wanted.contains(&(uuid.as_str(), path.as_str())) || !kept.evidence.sane() {
            continue;
        }
        let same = fs::metadata(&path).is_ok_and(|file| (file.len(), file.mtime(), file.mtime_nsec()) == (len, seconds, parts));
        let at = entry.metadata().map_or(0, |file| file.mtime());
        let place = (uuid, path);
        if same && found.get(&place).is_none_or(|old| old.0 < at) {
            found.insert(place, (at, kept.evidence, format!("{len}-{seconds}-{parts}")));
        }
    }
    found.into_iter().map(|(place, (_, evidence, file))| (place, (evidence, file))).collect()
}

fn based(evidence: &Evidence, song: &Song, grid: bool) -> Option<Evidence> {
    let beat = 60. / evidence.bpm;
    let gap = (song.first - evidence.downbeat()) / (4. * beat);
    if (song.bpm - evidence.bpm).abs() < 0.011 && (gap - gap.round()).abs() * 4. * beat < 0.002 {
        let mut same = evidence.clone();
        if !grid {
            same.notes.retain(|note| !matches!(doubt(note), Some("tempo" | "downbeat" | "bar")));
        }
        return Some(same);
    }
    let (mut moved, clean) = evidence.moved(song.bpm, song.first)?;
    moved.notes.retain(|note| !matches!(doubt(note), Some("tempo" | "downbeat" | "bar")));
    clean.then_some(moved)
}

struct Library {
    cases: Vec<Case>,
    shelf: Option<Shelf>,
    seen: [usize; 2],
}

impl Library {
    fn read(data: &Path, request: &Request, state: &State) -> Result<Self> {
        let journal = data.join("changes.json");
        let saved = if journal.try_exists()? { cue_kernel::journal::read(&journal)? } else { vec![] };
        let pending: Vec<Found> = if request.pending {
            fs::read(data.join("analysis/results.json")).ok().and_then(|bytes| serde_json::from_slice::<Results>(&bytes).ok()).map(|saved| saved.results).unwrap_or_default()
        } else {
            vec![]
        };
        let catalog = fs::read(data.join("catalog.json"))?;
        let rows = serde_json::from_slice::<Tracks>(&catalog)?.tracks;
        let edited: HashSet<&str> = saved.iter().filter_map(|row| row["original"]["id"].as_str()).collect();
        let mut waiting: HashMap<&str, Vec<&Song>> = HashMap::with_capacity(pending.len());
        for found in &pending {
            let songs = waiting.entry(&found.original.id).or_default();
            if !found.notes.is_empty() {
                songs.push(&found.original);
            }
        }
        let (mut tracks, mut others, mut library) = (vec![], vec![], vec![]);
        for row in rows {
            let known: Known = serde_json::from_str(row.get())?;
            if edited.contains(known.id.as_str()) {
                tracks.push(serde_json::from_str::<V>(row.get())?);
            } else if waiting.contains_key(known.id.as_str()) {
                others.push(serde_json::from_str::<Song>(row.get())?);
            }
            library.push(known);
        }
        let mut stories: HashMap<(&str, &str), Vec<Change>> = HashMap::new();
        for row in &saved {
            if let (Some(id), Some(uuid), Ok(change)) = (row["original"]["id"].as_str(), row["original"]["uuid"].as_str(), Change::deserialize(row)) {
                stories.entry((id, uuid)).or_default().push(change);
            }
        }
        let songs: Vec<Song> = cue_kernel::journal::current(&saved, &tracks).into_iter().filter_map(|(_, song)| serde_json::from_value(song).ok()).chain(others).collect();
        let letters = letters(&request.profile);
        let mut cases = vec![];
        for (age, song) in songs.into_iter().enumerate() {
            if song.protected || song.uuid.is_empty() {
                continue;
            }
            let story = stories.get(&(song.id.as_str(), song.uuid.as_str())).map(Vec::as_slice).unwrap_or_default();
            let analyzed = |change: &Change| ["Analyze", "Analyse"].iter().any(|word| change.action.starts_with(word));
            let moved = story.iter().rfind(|change| !change.original.placed(&change.proposed));
            let mut steps: Vec<Step> = story.iter().filter(|change| change.original.bpm != change.proposed.bpm || change.original.first != change.proposed.first || change.original.hot != change.proposed.hot)
                .map(|change| Step { action: change.action.clone(), before: change.original.grid(), after: change.proposed.grid() }).collect();
            let mut now = song.grid();
            Letters::story(&mut steps, &mut now, letters);
            let hand = Guide::read(&steps, &now);
            let own = hand.any() || !hand.cleared.is_empty() || !song.manual_colors.is_empty();
            let waits = waiting.get(song.id.as_str()).is_some_and(|songs| {
                songs.iter().any(|original| original.uuid == song.uuid && original.placed(&song))
            });
            let ours = moved.is_some_and(|change| analyzed(change) && change.proposed.placed(&song));
            let named = story.iter().rfind(|change| change.original.key != change.proposed.key || change.action.starts_with(lessons::FOUND) || change.action == "Key");
            let key = request.parts.key && named.is_some_and(|change| change.action == lessons::UNSURE && change.proposed.key == song.key);
            let genre = song.genre.is_empty() && story.iter().any(|change| analyzed(change) || change.action.starts_with(lessons::FOUND))
                && !story.iter().any(|change| change.original.genre != change.proposed.genre);
            let cues = (request.parts.hot || request.parts.memory) && !own && (ours || waits);
            if cues || key || genre {
                cases.push((age, cues, Case { song, cues: None, key, genre, pending: waits, mark: String::new() }));
            }
        }
        let wanted = cases.iter().filter(|case| case.1).map(|case| (case.2.song.uuid.as_str(), case.2.song.path.as_str())).collect();
        let mut evidence = evidences(data, &wanted);
        let shelf = cases.iter().any(|case| case.2.genre).then(|| shelf::read(&data.join(shelf::FILE)).ok()).flatten().map(|rows| {
            Shelf::new(rows, library.iter().map(|song| genres::Known { uuid: &song.uuid, path: &song.path, genre: &song.genre, bpm: song.bpm }))
        });
        let plays = played(data);
        let mut recent = HashMap::new();
        for (i, id) in request.recent.iter().chain(&plays).enumerate() {
            recent.entry(id.as_str()).or_insert(i);
        }
        let mut list: Vec<(_, Case)> = vec![];
        let mut seen = [0; 2];
        for (age, cues, mut case) in cases {
            let mut file = String::new();
            if let Some((found, stamp)) = evidence.remove(&(case.song.uuid.clone(), case.song.path.clone())).filter(|_| cues) {
                let found = match request.range.filter(|_| request.parts.grid) {
                    Some(span) => found.counted(span),
                    None => found,
                };
                let grid = if case.pending { Some(found) } else { based(&found, &case.song, request.parts.grid) };
                let unsure = |found: &Evidence| found.notes.iter().any(|note| doubt(note).is_some());
                let grid = grid.filter(|found| found.anchors.is_some());
                seen = [seen[0] + usize::from(grid.is_some()), seen[1] + usize::from(grid.as_ref().is_some_and(unsure))];
                case.cues = grid.filter(|found| request.level.every() || unsure(found));
                file = stamp;
            }
            case.pending &= case.cues.is_some();
            case.genre &= shelf.is_some();
            if case.cues.is_none() && !case.key && !case.genre {
                continue;
            }
            let kinds = format!("{}{}{}", u8::from(case.cues.is_some()), if case.key { &case.song.key } else { "" }, u8::from(case.genre));
            case.mark = mark(&[&case.song.uuid, &file, &kinds]);
            if !state.asked.contains(&case.mark) {
                let loaded = request.loaded.iter().position(|id| id == &case.song.id).unwrap_or(usize::MAX);
                let last = recent.get(case.song.id.as_str()).copied().unwrap_or(usize::MAX);
                list.push(((loaded, !case.pending, last, usize::MAX - age), case));
            }
        }
        list.sort_by_key(|row| row.0);
        Ok(Self { cases: list.into_iter().map(|row| row.1).collect(), shelf, seen })
    }
}

fn played(data: &Path) -> Vec<String> {
    let text = fs::read_to_string(data.join("plays.log")).unwrap_or_default();
    let mut list: Vec<String> = vec![];
    let mut seen = HashSet::new();
    for id in text.lines().rev().take(2000).filter_map(|line| line.split_once(' ')).map(|row| row.1) {
        if seen.insert(id) {
            list.push(id.into());
        }
    }
    list
}

fn wide(evidence: &Evidence, shape: &Shape) -> Option<(i64, Spots)> {
    let beat = 60. / evidence.bpm;
    let start = (evidence.downbeat() / (4. * beat) + 1e-9).floor() as i64 * 4;
    let anchors = evidence.anchors.as_ref()?;
    let at = |bar: i64| usize::try_from(start + bar * 4).ok().filter(|beat| *beat <= shape.beats());
    Some((start, Spots { first: at(anchors.drop1)?, lead: anchors.extra1, second: anchors.drop2.and_then(at), again: anchors.extra2, outro: anchors.outro.and_then(at) }))
}

fn led(evidence: &Evidence, start: i64, spots: &Spots) -> Option<Evidence> {
    let mut next = evidence.clone();
    let count = |beat: usize| beat as i64 - start + evidence.phase;
    next.phase = count(spots.first).rem_euclid(4);
    let bar = |beat: usize| (count(beat) - next.phase).div_euclid(4);
    next.anchors = Some(Anchors { drop1: bar(spots.first), drop2: spots.second.map(bar), outro: spots.outro.map(bar), extra1: spots.lead, extra2: spots.again });
    next.sane().then_some(next)
}

impl Case {
    fn facts(&self, shelf: Option<&Shelf>, level: Level) -> (Facts, i64) {
        let depth = level.depth();
        let mut facts = Facts::default();
        let mut start = 0;
        let path = Path::new(&self.song.path);
        let sound = if self.cues.is_some() { ear::hear(path) } else { None };
        if let (Some(evidence), Some(sound)) = (&self.cues, &sound) {
            let loose = evidence.notes.iter().filter_map(|note| doubt(note)).any(|word| ["tempo", "downbeat", "bar"].contains(&word));
            let shape = Shape::new(sound, evidence.bpm, evidence.downbeat(), &evidence.voice, loose);
            if let Some((from, now, mut shape)) = shape.and_then(|shape| wide(evidence, &shape).map(|(from, now)| (from, now, shape))) {
                if let Some([rises, falls]) = depth.turns {
                    shape.turns = shape.find(loose, rises, falls);
                }
                start = from;
                let mut doubts: Vec<&'static str> = vec![];
                for word in evidence.notes.iter().filter_map(|note| doubt(note)) {
                    if !doubts.contains(&word) {
                        doubts.push(word);
                    }
                }
                let proof = &evidence.proof;
                let tempos = proof["options"].as_array().into_iter().flatten().filter_map(|pair| Some((pair[0].as_f64()?, pair[1].as_f64()?))).take(4).collect();
                facts.timing = Some(Timing { bpm: evidence.bpm, tempos, fit: proof["fit"].as_u64().unwrap_or(0), accent: proof["accent"].as_f64().unwrap_or(0.), doubts, now, shape });
            }
        }
        if self.key {
            #[cfg(not(test))]
            let chances = cue_kernel::keyfind::chances(path);
            #[cfg(test)]
            let chances = trials::chances(path);
            let mut list: Vec<(&'static str, f64)> = chances.iter().filter_map(|(name, chance)| Some((sheet::KEYS.into_iter().find(|key| key == name)?, f64::from(*chance)))).collect();
            list.sort_by(|a, b| b.1.total_cmp(&a.1));
            list.truncate(depth.keys);
            list.retain(|key| key.1 >= 0.01);
            facts.key = list;
        }
        if let Some(shelf) = shelf.filter(|_| self.genre) {
            facts.genres = shelf.near(&self.song.uuid, &self.song.path, self.song.bpm);
        }
        (facts, start)
    }

    fn change(&self, choice: &Choice, start: i64, desk: &Judge) -> Option<V> {
        let mut plan: Option<Plan> = None;
        if let Some(evidence) = self.cues.as_ref().filter(|_| choice.agreed && (self.pending || choice.bpm.is_some() || choice.spots.is_some())) {
            let next = match (choice.bpm, &choice.spots) {
                (Some(bpm), _) => evidence.moved(bpm, evidence.downbeat()).filter(|moved| moved.1).map(|moved| moved.0),
                (None, Some(spots)) => led(evidence, start, spots),
                (None, None) => Some(evidence.clone()),
            };
            plan = next.and_then(|next| layout::place(&desk.profile, &next, desk.forest.as_ref()).filter(|plan| fits(plan, next.seconds, desk.profile.memory.limit)))
                .map(|plan| plan.written(desk.profile.letters));
        }
        let key = choice.key.filter(|key| *key != self.song.key);
        let genre = choice.genre.and_then(|name| desk.shelf.as_ref()?.own(name));
        if plan.is_none() && key.is_none() && genre.is_none() {
            return None;
        }
        let song = &self.song;
        let parts = desk.request.parts;
        Some(json!({"event": "change", "mark": self.mark, "id": song.id, "uuid": song.uuid, "pending": self.pending && plan.is_some(),
            "was": {"bpm": song.bpm, "first": song.first, "hot": song.hot, "memory": song.memory, "key": song.key},
            "plan": plan, "parts": {"grid": parts.grid, "hot": parts.hot, "memory": parts.memory}, "personal": desk.profile.personal(), "key": key, "genre": genre}))
    }
}

fn fits(plan: &Plan, seconds: f64, limit: usize) -> bool {
    let inside = |at: &f64| at.is_finite() && (0.0..seconds).contains(at);
    layout::TEMPI.contains(&plan.bpm) && (0.0..960. / plan.bpm).contains(&plan.first) && plan.memory.len() <= limit
        && plan.memory.iter().chain(plan.hot.values()).all(inside) && plan.memory.windows(2).all(|pair| pair[0] < pair[1])
}

struct Judge<'a> {
    request: &'a Request,
    profile: Profile,
    forest: Option<Forest>,
    shelf: Option<Shelf>,
}

pub fn program(desk: &Desk, state: &State) -> Option<PathBuf> {
    (desk.find)(&desk.home, &state.old)
}

fn meet(desk: &Desk, state: &mut State, cancel: &AtomicBool) -> std::result::Result<(PathBuf, Account), Issue> {
    let mut last = issue("missing", "");
    while let Some(path) = program(desk, state) {
        match account::read(&path, cancel) {
            Ok(account) => {
                state.with(find::mark(&path));
                return Ok((path, account));
            }
            Err(found) if found.kind == "old" => {
                state.old.push(find::mark(&path));
                last = found;
            }
            Err(found) => return Err(found),
        }
    }
    if last.kind == "missing" && !state.old.is_empty() {
        last = issue("old", "");
    }
    Err(last)
}

pub fn look(desk: &Desk) -> V {
    let state = State::load(desk.data);
    json!({"state": if program(desk, &state).is_some() { "found" } else if state.old.is_empty() { "missing" } else { "old" }})
}

fn told(account: &Account, state: &State) -> V {
    let model = models::order(&account.models, state.model.as_deref(), &state.refused, now()).into_iter().next().flatten();
    let pause = budget::pause(account);
    json!(Told::of(account, model.map(|model| model.efforts).unwrap_or_default(), pause))
}

pub fn account(desk: &Desk, cancel: &AtomicBool) -> V {
    let mut state = State::load(desk.data);
    let before = state.clone();
    state.old.clear();
    let found = meet(desk, &mut state, cancel);
    if state != before {
        let _ = state.save(desk.data);
    }
    match found {
        Ok((_, account)) => json!({"state": account.state(), "plan": account.plan, "costs": account.costs(), "told": told(&account, &state)}),
        Err(found) => json!({"state": match found.kind { "missing" | "old" | "canceled" => found.kind, _ => "away" }}),
    }
}

pub fn run(desk: &Desk, request: &Request, cancel: &AtomicBool, taken: &dyn Fn() -> Vec<String>, say: &mut dyn FnMut(V) -> Result<()>) -> Result<()> {
    gentle();
    let _lock = crate::ReviewLock::take(desk.data.join(".second.lock"))?;
    let mut state = State::load(desk.data);
    let start = now();
    budget::trim(&mut state.spent, start);
    if request.parts.grid || request.parts.hot || request.parts.memory || request.parts.key {
        for change in &state.waiting {
            say(change.clone())?;
        }
    }
    let done = |state: &str, next: u64, left: usize| json!({"event": "done", "state": state, "next": next.saturating_sub(now()).max(60), "left": left});
    if state.rest > start {
        return say(done("rest", state.rest, 0));
    }
    if request.level == Level::Manual || !desk.data.join("catalog.json").exists() {
        return say(done("idle", start + SIGNED, 0));
    }
    let Library { mut cases, shelf, seen } = Library::read(desk.data, request, &state)?;
    let _ = Usage::change(desk.data, |usage| usage.saw(seen[0], seen[1]));
    if cases.is_empty() {
        return say(done("idle", start + SIGNED, 0));
    }
    let text = fs::read_to_string(&request.profile)?;
    let forest = Forest::open(&desk.data.join("analysis"));
    let judge = Judge { request, profile: Profile::read(&text)?.roles(), forest, shelf };
    let level = request.level;
    let depth = level.depth();
    let mut rules = conventions(&judge.profile);
    if level.every() {
        rules.push_str(CLEAR);
    }
    let brief = wire::instructions(&rules);
    let schema = wire::choice_schema().to_string();
    let mut first = true;
    loop {
        let soon = cases.first().is_some_and(|case| request.loaded.contains(&case.song.id));
        let last = state.spent.iter().map(|row| row[0] as u64).max().unwrap_or(0);
        if cases.is_empty() || !soon && cases.len() < FEW && last + ALONE > now() {
            state.save(desk.data)?;
            return say(done("idle", if cases.is_empty() { now() + SIGNED } else { last + ALONE }, cases.len()));
        }
        let (path, account) = match meet(desk, &mut state, cancel) {
            Ok(found) => found,
            Err(found) => {
                state.rest = if ["missing", "old", "canceled"].contains(&found.kind) { 0 } else { now() + LATER };
                state.save(desk.data)?;
                return say(done(found.kind, now() + SIGNED, cases.len()));
            }
        };
        if !matches!(account.kind, Kind::Plan | Kind::Key) || account.costs() && !request.paid {
            state.save(desk.data)?;
            return say(done(account.state(), now() + SIGNED, cases.len()));
        }
        if let Some(until) = budget::wait(&account, level, &state.spent, state.rest, now()) {
            state.save(desk.data)?;
            return say(done("rest", until, cases.len()));
        }
        if first {
            first = false;
            say(json!({"event": "start", "left": cases.len()}))?;
        }
        let mut batch: Vec<(Case, Facts, i64)> = vec![];
        while batch.len() < depth.songs && !cases.is_empty() {
            if cancel.load(Ordering::Relaxed) {
                return say(done("canceled", now() + 60, cases.len()));
            }
            let case = cases.remove(0);
            let (facts, start) = case.facts(judge.shelf.as_ref(), level);
            if facts.any() {
                batch.push((case, facts, start));
            } else {
                state.asked.insert(case.mark);
            }
        }
        if batch.is_empty() {
            continue;
        }
        let facts: Vec<Facts> = batch.iter().map(|row| row.1.clone()).collect();
        let asking = Asking { desk, path: &path, brief: &brief, schema: &schema, level };
        let Asked { reply, mut after, mut count, sent } = asking.ask(&facts, &account, &mut state, cancel);
        let (text, wait) = match reply {
            Ok(text) => {
                state.trouble = 0;
                (text, None)
            }
            Err(found) if found.kind == "canceled" => {
                state.save(desk.data)?;
                return say(done("canceled", now() + 60, cases.len() + batch.len()));
            }
            Err(found) => {
                let until = match found.kind {
                    "limit" => after.as_ref().and_then(|account| budget::full(account, now())).unwrap_or(now() + 3 * 3600),
                    "signin" => now() + LATER,
                    "old" => {
                        state.old.push(find::mark(&path));
                        now()
                    }
                    _ => now() + LATER,
                };
                state.trouble += u32::from(["timeout", "codex", "tool"].contains(&found.kind));
                (String::new(), Some((found.kind, until)))
            }
        };
        if wait.is_none() || state.trouble > 1 {
            let mut choices = wire::choices(&text, &facts, &judge.profile.extensions);
            state.trouble = 0;
            let differs = |n: usize, choice: &Choice| {
                let (case, _, start) = &batch[n];
                let other = choice.bpm.is_some() || choice.spots.is_some() || choice.genre.is_some() || choice.key.is_some_and(|key| key != case.song.key);
                level.twice() && other && case.change(choice, *start, &judge).is_some()
            };
            let mut open: Vec<usize> = choices.iter().filter(|(n, choice)| differs(**n, choice)).map(|(n, _)| *n).collect();
            let room = after.clone().or((account.kind == Kind::Key).then_some(account)).filter(|account| budget::full(account, now()).is_none() && !cancel.load(Ordering::Relaxed));
            if let Some(account) = room.filter(|_| !open.is_empty()) {
                open.reverse();
                let facts: Vec<Facts> = open.iter().map(|n| facts[*n].clone()).collect();
                let again = asking.ask(&facts, &account, &mut state, cancel);
                count += again.count;
                after = again.after.or(after);
                if !again.reply.as_ref().is_err_and(|found| found.kind == "canceled") {
                    let found = again.reply.map(|text| wire::choices(&text, &facts, &judge.profile.extensions)).unwrap_or_default();
                    for (at, n) in std::mem::take(&mut open).into_iter().enumerate() {
                        choices.insert(n, both(&choices[&n], found.get(&at)));
                    }
                }
            }
            let _ = Usage::change(desk.data, |usage| usage.add(level, batch.len(), count));
            if count != Count::default() {
                say(json!({"event": "asked", "songs": batch.len(), "sent": sent, "read": count.read, "cached": count.cached, "wrote": count.wrote, "model": state.model,
                    "told": after.as_ref().map(|account| told(account, &state))}))?;
            }
            for (n, (case, _, start)) in batch.iter().enumerate().filter(|row| !open.contains(&row.0)) {
                state.asked.insert(case.mark.clone());
                if let Some(change) = choices.get(&n).and_then(|choice| case.change(choice, *start, &judge)) {
                    say(change.clone())?;
                    state.waiting.push(change);
                }
            }
        }
        state.rest = wait.map_or(0, |wait| wait.1);
        state.save(desk.data)?;
        let marks = taken();
        if !marks.is_empty() {
            state.taken(&marks);
            state.save(desk.data)?;
        }
        if let Some((kind, until)) = wait.filter(|wait| wait.0 != "old") {
            return say(done(kind, until, cases.len()));
        }
    }
}

pub fn settle(data: &Path, marks: &[String]) -> Result<()> {
    if marks.is_empty() {
        return Ok(());
    }
    let mut state = State::load(data);
    state.taken(marks);
    Ok(state.save(data)?)
}

pub fn main(word: &str, data: &Path, say: fn(&V) -> Result<()>) -> Result<()> {
    static CANCEL: AtomicBool = AtomicBool::new(false);
    static TAKEN: Mutex<Vec<String>> = Mutex::new(vec![]);
    let desk = Desk { data, home: std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default(), find: &chosen, limit: LIMIT };
    if word == "look" {
        return say(&look(&desk));
    }
    let (tell, asked) = channel();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(std::io::Result::ok) {
            match serde_json::from_str::<Taken>(&line) {
                Ok(list) => TAKEN.lock().unwrap().extend(list.taken),
                Err(_) => drop(tell.send(line)),
            }
        }
        CANCEL.store(true, Ordering::Relaxed);
    });
    if word == "state" {
        return say(&account(&desk, &CANCEL));
    }
    if word != "run" {
        return Err("Unknown word.".into());
    }
    let request: Request = serde_json::from_str(&asked.recv()?)?;
    let marks = || std::mem::take(&mut *TAKEN.lock().unwrap());
    let done = run(&desk, &request, &CANCEL, &marks, &mut |event| say(&event));
    let start = Instant::now();
    while !CANCEL.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(20) {
        thread::sleep(Duration::from_millis(50));
    }
    settle(data, &marks())?;
    done
}

#[derive(Deserialize)]
struct Taken {
    taken: Vec<String>,
}

fn chosen(home: &Path, old: &[String]) -> Option<PathBuf> {
    #[cfg(feature = "trial")]
    if let Some(path) = std::env::var_os("NU_CODEX") {
        return Some(PathBuf::from(path)).filter(|path| path.exists() && !old.contains(&find::mark(path)));
    }
    find::installed(home, old)
}

#[cfg(test)]
mod trials;
