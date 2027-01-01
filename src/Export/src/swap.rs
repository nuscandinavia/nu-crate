use crate::{
    grip::{above, Grip},
    journal::{Journal, Move, Phase, Proof, BIG, JOURNAL, SCHEMA, STAGE},
    ledger::{Backup, Ledger},
    look::{self, fold, Held},
    mend,
    mirror::From,
    owned::Known,
    proof::{self, Seal},
    stage,
    stick::{Step, Stick, HOLD, WHOLE},
    trail::{Proofs, Trail},
    private_folder, Result,
};
use ::stick::hand::{self, Answer, Seen, Trade, Who};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
};

pub const LIBRARY: &str = "PIONEER/rekordbox/";
const FLOOR: [&str; 5] = ["Contents", "PIONEER", "PIONEER/USBANLZ", "PIONEER/Artwork", "PIONEER/rekordbox"];
const NAMED: usize = 3;
const CHANGED: &str = "The USB changed during the update. Nothing on it was replaced. Update again";

pub struct Load {
    pub path: String,
    pub from: From,
    pub size: u64,
}

pub struct Gone {
    pub path: String,
    pub known: Known,
}

#[derive(Default)]
pub struct Change {
    pub adds: Vec<Load>,
    pub swaps: Vec<Load>,
    pub wipe: Vec<String>,
    pub late: Vec<String>,
    pub gone: Vec<Gone>,
    pub seen: BTreeMap<String, Known>,
    pub stays: Vec<String>,
}

pub type Wrote = HashMap<String, Seal>;

#[derive(Default, Debug)]
pub struct Rest {
    pub stays: Vec<String>,
    pub aside: Option<String>,
}

impl Rest {
    pub fn note(&self) -> Option<String> {
        let stays = (!self.stays.is_empty()).then(|| format!("NU CRATE cannot prove that it wrote these files, so they stay on the USB: {}.", named(&self.stays)));
        let aside = self.aside.as_ref().map(|name| format!("Files that NU CRATE does not know were in its way. They are now in “{name}” on the USB."));
        joined([stays, aside])
    }
}

pub fn joined<const N: usize>(parts: [Option<String>; N]) -> Option<String> {
    let parts = parts.into_iter().flatten().collect::<Vec<_>>();
    (!parts.is_empty()).then(|| parts.join(" "))
}

pub fn named(paths: &[String]) -> String {
    let shown = paths.iter().take(NAMED).map(String::as_str).collect::<Vec<_>>().join(", ");
    match paths.len().saturating_sub(NAMED) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

pub struct Done {
    pub backup: PathBuf,
    pub rest: Rest,
}

pub enum Stop {
    Before(Box<dyn std::error::Error>, Option<String>),
    Open(Box<dyn std::error::Error>),
}

pub fn pending(stick: &Stick) -> Result<bool> {
    stick.holds(STAGE)
}

fn appeared(path: &str) -> String {
    format!("A file that is not from NU CRATE is now at {path}. Nothing on the USB was replaced. Update again")
}

pub fn used(held: &Held) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for library in held.old.iter().chain(held.one.iter().map(|one| &one.library)) {
        for song in &library.songs {
            out.insert(fold(&song.path));
            if !song.analysis.is_empty() {
                out.extend(["DAT", "EXT", "2EX"].map(|ext| fold(&look::sibling(&song.analysis, ext))));
            }
            let cover = library.covers.get(&song.cover).map_or(vec![], |path| crate::mirror::pictures(path));
            out.extend(cover.iter().map(|path| fold(path)));
        }
    }
    out
}

pub fn now(stick: &Stick) -> Result<Held> {
    let mirror = private_folder(&crate::scratch()?, "nu-crate-look-")?;
    Held::read(stick, mirror.path())
}

fn wipe(grip: &Grip, who: Who, list: &[(String, String)]) -> Result<()> {
    for (path, was) in list {
        if !grip.remove(who, path, &mut |seen, _| proof::same(seen, None, was, 0))? {
            return Err("The USB changed during the update. Update again".into());
        }
    }
    Ok(())
}

pub fn swap(grip: &Grip, journal: &Journal) -> Result<()> {
    let stick = grip.stick;
    let changed = "The USB changed during the update. Update again";
    wipe(grip, Who::Wipe, &journal.wipe)?;
    let mut folders = BTreeSet::new();
    for part in journal.moves.iter().filter(|part| !part.skip) {
        if !stick.same(&part.from, part.now, &part.new)? {
            return Err(changed.into());
        }
        if folders.insert(above(&part.to)) {
            grip.folder(above(&part.to))?;
        }
        if let Some(aside) = part.aside.as_ref().filter(|_| stick.holds(&part.to).unwrap_or(false)) {
            let old = part.old.as_deref().unwrap_or_default();
            let ours = &mut |seen: &mut Seen, _| proof::same(seen, part.was, old, stick.start);
            if !part.to.starts_with("Contents/") {
                match grip.trade(Who::Renew, &part.from, &part.to, ours)? {
                    Trade::Kept => return Err(changed.into()),
                    Trade::Held if !grip.place(Who::Park, &part.from, aside)? => grip.put("Old", &part.from, &part.to)?,
                    _ => {}
                }
                continue;
            }
            if !stick.holds(aside)? && grip.park(Who::Park, &part.to, aside, ours)? != Answer::Done {
                return Err(changed.into());
            }
        }
        if !grip.place(Who::Place, &part.from, &part.to)? {
            return Err(appeared(&part.to).into());
        }
    }
    wipe(grip, Who::Late, &journal.late)?;
    flush(stick, journal)
}

pub fn flush(stick: &Stick, journal: &Journal) -> Result<()> {
    let mut folders = BTreeSet::new();
    for part in &journal.moves {
        if folders.insert(above(&part.to)) || part.to.starts_with(LIBRARY) {
            stick.flush(&part.to)?;
        }
    }
    stick.settle(JOURNAL)
}

pub fn landed(stick: &Stick, journal: &Journal) -> Result<bool> {
    for part in &journal.moves {
        let read = part.old.is_some() || part.to.starts_with(LIBRARY);
        if !stick.same(&part.to, part.now.filter(|_| !read), &part.new)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn finish(grip: &Grip, journal: &mut Journal, keep: &BTreeSet<String>) -> Result<Rest> {
    let stick = grip.stick;
    journal.turn(grip, Phase::Clean)?;
    let mut rest = Rest::default();
    for (at, path) in journal.gone.iter().enumerate().filter(|(_, path)| !keep.contains(&fold(path))) {
        if !stick.holds(path)? {
            grip.emptied(path);
            continue;
        }
        let seal = journal.seal(at).unwrap_or_default();
        if !grip.remove(Who::Gone, path, &mut |seen, last| seal.proves(seen, last, stick))? {
            rest.stays.push(path.clone());
        }
    }
    grip.prune(&FLOOR)?;
    for part in &journal.moves {
        let Some(aside) = part.aside.as_ref() else { continue };
        let old = part.old.as_deref().unwrap_or_default();
        if !grip.discard(Who::Parked, aside, &mut |seen, last| proof::same(seen, part.was.filter(|_| !last || stick.quick), old, stick.start))? {
            grip.put("Old", aside, &part.to)?;
        }
    }
    sweep(stick, journal)?;
    let left = grip.left()?.into_iter().filter(|path| !rest.stays.contains(path)).collect::<Vec<_>>();
    rest.stays.extend(left);
    rest.aside = stage::clear(grip, &journal.tag, &Proofs::of(grip.folder, journal))?;
    Ok(rest)
}

pub fn sweep(stick: &Stick, journal: &Journal) -> Result<()> {
    if !stick.pairs {
        return Ok(());
    }
    let paths = journal.moves.iter().map(|part| part.to.as_str()).collect::<BTreeSet<_>>();
    let folders = paths.iter().flat_map(|path| path.match_indices('/').map(|(at, _)| &path[..at])).collect::<BTreeSet<_>>();
    for path in paths.iter().chain(&folders) {
        if let Some(at) = stick.at(path)? {
            hand::clear_pair(&at)?;
        }
    }
    Ok(())
}

fn undo(grip: &Grip, journal: &Journal) -> Result<Rest> {
    grip.recall()?;
    let aside = stage::clear(grip, &journal.tag, &Proofs::of(grip.folder, journal))?;
    Ledger::withdraw(grip.folder, Some(&journal.update))?;
    Ok(Rest { stays: grip.left()?, aside })
}

pub fn need(change: &Change, cluster: u64) -> u64 {
    let round = |size: u64| (size.max(1).div_ceil(cluster) + 1).saturating_mul(cluster);
    change.adds.iter().chain(&change.swaps).map(|load| round(load.size)).sum::<u64>() + 32 * cluster
}

pub struct Job<'a> {
    pub folder: &'a Path,
    pub token: &'a str,
    pub update: &'a str,
    pub ledger: &'a mut dyn FnMut(&Wrote) -> Result<()>,
    pub check: &'a mut dyn FnMut() -> Result<()>,
    pub judge: &'a mut dyn FnMut(&Held) -> Result<()>,
    pub step: &'a mut dyn FnMut(&str, u64) -> Result<()>,
}

fn free(stick: &Stick, change: &Change) -> Result<()> {
    for load in &change.adds {
        if stick.holds(&load.path)? {
            return Err(appeared(&load.path).into());
        }
    }
    Ok(())
}

fn prepare(stick: &Stick, change: &Change, job: &Job) -> Result<(PathBuf, Journal)> {
    stick.recheck()?;
    let (room, cluster) = stick.room()?;
    let need = need(change, cluster).saturating_add(HOLD);
    if room < need {
        return Err(format!("Not enough room on the USB. {:.1} GB more is needed", (need - room) as f64 / WHOLE as f64).into());
    }
    if pending(stick)? {
        return Err("An earlier update is unfinished".into());
    }
    free(stick, change)?;
    let backup = Backup::start(job.folder)?;
    let mut journal = Journal {
        schema: SCHEMA,
        update: job.update.into(),
        tag: job.update.chars().take(12).collect(),
        backup: backup.name(),
        start: stick.start,
        adds: change.adds.iter().map(|load| load.path.clone()).collect(),
        folders: stick.missing(change.adds.iter().chain(&change.swaps).map(|load| above(&load.path)))?,
        ..Journal::default()
    };
    for name in [look::LEGACY, look::EXTRA, look::ONE, look::WAL, look::SHM, look::MANIFEST].into_iter().chain(look::SYNC).chain(look::CORE).chain(look::SETTINGS) {
        if let Some(data) = stick.read(name, BIG)? {
            backup.add(name, &data)?;
        }
    }
    let keep = |path: &str| -> Result<Option<Vec<u8>>> {
        crate::progress::check()?;
        let data = stick.read(path, BIG)?;
        if let Some(data) = &data {
            backup.add(path, data)?;
        }
        Ok(data)
    };
    for load in change.swaps.iter().filter(|load| !load.path.starts_with("Contents/")) {
        keep(&load.path)?;
    }
    for Gone { path, known } in &change.gone {
        let mut seal = Seal { mark: Some(known.stamp.mark()), sum: known.sum };
        if seal.sum == 0 && path.starts_with("Contents/") {
            seal.sum = stick.hash(path)?.map_or(0, |hash| proof::sum(&hash));
        }
        if !path.starts_with("Contents/") {
            let there = keep(path)?.map_or(0, |data| proof::sum(blake3::hash(&data).to_hex().as_str()));
            seal = Seal { mark: seal.mark.filter(|_| [0, there].contains(&seal.sum)), sum: if seal.sum == 0 { there } else { seal.sum } };
        }
        journal.gone.push(path.clone());
        journal.proofs.push(Proof::Seal(seal));
    }
    for (list, out) in [(&change.wipe, &mut journal.wipe), (&change.late, &mut journal.late)] {
        for path in list {
            if let Some(hash) = stick.hash(path)? {
                out.push((path.clone(), hash));
            }
        }
    }
    Ok((backup.finish()?, journal))
}

fn copy(grip: &Grip, change: &Change, journal: &mut Journal, job: &mut Job, trail: &mut Trail) -> Result<()> {
    let stick = grip.stick;
    stick.folder(STAGE)?;
    journal.save(grip)?;
    let loads = change.adds.iter().chain(&change.swaps).collect::<Vec<_>>();
    let parts = (0..loads.len()).map(|at| stage::slot(&journal.tag, at)).collect::<Vec<_>>();
    let paths = parts.iter().map(String::as_str).collect::<Vec<_>>();
    let mut trailed = |at: usize, step: Step| match step {
        Step::Next => trail.begun(paths[at], &loads[at].from),
        Step::Taken => trail.taken(paths[at]),
        Step::Done(seal) => trail.done(paths[at], seal),
    };
    let found = stick.carry(&paths, job.update, &|at| loads[at].from.open(), &mut |at, bytes| (job.step)(&loads[at].path, bytes), &mut trailed)?;
    let mut wrote = Wrote::new();
    for (at, ((load, from), (new, stamp))) in loads.iter().zip(&parts).zip(found).enumerate() {
        if stamp.size != load.size {
            return Err("A song changed while it was copied".into());
        }
        let was = if at < change.adds.len() { None } else { stick.stamp(&load.path)? };
        let old = was.map(|_| stick.hash(&load.path)).transpose()?.flatten();
        let seen = change.seen.get(&fold(&load.path)).filter(|_| was.is_some());
        if seen.is_some_and(|seen| Some(seen.stamp) != was || seen.sum != 0 && old.as_deref().map(proof::sum) != Some(seen.sum)) {
            return Err(CHANGED.into());
        }
        let aside = old.is_some().then(|| stage::parked(&journal.tag, at));
        wrote.insert(load.path.clone(), Seal { mark: Some(stamp.mark()), sum: proof::sum(&new) });
        journal.moves.push(Move { from: from.clone(), to: load.path.clone(), old, new, size: stamp.size, aside, was, now: Some(stamp), skip: false });
    }
    let ends = parts.iter().map(|path| (above(path), path)).collect::<BTreeMap<_, _>>();
    for path in ends.values() {
        stick.flush(path)?;
    }
    stick.settle(JOURNAL)?;
    crate::progress::check()?;
    (job.check)()?;
    stick.recheck()?;
    if look::token(stick)? != job.token {
        return Err(CHANGED.into());
    }
    free(stick, change)?;
    (job.ledger)(&wrote)
}

pub fn publish(stick: &Stick, change: &Change, mut job: Job) -> std::result::Result<Done, Stop> {
    let (backup, mut journal) = prepare(stick, change, &job).map_err(|error| Stop::Before(error, None))?;
    let mut trail = Trail::start(job.folder, job.update).map_err(|error| Stop::Before(error, None))?;
    let out = trail.out().map_err(|error| Stop::Before(error, None))?;
    let grip = Grip::new(stick, job.folder, job.update, &journal.tag, Some(out));
    if let Err(error) = copy(&grip, change, &mut journal, &mut job, &mut trail) {
        return Err(match undo(&grip, &journal) {
            Ok(rest) => Stop::Before(error, rest.note()),
            Err(_) => {
                let _ = trail.rescue();
                Stop::Open(error)
            }
        });
    }
    journal.phase = Phase::Swap;
    if let Err(error) = journal.save(&grip) {
        return Err(match undo(&grip, &journal) {
            Ok(rest) => Stop::Before(error, rest.note()),
            Err(_) => Stop::Open(error),
        });
    }
    match turn(&grip, &journal, &mut job) {
        Ok(held) => {
            let ended = finish(&grip, &mut journal, &used(&held)).and_then(|rest| Ledger::commit(job.folder, job.update).map(|()| rest));
            ended.map(|rest| Done { backup, rest }).map_err(Stop::Open)
        }
        Err(error) => match stick.recheck().and_then(|()| mend::back(&grip, &mut journal)) {
            Ok(mended) => Err(Stop::Before(error, mended.note())),
            Err(_) => Err(Stop::Open(error)),
        },
    }
}

fn turn(grip: &Grip, journal: &Journal, job: &mut Job) -> Result<Held> {
    swap(grip, journal)?;
    if !landed(grip.stick, journal)? {
        return Err("The USB gave back something else than was written".into());
    }
    let held = now(grip.stick)?;
    (job.judge)(&held)?;
    Ok(held)
}
