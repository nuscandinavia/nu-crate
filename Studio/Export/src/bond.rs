use crate::{
    look::{self, fold, Held},
    mirror::{From, Item},
    plan::{Act, Plan},
    owned::Owned,
    pool::Song,
    stick::Stick,
    Result,
};
use ::stick::{hand, files::{self, Fnv}, receipt::{Page, Receipt, State}};
use rustix::fs::{self as at, FlockOperation};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

const ENGINE: &str = "Engine Library/Database2/m.db";
const WAIT: Duration = Duration::from_secs(45);

static LOCKS: Mutex<BTreeMap<PathBuf, Weak<File>>> = Mutex::new(BTreeMap::new());

pub fn lock(path: &Path, wait: &mut dyn FnMut() -> Result<()>) -> Result<Arc<File>> {
    let missing = "The history importer was not found, so this USB stays as it is";
    let folder = path.parent().filter(|_| path.is_absolute()).and_then(|folder| folder.canonicalize().ok()).filter(|folder| folder.is_dir()).ok_or(missing)?;
    let path = &folder.join(path.file_name().ok_or(missing)?);
    let mut locks = LOCKS.lock().map_err(|_| missing)?;
    if let Some(file) = locks.get(path).and_then(Weak::upgrade) {
        return Ok(file);
    }
    let file = hand::append(path, true)?;
    let start = Instant::now();
    while at::flock(&file, FlockOperation::NonBlockingLockExclusive).is_err() {
        if start.elapsed() > WAIT {
            return Err("The history importer is reading this USB. Try again in a minute".into());
        }
        wait()?;
        std::thread::sleep(Duration::from_millis(250));
    }
    let file = Arc::new(file);
    locks.insert(path.to_owned(), Arc::downgrade(&file));
    Ok(file)
}

fn stars(value: i64) -> Option<u8> {
    match value {
        0..=5 => Some(value as u8),
        20 | 40 | 60 | 80 | 100 => Some(value as u8 / 20),
        _ => None,
    }
}

pub fn decks(stick: &Stick, held: &Held, work: &Path) -> Result<BTreeMap<u32, u8>> {
    let mut out = BTreeMap::new();
    let Some(receipt) = held.manifest.as_ref().filter(|receipt| receipt.state.is_some()) else { return Ok(out) };
    let Some(data) = stick.read(ENGINE, 256 * 1024 * 1024)? else { return Ok(out) };
    let path = work.join("deck.db");
    hand::write(&path, &data)?;
    let read = || -> std::result::Result<Vec<(u32, String, Option<i64>)>, rusqlite::Error> {
        let db = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA query_only=ON;")?;
        let mut query = db.prepare(
            "SELECT pdbImportKey,path,rating FROM Track WHERE isAvailable AND pdbImportKey>0 AND lastEditTime>=CAST(strftime('%s',replace(?1,' +','+')) AS integer)",
        )?;
        let rows = query.query_map([&receipt.when], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect();
        rows
    };
    let Ok(rows) = read() else { return Ok(out) };
    let base = ratings(receipt);
    for (id, path, rating) in rows {
        let Some(track) = held.track(id).filter(|track| path.strip_prefix("..") == Some(&track.path)) else { continue };
        let Some(rating) = rating.and_then(stars) else { continue };
        if base.get(&id).is_some_and(|(was, _)| *was == track.rating && *was != rating) {
            out.insert(id, rating);
        }
    }
    Ok(out)
}

pub fn ratings(receipt: &Receipt) -> BTreeMap<u32, (u8, u8)> {
    let views = receipt.state.iter().flat_map(|state| [&state.old, &state.new]).flatten();
    views.flat_map(|view| &view.songs).map(|song| (song.id, (song.rating as u8, song.color as u8))).collect()
}

pub fn hashed(file: &mut dyn Read) -> Result<u64> {
    let mut buffer = vec![0_u8; 1024 * 1024];
    let mut sum = Fnv::default();
    loop {
        crate::progress::check()?;
        let n = file.read(&mut buffer)?;
        if n == 0 {
            return Ok(sum.value());
        }
        sum.add(&buffer[..n]);
    }
}

pub fn receipt(stick: &Stick, owned: &Owned, before: &Held, after: &Held, plan: &Plan, songs: &[Song], ids: &[u32], items: &[Item], db: u64) -> Result<Option<Vec<u8>>> {
    let Some(old) = &before.manifest else { return Ok(None) };
    let was = old.songs.iter().map(|song| (song.id, song)).collect::<BTreeMap<_, _>>();
    let made = items.iter().map(|item| (fold(&item.path), item)).collect::<BTreeMap<_, _>>();
    let mut entries = vec![];
    let mut settled = BTreeMap::new();
    for (row, id) in plan.rows.iter().zip(ids) {
        let now = after.track(*id).ok_or("The new library did not verify. A song is missing")?;
        let known = was.get(id).copied();
        let Act::Put(put) = &row.act else {
            entries.extend(known.cloned());
            continue;
        };
        let song = &songs[put.song];
        settled.insert(*id, (song.track.rating(), song.track.color()));
        let folder = now.analysis.rsplit_once('/').map_or("", |(folder, _)| folder);
        let source = fs::metadata(&song.track.path)?;
        let mut entry = known.cloned().unwrap_or_default();
        entry.id = *id;
        entry.content = song.id;
        entry.from = song.track.path.to_string_lossy().into_owned();
        entry.path.clone_from(&now.path);
        entry.folder = folder.to_owned();
        entry.size = source.len();
        entry.time = source.mtime() * 1_000_000_000 + source.mtime_nsec();
        entry.cover = after.cover(now).to_owned();
        if let Some(Item { from: From::File(file), .. }) = made.get(&fold(&now.path)) {
            entry.sum = hashed(&mut File::open(file)?)?;
            entry.stamp = None;
            entry.theirs = false;
            let turned = *file != song.track.path;
            entry.turned = if turned { song.ready(true)?.aim.text() } else { String::new() };
            entry.first = if turned { hashed(&mut File::open(&song.track.path)?)? } else { 0 };
        } else if entry.sum == 0 && owned.ours(&now.path)? {
            let mut file = stick.open_file(&now.path)?.ok_or("A song on the USB is missing")?;
            entry.sum = hashed(&mut file)?;
        }
        for ext in ["DAT", "EXT", "2EX"] {
            let path = look::sibling(&now.analysis, ext);
            let Some(data) = made.get(&fold(&path)).map(|item| item.from.read()).transpose()? else { continue };
            entry.sums.insert(ext.into(), Fnv::of(&data));
            if !entry.kinds.iter().any(|known| known == ext) {
                entry.kinds.push(ext.into());
            }
        }
        entry.foreign = Some(false);
        entries.push(entry);
    }
    let lists = old.lists.iter().filter(|list| list.id != 0).map(|list| (list.id, list)).collect::<BTreeMap<_, _>>();
    let mut pages = vec![];
    for list in &plan.lists {
        let mut page = match (lists.get(&list.id), &list.shelf) {
            (Some(known), _) => (*known).clone(),
            (None, Some(_)) => Page { id: list.id, folder: list.folder, ..Page::default() },
            (None, None) => continue,
        };
        page.name.clone_from(&list.name);
        if let Some(shelf) = &list.shelf {
            page.content = crate::lists::numeric(shelf)?.into();
            page.theirs = false;
            page.songs = (!list.folder).then(|| list.rows.iter().map(|row| format!("#{}", plan.rows[*row].content)).collect());
        }
        pages.push(page);
    }
    let mut state = State::of(after.old.as_ref(), after.one.as_ref());
    let then = ratings(old);
    for view in [&mut state.old, &mut state.new].into_iter().flatten() {
        for song in &mut view.songs {
            let Some((rating, color)) = then.get(&song.id).copied() else { continue };
            let library = settled.get(&song.id).copied();
            if library.is_none_or(|(wanted, _)| u32::from(wanted) != song.rating) {
                song.rating = rating.into();
            }
            if library.is_none_or(|(_, wanted)| u32::from(wanted) != song.color) {
                song.color = color.into();
            }
        }
    }
    let listed = plan.lists.iter().flat_map(|list| &list.rows).copied().collect::<BTreeSet<_>>();
    let alone = plan.rows.iter().enumerate().filter(|(at, row)| !listed.contains(at) && row.entry.is_some()).map(|(_, row)| row.content);
    let mut out = Receipt {
        generation: old.generation.clone(),
        library: if old.library == 0 { db } else { old.library },
        state: Some(state),
        version: old.version,
        when: files::now(),
        songs: entries,
        lists: pages,
        alone: alone.collect(),
    };
    Ok(Some(out.write()?))
}
