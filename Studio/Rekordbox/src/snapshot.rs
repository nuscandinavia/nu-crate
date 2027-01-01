use crate::area::settle;
use crate::backup;
use crate::db::{self, Row, Val};
use crate::grids::{Beat, Known};
use crate::hash;
use crate::layout;
use crate::place::{self, Found};
use crate::py::{self, float, DATA};
use crate::say::say;
use crate::time::{self, Moment};
use crate::trouble::{failed, refused, Res, Trouble, DAMAGED};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Read as _, Write as _};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const SONGS: &str = "select c.ID,c.UUID,c.Title,a.Name,l.Name,g.Name,k.ScaleName,c.Length,c.BPM,c.FolderPath,c.Rating,c.ColorID,c.AnalysisDataPath,c.ReleaseDate,c.updated_at,c.Commnt,lab.Name,c.Analysed from djmdContent c left join djmdLabel lab on lab.ID=c.LabelID left join djmdArtist a on a.ID=c.ArtistID left join djmdAlbum l on l.ID=c.AlbumID left join djmdGenre g on g.ID=c.GenreID left join djmdKey k on k.ID=c.KeyID where not c.rb_local_deleted order by c.created_at desc";
const FACTS: &str = "select c.ID,c.StockDate,c.DateCreated,c.DJPlayCount,c.TrackNo,c.DiscNo,c.BitRate,c.SampleRate,c.BitDepth,c.FileSize,a.Name,c.ReleaseYear,x.Name,o.Name,c.Lyricist,c.Subtitle,c.ISRC,coalesce(c.ImagePath,'')='' from djmdContent c left join djmdArtist a on a.ID=c.ComposerID left join djmdArtist x on x.ID=c.RemixerID left join djmdArtist o on o.ID=c.OrgArtistID where not c.rb_local_deleted";
const WORDS: &str = "select c.ID,c.Title,a.Name,l.Name,la.Name,co.Name,re.Name,g.Name,lab.Name,k.ScaleName,c.Commnt,c.FileNameL,c.Subtitle,oa.Name,c.BPM,c.Length,c.Rating,c.ColorID,c.DJPlayCount,c.ReleaseYear,c.StockDate,c.DateCreated,c.ReleaseDate from djmdContent c left join djmdArtist a on a.ID=c.ArtistID left join djmdAlbum l on l.ID=c.AlbumID left join djmdArtist la on la.ID=l.AlbumArtistID left join djmdArtist co on co.ID=c.ComposerID left join djmdArtist re on re.ID=c.RemixerID left join djmdGenre g on g.ID=c.GenreID left join djmdLabel lab on lab.ID=c.LabelID left join djmdKey k on k.ID=c.KeyID left join djmdArtist oa on oa.ID=c.OrgArtistID where not c.rb_local_deleted order by c.rowid";
const CUES: &str = "select ContentID,Kind,InMsec,OutMsec,Color,ColorTableIndex,ActiveLoop,Comment,BeatLoopSize from djmdCue where not rb_local_deleted order by InMsec";
const HEARD: &str = "select h.ID,h.Name,h.DateCreated,s.ContentID,s.created_at from djmdSongHistory s join djmdHistory h on h.ID=s.HistoryID where s.rb_local_deleted=0 and h.rb_local_deleted=0 order by h.DateCreated,h.ID,s.TrackNo";
const COUNT_SONGS: &str = "select count(*) from djmdContent where not rb_local_deleted";
const COUNT_LISTS: &str = "select count(*) from djmdPlaylist where not rb_local_deleted and Attribute!=1";
const LETTERS: &str = "acpndbrtswexoyuiv";
const WHOLE: &str = "pndbrtsev";
const TAG: i64 = u32::MAX as i64;
const STRANGE: i64 = -1;
pub const LOCKED: i64 = 0x80;

struct Cue {
    kind: i64,
    ms: i64,
    end: i64,
    color: i64,
    code: i64,
    active: bool,
    note: String,
    size: i64,
    table: i64,
    flat: Option<i64>,
}

fn text(out: &mut String, v: &str) {
    py::text(out, v, false);
}

fn val(out: &mut String, v: &Val) {
    text(out, &v.text());
}

fn amount(out: &mut String, v: &Val) {
    let real = match v {
        Val::Int(n) => return out.push_str(&n.to_string()),
        Val::Text(t) if t.trim().parse::<i64>().is_ok() => return out.push_str(&whole(v).to_string()),
        other => other.real(),
    };
    out.push_str(&float(if real.is_finite() { real } else { 0.0 }));
}

fn within(n: i64, most: i64) -> Option<i64> {
    (0..=most).contains(&n).then_some(n)
}

fn joined(out: &mut String, count: usize, mut each: impl FnMut(&mut String, usize)) {
    for n in 0..count {
        if n > 0 {
            out.push(',');
        }
        each(out, n);
    }
}

fn whole(v: &Val) -> i64 {
    match v {
        Val::Text(t) => t.trim().parse::<i64>().unwrap_or(0),
        other => other.int(),
    }
}

impl Cue {
    fn read(row: &Row) -> Option<(String, Cue)> {
        let [song, kind, ms, end, color, table, active, note, size] = &row.vals[..] else { return None };
        let (kind, ms, table) = (kind.whole().filter(|_| ms.whole().is_some()).unwrap_or(STRANGE), ms.int(), table.int());
        let flat = color.whole();
        let paint = if matches!(kind, 0 | 4) { flat.filter(|c| (0..8).contains(c)).map_or(0, |c| c + 1) } else { 0 };
        Some((song.text(), Cue { kind, ms, end: end.int(), color: paint, code: table.clamp(0, 255), active: active.truthy(), note: note.text(), size: size.int(), table, flat }))
    }
    fn slot(&self) -> Option<char> {
        Some(crate::cues::slot(self.kind)).filter(|s| s.is_ascii_uppercase() && !matches!(s, 'M' | 'L'))
    }
    fn odd(&self) -> bool {
        if self.kind == 0 {
            !matches!(self.color, 1 | 7)
        } else {
            !matches!(self.code, 1 | 45)
        }
    }
    fn special(&self) -> bool {
        self.end > 0 || self.active || !self.note.is_empty() || self.kind != 0 && self.slot().is_none() || self.size != 0
    }
    fn lay(&self, out: &mut String) {
        let _ = write!(out, "{{\"kind\":{},\"time_ms\":{},\"loop_time_ms\":", self.kind, self.ms.max(0));
        if self.end != 0 && self.end > self.ms {
            let _ = write!(out, "{}", self.end);
        } else {
            out.push_str("null");
        }
        let _ = write!(out, ",\"color_id\":{},\"color_code\":{},\"comment\":", self.color, self.code);
        text(out, &self.note);
        let _ = write!(out, ",\"active_loop\":{},\"loop_numerator\":{},\"loop_denominator\":{}}}", self.kind == 4 || self.active, (self.size >> 16) & 65535, self.size & 65535);
    }
}

fn letters(out: &mut String, all: &[char]) {
    out.push('[');
    joined(out, all.len(), |out, n| {
        let _ = write!(out, "\"{}\"", all[n]);
    });
    out.push(']');
}

fn seconds(ms: i64) -> String {
    float(ms as f64 / 1000.0)
}

fn song(out: &mut String, row: &Row, cues: &[Cue], beat: Option<(i64, i64, i64, bool)>,  share: &str) {
    let v = &row.vals;
    out.push_str("{\"id\":");
    val(out, &v[0]);
    for (name, n) in [("comment", 15), ("label", 16)] {
        let _ = write!(out, ",\"{name}\":");
        if v[n].truthy() { val(out, &v[n]) } else { out.push_str("\"\"") }
    }
    out.push_str(",\"uuid\":");
    val(out, &v[1]);
    out.push_str(",\"title\":");
    if v[2].truthy() {
        val(out, &v[2]);
    } else {
        text(out, &crate::cues::stem(&v[9].text()));
        out.push_str(",\"untitled\":true");
    }
    for (name, n) in [("artist", 3), ("album", 4), ("genre", 5), ("key", 6)] {
        let _ = write!(out, ",\"{name}\":");
        if v[n].truthy() { val(out, &v[n]) } else { out.push_str("\"\"") }
    }
    out.push_str(",\"duration\":");
    amount(out, &v[7]);
    let bpm = beat.map(|b| b.1 as f64 / 100.0).unwrap_or(v[8].real() / 100.0);
    let bpm = if bpm.is_finite() { bpm } else { 0.0 };
    let _ = write!(out, ",\"bpm\":{},\"path\":", float(bpm));
    val(out, &v[9]);
    let rating = v[10].whole().filter(|r| (0..6).contains(r)).unwrap_or(0);
    let _ = write!(out, ",\"rating\":{rating},\"color\":{},\"anlz\":", whole(&v[11]));
    text(out, &analysis(share, &v[12]));
    out.push_str(",\"released\":");
    if v[13].truthy() { val(out, &v[13]) } else { out.push_str("\"\"") }
    out.push_str(",\"stamp\":");
    text(out, &if v[14].null() { "None".into() } else { v[14].text() });
    out.push_str(",\"first\":");
    match beat {
        Some((n, b, ms, _)) => out.push_str(&float((ms as f64 + (1 - n).rem_euclid(4) as f64 * 6e6 / b as f64) / 1000.0)),
        None => out.push('0'),
    }
    if beat.is_some_and(|b| b.3) {
        let _ = write!(out, ",\"varies\":{}", float(if v[8].truthy() { v[8].real() / 100.0 } else { bpm }));
    }
    let (mut hot, mut memory, mut pink, mut pinks): (Vec<(char, i64)>, Vec<i64>, Vec<char>, Vec<i64>) = Default::default();
    for cue in cues {
        if let Some(slot) = cue.slot() {
            match hot.iter_mut().find(|h| h.0 == slot) {
                Some(own) => own.1 = cue.ms,
                None => hot.push((slot, cue.ms)),
            }
            if cue.table == 45 {
                pink.push(slot);
            }
        }
        if cue.kind == 0 {
            memory.push(cue.ms);
            if cue.flat == Some(0) {
                pinks.push(cue.ms);
            }
        }
    }
    let protected = cues.iter().any(Cue::special) || beat.is_none();
    let mut raw = protected && !cues.is_empty() || cues.iter().any(Cue::odd);
    if !protected {
        let mut own = vec![];
        for (slot, at) in &hot {
            let under = memory.iter().filter(|m| **m as f64 / 1000.0 <= *at as f64 / 1000.0 + 0.002).max();
            if match under { None => pink.contains(slot), Some(m) => pinks.contains(m) } {
                own.push(*slot);
            }
        }
        own.sort_unstable();
        let old: HashSet<char> = pink.iter().copied().collect();
        raw |= old != own.iter().copied().collect();
        pink = own;
    }
    out.push_str(",\"hot\":{");
    joined(out, hot.len(), |out, n| {
        let _ = write!(out, "\"{}\":{}", hot[n].0, seconds(hot[n].1));
    });
    for (head, list) in [("},\"memory\":[", &memory), ("],\"pinkHot\":", &vec![])] {
        out.push_str(head);
        joined(out, list.len(), |out, n| out.push_str(&seconds(list[n])));
    }
    letters(out, &pink);
    out.push_str(",\"pinkMemory\":[");
    joined(out, pinks.len(), |out, n| out.push_str(&seconds(pinks[n])));
    let _ = write!(out, "],\"protected\":{protected}");
    for (name, on) in [("gridless", beat.is_none()), ("gridLocked", v[17].int() & LOCKED != 0)] {
        if on {
            let _ = write!(out, ",\"{name}\":true");
        }
    }
    if raw {
        out.push_str(",\"rawCues\":[");
        joined(out, cues.len(), |out, n| cues[n].lay(out));
        out.push(']');
    }
    out.push('}');
}

fn analysis(share: &str, path: &Val) -> String {
    if path.truthy() {
        format!("{share}/{}", path.text().trim_start_matches('/'))
    } else {
        String::new()
    }
}

fn epoch(v: &Val) -> i64 {
    time::read(&v.text()).map(|m| m.secs).unwrap_or(0)
}

struct Small {
    members: Vec<(String, String)>,
    lists: Vec<Row>,
    marks: Vec<Row>,
    linked: Vec<(String, i64)>,
    smart: Value,
    usb: Value,
    device: Value,
    groups: Vec<Value>,
    tags: Vec<(i64, i64, String)>,
    used: Vec<Value>,
}

fn numbered(row: &Row) -> Option<(String, i64)> {
    Some((row.vals[0].text(), within(row.vals[1].whole()?, TAG)?))
}

fn pairs(rows: Vec<Row>) -> Vec<(String, String)> {
    rows.into_iter().map(|r| (r.vals[0].text(), r.vals[1].text())).collect()
}

fn device(con: &Connection) -> Res<Value> {
    let shown = |table: &str, extra: &str| -> Res<Vec<Value>> {
        let sql = format!("select m.Name from {table} s join djmdMenuItems m on m.ID=s.MenuItemID where not s.rb_local_deleted and m.Name!='' and s.Disable&1=0{extra} order by s.Seq");
        Ok(db::rows(con, &sql, &[])?.iter().map(|r| r.vals[0].text().trim_matches(['\u{fffa}', '\u{fffb}']).to_uppercase().into()).collect())
    };
    let mut names: HashMap<i64, String> = HashMap::new();
    for row in db::rows(con, "select ID,Commnt from djmdColor where not rb_local_deleted", &[])? {
        names.insert(whole(&row.vals[0]), row.vals[1].text());
    }
    let colors: Vec<String> = if names.is_empty() { vec![] } else { (1..9).map(|n| names.get(&n).cloned().unwrap_or_default()).collect() };
    Ok(json!({"version": 1, "categories": shown("djmdCategory", "")?, "sorts": shown("djmdSort", "")?, "column": shown("djmdSort", " and s.Disable&2=2")?.first(), "colors": colors}))
}

fn small(con: &Connection) -> Res<Small> {
    let rows = |sql: &str| db::rows(con, sql, &[]);
    let members = pairs(rows("select PlaylistID,ContentID from djmdSongPlaylist where not rb_local_deleted order by TrackNo")?);
    let lists = rows("select ID,Name,ParentID,Seq,Attribute,SmartList from djmdPlaylist where rb_local_deleted=0")?;
    let marks = rows("select s.ContentID,m.Name from djmdSongMyTag s join djmdMyTag m on m.ID=s.MyTagID left join djmdMyTag p on p.ID=m.ParentID where not s.rb_local_deleted and not m.rb_local_deleted order by p.Seq,m.Seq")?;
    let linked = rows("select ContentID,MyTagID from djmdSongMyTag where not rb_local_deleted order by rowid")?.iter().filter_map(|r| Some((r.vals[0].text(), numbered(r)?.1))).collect();
    let named = |row: &Row, n: usize| -> Value { row.vals[n].text().into() };
    let groups = rows("select ID,Name from djmdMyTag where Attribute=1 and not rb_local_deleted order by Seq,ID")?.iter().filter_map(|r| Some(json!([within(whole(&r.vals[0]), TAG)?, named(r, 1)]))).collect();
    let tags = rows("select m.ID,m.ParentID,m.Name from djmdMyTag m join djmdMyTag p on p.ID=m.ParentID and p.Attribute=1 where m.Attribute!=1 and not m.rb_local_deleted and not p.rb_local_deleted order by p.Seq,m.Seq,m.ID")?;
    let tags = tags.iter().filter_map(|r| Some((within(whole(&r.vals[0]), TAG)?, within(whole(&r.vals[1]), TAG)?, r.vals[2].text()))).collect();
    let used = rows("select ID from djmdMyTag")?.iter().filter_map(|r| r.vals[0].whole().and_then(|id| within(id, TAG)).map(Value::from)).collect();
    let taken: Vec<Value> = rows("select ID from djmdPlaylist where rb_local_deleted")?.iter().map(|r| named(r, 0)).collect();
    let all: Vec<Value> = rows("select m.ID,m.Name,p.Name,m.rb_local_deleted or coalesce(p.rb_local_deleted,0) from djmdMyTag m left join djmdMyTag p on p.ID=m.ParentID where m.Attribute!=1 order by p.Seq,m.Seq")?
        .iter()
        .map(|r| json!([named(r, 0), named(r, 1), named(r, 2), r.vals[3].truthy()]))
        .collect();
    let colors: Vec<Value> = rows("select ID,Commnt from djmdColor order by SortKey")?.iter().filter_map(|r| Some(json!([within(whole(&r.vals[0]), i32::MAX as i64)?, named(r, 1)]))).collect();
    let keys: Vec<Value> = rows("select ScaleName from djmdKey where not rb_local_deleted and ScaleName!=''")?.iter().map(|r| named(r, 0)).collect();
    let own = whole(&db::one(con, "select DBID from djmdProperty", &[])?).max(0);
    let tree: Vec<Value> = rows("select ID,ParentID,Seq,Name,Attribute from djmdMyTag where not rb_local_deleted order by Seq")?
        .iter()
        .filter_map(|r| Some(json!([within(whole(&r.vals[0]), i64::MAX)?, r.vals[1].text().parse::<u64>().unwrap_or(0), r.vals[2].int().clamp(0, TAG), named(r, 3), r.vals[4].int().clamp(0, 255)])))
        .collect();
    Ok(Small { members, lists,  marks, linked, smart: json!({"taken": taken, "tags": all, "colors": colors, "keys": keys}), usb: json!({"db": own, "tags": tree}), device: device(con)?, groups, tags, used })
}

fn prepare(path: &Path, data: &[u8]) -> Res<PathBuf> {
    let draft = crate::area::beside(path, ".tmp");
    if draft.is_file() && !draft.is_symlink() {
        fs::remove_file(&draft)?;
    }
    let mut file = File::options().write(true).create_new(true).open(&draft)?;
    file.write_all(data)?;
    settle(&file)?;
    Ok(draft)
}

fn stamps(library: &Path) -> Vec<Value> {
    let look = |name: &str| fs::metadata(library.join(name)).ok().filter(|m| m.is_file()).map(|m| json!([name, m.ino(), m.size(), m.mtime() * 1_000_000_000 + m.mtime_nsec()]));
    ["master.db", "master.db-wal"].into_iter().filter_map(look).collect()
}

struct Room(PathBuf);

impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn after<T: Send>(path: &Path, run: impl FnOnce(&Connection) -> Res<T>) -> Res<T> {
    let con = db::open(path)?;
    con.execute_batch("pragma cache_size=-16384")?;
    run(&con)
}

fn waited<T>(own: std::thread::ScopedJoinHandle<Res<T>>) -> Res<T> {
    own.join().unwrap_or_else(|_| failed("The Rekordbox library could not be read."))
}

fn beats(songs: &[Row], root: &str, kept: &Path) -> Res<Vec<Beat>> {
    let (known, begun) = (Known::read(kept), Moment::now());
    let now = begun.secs.saturating_mul(1_000_000_000).saturating_add(begun.micros * 1000);
    let paths: Vec<String> = songs.iter().map(|r| analysis(root, &r.vals[12])).collect();
    let tell = |now: usize| say("read", vec![("songs", now.into()), ("of", paths.len().into())]);
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (mut all, mut seen) = (vec![None; paths.len()], vec![None; paths.len()]);
    std::thread::scope(|s| -> Res<()> {
        let count = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(2, 8);
        let read = || {
            let mut own = vec![];
            loop {
                let from = next.fetch_add(64, Ordering::Relaxed);
                if from >= paths.len() {
                    return own;
                }
                for (n, path) in paths.iter().enumerate().skip(from).take(64).filter(|(_, p)| !p.is_empty()) {
                    own.push((n, known.beat(path, now)));
                }
                done.fetch_add(64, Ordering::Relaxed);
            }
        };
        let readers: Vec<_> = (0..count).map(|_| s.spawn(read)).collect();
        let mut told = 0;
        while !readers.iter().all(|r| r.is_finished()) {
            std::thread::sleep(std::time::Duration::from_millis(5));
            let now = done.load(Ordering::Relaxed).min(paths.len());
            if now >= told + (paths.len() / 50).max(1) {
                tell(now);
                told = now;
            }
        }
        for own in readers {
            for (n, (beat, row, _)) in own.join().map_err(|_| Trouble::Failed("The analysis files could not be read.".into()))? {
                (all[n], seen[n]) = (beat, row);
            }
        }
        if told < paths.len() {
            tell(paths.len());
        }
        Ok(())
    })?;
    Known::save(&seen.into_iter().flatten().collect::<Vec<_>>(), kept);
    Ok(all)
}

pub enum End {
    Done,
    Locked,
}

pub fn run(live: &Path, out: &Path) -> Res<End> {
    unsafe { libc::umask(0o077) };
    let folder = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let lock = OpenOptions::new().append(true).create(true).open(folder.join(".snapshot.lock"))?;
    if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Ok(End::Locked);
    }
    for item in fs::read_dir(folder)?.flatten().filter(|e| {
        e.file_name().to_string_lossy().strip_prefix(".snapshot-").is_some_and(|part| part.len() == 12 && part.bytes().all(|b| b.is_ascii_hexdigit()))
            && e.file_type().is_ok_and(|kind| kind.is_dir()) && e.path().join(".nu-snapshot").is_file()
    }) {
        let _ = fs::remove_dir_all(item.path());
    }
    place::wanted(live)?;
    let (before, began) = (stamps(live), Moment::now().secs);
    let share = place::share(&place::real(live));
    let share = if share == place::real(live).join("share") { live.join("share") } else { share };
    let mut mark = [0; 6];
    hash::chance(&mut mark);
    let room = Room(folder.join(format!(".snapshot-{}", hash::hex(&mark))));
    fs::create_dir(&room.0)?;
    File::create_new(room.0.join(".nu-snapshot"))?;
    for name in ["master.db", "master.db-wal"].iter().filter(|n| live.join(n).is_file()) {
        backup::clone(&live.join(name), &room.0.join(name))?;
    }
    if stamps(live) != before {
        return failed("Rekordbox is saving its library right now. Try again in a moment.");
    }
    let path = room.0.join("master.db");
    let con = db::open(&path)?;
    let state = layout::state(&con);
    if !layout::completed(&con)? {
        return failed(DAMAGED);
    }
    let count = |sql: &str| db::one(&con, sql, &[]).map(|v| v.int()).unwrap_or(0);
    say("found", vec![
        ("songs", count(COUNT_SONGS).into()),
        ("playlists", count(COUNT_LISTS).into()),
        ("sets", count("select count(*) from djmdHistory where not rb_local_deleted and Attribute=0").into()),
        ("state", state.into()),
    ]);
    let root = share.to_string_lossy().into_owned();
    let (songs, beats, facts, words, cues, small, heard, last, by) = std::thread::scope(|s| -> Res<_> {
        let facts = s.spawn(|| after(&path, |con| db::rows(con, FACTS, &[])));
        let words = s.spawn(|| after(&path, |con| db::rows(con, WORDS, &[])));
        let cues = s.spawn(|| after(&path, |con| {
            let mut all: HashMap<String, Vec<Cue>> = HashMap::new();
            for (id, cue) in db::rows(con, CUES, &[])?.iter().filter_map(Cue::read) {
                all.entry(id).or_default().push(cue);
            }
            Ok(all)
        }));
        let small = s.spawn(|| after(&path, |con| small(con)));
        let rest = s.spawn(|| after(&path, |con| {
            let heard = db::rows(con, HEARD, &[])?;
            let last = db::rows(con, "select ContentID,strftime('%s',max(substr(updated_at,1,19))) from djmdCue group by ContentID", &[])?;
            let by = db::rows(con, "select c.ID,a.Name from djmdContent c join djmdAlbum l on l.ID=c.AlbumID join djmdArtist a on a.ID=l.AlbumArtistID", &[])?;
            Ok((heard, last, by))
        }));
        let mut songs: Vec<Row> = db::rows(&con, SONGS, &[])?.into_iter().filter(|r| r.vals[0].truthy() && r.vals[9].truthy()).collect();
        crate::length::fill(&mut songs, 9, 7);
        let covers = db::rows(&con, "select ImagePath from djmdContent where not rb_local_deleted and ImagePath<>'' order by created_at desc limit 60", &[])?;
        say("covers", vec![("paths", covers.iter().map(|r| Value::from(analysis(&root, &r.vals[0]))).collect::<Vec<_>>().into())]);
        let beats = beats(&songs, &root, &folder.join(".grids"))?;
        let (heard, last, by) = waited(rest)?;
        Ok((songs, beats, waited(facts)?, waited(words)?, waited(cues)?, waited(small)?, heard, last, by))
    })?;
    drop(con);
    if songs.is_empty() && filled(&folder.join("catalog.json")) {
        return refused("The Rekordbox library is empty now. The previous one stays in use.");
    }
    let known: HashMap<String, usize> = songs.iter().enumerate().map(|(n, r)| (r.vals[0].text(), n)).collect();
    let none = vec![];
    let mut catalog = String::with_capacity(songs.len() * 900);
    catalog.push_str("{\"tracks\":[");
    joined(&mut catalog, songs.len(), |out, n| {
        let (row, id) = (&songs[n], songs[n].vals[0].text());
        song(out, row, cues.get(&id).unwrap_or(&none), beats[n],  &root);
    });
    catalog.push_str("],\"lists\":[");
    let mut members: HashMap<&str, Vec<&str>> = HashMap::new();
    small.members.iter().filter(|(_, i)| known.contains_key(i)).for_each(|(p, i)| members.entry(p).or_default().push(i));
    let mut lists: Vec<&Row> = small.lists.iter().collect();
    lists.sort_by_key(|r| r.vals[3].int());
    let mut smart_lists = 0;
    joined(&mut catalog, lists.len(), |out, n| {
        let v = &lists[n].vals;
        let smart = v[4].whole() == Some(4);
        smart_lists += smart as i64;
        out.push_str("{\"id\":");
        val(out, &v[0]);
        out.push_str(",\"name\":");
        text(out, &if v[1].truthy() { v[1].text() } else { "  ".into() });
        out.push_str(",\"parent\":");
        text(out, &if v[2].truthy() { v[2].text() } else { "root".into() });
        let _ = write!(out, ",\"order\":{},\"kind\":{}", v[3].int(), v[4].int());
        out.push_str(",\"ids\":[");
        let id = v[0].text();
        let own = if smart { None } else { members.get(id.as_str()) };
        joined(out, own.map_or(0, Vec::len), |out, n| text(out, own.unwrap()[n]));
        let _ = write!(out, "],\"unavailable\":{smart}}}");
    });
    say("read", vec![("playlists", lists.len().into()), ("of", lists.len().into())]);
    let mut groups: HashMap<String, String> = HashMap::new();
    for row in &small.marks {
        let name = row.vals[1].text();
        if !name.is_empty() {
            groups.entry(row.vals[0].text()).and_modify(|g| { let _ = write!(g, ", {name}"); }).or_insert(name);
        }
    }
    let by: HashMap<String, String> = by.iter().filter(|r| r.vals[1].truthy()).map(|r| (r.vals[0].text(), r.vals[1].text())).collect();
    catalog.push_str("],\"facts\":{");
    let facts: Vec<&Row> = facts.iter().filter(|r| known.contains_key(&r.vals[0].text())).collect();
    joined(&mut catalog, facts.len(), |out, n| {
        let (v, id) = (&facts[n].vals, facts[n].vals[0].text());
        text(out, &id);
        out.push_str(":{");
        let mut first = true;
        let mut key = |out: &mut String, name: char| {
            let _ = write!(out, "{}\"{name}\":", if first { "" } else { "," });
            first = false;
        };
        for (letter, v) in LETTERS.chars().zip(&v[1..]).filter(|(_, v)| v.truthy()) {
            if !WHOLE.contains(letter) {
                key(out, letter);
                val(out, v);
            } else if whole(v) != 0 {
                key(out, letter);
                let _ = write!(out, "{}", whole(v));
            }
        }
        for (letter, own) in [('g', groups.get(&id)), ('l', by.get(&id))] {
            if let Some(own) = own {
                key(out, letter);
                text(out, own);
            }
        }
        out.push('}');
    });
    catalog.push_str("}}");

    let mut linked: HashMap<&str, Vec<i64>> = HashMap::new();
    small.linked.iter().for_each(|(i, t)| linked.entry(i).or_default().push(*t));
    let numbers = |out: &mut String, all: &[i64]| {
        out.push('[');
        joined(out, all.len(), |out, n| {
            let _ = write!(out, "{}", all[n]);
        });
        out.push(']');
    };
    let mut smart = String::with_capacity(words.len() * 400);
    smart.push_str("{\"version\":1,\"tracks\":[");
    let words: Vec<&Row> = words.iter().filter(|r| known.contains_key(&r.vals[0].text())).collect();
    joined(&mut smart, words.len(), |out, n| {
        let v = &words[n].vals;
        out.push('[');
        val(out, &v[0]);
        out.push_str(",[");
        joined(out, 13, |out, n| if v[n + 1].truthy() { val(out, &v[n + 1]) } else { out.push_str("\"\"") });
        out.push_str("],[");
        joined(out, 6, |out, n| {
            let _ = write!(out, "{}", whole(&v[n + 14]));
        });
        out.push_str("],[");
        joined(out, 3, |out, n| text(out, &if v[n + 20].truthy() { v[n + 20].text() } else { String::new() }));
        out.push_str("],");
        numbers(out, linked.get(v[0].text().as_str()).map(Vec::as_slice).unwrap_or(&[]));
        out.push(']');
    });
    smart.push_str("],\"lists\":[");
    joined(&mut smart, small.lists.len(), |out, n| {
        let v = &small.lists[n].vals;
        out.push('[');
        val(out, &v[0]);
        out.push(',');
        text(out, &v[1].text());
        out.push(',');
        text(out, &if v[2].truthy() { v[2].text() } else { "root".into() });
        let _ = write!(out, ",{},{},", v[3].int(), v[4].int());
        text(out, &v[5].text());
        out.push(']');
    });
    out_more(&mut smart, &small, &last);

    let (mut sets, mut past): (Vec<(String, Vec<String>)>, Vec<Value>) = (vec![], vec![]);
    let mut at = 0;
    while at < heard.len() {
        let id = heard[at].vals[0].text();
        let end = heard[at..].iter().position(|r| r.vals[0].text() != id).map_or(heard.len(), |n| at + n);
        let rows = &heard[at..end];
        let plays: Vec<(String, i64)> = rows.iter().map(|r| (r.vals[3].text(), epoch(&r.vals[4]))).collect();
        let (times, made): (HashSet<i64>, i64) = (plays.iter().map(|p| p.1).collect(), epoch(&rows[0].vals[2]));
        let first = *times.iter().min().unwrap_or(&0);
        let timed = (times.len() > 1 || plays.len() == 1) && (first - made).abs() < 86400;
        let list: Vec<Value> = plays.iter().map(|(i, at)| if timed { json!([i, at]) } else { json!([i, null]) }).collect();
        past.push(json!({"id": id, "name": rows[0].vals[1].text(), "at": if timed { first } else { made }, "timed": timed, "plays": list}));
        sets.push((id, plays.into_iter().map(|p| p.0).filter(|i| known.contains_key(i)).collect()));
        at = end;
    }
    let sets: Vec<Value> = sets.into_iter().filter(|s| s.1.len() > 1).map(|s| s.1.into()).collect();
    let shown: HashSet<i64> = small.tags.iter().map(|t| t.0).collect();
    let own = |id: &str| -> Vec<i64> {
        let mut seen = HashSet::new();
        linked.get(id).into_iter().flatten().filter(|t| shown.contains(t) && seen.insert(**t)).copied().collect()
    };
    let tags: Vec<Value> = small.tags.iter().map(|t| json!([t.0, t.1, t.2])).collect();
    let tracks: Vec<Value> = songs.iter().map(|r| json!([r.vals[0].text(), own(&r.vals[0].text())])).collect();
    let tags = json!({"version": 1, "groups": small.groups, "tags": tags, "taken": small.used, "tracks": tracks});

    let data = |v: Value| py::dumps(&v, DATA);
    let files = [
        ("sets.json", data(json!({"version": 1, "sets": sets}))),
        ("smart.json", smart),
        ("history.json", data(json!({"version": 1, "read": began, "sets": past}))),
        ("tags.json", data(tags)),
        ("device.json", data(small.device)),
    ];
    let mut ready = vec![];
    let mut stage = |path: PathBuf, text: &str| -> Res<()> {
        ready.push((prepare(&path, text.as_bytes())?, path));
        Ok(())
    };
    for (name, text) in &files {
        stage(folder.join(name), text)?;
    }
    stage(out.into(), &catalog)?;
    stage(out.with_extension("source.json"), &data(json!({"version": 6, "files": before})))?;
    for (draft, path) in ready {
        fs::rename(draft, path)?;
    }
    say("done", vec![("songs", songs.len().into()), ("playlists", lists.len().into()), ("smart", smart_lists.into()), ("state", state.into())]);
    Ok(End::Done)
}

fn filled(catalog: &Path) -> bool {
    let mut start = [0; 12];
    File::open(catalog).and_then(|mut file| file.read_exact(&mut start)).is_ok() && start == *b"{\"tracks\":[{"
}

fn out_more(smart: &mut String, small: &Small, last: &[Row]) {
    smart.push(']');
    for key in ["taken", "tags", "colors", "keys"] {
        let _ = write!(smart, ",\"{key}\":");
        py::put(smart, &small.smart[key], DATA);
    }
    let _ = write!(smart, ",\"usb\":{{\"db\":");
    py::put(smart, &small.usb["db"], DATA);
    smart.push_str(",\"tags\":");
    py::put(smart, &small.usb["tags"], DATA);
    smart.push_str(",\"cues\":{");
    let last: Vec<(&Row, i64)> = last.iter().filter_map(|r| Some((r, r.vals[1].whole()?))).collect();
    joined(smart, last.len(), |out, n| {
        text(out, &last[n].0.vals[0].text());
        let _ = write!(out, ":{}", last[n].1);
    });
    smart.push_str("}}}");
}

pub fn look(library: Option<PathBuf>) -> Res<()> {
    let folder = library.unwrap_or_else(place::library);
    let found = place::find(Some(folder.clone()));
    let mut reason: Value = found.trouble().into();
    let state;
    let mut rest = vec![];
    match &found {
        Found::Here(folder) => {
            let con = db::look(&folder.join("master.db"));
            state = con.as_ref().map(layout::state).unwrap_or("damaged");
            reason = match state {
                "ready" => Value::Null,
                "older" => layout::OLDER.into(),
                "newer" => layout::NEWER.into(),
                _ => DAMAGED.into(),
            };
            if let (Ok(con), true) = (con, state != "damaged") {
                let count = |sql: &str| Value::from(db::one(&con, sql, &[]).map(|v| v.int()).unwrap_or(0));
                rest = vec![("version", layout::version(&con).into()), ("share", place::share(&place::real(folder)).to_string_lossy().into_owned().into()), ("songs", count(COUNT_SONGS)), ("playlists", count(COUNT_LISTS))];
            }
        }
        Found::Away(_) => state = "away",
        Found::Lost(_) => state = "lost",
        Found::Old => state = "old",
        Found::None => state = "none",
    }
    let running = place::running();
    let mut all = vec![("state", state.into()), ("reason", reason), ("library", if state == "none" { Value::Null } else { folder.to_string_lossy().into_owned().into() })];
    all.append(&mut rest);
    all.extend([("running", (running == Some(true)).into()), ("agent", running.is_some().into())]);
    say("where", all);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anlz;

    fn file(beats: &[(u16, u16, u32)]) -> Vec<u8> {
        let size = 24 + 8 * beats.len() as u32;
        let mut data = b"PMAI\0\0\0\x1c".to_vec();
        data.extend((28 + size).to_be_bytes());
        data.extend([0; 16]);
        data.extend(b"PQTZ\0\0\0\x18");
        data.extend(size.to_be_bytes());
        data.extend([0, 0, 0, 0, 0, 8, 0, 0]);
        data.extend((beats.len() as u32).to_be_bytes());
        for (n, bpm, ms) in beats {
            data.extend([n.to_be_bytes(), bpm.to_be_bytes()].concat());
            data.extend(ms.to_be_bytes());
        }
        data
    }

    fn line(beats: &[(u16, u16, u32)]) -> serde_json::Value {
        let mut vals: Vec<Val> = (0..18).map(|_| Val::Null).collect();
        for (n, word) in [(0, "7"), (1, "u7"), (2, "Song"), (9, "/a/song.wav"), (14, "s")] {
            vals[n] = Val::Text(word.into());
        }
        (vals[7], vals[8], vals[10], vals[11]) = (Val::Int(180), Val::Int(11850), Val::Int(0), Val::Int(0));
        let mut out = String::new();
        song(&mut out, &Row { names: Default::default(), vals }, &[], anlz::first_beat(&file(beats)),  "");
        serde_json::from_str(&out).unwrap()
    }

    #[test]
    fn only_a_changing_tempo_is_marked_and_keeps_the_bpm_of_rekordbox() {
        let steady: Vec<_> = (0..400).map(|i| (1 + i as u16 % 4, 12750, (20. + i as f64 * 6e6 / 12750.).round() as u32)).collect();
        let plain = line(&steady);
        assert_eq!((plain.get("varies"), plain["bpm"].as_f64(), plain["first"].as_f64()), (None, Some(127.5), Some(0.02)));

        let (mut ms, mut live) = (350., vec![]);
        for i in 0..400u16 {
            let bpm = 118.5 + 2.5 * (i as f64 / 40.).sin();
            live.push((1 + i % 4, (bpm * 100.).round() as u16, ms as u32));
            ms += 6e4 / bpm;
        }
        let moving = line(&live);
        assert_eq!((moving["varies"].as_f64(), moving["bpm"].as_f64(), moving["first"].as_f64()), (Some(118.5), Some(118.5), Some(0.35)));

        let jump: Vec<_> = (0..200).map(|i| if i < 100 { (1 + i % 4, 12000, 500 * i as u32) } else { (1 + i % 4, 12500, 50_000 + 480 * (i as u32 - 100)) }).collect();
        assert_eq!(line(&jump)["varies"].as_f64(), Some(118.5));
        assert!(line(&steady[..1]).get("varies").is_none());
        assert!(line(&[]).get("varies").is_none());
        assert!(anlz::first_beat(&file(&steady)[..200]).is_none());
    }
}
