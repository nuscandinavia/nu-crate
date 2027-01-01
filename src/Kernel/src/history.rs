use crate::journal::hand;
use crate::upkeep::{book::Book, store};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

mod neighbors;
mod sent;
mod stick;
#[cfg(test)]
mod sticktests;
mod tapes;
pub(crate) use tapes::pending;

const PAUSE: i64 = 10_800;
const NAMES: u64 = 1;
const LEAST: f64 = 30.;

#[derive(Deserialize)]
struct Request {
    history: PathBuf,
    plays: PathBuf,
    names: PathBuf,
    book: PathBuf,
    lengths: HashMap<String, f64>,
    #[serde(default)]
    counts: HashMap<String, u32>,
    #[serde(default)]
    sent: PathBuf,
    #[serde(default)]
    recordings: PathBuf,
    #[serde(default)]
    catalog: PathBuf,
    #[serde(default)]
    folder: Option<PathBuf>,
    #[serde(default)]
    sticks: PathBuf,
    #[serde(default)]
    scans: Vec<stick::Scan>,
}

#[derive(Deserialize, Default)]
struct Saved {
    #[serde(default)]
    read: i64,
    #[serde(default)]
    sets: Vec<Rekordbox>,
}

#[derive(Deserialize)]
struct Rekordbox {
    id: String,
    name: String,
    at: i64,
    #[serde(default)]
    timed: bool,
    plays: Vec<(String, Option<i64>)>,
}

#[derive(Serialize, Deserialize, Default)]
struct Names {
    version: u64,
    names: BTreeMap<String, String>,
}

#[derive(Serialize, Debug)]
struct Set {
    id: String,
    name: String,
    at: i64,
    timed: bool,
    own: bool,
    seconds: f64,
    exact: bool,
    tracks: Vec<String>,
    times: Vec<Option<i64>>,
    #[serde(skip)]
    starts: Vec<f64>,
    lost: usize,
    sent: u8,
    tapes: Vec<tapes::Shown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stick: Option<Stick>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gone: Vec<(usize, String, Option<i64>)>,
}

#[derive(Serialize, Debug)]
struct Stick {
    name: String,
    root: String,
    fresh: bool,
    grows: usize,
    have: usize,
    history: String,
    label: String,
    mark: String,
    count: bool,
    lines: Vec<(usize, String, String)>,
}

#[derive(Serialize, Default)]
struct Answer {
    sets: Vec<Set>,
    tracks: BTreeMap<String, (i64, u32)>,
    extra: BTreeMap<String, u32>,
}

fn logged(text: &str) -> Vec<Vec<(i64, &str, f64)>> {
    let mut plays: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let (at, id) = line.split_once(' ')?;
            let seconds = at.parse::<f64>().ok().filter(|t| t.is_finite() && *t > 0.)?;
            let start = if at.starts_with('+') { seconds } else { seconds.trunc() - 30. };
            Some((seconds as i64, id.trim(), start)).filter(|p| !p.1.is_empty())
        })
        .collect();
    plays.sort_by_key(|p| p.0);
    let mut sets: Vec<Vec<(i64, &str, f64)>> = Vec::new();
    for play in plays {
        match sets.last_mut().filter(|s| play.0 - s[s.len() - 1].0 <= PAUSE) {
            Some(set) => set.push(play),
            None => sets.push(vec![play]),
        }
    }
    sets
}

fn length(plays: &[(String, Option<i64>)], lengths: &HashMap<String, f64>) -> (f64, bool) {
    let own = |n: usize| lengths.get(&plays[n].0).copied().unwrap_or(0.);
    let exact = plays.len() > 1 && plays.iter().all(|p| p.1.is_some()) && plays.first().map(|p| p.1) != plays.last().map(|p| p.1);
    let sum = (0..plays.len())
        .map(|n| match (plays[n].1, plays.get(n + 1).and_then(|p| p.1)) {
            (Some(at), Some(next)) if exact => ((next - at).max(0) as f64).min(own(n).max(LEAST)),
            _ => own(n),
        })
        .sum();
    (sum, exact)
}

struct Ground {
    book: Book,
    sent: sent::Book,
    sets: Vec<Rekordbox>,
    read: i64,
    twins: HashMap<String, String>,
    own: Vec<Own>,
}

struct Own {
    at: i64,
    starts: Vec<f64>,
    plays: Vec<(String, Option<i64>)>,
    state: u8,
}

fn ground(request: &Request) -> Ground {
    let saved: Saved = std::fs::read(&request.history).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let book = Book::load(&request.book);
    let log = std::fs::read(&request.plays).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let sent = sent::Book::load(&request.sent);
    let now = |plays: Vec<(String, Option<i64>)>| plays.into_iter().map(|p| (book.now(&p.0).to_owned(), p.1)).collect::<Vec<_>>();
    let mut sets: Vec<Rekordbox> = saved.sets.into_iter().map(|s| Rekordbox { plays: now(s.plays), ..s }).collect();
    let (mut twins, mut own) = (HashMap::new(), Vec::new());
    for set in logged(&log) {
        let at = set[0].0;
        let starts = set.iter().map(|p| p.2).collect();
        let plays = now(set.into_iter().map(|p| (p.1.to_owned(), Some(p.0))).collect());
        let known = sent.of(at);
        let twin = sets.iter().position(|s| known.is_some_and(|k| k.history == s.id) || !s.plays.is_empty() && s.plays.iter().all(|p| plays.contains(p)));
        if let Some(twin) = twin {
            twins.insert(format!("rb-{}", sets.remove(twin).id), format!("nu-{at}"));
        }
        own.push(Own { at, starts, plays, state: sent::state(known, twin.is_some(), saved.read) });
    }
    Ground { book, sent, sets, read: saved.read, twins, own }
}

fn answer(request: &Request) -> Answer {
    let Ground { book, sent, sets, read, mut twins, own } = ground(request);
    let names: Names = store::load(&request.names, NAMES).ok().flatten().unwrap_or_default();
    let mut all: Vec<Set> = Vec::new();
    let mut add = |id: String, name: String, at: i64, timed: bool, starts: Option<Vec<f64>>, sent: u8, plays: Vec<(String, Option<i64>)>| {
        let known = |p: &(String, Option<i64>)| request.lengths.contains_key(&p.0);
        let own = starts.is_some();
        let starts = starts.unwrap_or_default().into_iter().zip(&plays).filter_map(|(t, p)| known(p).then_some(t)).collect();
        let gone: Vec<_> = plays.iter().enumerate().filter(|(_, p)| !known(p)).map(|(n, p)| (n, p.0.clone(), p.1)).collect();
        let plays: Vec<_> = plays.into_iter().filter(known).collect();
        if plays.is_empty() {
            return;
        }
        let lost = gone.len();
        let (seconds, exact) = length(&plays, &request.lengths);
        let (tracks, times) = plays.into_iter().unzip();
        all.push(Set { id, name, at, timed, own, seconds, exact, tracks, times, starts, lost, sent, tapes: vec![], stick: None, gone });
    };
    for set in own {
        let name = names.names.get(&set.at.to_string()).cloned().unwrap_or_default();
        add(format!("nu-{}", set.at), name, set.at, true, Some(set.starts), set.state, set.plays);
    }
    let here = |id: &str| request.lengths.contains_key(id);
    let look = stick::Look { book: &book, sent: &sent, read, here: &here };
    let shown = stick::show(&request.files(), &sets, &look);
    for set in sets.into_iter().filter(|s| !shown.twins.contains_key(&format!("rb-{}", s.id))) {
        add(format!("rb-{}", set.id), set.name, set.at, set.timed, None, sent::NEW, set.plays);
    }
    all.extend(shown.items.into_iter().map(|item| listed(item, &names.names, request, &book)));
    twins.extend(shown.twins);
    let played: HashSet<&str> = all.iter().filter(|s| s.own).flat_map(|s| s.tracks.iter().map(String::as_str)).collect();
    let kept = match &request.folder {
        Some(folder) => tapes::Tapes::look(&request.recordings, folder, &request.catalog, &played),
        None => tapes::Tapes::load(&request.recordings),
    };
    tapes::bind(&kept, &mut all, &twins, &request.lengths, &book);
    all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| b.id.cmp(&a.id)));
    let there: HashSet<&String> = twins.values().collect();
    let mut seen: BTreeMap<String, (i64, u32, u32)> = BTreeMap::new();
    let mut extra: BTreeMap<String, u32> = BTreeMap::new();
    for set in all.iter().filter(|s| s.stick.as_ref().is_none_or(|k| !k.fresh)) {
        for (n, (id, time)) in set.tracks.iter().zip(&set.times).enumerate().filter(|(_, (id, _))| !id.starts_with(stick::LINE)) {
            let row = seen.entry(id.clone()).or_default();
            row.0 = row.0.max(time.unwrap_or(set.at));
            if let Some(stick) = &set.stick {
                if n < stick.have || !stick.count {
                    row.1 += 1;
                } else {
                    row.2 += 1;
                    *extra.entry(id.clone()).or_default() += 1;
                }
                continue;
            }
            if set.own && !there.contains(&set.id) { row.2 += 1 } else { row.1 += 1 }
        }
    }
    for (id, count) in &request.counts {
        let id = book.now(id);
        if request.lengths.contains_key(id) {
            let row = seen.entry(id.to_owned()).or_default();
            row.1 = row.1.max(*count);
        }
    }
    Answer { sets: all, tracks: seen.into_iter().map(|(id, (at, rekordbox, own))| (id, (at, rekordbox + own))).collect(), extra }
}

impl Request {
    fn files(&self) -> stick::Files<'_> {
        stick::Files { shelf: &self.sticks, catalog: &self.catalog, scans: &self.scans }
    }
}

fn listed(item: stick::Item, names: &BTreeMap<String, String>, request: &Request, book: &Book) -> Set {
    let set = item.set;
    let (mut plays, mut lines, mut lengths) = (Vec::new(), Vec::new(), HashMap::new());
    for (n, (song, play)) in set.songs().into_iter().zip(&set.plays).enumerate() {
        let id = book.now(&song.id);
        let id = match request.lengths.get(id) {
            Some(long) => {
                lengths.insert(id.to_owned(), *long);
                id.to_owned()
            }
            None => {
                let line = format!("{}{}:{n}", stick::LINE, set.id);
                lengths.insert(line.clone(), song.seconds);
                lines.push((n, song.title, song.artist));
                line
            }
        };
        plays.push((id, play.1));
    }
    let (seconds, exact) = length(&plays, &lengths);
    let (tracks, times) = plays.into_iter().unzip();
    let named = names.get(set.id.trim_end_matches('+')).cloned();
    Set {
        name: named.clone().unwrap_or_else(|| set.name.clone()),
        at: set.at,
        timed: set.timed,
        own: false,
        seconds,
        exact,
        tracks,
        times,
        starts: vec![],
        lost: 0,
        sent: item.state,
        tapes: vec![],
        stick: Some(Stick {
            name: set.stick.clone(),
            root: item.root,
            fresh: item.fresh,
            grows: item.grows,
            have: item.covered,
            history: item.history,
            label: named.filter(|_| !set.paired).unwrap_or_else(|| set.label()),
            mark: format!("{}:{}", set.id.trim_end_matches('+'), set.plays.len()),
            count: !set.counted,
            lines,
        }),
        id: set.id,
        gone: vec![],
    }
}

unsafe fn bytes<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() { &[] } else { std::slice::from_raw_parts(from, length) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_history_read(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let Ok(request) = serde_json::from_slice::<Request>(bytes(input, length)) else { return null_mut() };
    match catch_unwind(AssertUnwindSafe(|| serde_json::to_vec(&answer(&request)))) {
        Ok(Ok(found)) => hand(found, size),
        _ => null_mut(),
    }
}

fn rename(path: &Path, id: &str, name: &str) -> bool {
    let Some(at) = id.strip_prefix("nu-").filter(|at| at.parse::<i64>().is_ok()).or_else(|| Some(id).filter(|id| id.starts_with("usb-"))) else { return false };
    let name = name.trim();
    store::change(path, NAMES, |all: &mut Names| {
        all.version = NAMES;
        let before = all.names.get(at).cloned().unwrap_or_default();
        if name.is_empty() {
            all.names.remove(at);
        } else {
            all.names.insert(at.to_owned(), name.to_owned());
        }
        before != name
    })
    .is_ok()
}

#[no_mangle]
pub unsafe extern "C" fn nu_history_rename(path: *const u8, length: usize, id: *const u8, count: usize, name: *const u8, size: usize) -> i32 {
    let path = Path::new(OsStr::from_bytes(bytes(path, length)));
    let (Ok(id), Ok(name)) = (std::str::from_utf8(bytes(id, count)), std::str::from_utf8(bytes(name, size))) else { return 0 };
    catch_unwind(AssertUnwindSafe(|| rename(path, id, name))).unwrap_or(false).into()
}

#[derive(Deserialize)]
struct Change {
    file: PathBuf,
    #[serde(default)]
    recording: Option<tapes::Edit>,
    #[serde(default)]
    at: i64,
    #[serde(default)]
    set: String,
    #[serde(default)]
    sent: Option<sent::Sent>,
    #[serde(default)]
    made: Option<Vec<(String, sent::Sent)>>,
    #[serde(default)]
    restored: Option<i64>,
    #[serde(default)]
    turn: Option<String>,
    #[serde(default)]
    back: Option<Back>,
}

#[derive(Deserialize)]
struct Back {
    since: i64,
    at: i64,
    #[serde(flatten)]
    ways: crate::turns::Ways,
}

fn change(change: Change) -> &'static str {
    if let Some(back) = change.back {
        return sent::Book::back(&change.file, back.since, back.at, &back.ways).map_or("failed", |()| "done");
    }
    let done = match (change.recording, change.made, change.restored) {
        (Some(edit), ..) => tapes::Tapes::change(&change.file, edit).map(|_| ()),
        (_, Some(made), _) => sent::Book::publish(&change.file, made, change.turn.as_deref()).map_err(Into::into),
        (.., Some(when)) => sent::Book::restore(&change.file, when).map_err(Into::into),
        _ => sent::Book::change(&change.file, if change.set.is_empty() { change.at.to_string() } else { change.set }, change.sent).map_err(Into::into),
    };
    match done {
        Ok(()) => "done",
        Err(tapes::Fault::Sound) => "sound",
        Err(tapes::Fault::Other) => "other",
        Err(tapes::Fault::Failed) => "failed",
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_history_change(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let Ok(request) = serde_json::from_slice::<Change>(bytes(input, length)) else { return null_mut() };
    let done = catch_unwind(AssertUnwindSafe(|| change(request))).unwrap_or("failed");
    hand(done.as_bytes().to_vec(), size)
}

#[derive(Deserialize)]
struct Sticks {
    #[serde(default)]
    read: Option<Request>,
    #[serde(default)]
    sets: Vec<String>,
    #[serde(default)]
    auto: bool,
    #[serde(default)]
    now: i64,
    #[serde(default)]
    file: PathBuf,
    #[serde(default)]
    back: stick::Token,
}

#[derive(Serialize)]
struct Brought {
    names: Vec<(String, String)>,
    back: stick::Token,
}

fn sticks(ask: Sticks) -> std::io::Result<Brought> {
    let Some(request) = ask.read else {
        return Ok(Brought { names: vec![], back: stick::put(&ask.file, ask.back)? });
    };
    let Ground { book, sent, sets, read, .. } = ground(&request);
    let here = |id: &str| request.lengths.contains_key(id);
    let look = stick::Look { book: &book, sent: &sent, read, here: &here };
    let (names, back) = stick::bring(&request.files(), &sets, &look, &ask.sets, ask.auto, ask.now)?;
    Ok(Brought { names, back })
}

#[no_mangle]
pub unsafe extern "C" fn nu_history_stick(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let Ok(ask) = serde_json::from_slice::<Sticks>(bytes(input, length)) else { return null_mut() };
    match catch_unwind(AssertUnwindSafe(|| sticks(ask).ok().and_then(|b| serde_json::to_vec(&b).ok()))) {
        Ok(Some(done)) => hand(done, size),
        _ => null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Room(PathBuf);
    impl Room {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nu-history-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn put(&self, name: &str, text: &str) {
            std::fs::write(self.0.join(name), text).unwrap();
        }
        fn ask(&self, counts: &[(&str, u32)]) -> Answer {
            answer(&Request {
                history: self.0.join("history.json"),
                plays: self.0.join("plays.log"),
                names: self.0.join("names.json"),
                book: self.0.join("book.json"),
                lengths: [("a", 200.), ("b", 300.), ("c", 240.)].map(|(k, v)| (k.to_owned(), v)).into(),
                counts: counts.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
                sent: self.0.join("sent.json"),
                recordings: self.0.join("recordings.json"),
                catalog: self.0.join("catalog.json"),
                folder: Some(self.0.join("tapes")),
                sticks: self.0.join("sticks.json"),
                scans: vec![],
            })
        }
        fn tape(&self, name: &str, seconds: f64) -> String {
            let path = self.0.join("tapes").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mut head = b"FORM\0\0\0\0AIFFCOMM\0\0\0\x12\0\x02".to_vec();
            head.extend(((seconds * 44_100.) as u32).to_be_bytes());
            head.extend([0, 24, 0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
            std::fs::write(&path, head).unwrap();
            path.to_str().unwrap().to_owned()
        }
        fn aged(&self, path: &str, at: i64, seconds: i64) {
            use std::time::{Duration, UNIX_EPOCH};
            use std::os::macos::fs::FileTimesExt;
            let time = |t: i64| UNIX_EPOCH + Duration::from_secs(t as u64);
            let times = std::fs::FileTimes::new().set_created(time(at)).set_modified(time(at + seconds));
            std::fs::OpenOptions::new().write(true).open(path).unwrap().set_times(times).unwrap();
        }
        fn edit(&self, text: serde_json::Value) -> &'static str {
            let mut text = text;
            text["file"] = self.0.join(if text.get("recording").is_some() { "recordings.json" } else { "sent.json" }).to_str().unwrap().into();
            change(serde_json::from_value(text).unwrap())
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PAST: &str = r#"{"version":1,"sets":[
        {"id":"1","name":"HISTORY 2026-01-02","at":1000,"timed":true,"plays":[["a",1000],["b",1120],["gone",1300],["c",9000]]},
        {"id":"2","name":"USB","at":500,"timed":false,"plays":[["b",null],["c",null]]},
        {"id":"3","name":"Empty","at":700,"plays":[["gone",700]]}]}"#;

    #[test]
    fn both_sources_make_one_list_with_the_newest_first() {
        let room = Room::new("both");
        room.put("history.json", PAST);
        room.put("plays.log", "50000 a\n50100.5 b\nbroken\n70000 c\n");
        let found = room.ask(&[]);
        assert_eq!(found.sets.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["nu-70000", "nu-50000", "rb-1", "rb-2"]);
        assert_eq!(found.sets[1].tracks, ["a", "b"]);
        assert_eq!(found.sets[2].tracks, ["a", "b", "c"]);
        assert_eq!((found.sets[2].lost, &found.sets[2].gone), (1, &vec![(2, "gone".to_owned(), Some(1300))]));
        assert!(found.sets[1].own && !found.sets[2].own);
    }

    #[test]
    fn a_pause_does_not_make_a_set_longer() {
        let room = Room::new("length");
        room.put("history.json", PAST);
        let found = room.ask(&[]);
        assert_eq!((found.sets[0].seconds, found.sets[0].exact), (120. + 300. + 240., true));
        assert_eq!((found.sets[1].seconds, found.sets[1].exact), (540., false));
    }

    #[test]
    fn plays_and_the_last_time_count_every_source_once() {
        let room = Room::new("plays");
        room.put("history.json", PAST);
        room.put("plays.log", "50000 a\n");
        let found = room.ask(&[("a", 7), ("b", 1), ("gone", 9)]);
        assert_eq!(found.tracks["a"], (50000, 8));
        assert_eq!(found.tracks["b"], (1120, 2));
        assert!(!found.tracks.contains_key("gone"));
    }

    #[test]
    fn a_merged_track_keeps_its_plays() {
        let room = Room::new("merged");
        room.put("history.json", PAST);
        room.put("plays.log", "50000 old\n");
        room.put("book.json", r#"{"version":1,"merged":[["old","mid"],["mid","b"]]}"#);
        let found = room.ask(&[]);
        assert_eq!(found.sets[0].tracks, ["b"]);
        assert_eq!(found.tracks["b"], (50000, 3));
    }

    #[test]
    fn names_are_kept_and_a_damaged_file_stays_beside() {
        let room = Room::new("names");
        room.put("plays.log", "50000 a\n");
        let path = room.0.join("names.json");
        assert!(rename(&path, "nu-50000", " Friday "));
        assert_eq!(room.ask(&[]).sets[0].name, "Friday");
        assert!(!rename(&path, "rb-1", "No"));
        room.put("names.json", "{broken");
        assert!(rename(&path, "nu-50000", "Again"));
        assert_eq!(room.ask(&[]).sets[0].name, "Again");
        let kept = std::fs::read_dir(&room.0).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().contains("damaged")).count();
        assert_eq!(kept, 1);
        assert!(rename(&path, "nu-50000", ""));
        assert_eq!(room.ask(&[]).sets[0].name, "");
    }

    const LOG: &str = "50000 a\n50001 b\n50400 c\n50700 a\n90000 b\n90200 c\n";

    #[test]
    fn tape_estimates_use_first_play_or_the_legacy_delay_per_entry() {
        let room = Room::new("play-clock");
        room.put("plays.log", "50000 a\n+50100.000 gone\n+50200.500 b\n+50300.250 c\n");
        let path = room.tape("session.aiff", 600.);
        assert_eq!(room.edit(json!({"recording":{"keep":{"parts":[path],"at":49900.,"seconds":600.}}})), "done");
        let found = room.ask(&[]);
        assert_eq!(found.sets[0].times, [Some(50000), Some(50200), Some(50300)]);
        assert_eq!(found.sets[0].tapes[0].starts, [Some(70.), Some(300.5), Some(400.25)]);
    }

    #[test]
    fn a_recording_belongs_to_the_set_it_was_made_in() {
        let room = Room::new("tape");
        room.put("plays.log", LOG);
        let path = room.tape("NU CRATE.aiff", 600.);
        assert_eq!(room.edit(json!({"recording":{"keep":{"parts":[path],"at":49900.5,"seconds":600.,"songs":[["a",0.],["b",70.],["c",471.5]]}}})), "done");
        let found = room.ask(&[]);
        assert!(found.sets[0].tapes.is_empty());
        let tape = &found.sets[1].tapes[0];
        assert_eq!((tape.seconds, tape.at, tape.parts[0].here), (600., Some(49900), true));
        assert_eq!(tape.starts, [Some(0.), Some(70.), Some(471.5), None]);
    }

    #[test]
    fn a_recording_may_start_before_or_end_after_and_there_may_be_more() {
        let room = Room::new("many");
        room.put("plays.log", LOG);
        for (name, at, seconds) in [("late.aiff", 50300., 5000.), ("early.aiff", 45000., 5005.), ("other.aiff", 70000., 100.)] {
            let path = room.tape(name, seconds);
            assert_eq!(room.edit(json!({"recording":{"keep":{"parts":[path],"at":at,"seconds":seconds}}})), "done");
        }
        let found = room.ask(&[]);
        assert!(found.sets[0].tapes.is_empty());
        let names: Vec<_> = found.sets[1].tapes.iter().map(|t| t.at).collect();
        assert_eq!(names, [Some(45000), Some(50300)]);
        assert_eq!(found.sets[1].tapes[0].starts, [Some(4970.), Some(4971.), None, None]);
        assert_eq!(found.sets[1].tapes[1].starts, [None, None, Some(70.), Some(370.)]);
    }

    #[test]
    fn a_moved_or_renamed_recording_keeps_its_place() {
        let room = Room::new("moved");
        room.put("plays.log", LOG);
        let path = room.tape("Set.aiff", 600.);
        let part = room.tape("Set part 2.aiff", 80.);
        room.edit(json!({"recording":{"keep":{"parts":[path,part],"at":50000.,"seconds":680.}}}));
        let away = room.0.join("away");
        std::fs::create_dir_all(&away).unwrap();
        for name in ["Set", "Set part 2"] {
            std::fs::rename(room.0.join(format!("tapes/{name}.aiff")), away.join(format!("{}.aiff", name.replace("Set", "Friday")))).unwrap();
        }
        let found = room.ask(&[]);
        let tape = &found.sets[1].tapes[0];
        assert!(tape.parts.iter().all(|p| !p.here));
        let id = tape.id.clone();
        let wrong = room.tape("wrong.aiff", 30.);
        assert_eq!(room.edit(json!({"recording":{"find":{"id":id,"path":wrong}}})), "other");
        assert_eq!(room.edit(json!({"recording":{"find":{"id":id,"path":room.0.join("book.json")}}})), "sound");
        assert_eq!(room.edit(json!({"recording":{"find":{"id":id,"path":away.join("Friday.aiff")}}})), "done");
        let found = room.ask(&[]);
        assert!(found.sets[1].tapes.len() == 1 && found.sets[1].tapes[0].parts.iter().all(|p| p.here));
        let (from, to) = (away.join("Friday.aiff"), away.join("Home.aiff"));
        std::fs::rename(&from, &to).unwrap();
        std::fs::rename(away.join("Friday part 2.aiff"), away.join("Home part 2.aiff")).unwrap();
        assert_eq!(room.edit(json!({"recording":{"rename":{"from":from,"to":to}}})), "done");
        assert!(room.ask(&[]).sets[1].tapes[0].parts.iter().all(|p| p.here && p.path.contains("Home")));
    }

    #[test]
    fn removing_forgets_the_link_and_leaves_the_file() {
        let room = Room::new("remove");
        room.put("plays.log", LOG);
        let path = room.tape("Set.aiff", 600.);
        room.edit(json!({"recording":{"keep":{"parts":[path],"at":50000.,"seconds":600.}}}));
        assert_eq!(room.edit(json!({"recording":{"remove":{"id":"50000"}}})), "done");
        assert!(room.ask(&[]).sets[1].tapes.is_empty() && Path::new(&path).is_file());
        assert_eq!(room.edit(json!({"recording":{"back":{"id":"50000"}}})), "done");
        assert_eq!(room.ask(&[]).sets[1].tapes.len(), 1);
        assert_eq!(room.edit(json!({"recording":{"remove":{"id":"1"}}})), "failed");
        room.put("recordings.json", "{\"version\":1,\"recordings\":[{");
        assert!(room.ask(&[]).sets[1].tapes.is_empty());
        assert_eq!(std::fs::read_dir(&room.0).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("recordings.damaged")).count(), 1);
    }

    const SHEET: &str = "TITLE \"Set\"\nFILE \"Set.aiff\" AIFF\n  TRACK 01 AUDIO\n    TITLE \"One 'Mix'\"\n    PERFORMER \"First\"\n    INDEX 01 00:00:00\n  TRACK 02 AUDIO\n    TITLE \"Two\"\n    INDEX 01 01:10:30\n";
    const CATALOG: &str = r#"{"tracks":[{"id":"x","title":"Two","artist":""},{"id":"b","title":"Two","artist":"","bpm":120},{"id":"a","title":"One \"Mix\"","artist":"First"},{"id":"y","title":"Two","artist":""}]}"#;

    #[test]
    fn a_recording_from_before_is_matched_by_its_start_time() {
        let room = Room::new("older");
        room.put("plays.log", LOG);
        room.put("catalog.json", CATALOG);
        let path = room.tape("Set.aiff", 600.);
        room.aged(&path, 49_950, 600);
        assert!(room.ask(&[]).sets[1].tapes.is_empty());
        room.put("tapes/Set.cue", SHEET);
        let strange = room.tape("Bounce.aiff", 600.);
        room.put("tapes/Bounce.cue", SHEET);
        room.aged(&strange, 49_950, 5000);
        let found = room.ask(&[]);
        assert_eq!(found.sets[1].tapes.len(), 1);
        assert_eq!(found.sets[1].tapes[0].starts, [Some(0.), Some(70.4), Some(420.), None]);
        let moved = room.0.join("tapes/Renamed.aiff");
        std::fs::rename(&path, &moved).unwrap();
        let found = room.ask(&[]);
        assert_eq!((found.sets[1].tapes.len(), found.sets[1].tapes[0].parts[0].path.as_str()), (1, moved.to_str().unwrap()));
    }

    #[test]
    fn a_recording_can_be_added_by_hand() {
        let room = Room::new("add");
        room.put("history.json", PAST);
        room.put("plays.log", LOG);
        room.put("catalog.json", CATALOG);
        let path = room.tape("Any.aiff", 600.);
        room.put("tapes/Any.cue", SHEET);
        room.aged(&path, 1, 10);
        let add = |set: &str| room.edit(json!({"recording":{"add":{"path":path,"set":set,"tracks":["a","b"],"catalog":room.0.join("catalog.json")}}}));
        assert_eq!(add("rb-2"), "done");
        let found = room.ask(&[]);
        let usb = found.sets.iter().find(|s| s.id == "rb-2").unwrap();
        assert_eq!((usb.tapes[0].at, &*usb.tapes[0].starts), (None, &[Some(70.4), None][..]));
        assert_eq!(add("nu-90000"), "done");
        let count = || room.ask(&[]).sets.iter().map(|s| s.tapes.len()).sum::<usize>();
        assert!(room.ask(&[]).sets[0].tapes.len() == 1 && count() == 1);
        let drop = |back: bool| room.edit(json!({"recording":{"drop":{"path":path,"back":back}}}));
        assert_eq!((drop(false), count(), drop(true), count()), ("done", 0, "done", 1));
    }

    #[test]
    fn a_sent_set_appears_once_and_counts_once() {
        let room = Room::new("sent");
        room.put("plays.log", LOG);
        room.put("history.json", PAST);
        let path = room.tape("Set.aiff", 600.);
        room.edit(json!({"recording":{"keep":{"parts":[path],"at":50000.,"seconds":600.}}}));
        rename(&room.0.join("names.json"), "nu-50000", "Friday");
        assert_eq!(room.ask(&[]).sets.iter().map(|s| s.sent).collect::<Vec<_>>(), [0, 0, 0, 0]);
        assert_eq!(room.edit(json!({"at":50000,"sent":{"history":"77","when":60000}})), "done");
        let found = room.ask(&[("a", 1)]);
        assert_eq!((found.sets[1].sent, found.tracks["a"].1), (1, 3));
        let after = |read: i64, id: &str, more: &str| format!(r#"{{"version":1,"read":{read},"sets":[{{"id":"1","name":"HISTORY","at":1000,"timed":true,"plays":[["a",1000]]}}{more}{}]}}"#,
            if id.is_empty() { String::new() } else { format!(r#",{{"id":"{id}","name":"Friday","at":50000,"timed":true,"plays":[["a",50000],["b",50001],["c",50400],["a",50700]]}}"#) });
        room.put("history.json", &after(61000, "77", ""));
        let found = room.ask(&[("a", 3)]);
        assert_eq!(found.sets.iter().map(|s| (s.id.as_str(), s.sent)).collect::<Vec<_>>(), [("nu-90000", 0), ("nu-50000", 1), ("rb-1", 0)]);
        assert_eq!((found.sets[1].name.as_str(), found.sets[1].tapes.len(), found.tracks["a"]), ("Friday", 1, (50700, 3)));
        std::fs::remove_file(room.0.join("sent.json")).unwrap();
        assert_eq!(room.ask(&[]).sets.iter().map(|s| (s.id.as_str(), s.sent)).collect::<Vec<_>>(), [("nu-90000", 0), ("nu-50000", 1), ("rb-1", 0)]);
        room.edit(json!({"at":50000,"sent":{"history":"77","when":60000}}));
        room.put("history.json", &after(61000, "", ""));
        assert_eq!(room.ask(&[]).sets[1].sent, 2);
        room.edit(json!({"at":50000,"sent":{"history":"77","when":62000,"undone":true}}));
        for (read, id, sent) in [(61000, "77", 0), (63000, "", 0), (63000, "77", 1)] {
            room.put("history.json", &after(read, id, ""));
            let found = room.ask(&[]);
            assert_eq!((found.sets.len(), found.sets[1].sent), (3, sent));
        }
        room.edit(json!({"at":50000}));
        room.put("history.json", &after(61000, "", ""));
        assert_eq!(room.ask(&[]).sets[1].sent, 0);
    }

    #[test]
    fn songs_that_are_gone_are_counted() {
        let room = Room::new("gone");
        room.put("plays.log", "50000 a\n50001 gone\n50400 c\n");
        assert_eq!(room.ask(&[]).sets[0].lost, 1);
    }

    #[test]
    fn nothing_at_all_is_an_empty_list() {
        assert!(Room::new("none").ask(&[]).sets.is_empty());
    }
}
