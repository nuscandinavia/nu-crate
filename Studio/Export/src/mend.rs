use crate::{
    grip::{self, above, Grip},
    journal::{self, Journal, Move, Note, Phase},
    ledger::{Backup, Ledger},
    look::Held,
    proof::{self, Files},
    stage,
    stick::{Stamp, Stick},
    swap::{self, joined, named, Rest},
    trail::{self, Proofs},
    Result,
};
use ::stick::hand::{self, Trade, Who};
use std::{collections::BTreeSet, path::Path};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    Finished,
    #[default]
    Undone,
    Left,
}

#[derive(Default, Debug)]
pub struct Mended {
    pub state: State,
    pub damaged: Vec<String>,
    pub torn: Option<String>,
    pub rest: Rest,
}

impl Mended {
    pub fn word(&self) -> &'static str {
        match self.state {
            State::Finished => "finished",
            State::Undone => "undone",
            State::Left => "left",
        }
    }

    pub fn note(&self) -> Option<String> {
        let torn = self.torn.as_ref().map(|name| format!("The work folder of an interrupted update could not be read for certain, so nothing in it was deleted. It is now “{name}” on the USB."));
        let end = if self.state == State::Left { "Nothing was deleted. Update again to repair them" } else { "The old library is back" };
        let damaged = (!self.damaged.is_empty()).then(|| format!("These files of the interrupted update are damaged or could not be checked: {}. {end}.", named(&self.damaged)));
        let stays = self.rest.stays.iter().filter(|path| !self.damaged.contains(path)).cloned().collect();
        joined([torn, damaged, Rest { stays, aside: self.rest.aside.clone() }.note()])
    }
}

type Say<'a> = &'a mut dyn FnMut(u64, u64) -> Result<()>;

#[derive(Default)]
struct File {
    there: bool,
    stamp: Option<Stamp>,
    hash: Option<String>,
}

impl File {
    fn is(&self, hash: &str) -> bool {
        self.hash.as_deref() == Some(hash)
    }
}

struct Eyes<'a, 'b> {
    stick: &'a Stick,
    say: Say<'b>,
    done: u64,
    total: u64,
}

impl Eyes<'_, '_> {
    fn see(&mut self, path: &str, known: &[(Option<Stamp>, Option<&String>)]) -> Result<File> {
        if !self.stick.holds(path)? {
            return Ok(File::default());
        }
        let stamp = self.stick.stamp(path)?;
        let early = stamp.is_some_and(|stamp| !stamp.late(self.stick.start));
        let mut same = known.iter().filter(|(was, _)| early && *was == stamp);
        let hash = match (same.next(), same.next()) {
            (Some((_, hash)), None) => hash.cloned(),
            _ if stamp.is_some() => self.stick.digest(path, &mut |bytes| {
                self.done += bytes as u64;
                (self.say)(self.done, self.total.max(self.done))
            })?,
            _ => None,
        };
        Ok(File { there: true, stamp, hash })
    }
}

struct Seen {
    to: File,
    from: File,
    aside: File,
    held: bool,
}

impl Seen {
    fn ready(&self, part: &Move) -> bool {
        self.from.is(&part.new) && (!self.to.there || self.held || part.old.as_ref().is_some_and(|old| self.to.is(old)))
    }

    fn settle(&self, part: &mut Move) {
        part.now = if self.landed(part) { self.to.stamp } else { self.from.stamp };
        part.was = self.to.stamp.filter(|_| part.old.as_ref().is_some_and(|old| self.to.is(old)));
    }

    fn landed(&self, part: &Move) -> bool {
        self.to.is(&part.new) && (part.size == 0 || self.to.stamp.is_some_and(|stamp| stamp.size == part.size))
    }

    fn spoiled(&self, part: &Move, back: bool) -> bool {
        let old = part.old.as_ref().is_some_and(|old| self.to.is(old));
        !self.landed(part) && !self.from.is(&part.new) && !(back && (old || !self.to.there))
    }
}

#[derive(Default)]
struct Side {
    faults: Vec<String>,
    broken: bool,
}

impl Side {
    fn fault(&mut self, path: &str) {
        self.faults.push(path.to_owned());
        self.broken |= path.starts_with(swap::LIBRARY);
    }

    fn whole(&self) -> bool {
        self.faults.is_empty()
    }
}

fn holder(stick: &Stick, journal: &Journal, part: &Move) -> Result<bool> {
    let seen = stick.at(&part.to)?.map(|at| at.open()).transpose()?.flatten();
    Ok(seen.map(|mut seen| journal.held(part, &mut seen)).transpose()?.unwrap_or(false))
}

fn survey(stick: &Stick, journal: &Journal, say: Say) -> Result<(Vec<Seen>, Side)> {
    let total = journal.moves.iter().map(|part| part.size).sum();
    let mut eyes = Eyes { stick, say, done: 0, total };
    let mut ahead = Side::default();
    let mut seen = Vec::with_capacity(journal.moves.len());
    for part in &journal.moves {
        let known = [(part.now, Some(&part.new)), (part.was, part.old.as_ref())];
        let to = eyes.see(&part.to, &known)?;
        let found = Seen {
            held: to.there && !to.is(&part.new) && holder(stick, journal, part)?,
            to,
            from: eyes.see(&part.from, &known)?,
            aside: part.aside.as_ref().map(|aside| eyes.see(aside, &known)).transpose()?.unwrap_or_default(),
        };
        if !found.landed(part) && !found.ready(part) {
            ahead.fault(&part.to);
        }
        seen.push(found);
    }
    for path in journal.loose() {
        if !stick.holds(path)? {
            ahead.fault(path);
        }
    }
    for (path, old) in journal.wipe.iter().chain(&journal.late) {
        if stick.hash(path)?.is_some_and(|there| there != *old) {
            ahead.fault(path);
        }
    }
    Ok((seen, ahead))
}

fn saved(folder: &Path, journal: &Journal, path: &str, hash: &str) -> Result<Option<Vec<u8>>> {
    Ok(Backup::read(folder, &journal.backup, path)?.filter(|data| blake3::hash(data).to_hex().as_str() == hash))
}

fn behind(stick: &Stick, journal: &Journal, seen: &[Seen], folder: &Path) -> Result<Side> {
    let mut out = Side::default();
    for (part, found) in journal.moves.iter().zip(seen) {
        let Some(old) = &part.old else { continue };
        if !found.to.is(old) && !found.aside.is(old) && saved(folder, journal, &part.to, old)?.is_none() {
            out.fault(&part.to);
        }
    }
    for (path, old) in journal.wipe.iter().chain(&journal.late) {
        if stick.hash(path)?.as_ref() != Some(old) && saved(folder, journal, path, old)?.is_none() {
            out.fault(path);
        }
    }
    for (at, path) in journal.gone.iter().enumerate() {
        let there = match journal.seal(at) {
            Some(seal) => stick.sealed(path, seal, journal.start)?,
            None => stick.holds(path)?,
        };
        if !there {
            out.fault(path);
        }
    }
    Ok(out)
}

fn unhold(grip: &Grip, journal: &Journal, seen: &[Seen]) -> Result<()> {
    for (part, _) in journal.moves.iter().zip(seen).filter(|(_, found)| found.held) {
        grip.remove(Who::Holder, &part.to, &mut |seen, _| journal.held(part, seen))?;
    }
    Ok(())
}

fn kept(stick: &Stick, journal: &Journal, stays: &mut Vec<String>) -> Result<()> {
    for (path, old) in journal.wipe.iter().chain(&journal.late) {
        if stick.holds(path)? && !stick.hash(path).is_ok_and(|now| now.as_ref() == Some(old)) && !stays.contains(path) {
            stays.push(path.clone());
        }
    }
    for folder in journal.folders.iter().rev() {
        let inside = format!("{folder}/");
        if stick.holds(folder)? && !stays.iter().any(|path| path == folder || path.starts_with(&inside)) {
            stays.push(folder.clone());
        }
    }
    Ok(())
}

struct Older<'a> {
    grip: &'a Grip<'a>,
    journal: &'a Journal,
    keep: bool,
}

impl Older<'_> {
    fn saved(&self, path: &str, hash: &str) -> Result<Option<Vec<u8>>> {
        saved(self.grip.folder, self.journal, path, hash)
    }

    fn spare(&self, at: usize, path: &str, hash: &str) -> Result<Option<String>> {
        let Some(data) = self.saved(path, hash)? else { return Ok(None) };
        let spare = stage::spare(&self.journal.tag, at);
        self.grip.stick.folder(above(&spare))?;
        let key = grip::key(&self.journal.update, &spare);
        let ours = self.grip.discard(Who::Spare, &spare, &mut |seen, _| {
            if seen.untouched(&key) {
                return Ok(true);
            }
            let there = seen.text(data.len() as u64)?.unwrap_or_default();
            Ok(there == data || seen.signed(&key) && !there.is_empty() && data.starts_with(&there))
        })?;
        if !ours {
            self.grip.put("Found", &spare, path)?;
        }
        self.grip.stick.write(&spare, &data, &self.journal.update)?;
        Ok(Some(spare))
    }

    fn part(&self, at: usize, part: &Move, found: &Seen, old: &str) -> Result<()> {
        if found.to.is(old) {
            return Ok(());
        }
        let parked = part.aside.clone().filter(|_| found.aside.is(old));
        let Some(from) = parked.map_or_else(|| self.spare(at, &part.to, old), |aside| Ok(Some(aside)))? else { return Ok(()) };
        if found.to.there && !found.to.is(&part.new) {
            self.grip.put("Changed", &part.to, &part.to)?;
        } else if found.to.there && self.keep {
            self.grip.put("New", &part.to, &part.to)?;
        } else if found.to.there && !part.to.starts_with("Contents/") {
            match self.grip.trade(Who::Renew, &from, &part.to, &mut |seen, last| self.fresh(part, found.to.stamp, seen, last))? {
                Trade::Kept => self.grip.put("Changed", &part.to, &part.to)?,
                Trade::Over => return Ok(()),
                Trade::Held => {
                    if !self.grip.discard(Who::New, &from, &mut |seen, last| self.fresh(part, None, seen, last))? {
                        self.grip.put("Changed", &from, &part.to)?;
                    }
                    return Ok(());
                }
            }
        } else if found.to.there && !self.grip.remove(Who::New, &part.to, &mut |seen, last| self.fresh(part, found.to.stamp, seen, last))? {
            self.grip.put("Changed", &part.to, &part.to)?;
        }
        self.grip.land(Who::Return, &from, &part.to)
    }

    fn fresh(&self, part: &Move, was: Option<Stamp>, seen: &mut hand::Seen, last: bool) -> Result<bool> {
        let stick = self.grip.stick;
        proof::same(seen, was.filter(|_| !last || stick.quick), &part.new, stick.start)
    }

    fn loose(&self, at: usize, path: &str, old: &str) -> Result<()> {
        let there = self.grip.stick.hash(path)?;
        if there.as_deref() == Some(old) {
            return Ok(());
        }
        let Some(spare) = self.spare(at, path, old)? else { return Ok(()) };
        if there.is_some() {
            self.grip.put("Changed", path, path)?;
        }
        self.grip.land(Who::Return, &spare, path)
    }

    fn restore(&self, seen: &[Seen]) -> Result<()> {
        for (at, (part, found)) in self.journal.moves.iter().zip(seen).enumerate().rev() {
            if let Some(old) = &part.old {
                self.part(at, part, found, old)?;
            }
        }
        for (at, (path, old)) in (self.journal.moves.len()..).zip(self.journal.wipe.iter().chain(&self.journal.late)) {
            self.loose(at, path, old)?;
        }
        swap::flush(self.grip.stick, self.journal)
    }

    fn remove(&self, seen: &[Seen]) -> Result<Vec<String>> {
        let (grip, stick) = (self.grip, self.grip.stick);
        let mut stays = vec![];
        for (part, found) in self.journal.moves.iter().zip(seen) {
            if part.old.is_some() || !found.to.there || found.held {
                continue;
            }
            let ours = found.landed(part) && grip.remove(Who::New, &part.to, &mut |seen, last| self.fresh(part, found.to.stamp, seen, last))?;
            if !ours {
                stays.push(part.to.clone());
            }
        }
        for path in self.journal.loose() {
            if stick.holds(path)? {
                stays.push(path.clone());
            }
        }
        swap::sweep(stick, self.journal)?;
        for folder in self.journal.folders.iter().rev() {
            grip.shut(folder, None)?;
        }
        Ok(stays)
    }
}

fn both(grip: &Grip, journal: &mut Journal, seen: &[Seen], sides: [Side; 2]) -> Result<Mended> {
    let stick = grip.stick;
    let [ahead, behind] = sides;
    let forward = journal.phase != Phase::Back && !ahead.broken && (behind.broken || ahead.faults.len() < behind.faults.len());
    if forward {
        for (part, found) in journal.moves.iter_mut().zip(seen) {
            found.settle(part);
            part.skip = !found.ready(part);
        }
        let unsure = ahead.faults.iter().collect::<BTreeSet<_>>();
        journal.wipe.retain(|(path, _)| !unsure.contains(path));
        journal.late.retain(|(path, _)| !unsure.contains(path));
        swap::swap(grip, journal)?;
    } else {
        Older { grip, journal, keep: true }.restore(seen)?;
    }
    for part in &journal.moves {
        for (group, path) in [("New", Some(&part.from)), ("Old", part.aside.as_ref())] {
            if let Some(path) = path.filter(|path| stick.holds(path).unwrap_or(false)) {
                grip.put(group, path, &part.to)?;
            }
        }
    }
    swap::sweep(stick, journal)?;
    let stays = grip.left()?;
    let aside = stage::clear(grip, &journal.tag, &Proofs::of(grip.folder, journal))?;
    if forward { Ledger::commit(grip.folder, &journal.update)? } else { Ledger::withdraw(grip.folder, Some(&journal.update))? }
    let mut damaged = ahead.faults;
    damaged.extend(behind.faults);
    Ok(Mended { state: State::Left, damaged, rest: Rest { aside, stays }, ..Mended::default() })
}

fn blocked(stick: &Stick, journal: &Journal) -> Result<Vec<String>> {
    let ups = journal.moves.iter().flat_map(|part| part.to.match_indices('/').map(|(at, _)| &part.to[..at])).collect::<BTreeSet<_>>();
    let mut out = vec![];
    for up in ups {
        if stick.holds(up)? && !stick.solid(up)? {
            out.push(up.to_owned());
        }
    }
    Ok(out)
}

fn undone(grip: &Grip, journal: &mut Journal, seen: &[Seen], ahead: Side) -> Result<Mended> {
    let behind = behind(grip.stick, journal, seen, grip.folder)?;
    let back = journal.phase == Phase::Back;
    let damaged = journal.moves.iter().zip(seen).filter(|(part, found)| found.spoiled(part, back)).map(|(part, _)| part.to.clone()).collect();
    unhold(grip, journal, seen)?;
    if !behind.whole() {
        return both(grip, journal, seen, [ahead, behind]);
    }
    journal.turn(grip, Phase::Back)?;
    let older = Older { grip, journal, keep: false };
    older.restore(seen)?;
    let mut stays = older.remove(seen)?;
    for path in grip.left()?.into_iter().chain(blocked(grip.stick, journal)?) {
        if !stays.contains(&path) {
            stays.push(path);
        }
    }
    kept(grip.stick, journal, &mut stays)?;
    let aside = stage::clear(grip, &journal.tag, &Proofs::of(grip.folder, journal))?;
    Ledger::withdraw(grip.folder, Some(&journal.update))?;
    Ok(Mended { damaged, rest: Rest { stays, aside }, ..Mended::default() })
}

pub fn back(grip: &Grip, journal: &mut Journal) -> Result<Mended> {
    grip.recall()?;
    unpark(grip, journal)?;
    journal.turn(grip, Phase::Back)?;
    let (seen, ahead) = survey(grip.stick, journal, &mut |_, _| Ok(()))?;
    undone(grip, journal, &seen, ahead)
}

fn unsure(stick: &Stick, journal: &Journal, folder: &Path, held: &Held) -> Result<Vec<String>> {
    let mut out = vec![];
    if !journal.loose().is_empty() {
        let files = Ledger::proposed(folder, &journal.update)?.map(|ledger| Files::old(&ledger, held)).unwrap_or_default();
        for path in journal.loose() {
            if !stick.sealed(path, files.get(path), i64::MAX)? {
                out.push(path.clone());
            }
        }
    }
    Ok(out)
}

fn finished(grip: &Grip, journal: &mut Journal, seen: &[Seen]) -> Result<Mended> {
    let stick = grip.stick;
    unhold(grip, journal, seen)?;
    for (part, found) in journal.moves.iter_mut().zip(seen) {
        found.settle(part);
        part.skip = found.landed(part);
    }
    if !swap::swap(grip, journal).and_then(|()| swap::landed(stick, journal)).unwrap_or(false) {
        stick.recheck()?;
        return back(grip, journal);
    }
    let held = swap::now(stick)?;
    let damaged = unsure(stick, journal, grip.folder, &held)?;
    let mut rest = swap::finish(grip, journal, &swap::used(&held))?;
    Ledger::commit(grip.folder, &journal.update)?;
    rest.stays.extend(damaged.iter().cloned());
    let state = if damaged.is_empty() { State::Finished } else { State::Left };
    Ok(Mended { state, damaged, rest, ..Mended::default() })
}

fn uncopied(grip: &Grip, journal: &Journal) -> Result<Mended> {
    let mut stays = grip.left()?;
    for path in journal.loose() {
        if grip.stick.holds(path)? {
            stays.push(path.clone());
        }
    }
    let aside = stage::clear(grip, &journal.tag, &Proofs::of(grip.folder, journal))?;
    Ledger::withdraw(grip.folder, Some(&journal.update))?;
    Ok(Mended { rest: Rest { stays, aside }, ..Mended::default() })
}

fn unpark(grip: &Grip, journal: &Journal) -> Result<()> {
    for part in &journal.moves {
        let (Some(aside), Some(old)) = (&part.aside, &part.old) else { continue };
        if old != &part.new && !grip.stick.holds(aside)? && grip.stick.holds(&part.to)? && grip.stick.hash(&part.from).ok().flatten().as_ref() == Some(old) {
            grip.place(Who::Park, &part.from, aside)?;
        }
        if grip.stick.holds(aside)? && !grip.stick.holds(&part.to)? && grip.stick.hash(aside).ok().flatten().as_ref() != Some(old) {
            grip.place(Who::Return, aside, &part.to)?;
        }
    }
    Ok(())
}

pub fn recover(stick: &Stick, folder: &Path, say: Say) -> Result<Option<Mended>> {
    if !swap::pending(stick)? {
        return Ok(None);
    }
    let bare = || Grip::new(stick, folder, "", "", None);
    let mut journal = match journal::load(stick, folder)? {
        Note::Whole(journal) => *journal,
        Note::Torn => {
            let torn = Some(stage::set_aside(&bare())?);
            Ledger::withdraw(folder, None)?;
            return Ok(Some(Mended { state: State::Left, torn, ..Mended::default() }));
        }
        Note::Unborn => {
            let aside = stage::clear(&bare(), "", &Proofs::none(folder))?;
            Ledger::withdraw(folder, None)?;
            return Ok(Some(Mended { rest: Rest { aside, ..Rest::default() }, ..Mended::default() }));
        }
    };
    let lost = trail::lines(folder, &journal.update).is_empty();
    let grip = Grip::again(stick, folder, &journal.update, &journal.tag)?;
    if lost && [Phase::Clean, Phase::Back].contains(&journal.phase) {
        grip.blind();
    }
    journal.rejoin(&grip)?;
    if journal.phase == Phase::Copy {
        return uncopied(&grip, &journal).map(Some);
    }
    unpark(&grip, &journal)?;
    let (seen, ahead) = survey(stick, &journal, say)?;
    if journal.phase != Phase::Back && ahead.whole() {
        return finished(&grip, &mut journal, &seen).map(Some);
    }
    undone(&grip, &mut journal, &seen, ahead).map(Some)
}
