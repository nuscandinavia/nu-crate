use crate::{browse, device, Result};
use ::stick::{drives, hand, library, model::Library, one};
use rusqlite::{Connection, OpenFlags};
use rustix::fs::{self as at, Mode};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::File,
    io::{self, Read},
    os::unix::fs::MetadataExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const LIMIT: u64 = 512 * 1024 * 1024;
const SESSIONS: usize = 4096;
const PLAYS: usize = 200_000;
const HOUR: i64 = 3600;
const ERA: i64 = 978_307_200;
const LEGACY: &str = "export.pdb";
const ONE: &str = "exportLibrary.db";
const RECORD: &str = "ImportedHistory.xml";

#[derive(Default, Clone)]
struct Song {
    id: u64,
    db: u64,
    path: String,
    title: String,
    artist: String,
    size: u64,
    seconds: u64,
}

#[derive(Default)]
struct Songs {
    all: Vec<Song>,
    places: HashMap<String, usize>,
}

impl Songs {
    fn put(&mut self, song: Song) -> usize {
        let key = match (song.path.is_empty(), song.id) {
            (false, _) => song.path.to_lowercase(),
            (true, 0) => format!("?{}", self.all.len()),
            (true, id) => format!("{}/{id}", song.db),
        };
        *self.places.entry(key).or_insert_with(|| {
            self.all.push(song);
            self.all.len() - 1
        })
    }
}

#[derive(Clone, Debug)]
struct Session {
    number: i64,
    name: String,
    plays: Vec<usize>,
    old: bool,
    written: i64,
    at: i64,
    timed: bool,
    mark: Option<i64>,
    times: Vec<Option<i64>>,
}

impl Session {
    fn new(number: i64, name: String, plays: Vec<usize>, old: bool, written: i64) -> Self {
        let times = vec![None; plays.len()];
        Self { number, name, plays, old, written, at: 0, timed: false, mark: None, times }
    }
}

fn canonical(name: &str) -> &str {
    let name = name.trim();
    match name.strip_suffix(')').and_then(|s| s.rsplit_once(" (")) {
        Some((own, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => own,
        _ => name,
    }
}

fn digits(name: &str) -> Option<i64> {
    let name = canonical(name);
    let from = name.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |at| at + 1);
    name[from..].parse().ok()
}

fn bytes(file: &File) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut data)?;
    if data.len() as u64 > LIMIT {
        return Err("A library on the USB exceeds 512 MiB".into());
    }
    Ok(data)
}

fn gather(library: &Library, old: bool, written: i64, songs: &mut Songs) -> Result<Vec<Session>> {
    let heads = library.sessions.iter().filter(|session| !session.folder).collect::<Vec<_>>();
    if heads.len() > SESSIONS {
        return Err("Too many histories".into());
    }
    let rows = library.songs.iter().map(|song| (song.id, song)).collect::<HashMap<_, _>>();
    let mut room = PLAYS;
    let mut out = vec![];
    for head in heads {
        let ids = &head.songs[..head.songs.len().min(room)];
        room -= ids.len();
        let plays = ids.iter().map(|id| {
            let song = rows.get(id).map(|song| Song {
                id: song.content,
                db: song.owner,
                path: song.path.clone(),
                title: song.title.clone(),
                artist: song.artist.clone(),
                size: song.size.into(),
                seconds: song.seconds.into(),
            });
            songs.put(song.unwrap_or_default())
        });
        out.push(Session::new(head.id.into(), head.name.clone(), plays.collect(), old, written));
    }
    Ok(out)
}

fn legacy(file: &File, songs: &mut Songs) -> Result<Vec<Session>> {
    gather(&library::read(&bytes(file)?)?, true, file.metadata()?.mtime(), songs)
}

fn copied(file: &File, to: &Path) -> Result<()> {
    let count = io::copy(&mut file.take(LIMIT + 1), &mut hand::create(to)?)?;
    if count != file.metadata()?.len() || count > LIMIT {
        return Err("A library on the USB could not be read whole".into());
    }
    Ok(())
}

fn newer(file: &File, dir: &File, songs: &mut Songs) -> Result<Vec<Session>> {
    let written = file.metadata()?.mtime();
    if browse::catalog(dir, "exportLibrary.db-journal")?.is_some_and(|f| f.metadata().is_ok_and(|m| m.len() > 0)) {
        return Err("OneLibrary is still being written".into());
    }
    let private = crate::private_folder(&crate::scratch()?, "nu-crate-history-")?;
    let path = private.path().join(ONE);
    copied(file, &path)?;
    if let Some(log) = browse::catalog(dir, "exportLibrary.db-wal")? {
        copied(&log, &private.path().join("exportLibrary.db-wal"))?;
    }
    gather(&one::read(&path)?.library, false, written, songs)
}

fn merged(all: Vec<Session>) -> Vec<Session> {
    let mut out: Vec<Session> = Vec::new();
    for next in all.into_iter().filter(|s| !s.plays.is_empty()) {
        let twin = out.iter_mut().find(|s| {
            canonical(&s.name) == canonical(&next.name)
                && if s.old == next.old { s.plays == next.plays } else { s.plays.starts_with(&next.plays) || next.plays.starts_with(&s.plays) }
        });
        match twin {
            Some(twin) => {
                twin.written = twin.written.max(next.written);
                if next.plays.len() > twin.plays.len() {
                    (twin.plays, twin.times) = (next.plays, next.times);
                }
            }
            None => out.push(next),
        }
    }
    out.sort_by_key(|s| (digits(&s.name).unwrap_or(s.number), s.number, s.old));
    out
}

#[derive(Default)]
struct Engine {
    starts: Vec<i64>,
    played: HashMap<String, i64>,
}

impl Engine {
    fn rows<T>(root: &File, base: &Path, name: &str, sql: &str, row: impl Fn(&rusqlite::Row) -> rusqlite::Result<T>) -> Result<Vec<T>> {
        let folder = device::open_folder(&device::open_folder(root, OsStr::new("Engine Library"))?, OsStr::new("Database2"))?;
        if browse::catalog(&folder, name)?.is_none() {
            return Ok(vec![]);
        }
        for side in ["-wal", "-journal"] {
            if browse::catalog(&folder, &format!("{name}{side}"))?.is_some_and(|f| f.metadata().is_ok_and(|m| m.len() > 0)) {
                return Err("Engine Library is still being written".into());
            }
        }
        let path = base.join("Engine Library/Database2").join(name);
        let text = path.to_str().ok_or("Unreadable path")?.replace('%', "%25").replace('?', "%3f").replace('#', "%23");
        let con = Connection::open_with_flags(format!("file:{text}?mode=ro&immutable=1"), OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI)?;
        con.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
        let found = con.prepare(sql)?.query_map([], |r| row(r))?.collect::<std::result::Result<Vec<_>, _>>()?;
        Ok(found)
    }

    fn read(root: &File, base: &Path, now: i64) -> Self {
        let real = |t: &i64| (ERA..=now + 300).contains(t);
        let mut starts = Self::rows(root, base, "hm.db", "SELECT startTime FROM Historylist WHERE NOT isDeleted AND startTime>0", |r| r.get::<_, i64>(0)).unwrap_or_default();
        starts.retain(real);
        starts.sort_unstable();
        starts.dedup();
        let played = Self::rows(root, base, "m.db", "SELECT path, timeLastPlayed FROM Track WHERE timeLastPlayed>0 AND path<>''", |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)));
        let played = played.unwrap_or_default().into_iter().filter(|p| real(&p.1));
        Self { starts, played: played.map(|(path, t)| (path.strip_prefix("..").unwrap_or(&path).to_lowercase(), t)).collect() }
    }

    fn date(&self, songs: &Songs, all: &mut [Session]) {
        let clock = |song: usize| self.played.get(&songs.all[song].path.to_lowercase()).copied();
        let mut last = HashMap::new();
        for (i, session) in all.iter().enumerate() {
            for (n, song) in session.plays.iter().enumerate() {
                last.insert(*song, (i, n));
            }
        }
        let mut taken: HashMap<i64, (usize, usize)> = HashMap::new();
        for (i, session) in all.iter_mut().enumerate() {
            let own = clock(session.plays[0]);
            session.mark = own.map(|t| self.starts.iter().rev().find(|s| (0..=HOUR).contains(&(t - **s))).copied().unwrap_or(t));
            let known: Vec<_> = session.plays.iter().enumerate().map(|(n, song)| clock(*song).filter(|_| last[song] == (i, n))).collect();
            let times: Vec<i64> = known.iter().flatten().copied().collect();
            let Some(first) = known.iter().position(Option::is_some) else { continue };
            if !times.is_sorted() || times[times.len() - 1] - times[0] > 24 * HOUR {
                continue;
            }
            let room = (HOUR * (first as i64 + 1)).min(12 * HOUR);
            let start = self.starts.iter().rev().find(|s| **s <= times[0]).copied().filter(|s| times[0] - s <= room);
            session.times = known;
            session.timed = start.is_some() || first == 0;
            session.at = start.unwrap_or(times[0]);
            if let Some(start) = start {
                let rival = taken.get(&start).copied();
                if rival.is_none_or(|(_, n)| n < times.len()) {
                    taken.insert(start, (i, times.len()));
                }
            }
        }
        for (i, session) in all.iter_mut().enumerate() {
            if session.timed && taken.get(&session.at).is_some_and(|(owner, _)| *owner != i) {
                (session.at, session.timed) = (0, false);
                session.times.fill(None);
            }
        }
    }
}

fn dated(all: &mut [Session], now: i64) {
    let mut later = i64::MAX;
    for session in all.iter_mut().rev() {
        if session.at == 0 {
            let written = if (ERA..=now + 24 * HOUR).contains(&session.written) { session.written } else { now };
            session.at = written.min(later - 1);
        }
        later = session.at;
    }
}

fn volume(path: &Path) -> Option<(String, String)> {
    drives::describe(path).filter(|found| found.mount == path).map(|found| (found.name, found.uuid))
}

fn library(root: &File) -> Option<File> {
    ["PIONEER", ".PIONEER"].iter().find_map(|name| device::open_folder(&device::open_folder(root, OsStr::new(name)).ok()?, OsStr::new("rekordbox")).ok())
}

fn stamp(file: &Option<File>) -> Result<Option<(u64, u64, i64, i64)>> {
    Ok(file.as_ref().map(File::metadata).transpose()?.map(|m| (m.ino(), m.len(), m.mtime(), m.mtime_nsec())))
}

pub fn read(path: &Path) -> Result<Value> {
    if !path.is_absolute() || path.canonicalize()? != path || path.parent().is_none() {
        return Err("Choose an absolute folder without links".into());
    }
    if path.starts_with("/Volumes") && path.parent() != Some(Path::new("/Volumes")) {
        return Err("Choose the root of the volume".into());
    }
    let root = File::from(at::open(path, device::dir_flags(), Mode::empty())?);
    let (name, uuid) = volume(path).unwrap_or_else(|| (path.file_name().unwrap_or_default().to_string_lossy().into_owned(), String::new()));
    let paired = device::paired(&uuid, &name);
    let Some(dir) = library(&root) else {
        return Ok(json!({"name":name,"volume":uuid,"paired":paired,"counted":false,"notes":[],"songs":[],"sessions":[]}));
    };
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let files = [browse::catalog(&dir, ONE), browse::catalog(&dir, LEGACY)];
    let before = files.iter().map(|f| f.as_ref().map_or(Ok(None), stamp)).collect::<Result<Vec<_>>>()?;
    let (mut songs, mut found, mut notes) = (Songs::default(), Vec::new(), Vec::new());
    for (n, file) in files.iter().enumerate() {
        let read = match file {
            Ok(Some(file)) if n == 0 => newer(file, &dir, &mut songs),
            Ok(Some(file)) => legacy(file, &mut songs),
            Ok(None) => continue,
            Err(error) => Err(error.to_string().into()),
        };
        match read {
            Ok(list) => found.extend(list),
            Err(error) => notes.push(format!("{}: {error}", [ONE, LEGACY][n])),
        }
    }
    for (n, name) in [ONE, LEGACY].iter().enumerate() {
        if files[n].is_ok() && stamp(&browse::catalog(&dir, name)?)? != before[n] {
            return Err("The USB changed while it was read".into());
        }
    }
    if found.is_empty() && !notes.is_empty() {
        return Err(notes.join(". ").into());
    }
    let mut sessions = merged(found);
    if !sessions.is_empty() {
        Engine::read(&root, path, now).date(&songs, &mut sessions);
        dated(&mut sessions, now);
    }
    let list = |s: &Session| s.plays.iter().zip(&s.times).map(|(song, time)| json!([song, time])).collect::<Vec<_>>();
    Ok(json!({
        "name": name, "volume": uuid, "paired": paired, "counted": browse::catalog(&dir, RECORD).is_ok_and(|f| f.is_some()), "notes": notes,
        "songs": songs.all.iter().map(|s| json!([s.id, s.db, s.path, s.title, s.artist, s.size, s.seconds])).collect::<Vec<_>>(),
        "sessions": sessions.iter().map(|s| json!({"number":digits(&s.name).unwrap_or(s.number),"name":canonical(&s.name),"at":s.at,"timed":s.timed,"mark":s.mark,"plays":list(s)})).collect::<Vec<_>>(),
    }))
}
