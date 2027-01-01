use crate::{
    known::{self, alike, Past, Was},
    ledger::{self, Ledger},
    look::{self, Held, Trace, LEGACY, EXTRA, ONE, WAL},
    plan, private_folder,
    progress::Canceled,
    scratch,
    seen::{place, Marked, Row, Seen, SCAN, SEEN},
    stick::{Mark, Stick},
    swap, twin,
    update::Asked,
    Result,
};
use ::stick::{
    model::{Cue, Fault, Song},
    work::each,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const JOURNAL: &str = "PIONEER/rekordbox/exportLibrary.db-journal";
const LIMIT: u64 = 512 * 1024 * 1024;
const TOKEN: usize = 32;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Order {
    destination: PathBuf,
    usb_identity: Option<String>,
    record: PathBuf,
    #[serde(default)]
    cues: bool,
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Field {
    Rating,
    Color,
    Cues,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Handled {
    record: PathBuf,
    key: String,
    token: String,
    fields: Vec<Field>,
    songs: Option<BTreeSet<String>>,
}

#[derive(Serialize)]
struct Change<T> {
    was: Option<T>,
    now: T,
}

#[derive(Serialize)]
struct Told {
    content: String,
    owner: u64,
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    rating: Option<(Option<u8>, u8)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<(Option<u8>, u8)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cues: Option<Change<Vec<Cue>>>,
}

fn was<T>(was: Was<T>) -> Option<T> {
    match was {
        Was::Known(was) => Some(was),
        Was::Unknown => None,
    }
}

type Stamp = Option<(u64, u64, i64, i64)>;

fn stamps(stick: &Stick) -> Result<Vec<Stamp>> {
    let stamp = |name: &str| -> Result<Stamp> {
        let Some(file) = stick.open_file(name)? else { return Ok(None) };
        let meta = file.metadata()?;
        if meta.len() > LIMIT {
            return Err("A library on the USB exceeds 512 MiB".into());
        }
        Ok(Some((meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec())))
    };
    if stick.mark(JOURNAL)?.is_some_and(|mark| mark.size > 0) {
        return Err("OneLibrary is still being written".into());
    }
    [LEGACY, EXTRA, ONE, WAL].iter().map(|name| stamp(name)).collect()
}

fn fault(error: Box<dyn std::error::Error>) -> Fault {
    match error.downcast::<Fault>() {
        Ok(fault) => *fault,
        Err(error) => match error.downcast::<io::Error>() {
            Ok(error) => (*error).into(),
            Err(error) => Fault::Refused(error.to_string()),
        },
    }
}

type Marks = BTreeMap<String, Mark>;

fn drift(seats: &[Seat], marks: &[Marks], held: &Held, past: &Past) -> i64 {
    let (mut counts, mut all) = (HashMap::<i64, usize>::new(), 0);
    for (seat, now) in seats.iter().zip(marks) {
        let was = past.cues(held, seat.song.id, seat.entry).and_then(|base| base.marks?.get("DAT").copied());
        if let Some((now, was)) = now.get("DAT").zip(was) {
            *counts.entry(now.time - was.time).or_default() += 1;
            all += 1;
        }
    }
    counts.into_iter().find(|(by, count)| count * 2 > all && zoned(*by)).map_or(0, |(by, _)| by)
}

pub fn zoned(by: i64) -> bool {
    by % 900 == 0 && by.abs() <= 26 * 3600
}

fn marked(stick: &Stick, held: &Held, past: &Past, seat: &Seat, marks: &Marks, drift: i64) -> Result<Option<Marked>> {
    let song = seat.song;
    let one = held.one.is_some().then(|| held.cues.get(&song.id).map_or(&[][..], Vec::as_slice));
    let base = past.cues(held, song.id, seat.entry);
    let still = |was: &Marks| was.len() == marks.len() && was.iter().zip(marks).all(|(was, now)| was.0 == now.0 && was.1.size == now.1.size && was.1.time + drift == now.1.time);
    let calm = |base: &look::Base| base.marks.is_some_and(|was| was == marks || still(was)) && one.is_none_or(|one| base.one(one));
    if let Some(base) = base.as_ref().filter(|base| calm(base)) {
        return Ok(base.open.map(|_| Marked { left: base.left.to_vec(), marks: marks.clone(), apart: base.apart }));
    }
    let anlz = look::analysis(stick, &song.analysis)?.map(|seen| seen.cues);
    let left = look::there(anlz.as_deref(), one, base.as_ref());
    let sums = |anlz: Option<&[Cue]>, one: Option<&[Cue]>| (anlz.map_or(0, |cues| look::sum(cues, true)), one.map_or(0, |cues| look::sum(cues, false)));
    let raw = sums(anlz.as_deref(), one);
    let even = sums(anlz.as_ref().map(|_| left.as_slice()), one.map(|_| left.as_slice()));
    Ok(Some(Marked { left, marks: marks.clone(), apart: (raw != even).then_some(raw) }))
}

struct Seat<'a> {
    song: &'a Song,
    content: u64,
    owner: u64,
    path: String,
    entry: Option<&'a ledger::Entry>,
}

fn seats<'a>(held: &'a Held, past: &'a Past) -> Vec<Seat<'a>> {
    let ours = plan::ours(held, &past.ledger).into_iter().map(|(content, id)| (id, content)).collect::<HashMap<_, _>>();
    let origins = held.old.iter().filter(|_| held.one.is_none()).flat_map(|old| &old.songs).map(|song| (song.id, (song.content, song.owner))).collect::<HashMap<_, _>>();
    let receipt = held.manifest.iter().flat_map(|receipt| receipt.songs.iter().map(|song| (song.id, (song, receipt.library)))).collect::<HashMap<_, _>>();
    let raw = |song: &Song| origins.get(&song.id).copied().unwrap_or((song.content, song.owner));
    let entry = |song: &Song| ours.get(&song.id).and_then(|content| past.ledger.tracks.get(&content.to_string())).filter(|entry| alike(&entry.audio, &song.path));
    let home = held.library.songs.iter().find(|song| entry(song).is_some() && raw(song).1 != 0 && ours.get(&song.id) == Some(&raw(song).0)).map_or(0, |song| raw(song).1);
    held.library.songs.iter().map(|song| {
        let (content, owner) = raw(song);
        let own = ours.get(&song.id).copied();
        let entry = entry(song);
        let written = receipt.get(&song.id).filter(|(written, _)| own == Some(written.content) && alike(&written.path, &song.path));
        let owner = match own {
            Some(own) if own != content || owner == 0 => if entry.is_some() && home != 0 { home } else { written.map_or(0, |(_, library)| *library) },
            _ => owner,
        };
        let path = entry.map(|entry| entry.source.0.to_string_lossy().into_owned()).or_else(|| written.map(|(written, _)| written.from.clone()));
        Seat { song, content: own.unwrap_or(content), owner, path: path.unwrap_or_default(), entry }
    }).collect()
}

fn news(seat: &Seat, held: &Held, past: &Past, cues: Option<Marked>) -> (Told, Row) {
    let id = seat.song.id;
    let [rating, color] = held.trace(seat.song);
    let known = [past.rating(id, seat.entry), past.color(id, seat.entry)];
    let fresh = |now: Trace, known: Option<(Trace, Option<&Was<u8>>)>| known.is_none_or(|(was, open)| was != now || open.is_some()).then_some(now);
    let told = Told {
        content: seat.content.to_string(),
        owner: seat.owner,
        path: seat.path.clone(),
        rating: known::level(rating.left, known[0]).map(|own| (was(own), rating.left)),
        color: known::level(color.left, known[1]).map(|own| (was(own), color.left)),
        cues: cues.as_ref().and_then(|cues| {
            let own = known::cues(&cues.left, past.cues(held, id, seat.entry).as_ref())?;
            Some(Change { was: was(own), now: cues.left.clone() })
        }),
    };
    (told, Row { content: seat.content, rating: fresh(rating, known[0]), color: fresh(color, known[1]), cues })
}

fn joined(all: Vec<Told>) -> Vec<Told> {
    let mut places = BTreeMap::new();
    let mut out: Vec<Told> = vec![];
    for told in all {
        match places.get(&(told.content.clone(), told.owner)) {
            None => {
                places.insert((told.content.clone(), told.owner), out.len());
                out.push(told);
            }
            Some(at) => {
                let first: &mut Told = &mut out[*at];
                first.rating = first.rating.or(told.rating);
                first.color = first.color.or(told.color);
                first.cues = first.cues.take().or(told.cues);
            }
        }
    }
    out
}

pub fn scan(order: &Order) -> Result<Value> {
    let record = ledger::real(&order.record)?;
    let gone = |error: Box<dyn std::error::Error>, away: bool| if away && !error.is::<Asked>() { Asked("away", "The USB was unplugged".into()).into() } else { error };
    let stick = Stick::still(&order.destination, order.usb_identity.as_deref()).map_err(|error| gone(error, fs::metadata(&order.destination).is_err()))?;
    seen(&stick, order, &record).map_err(|error| gone(error, stick.recheck().is_err()))
}

fn seen(stick: &Stick, order: &Order, record: &Path) -> Result<Value> {
    stick.seal(false)?;
    if swap::pending(stick)? {
        return Err(Asked("open", "The last update of this USB stopped halfway. NU CRATE has to put it in order first".into()).into());
    }
    ledger::apart(record, &stick.key)?;
    let folder = record.join(&stick.key);
    let before = stamps(stick)?;
    let ledger = Ledger::read(&folder)?;
    let work = private_folder(&scratch()?, "nu-crate-returns-")?;
    let mut held = Held::load(stick, work.path(), &|name, error| format!("{}: {error}", name.rsplit('/').next().unwrap_or(name)))?;
    let past = Past::new(ledger, &folder, &held)?;
    past.settle(stick, &mut held, work.path())?;
    let held = held;
    let seats = seats(&held, &past);
    let cues = if order.cues {
        let marks = each(seats.len(), &Canceled, &|at, _| look::marks(stick, &seats[at].song.analysis).map_err(fault))?;
        let drift = drift(&seats, &marks, &held, &past);
        each(seats.len(), &Canceled, &|at, _| marked(stick, &held, &past, &seats[at], &marks[at], drift).map_err(fault))?
    } else {
        seats.iter().map(|_| None).collect()
    };
    if stamps(stick)? != before {
        return Err("The USB changed while it was read".into());
    }
    stick.recheck()?;
    let mut scan = Seen { update: past.ledger.update.clone(), when: known::when(&held), ..Seen::default() };
    let mut songs = vec![];
    for (seat, cues) in seats.iter().zip(cues) {
        let (told, row) = news(seat, &held, &past, cues);
        if seat.content != 0 && (told.rating.is_some() || told.color.is_some() || told.cues.is_some()) {
            songs.push(told);
        }
        if !row.blank() {
            scan.rows.insert(place(&seat.song.path), row);
        }
    }
    let mut hash = blake3::Hasher::new();
    hash.update(held.token.as_bytes());
    hash.update(&[u8::from(order.cues)]);
    hash.update(&scan.write());
    scan.token = hash.finalize().to_hex()[..TOKEN].to_owned();
    past.keep(&folder, &held)?;
    scan.store(&folder, SCAN)?;
    Ok(json!({"key": stick.key, "name": stick.name, "songs": joined(songs), "seen": seats.len(), "token": scan.token}))
}

fn kept(entry: &ledger::Entry, row: &Row) -> Row {
    let even = |left: u8, trace: Option<Trace>| trace.filter(|trace| trace.left == left).map(|_| Trace::even(left));
    let cues = row.cues.as_ref().filter(|cues| look::same(entry.cues.as_deref().unwrap_or_default(), &cues.left, true));
    Row {
        content: 0,
        rating: even(entry.rating, row.rating),
        color: even(entry.color, row.color),
        cues: cues.map(|cues| Marked { left: cues.left.clone(), marks: entry.anlz.clone(), apart: None }),
    }
}

pub fn handled(order: &Handled) -> Result<Value> {
    let record = ledger::real(&order.record)?;
    if !twin::named(&order.key) {
        return Err("Unknown USB".into());
    }
    ledger::apart(&record, &order.key)?;
    let folder = record.join(&order.key);
    let scan = Seen::read(&folder, SCAN)?.filter(|scan| scan.token == order.token);
    let Some(scan) = scan else {
        return Err(Asked("changed", "This USB was read again in the meantime. Look at the new list first".into()).into());
    };
    let ledger = Ledger::read(&folder)?;
    let ours = ledger.tracks.values().map(|entry| (place(&entry.audio), entry)).collect::<HashMap<_, _>>();
    let mut seen = Seen::read(&folder, SEEN)?.unwrap_or_default();
    if seen.update != ledger.update {
        seen.rows.retain(|place, _| !ours.contains_key(place));
    }
    let mut count = 0;
    for (place, row) in scan.rows {
        if order.songs.as_ref().is_some_and(|songs| !songs.contains(&row.content.to_string())) {
            continue;
        }
        let row = match ours.get(&place).filter(|_| scan.update != ledger.update) {
            Some(entry) => kept(entry, &row),
            None => row,
        };
        let own = seen.rows.entry(place).or_default();
        for field in &order.fields {
            match field {
                Field::Rating => own.rating = row.rating.or(own.rating),
                Field::Color => own.color = row.color.or(own.color),
                Field::Cues => own.cues = row.cues.clone().or(own.cues.take()),
            }
        }
        count += 1;
    }
    (seen.token, seen.update, seen.when) = (String::new(), ledger.update, scan.when);
    seen.store(&folder, SEEN)?;
    Ok(json!({"handled": count}))
}
