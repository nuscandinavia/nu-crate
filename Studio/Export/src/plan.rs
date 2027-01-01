use crate::{
    audio::{self, Facts, Track},
    finger::{self, Print},
    known::{self, Entries, Open, Past},
    ledger::{Entry, Ledger},
    lists::{self, Shelf, ROOT},
    look::{self, fold, sibling, Held},
    names::Names,
    owned::{self, Owned},
    pool::Song,
    progress::Canceled,
    stick::{Mark, Stick},
    Result,
};
use ::stick::{files::Fnv, model::{self, Cue}, names::unmarked, work::each};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

const RECIPE: &[u8] = b"1";
const SLACK: f64 = 2.;
const QUARTER: i64 = 900;
const DAY: i64 = 26 * 3600;

pub struct Wish<'a> {
    pub songs: &'a [Song],
    pub lists: Vec<Shelf>,
    pub drop: BTreeSet<u32>,
    pub drop_songs: BTreeSet<u32>,
    pub mine: BTreeSet<u64>,
    pub db: u64,
    pub shared: &'a Path,
}

#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Kept {
    pub id: String,
    pub cues: Option<Vec<Cue>>,
    pub grid: bool,
    pub rating: Option<u8>,
    pub color: Option<u8>,
}

pub struct Put {
    pub song: usize,
    pub cues: Option<Vec<Cue>>,
    pub rating: u8,
    pub color: u8,
    pub anlz: bool,
    pub held_grid: bool,
    pub sound: bool,
    pub cover: bool,
    pub tags: bool,
    pub fresh: bool,
    pub names: Names,
}

pub enum Act {
    Keep,
    Put(Put),
}

pub struct Row {
    pub id: Option<u32>,
    pub content: u64,
    pub act: Act,
    pub entry: Option<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    pub id: u32,
    pub parent: u32,
    pub name: String,
    pub folder: bool,
    pub shelf: Option<String>,
    pub rows: Vec<usize>,
}

#[derive(Default)]
pub struct Plan {
    pub rows: Vec<Row>,
    pub lists: Vec<List>,
    pub gone: Vec<u32>,
    pub kept: Vec<Kept>,
    pub limited: Vec<String>,
    pub problems: BTreeMap<&'static str, Vec<(String, String)>>,
    pub pairs: BTreeMap<String, u32>,
    pub added: usize,
    pub changed: usize,
    pub lists_added: usize,
    pub lists_changed: usize,
    pub lists_removed: usize,
    pub bytes: u64,
    pub held: usize,
    pub split: bool,
}

impl Plan {
    pub fn empty(&self) -> bool {
        self.added + self.changed + self.gone.len() + self.lists_added + self.lists_changed + self.lists_removed == 0
    }
}

pub fn recipe(value: &Value, track: &Track) -> Result<(String, (PathBuf, u64, i64))> {
    let mut plain = value.clone();
    if let Some(map) = plain.as_object_mut() {
        for name in ["artwork", "changed"] {
            map.remove(name);
        }
    }
    let mut hash = blake3::Hasher::new();
    hash.update(RECIPE);
    hash.update(plain.to_string().as_bytes());
    hash.update(&[u8::from(track.edited)]);
    let source = fs::metadata(&track.path).map(|m| (track.path.clone(), m.len(), m.mtime())).unwrap_or_default();
    hash.update(format!("{source:?}").as_bytes());
    if let Some(dat) = track.anlz() {
        for ext in ["DAT", "EXT", "2EX"] {
            let mark = fs::metadata(dat.with_extension(ext)).map(|m| (m.len(), m.mtime(), m.mtime_nsec())).ok();
            hash.update(format!("{mark:?}").as_bytes());
        }
    }
    if let Some(cover) = track.cover() {
        hash.update(blake3::hash(&fs::read(audio::picture(&cover, true))?).as_bytes());
    }
    Ok((hash.finalize().to_hex().to_string(), source))
}

fn owners(held: &Held, ledger: &Ledger, wish: &Wish) -> BTreeMap<u64, u32> {
    let entries = Entries::new(held);
    let mut out = BTreeMap::new();
    let mut used = BTreeSet::new();
    let mut claim = |content: u64, id: u32| {
        if content != 0 && !out.contains_key(&content) && used.insert(id) {
            out.insert(content, id);
        }
    };
    for (content, entry) in &ledger.tracks {
        if let Some(id) = entries.find(entry.id, &entry.audio) {
            claim(content.parse().unwrap_or(0), id);
        }
    }
    for old in held.manifest.iter().filter(|receipt| wish.db == 0 || receipt.library == wish.db).flat_map(|receipt| &receipt.songs) {
        if let Some(id) = entries.find(old.id, &old.path).filter(|_| old.foreign != Some(true)) {
            claim(old.content, id);
        }
    }
    let wanted = wish.songs.iter().map(|song| (song.id, song)).collect::<BTreeMap<_, _>>();
    for own in [true, false] {
        for row in &held.library.songs {
            let (db, content) = (row.owner, row.content);
            let known = wanted.get(&content).is_none_or(|song| {
                let stem = |path: &str| fold(path.rsplit('/').next().unwrap_or(path).rsplit_once('.').map_or(path, |(stem, _)| stem));
                let (own, there) = (stem(&song.track.path.to_string_lossy()), stem(&row.path));
                song.track.title == row.title || own == there || own == unmarked(&there, row.id)
            });
            if if own { wish.db != 0 && db == wish.db } else { db == 0 && known } {
                claim(content, row.id);
            }
        }
    }
    out
}

fn by_device(owners: &BTreeMap<u64, u32>) -> BTreeMap<u32, u64> {
    owners.iter().map(|(&content, &id)| (id, content)).collect()
}

fn pairs(held: &Held, ledger: &Ledger, wish: &Wish, ours: &BTreeMap<u32, u64>) -> Result<BTreeMap<String, u32>> {
    let lists = held.library.lists.iter().map(|list| (list.id, list)).collect::<BTreeMap<_, _>>();
    let mut out = BTreeMap::<String, u32>::new();
    let mut used = BTreeSet::new();
    let fits = |id: u32, shelf: &Shelf| lists.get(&id).is_some_and(|list| list.folder == (shelf.kind == 1));
    let receipt = held.manifest.iter().filter(|receipt| wish.db == 0 || receipt.library == wish.db).flat_map(|receipt| &receipt.lists);
    let receipt = receipt.filter(|list| !list.theirs && list.id != 0).map(|list| (list.content, list.id)).collect::<BTreeMap<_, _>>();
    let sync = held.sync.as_ref().filter(|sync| wish.db != 0 && sync.library == wish.db);
    let first = |shelf: &Shelf, number: u32| {
        let number = u64::from(number);
        let known = [ledger.lists.get(&shelf.id).map(|list| list.id), receipt.get(&number).copied(), sync.and_then(|sync| sync.places.get(&number).copied())];
        known.into_iter().flatten().find(|id| fits(*id, shelf))
    };
    for shelf in &wish.lists {
        let number = lists::numeric(&shelf.id)?;
        let same = lists.get(&number).filter(|list| list.name == shelf.name).map(|list| list.id).filter(|id| fits(*id, shelf));
        if let Some(id) = first(shelf, number).or(same).filter(|id| used.insert(*id)) {
            out.insert(shelf.id.clone(), id);
        }
    }
    for shelf in &wish.lists {
        if out.contains_key(&shelf.id) {
            continue;
        }
        let parent = if shelf.parent == ROOT { Some(0) } else { out.get(&shelf.parent).copied() };
        let found = lists.values().find(|list| {
            Some(list.parent) == parent && list.name == shelf.name && fits(list.id, shelf) && !used.contains(&list.id) && list.songs.iter().all(|id| ours.contains_key(id))
        });
        if let Some(list) = found {
            used.insert(list.id);
            out.insert(shelf.id.clone(), list.id);
        }
    }
    Ok(out)
}

fn bare(lists: Vec<Shelf>, db: u64) -> Wish<'static> {
    Wish { songs: &[], lists, drop: BTreeSet::new(), drop_songs: BTreeSet::new(), mine: BTreeSet::new(), db, shared: Path::new("") }
}

pub fn ours(held: &Held, ledger: &Ledger) -> BTreeMap<u64, u32> {
    owners(held, ledger, &bare(vec![], 0))
}

pub fn matched(held: &Held, ledger: &Ledger, lists: Vec<Shelf>, db: u64) -> Result<BTreeMap<String, u32>> {
    let wish = bare(if lists.is_empty() { vec![] } else { lists::ordered(lists)? }, db);
    pairs(held, ledger, &wish, &by_device(&owners(held, ledger, &wish)))
}

struct Judge<'a> {
    stick: &'a Stick,
    owned: &'a Owned<'a>,
    held: &'a Held,
    wish: &'a Wish<'a>,
    past: &'a Past,
    base: BTreeMap<u32, (u8, u8)>,
}

enum Verdict {
    Row(Row, Option<Kept>, u64),
    Problem(&'static str, String),
}

fn cover_of(stick: &Stick, held: &Held, id: u32) -> Result<String> {
    let path = held.track(id).map_or("", |song| held.cover(song));
    if path.is_empty() {
        return Ok(String::new());
    }
    let medium = path.strip_suffix(".jpg").map_or_else(|| path.to_owned(), |stem| format!("{stem}_m.jpg"));
    for path in [medium.as_str(), path] {
        if let Some(data) = stick.read(path, 64 * 1024 * 1024)? {
            return Ok(blake3::hash(&data).to_hex().to_string());
        }
    }
    Ok(String::new())
}

fn row_facts(row: &model::Song) -> Facts {
    Facts {
        title: row.title.clone(),
        artist: row.artist.clone(),
        album: row.album.clone(),
        genre: row.genre.clone(),
        label: row.label.clone(),
        key: row.key.clone(),
        comment: row.comment.clone(),
        bpm: row.tempo,
        rating: row.rating,
        color: row.color,
        tags: Some(row.tags.iter().map(|tag| u64::from(*tag)).collect()),
        ..Default::default()
    }
}

fn worded(have: &Facts, want: &Facts) -> bool {
    let words = |f: &Facts| [&f.title, &f.artist, &f.album, &f.genre, &f.label, &f.key, &f.comment].map(|text| text.trim_end().to_owned());
    words(have) != words(want) || have.bpm != want.bpm
}

#[derive(Default)]
struct Sound {
    again: bool,
    print: Print,
    wrote: Option<Print>,
}

pub fn turned(song: &Song, row: &model::Song) -> bool {
    let ext = |path: &str| path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    let limited = song.checked().is_some_and(|(checked, _)| checked.limited);
    ext(&row.path) == "aiff" && (limited || ext(&song.track.path.to_string_lossy()) != "aiff")
}

fn shifted(a: Mark, b: Mark) -> bool {
    let apart = (a.time - b.time).abs();
    a.size == b.size && apart % QUARTER == 0 && apart <= DAY
}

impl Judge<'_> {
    fn stands(&self, row: &model::Song, entry: &Entry, mark: Mark) -> Result<bool> {
        if entry.sound.is_none_or(|was| shifted(was, mark)) {
            return Ok(true);
        }
        if let Some(whole) = self.owned.whole(&row.path)? {
            return Ok(whole);
        }
        let mut file = self.stick.open_file(&row.path)?.ok_or("A song on the USB is missing")?;
        Ok(finger::alike(&finger::print(&mut file)?, entry.wrote.as_ref().unwrap_or(&entry.print)))
    }

    fn sound(&self, song: &Song, row: &model::Song, entry: Option<&Entry>) -> Result<Sound> {
        let Some(mark) = self.stick.mark(&row.path)? else { return Ok(Sound { again: true, ..Sound::default() }) };
        if let Some(entry) = entry.filter(|entry| entry.sound.is_none_or(|was| was.size == mark.size)) {
            if !self.stands(row, entry, mark)? {
                return Ok(Sound { again: true, print: song.print()?, wrote: None });
            }
            let wrote = entry.wrote.clone();
            if entry.source == song.source {
                return Ok(Sound { again: false, print: entry.print.clone(), wrote });
            }
            let print = song.print()?;
            return Ok(Sound { again: !finger::alike(&print, &entry.print), print, wrote });
        }
        let print = song.print()?;
        let mut file = self.stick.open_file(&row.path)?.ok_or("A song on the USB is missing")?;
        let there = finger::print(&mut file)?;
        if finger::alike(&print, &there) {
            return Ok(Sound { again: false, print, wrote: None });
        }
        let length = song.checked().map_or(0, |(checked, _)| checked.seconds);
        let mut same = turned(song, row) && u32::from(row.seconds).abs_diff(length) <= 1;
        if same {
            let made = || Ok(song.turned(self.wish.shared)?.0);
            same = owned::made_again(self.stick, self.held, row, &mut File::open(&song.track.path)?, &made).unwrap_or(false);
        }
        Ok(Sound { again: !same, print, wrote: same.then_some(there) })
    }

    fn weigh(&self, index: usize, song: &Song, id: Option<u32>, entry: Option<&Entry>) -> Result<Verdict> {
        let Some(id) = id else { return self.fresh(index, song) };
        let row = self.held.track(id).ok_or("A song on the USB is missing")?;
        let marks = look::marks(self.stick, &row.analysis)?;
        let one = self.held.cues.get(&id).map_or(&[][..], Vec::as_slice);
        let has_one = self.held.one.is_some();
        let calm = entry.is_some_and(|entry| {
            entry.anlz == marks && entry.apart.is_none() && (entry.rating, entry.color) == (row.rating, row.color)
                && (!has_one || look::same(one, entry.cues.as_deref().unwrap_or_default(), false))
        });
        let sound_there = self.stick.mark(&row.path)?;
        let still = entry.is_some_and(|entry| entry.sound == sound_there && sound_there.is_some());
        let mine = self.wish.mine.contains(&song.id);
        let told = |entry: &Entry| {
            let cues = entry.cues != entry.facts.cues && !same_or(&entry.cues, &entry.facts.cues);
            let kept = Kept {
                id: song.id.to_string(),
                cues: cues.then(|| entry.cues.clone().unwrap_or_default()),
                grid: entry.grid != entry.facts.grid,
                rating: (entry.rating != entry.facts.rating).then_some(entry.rating),
                color: (entry.color != entry.facts.color).then_some(entry.color),
            };
            (kept.cues.is_some() || kept.grid || kept.rating.is_some() || kept.color.is_some()).then_some(kept)
        };
        let Some((checked, facts)) = song.checked() else {
            let entry = entry.ok_or("Missing record")?;
            if calm && still && !mine {
                return Ok(Verdict::Row(Row { id: Some(id), content: song.id, act: Act::Keep, entry: Some(entry.clone()) }, told(entry), 0));
            }
            return self.compare(index, song, row, Some(entry), &entry.facts, mine);
        };
        if let Some((kind, note)) = &checked.problem {
            if *kind == "missing" {
                return Ok(Verdict::Row(Row { id: Some(id), content: song.id, act: Act::Keep, entry: entry.cloned() }, None, 0));
            }
            return Ok(Verdict::Problem(kind, note.clone()));
        }
        self.compare(index, song, row, entry, facts.as_ref().ok_or("Missing facts")?, mine)
    }

    fn fresh(&self, index: usize, song: &Song) -> Result<Verdict> {
        let Some((checked, facts)) = song.checked() else { return Err("Missing facts".into()) };
        if let Some((kind, note)) = &checked.problem {
            return Ok(Verdict::Problem(kind, note.clone()));
        }
        let facts = facts.as_ref().ok_or("Missing facts")?;
        if song.source.1 > u64::from(u32::MAX) {
            return Ok(Verdict::Problem("large", "Files over 4 GB do not fit on this USB".into()));
        }
        let entry = Entry {
            recipe: song.recipe.clone(),
            facts: facts.clone(),
            cues: facts.cues.clone(),
            grid: facts.grid.clone(),
            rating: facts.rating,
            color: facts.color,
            source: song.source.clone(),
            ..Default::default()
        };
        let put = Put {
            song: index,
            cues: facts.cues.clone(),
            rating: facts.rating,
            color: facts.color,
            anlz: true,
            held_grid: false,
            sound: true,
            cover: true,
            tags: true,
            fresh: true,
            names: song.track.names(),
        };
        Ok(Verdict::Row(Row { id: None, content: song.id, act: Act::Put(put), entry: Some(entry) }, None, song.source.1))
    }

    fn compare(&self, index: usize, song: &Song, row: &model::Song, entry: Option<&Entry>, want: &Facts, mine: bool) -> Result<Verdict> {
        let id = row.id;
        let seen = look::analysis(self.stick, &row.analysis)?;
        let one = self.held.one.is_some().then(|| self.held.cues.get(&id).cloned().unwrap_or_default());
        let known = self.past.cues(self.held, id, entry);
        let anlz_cues = seen.as_ref().map(|seen| seen.cues.clone());
        let there = look::there(anlz_cues.as_deref(), one.as_deref(), known.as_ref());
        let recorded = self.held.manifest.iter().flat_map(|receipt| &receipt.songs).find(|old| old.id == id && !old.sums.is_empty());
        let untouched = || -> Result<bool> {
            let Some(old) = recorded else { return Ok(false) };
            if one.as_ref().zip(known.as_ref()).is_some_and(|(one, known)| !known.one(one)) {
                return Ok(false);
            }
            for (ext, sum) in &old.sums {
                let data = self.stick.read(&sibling(&row.analysis, ext), 64 * 1024 * 1024)?;
                if !data.is_some_and(|data| Fnv::of(&data) == *sum) {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let later = || song.track.changed.is_some_and(|at| at > seen.as_ref().map_or(0, |seen| seen.newest) as f64 + SLACK);
        let mut newer = None;
        let mut wins = || -> Result<bool> {
            if newer.is_none() {
                newer = Some(mine || later() || untouched()?);
            }
            Ok(newer == Some(true))
        };
        let library_cues = want.cues.clone().unwrap_or_default();
        let keep_cues = if mine || want.cues.is_none() || look::same(&there, &library_cues, true) {
            want.cues.is_none()
        } else if let Some(entry) = entry {
            let edited = !look::same(&there, &entry.cues.clone().unwrap_or_default(), true);
            edited || same_or(&entry.facts.cues, &want.cues)
        } else {
            !wins()?
        };
        let there_grid = seen.as_ref().map_or_else(String::new, |seen| seen.grid.clone());
        let keep_grid = if mine || there_grid.is_empty() || there_grid == want.grid {
            false
        } else if let Some(entry) = entry {
            there_grid != entry.grid || entry.facts.grid == want.grid
        } else {
            !wins()?
        };
        let mut value = |stick: u8, library: u8, was: Option<(u8, u8)>| -> Result<u8> {
            if mine || stick == library {
                return Ok(library);
            }
            let keep = match was {
                Some((left, library_then)) => stick != left || library == library_then,
                None => !wins()?,
            };
            Ok(if keep { stick } else { library })
        };
        let base = self.base.get(&id).copied();
        let rating = value(row.rating, want.rating, entry.map(|entry| (entry.rating, entry.facts.rating)).or(base.map(|base| (base.0, base.0))))?;
        let color = value(row.color, want.color, entry.map(|entry| (entry.color, entry.facts.color)).or(base.map(|base| (base.1, base.1))))?;
        let cues = if want.cues.is_none() || keep_cues { Some(there.clone()) } else { want.cues.clone() };
        let Sound { again: sound, print, wrote } = self.sound(song, row, entry)?;
        let have = row_facts(row);
        let mut tags = have.tags.clone().unwrap_or_default();
        tags.sort_unstable();
        let tags = want.tags.as_ref().is_some_and(|want| *want != tags);
        let cover = match entry {
            _ if want.cover.is_empty() => false,
            Some(entry) if entry.facts.cover == want.cover => false,
            _ => cover_of(self.stick, self.held, id)? != want.cover,
        };
        let wave = entry.map_or_else(|| seen.as_ref().map_or_else(String::new, |seen| seen.wave.clone()), |entry| entry.facts.wave.clone());
        let final_cues = cues.clone().unwrap_or_default();
        let anlz = sound
            || seen.is_none()
            || !look::same(anlz_cues.as_deref().unwrap_or_default(), &final_cues, true)
            || (!keep_grid && there_grid != want.grid)
            || (!want.wave.is_empty() && !wave.is_empty() && wave != want.wave);
        let dates = entry.is_some_and(|entry| (&entry.facts.released, &entry.facts.added) != (&want.released, &want.added));
        let table = one.as_ref().is_none_or(|one| !look::same(one, &final_cues, false));
        let there_names = self.held.names(id);
        let names = song.track.names().over(&there_names, entry.and_then(|entry| entry.facts.names.as_ref()), have.album.trim_end() == want.album.trim_end());
        let words = worded(&have, want) || dates || self.held.one.is_some() && names != there_names || (rating, color) != (row.rating, row.color);
        let grid = if keep_grid { there_grid } else { want.grid.clone() };
        let kept = Kept {
            id: song.id.to_string(),
            cues: (keep_cues && want.cues.is_some()).then(|| there.clone()),
            grid: keep_grid,
            rating: (rating != want.rating).then_some(rating),
            color: (color != want.color).then_some(color),
        };
        let open = Open {
            rating: kept.rating.and_then(|now| known::level(now, self.past.rating(id, entry))),
            color: kept.color.and_then(|now| known::level(now, self.past.color(id, entry))),
            cues: keep_cues.then(|| known::cues(&there, known.as_ref())).flatten(),
        };
        let kept = (kept.cues.is_some() || kept.grid || kept.rating.is_some() || kept.color.is_some()).then_some(kept);
        let entry = Entry {
            id,
            audio: row.path.clone(),
            recipe: song.recipe.clone(),
            facts: want.clone(),
            cues: cues.clone(),
            grid,
            rating,
            color,
            print,
            wrote,
            source: song.source.clone(),
            sound: self.stick.mark(&row.path)?,
            anlz: seen.map(|seen| seen.marks).unwrap_or_default(),
            open,
            apart: None,
        };
        let different = words || tags || cover || anlz || table || sound;
        if different {
            let bytes = if sound { song.source.1 } else { 0 };
            let put = Put { song: index, cues, rating, color, anlz, held_grid: keep_grid, sound, cover, tags, fresh: false, names };
            return Ok(Verdict::Row(Row { id: Some(id), content: song.id, act: Act::Put(put), entry: Some(entry) }, kept, bytes));
        }
        Ok(Verdict::Row(Row { id: Some(id), content: song.id, act: Act::Keep, entry: Some(entry) }, kept, 0))
    }
}

fn same_or(a: &Option<Vec<Cue>>, b: &Option<Vec<Cue>>) -> bool {
    look::same(a.as_deref().unwrap_or_default(), b.as_deref().unwrap_or_default(), true)
}

pub fn plan(stick: &Stick, held: &Held, past: &Past, owned: &Owned, wish: &Wish, step: &mut dyn FnMut(usize, usize) -> Result<()>) -> Result<Plan> {
    let ledger = &past.ledger;
    let owners = owners(held, ledger, wish);
    let by_device = by_device(&owners);
    let pairs = pairs(held, ledger, wish, &by_device)?;
    let mut out = Plan::default();
    let base = held.manifest.as_ref().map(crate::bond::ratings).unwrap_or_default();
    let judge = Judge { stick, owned, held, wish, past, base };
    let mut at = BTreeMap::<u32, usize>::new();
    let mut by_content = BTreeMap::<u64, usize>::new();
    let unsure = |song: &Song| {
        let row = owners.get(&song.id).and_then(|id| held.track(*id));
        !ledger.tracks.contains_key(&song.id.to_string()) && row.is_some_and(|row| turned(song, row))
    };
    let unsure = wish.songs.iter().filter(|song| unsure(song)).collect::<Vec<_>>();
    each(unsure.len(), &Canceled, &|at, _| {
        let _ = unsure[at].turned(wish.shared);
        Ok(())
    })?;
    for (index, song) in wish.songs.iter().enumerate() {
        step(index, wish.songs.len())?;
        let id = owners.get(&song.id).copied().filter(|id| !wish.drop_songs.contains(id));
        let entry = ledger.tracks.get(&song.id.to_string()).filter(|entry| id.and_then(|id| held.track(id)).is_some_and(|row| fold(&row.path) == fold(&entry.audio)));
        match judge.weigh(index, song, id, entry)? {
            Verdict::Problem(kind, note) => {
                out.problems.entry(kind).or_default().push((song.id.to_string(), note));
                if let Some(id) = id {
                    at.insert(id, out.rows.len());
                    by_content.insert(song.id, out.rows.len());
                    out.rows.push(Row { id: Some(id), content: song.id, act: Act::Keep, entry: entry.cloned() });
                }
            }
            Verdict::Row(row, kept, bytes) => {
                out.bytes += bytes;
                out.kept.extend(kept);
                if let Act::Put(put) = &row.act {
                    if put.fresh { out.added += 1 } else { out.changed += 1 }
                    if put.sound && song.checked().is_some_and(|(checked, _)| checked.limited) {
                        out.limited.push(song.id.to_string());
                    }
                }
                if let Some(id) = row.id {
                    at.insert(id, out.rows.len());
                }
                by_content.insert(song.id, out.rows.len());
                out.rows.push(row);
            }
        }
    }

    let now = held.library.lists.iter().map(|list| (list.id, list)).collect::<BTreeMap<_, _>>();
    let paired = pairs.iter().map(|(shelf, id)| (*id, shelf.clone())).collect::<BTreeMap<_, _>>();
    let mut leaving = ledger.lists.values().map(|list| list.id).chain(wish.drop.iter().copied()).filter(|id| now.contains_key(id) && !paired.contains_key(id)).collect::<BTreeSet<_>>();
    let mut grown = wish.drop.iter().filter(|id| now.get(id).is_some_and(|list| list.folder)).copied().collect::<Vec<_>>();
    while let Some(folder) = grown.pop() {
        for list in held.library.lists.iter().filter(|list| list.parent == folder && !paired.contains_key(&list.id)) {
            if leaving.insert(list.id) && list.folder {
                grown.push(list.id);
            }
        }
    }
    loop {
        let needed = held.library.lists.iter().filter(|list| !leaving.contains(&list.id) && !paired.contains_key(&list.id)).map(|list| list.parent).collect::<BTreeSet<_>>();
        let back = leaving.iter().copied().filter(|id| needed.contains(id)).collect::<Vec<_>>();
        if back.is_empty() {
            break;
        }
        back.iter().for_each(|id| { leaving.remove(id); });
    }

    let written = ledger.tracks.keys().filter_map(|content| owners.get(&content.parse().ok()?).copied());
    let touched = held.library.lists.iter().filter(|list| leaving.contains(&list.id) || paired.contains_key(&list.id)).flat_map(|list| &list.songs).copied().filter(|id| by_device.contains_key(id));
    let owned = written.chain(touched).chain(wish.drop_songs.iter().copied()).collect::<BTreeSet<_>>();
    let history = held.library.sessions.iter().flat_map(|session| &session.songs).copied().collect::<BTreeSet<_>>();

    let dropped = |id: &u32| wish.drop_songs.contains(id);
    let mut lists = BTreeMap::<u32, (List, Vec<u32>)>::new();
    let mut extra = BTreeSet::new();
    for list in held.library.lists.iter().filter(|list| !leaving.contains(&list.id) && !paired.contains_key(&list.id)) {
        let tracks = list.songs.iter().copied().filter(|id| !dropped(id)).collect::<Vec<_>>();
        extra.extend(tracks.iter().copied());
        lists.insert(list.id, (List { id: list.id, parent: list.parent, name: list.name.clone(), folder: list.folder, shelf: None, rows: vec![] }, tracks));
    }
    let twins = lists.values().filter(|(list, _)| held.one.as_ref().is_some_and(|one| one.library.lists.iter().all(|other| other.id != list.id)))
        .filter(|(list, _)| held.library.lists.iter().any(|other| other.id != list.id && other.parent == list.parent && other.name == list.name && other.folder == list.folder))
        .map(|(list, _)| list.id).collect::<Vec<_>>();
    for id in twins {
        if let Some((list, _)) = lists.get_mut(&id) {
            list.name.push_str(" (1)");
        }
    }

    let mut used = now.keys().copied().collect::<BTreeSet<_>>();
    let mut ids = pairs.clone();
    for shelf in &wish.lists {
        if !ids.contains_key(&shelf.id) {
            let number = lists::numeric(&shelf.id)?;
            let id = if used.contains(&number) { (1..).find(|id| !used.contains(id)).ok_or("No free playlist ID")? } else { number };
            used.insert(id);
            ids.insert(shelf.id.clone(), id);
        }
    }
    let mut chosen = vec![];
    for shelf in &wish.lists {
        if shelf.unavailable || !matches!(shelf.kind, 0 | 1 | 4) {
            return Err(format!("Unavailable playlist — {}", shelf.name).into());
        }
        if shelf.name != "  " {
            crate::text_check(&shelf.name)?;
        }
        let id = ids[&shelf.id];
        let parent = if shelf.parent == ROOT { 0 } else { *ids.get(&shelf.parent).ok_or("Missing folder")? };
        let mut rows = vec![];
        if shelf.kind != 1 {
            let before = ledger.lists.get(&shelf.id).filter(|old| pairs.get(&shelf.id) == Some(&old.id));
            let there = pairs.get(&shelf.id).and_then(|id| now.get(id));
            let added = before.zip(there).filter(|(before, there)| before.entries == shelf.ids && before.rows != there.songs);
            let added = added.map(|(_, there)| there.songs.iter().copied().filter(|id| !dropped(id)).collect::<Vec<_>>());
            if let Some(tracks) = added {
                extra.extend(tracks.iter().copied());
                lists.insert(id, (List { id, parent, name: shelf.name.clone(), folder: false, shelf: Some(shelf.id.clone()), rows: vec![] }, tracks));
                chosen.push(id);
                out.held += 1;
                continue;
            }
            for content in &shelf.ids {
                let content = content.parse::<u64>().map_err(|_| "Invalid song ID")?;
                rows.extend(by_content.get(&content).copied());
            }
        }
        lists.insert(id, (List { id, parent, name: shelf.name.clone(), folder: shelf.kind == 1, shelf: Some(shelf.id.clone()), rows }, vec![]));
        chosen.push(id);
    }

    for track in &held.library.songs {
        let stays = !owned.contains(&track.id) || extra.contains(&track.id) || history.contains(&track.id);
        if at.contains_key(&track.id) {
            continue;
        }
        if stays {
            let content = track.content;
            let key = by_device.get(&track.id).map(|content| content.to_string());
            at.insert(track.id, out.rows.len());
            out.rows.push(Row { id: Some(track.id), content, act: Act::Keep, entry: key.and_then(|key| ledger.tracks.get(&key).cloned()) });
        } else {
            out.gone.push(track.id);
        }
    }
    for (list, tracks) in lists.values_mut() {
        for id in tracks {
            list.rows.push(*at.get(id).ok_or("A playlist on the USB names a missing song")?);
        }
    }

    out.lists = arranged(held, lists, &chosen);
    let was = held.library.lists.iter().map(|list| (list.id, (list.parent, list.name.as_str(), list.folder, list.songs.clone()))).collect::<BTreeMap<_, _>>();
    let order = |lists: &mut dyn Iterator<Item = (u32, u32)>, keep: &dyn Fn(u32) -> bool| {
        let mut out = BTreeMap::<u32, Vec<u32>>::new();
        for (parent, id) in lists.filter(|(_, id)| keep(*id)) {
            out.entry(parent).or_default().push(id);
        }
        out
    };
    let next = out.lists.iter().map(|list| list.id).collect::<BTreeSet<_>>();
    let both = |id: u32| next.contains(&id) && was.contains_key(&id);
    let old_order = order(&mut held.library.lists.iter().map(|list| (list.parent, list.id)), &both);
    let new_order = order(&mut out.lists.iter().map(|list| (list.parent, list.id)), &both);
    let moved = |list: &List| {
        let place = |order: &BTreeMap<u32, Vec<u32>>| order.get(&list.parent).and_then(|ids| ids.iter().position(|id| *id == list.id));
        place(&old_order) != place(&new_order)
    };
    for list in &out.lists {
        let Some((parent, name, _, tracks)) = was.get(&list.id) else {
            out.lists_added += 1;
            continue;
        };
        let now = list.rows.iter().map(|row| out.rows[*row].id).collect::<Vec<_>>();
        let then = tracks.iter().map(|id| Some(*id)).collect::<Vec<_>>();
        if (*parent, *name) != (list.parent, list.name.as_str()) || now != then || moved(list) {
            out.lists_changed += 1;
        }
    }
    out.lists_removed = was.keys().filter(|id| !next.contains(id)).count();
    out.pairs = pairs;
    out.split = !held.blank() && held.apart;
    Ok(out)
}

fn arranged(held: &Held, mut lists: BTreeMap<u32, (List, Vec<u32>)>, chosen: &[u32]) -> Vec<List> {
    let mut order = vec![];
    let picked = chosen.iter().copied().collect::<BTreeSet<_>>();
    let parents = lists.values().map(|(list, _)| list.parent).collect::<BTreeSet<_>>();
    let parent = lists.values().map(|(list, _)| (list.id, list.parent)).collect::<BTreeMap<_, _>>();
    for folder in parents {
        let mut wanted = chosen.iter().copied().filter(|id| parent[id] == folder).collect::<Vec<_>>().into_iter();
        let mut line = vec![];
        let mut last = 0;
        for list in held.library.lists.iter().filter(|list| list.parent == folder && parent.get(&list.id).is_some_and(|now| *now == folder)) {
            if picked.contains(&list.id) {
                line.extend(wanted.next());
                last = line.len();
            } else {
                line.push(list.id);
            }
        }
        let rest = wanted.collect::<Vec<_>>();
        let place = if last == 0 { line.len() } else { last };
        line.splice(place..place, rest);
        order.extend(line);
    }
    order.into_iter().filter_map(|id| lists.remove(&id)).map(|(list, _)| list).collect()
}

pub fn marks_of(stick: &Stick, audio: &str, dat: &str) -> Result<(Option<Mark>, BTreeMap<String, Mark>)> {
    Ok((stick.mark(audio)?, look::marks(stick, dat)?))
}
