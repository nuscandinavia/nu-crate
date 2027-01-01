use crate::{
    journal::STAGE,
    look::fold,
    stick::{clean, Stick},
    trail::{self, Line},
    Result,
};
use ::stick::hand::{self, Answer, Hands, Holder, Kind, Look, Out, Place, Proof, Shift, Trade, Turn, Who};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::Path,
};

const TRIES: usize = 8;
const GONE: &str = "A folder on the USB is missing";
const AWAY: &str = ".nu-crate-out-";

type Error = Box<dyn std::error::Error>;

#[derive(Default)]
struct State {
    out: Option<File>,
    next: usize,
    ready: bool,
    blind: bool,
    held: BTreeMap<String, String>,
    over: BTreeMap<String, String>,
    ups: BTreeMap<String, Option<Look>>,
    strange: BTreeSet<String>,
}

pub struct Grip<'a> {
    pub stick: &'a Stick,
    pub folder: &'a Path,
    update: String,
    tag: String,
    hold: String,
    state: RefCell<State>,
}

pub fn holder(tag: &str, path: &str) -> String {
    format!("NU CRATE {tag} {path}")
}

pub fn key(update: &str, path: &str) -> String {
    format!("{update} {path}")
}

pub fn above(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn beside(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((folder, name)) => format!("{folder}/._{name}"),
        None => format!("._{path}"),
    }
}

impl<'a> Grip<'a> {
    pub fn new(stick: &'a Stick, folder: &'a Path, update: &str, tag: &str, out: Option<File>) -> Self {
        let hold = format!("{STAGE}/{tag}-hold-{}", hand::chance());
        Self { stick, folder, update: update.to_owned(), tag: tag.to_owned(), hold, state: RefCell::new(State { out, ..State::default() }) }
    }

    pub fn again(stick: &'a Stick, folder: &'a Path, update: &str, tag: &str) -> Result<Self> {
        let out = Self::new(stick, folder, update, tag, Some(trail::again(folder, update)?));
        for line in trail::lines(folder, update) {
            let mut state = out.state.borrow_mut();
            match line {
                Line::Hold(spot, path) => { state.held.insert(spot, path); }
                Line::Out(path) => { state.over.insert(fold(&path), path); }
                Line::Free(path) => { state.over.remove(&fold(&path)); }
                _ => {}
            }
        }
        out.recall()?;
        Ok(out)
    }

    pub fn recall(&self) -> Result<()> {
        let held = std::mem::take(&mut self.state.borrow_mut().held);
        for (spot, path) in held {
            if !self.stick.holds(&spot)? {
                continue;
            }
            self.folder(above(&path))?;
            if !self.place(Who::Return, &spot, &path)? {
                self.close(&path)?;
            }
        }
        Ok(())
    }

    pub fn blind(&self) {
        self.state.borrow_mut().blind = true;
    }

    fn log(&self, line: &Line) -> Result<()> {
        match &mut self.state.borrow_mut().out {
            Some(out) => trail::kept_first(out, line),
            None => Ok(()),
        }
    }

    fn at(&self, path: &str) -> Result<Place> {
        Ok(self.stick.at(path)?.ok_or(GONE)?)
    }

    fn free(&self, path: &str) -> Result<()> {
        if self.state.borrow_mut().over.remove(&fold(path)).is_some() {
            self.log(&Line::Free(path.to_owned()))?;
        }
        Ok(())
    }

    fn close(&self, path: &str) -> Result<()> {
        self.state.borrow_mut().over.insert(fold(path), path.to_owned());
        self.log(&Line::Out(path.to_owned()))
    }

    pub fn over(&self, path: &str) -> bool {
        self.state.borrow().over.contains_key(&fold(path))
    }

    pub fn emptied(&self, path: &str) {
        self.state.borrow_mut().ups.entry(above(path).to_owned()).or_default();
    }

    fn slot(&self, path: &str) -> String {
        let mut state = self.state.borrow_mut();
        let spot = if path.strip_prefix(STAGE).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')) {
            format!("{}{AWAY}{}", &path[..path.rfind('/').map_or(0, |at| at + 1)], hand::chance())
        } else {
            state.next += 1;
            format!("{}/{}", self.hold, state.next)
        };
        state.held.insert(spot.clone(), path.to_owned());
        spot
    }

    fn out(&self, path: &str, work: impl FnOnce(&mut Hands<Error>) -> Result<Out>) -> Result<Out> {
        let spot = self.slot(path);
        let mut hold = || {
            if spot.starts_with(&self.hold) && !std::mem::replace(&mut self.state.borrow_mut().ready, true) {
                self.stick.folder(&self.hold)?;
            }
            self.log(&Line::Hold(spot.clone(), path.to_owned()))?;
            self.at(&spot)
        };
        let mut told = |turn| match turn {
            Turn::Out => self.close(path),
            Turn::Back => self.free(path),
        };
        let (key, text) = (key(&self.update, path), holder(&self.tag, path));
        let out = work(&mut Hands { spot: &mut hold, told: &mut told, holder: Holder { text: &text, key: &key } })?;
        let mut state = self.state.borrow_mut();
        state.held.remove(&spot);
        if out.pair != Answer::Nothing {
            state.strange.insert(beside(path));
        }
        if out.answer == Answer::Moved && !spot.starts_with(&self.hold) {
            state.strange.insert(spot.clone());
        }
        Ok(out)
    }

    pub fn remove(&self, who: Who, path: &str, ours: Proof<Error>) -> Result<bool> {
        let path = clean(path)?;
        if self.over(path) || self.state.borrow().blind && [Who::Gone, Who::New].contains(&who) {
            return Ok(!self.stick.holds(path)?);
        }
        let Some(from) = self.stick.at(path)? else { return Ok(true) };
        let up = from.above()?;
        let out = self.out(path, |hands| hand::remove(who, &from, hands, ours))?;
        if out.done() {
            self.state.borrow_mut().ups.insert(above(path).to_owned(), Some(up));
        }
        Ok(out.done())
    }

    fn bare(&self, path: &str) -> Result<()> {
        if self.stick.pairs && self.stick.at(path)?.map_or(Ok(false), |at| at.strange_pair())? {
            self.put("Found", &beside(path), &beside(path))?;
        }
        Ok(())
    }

    pub fn folder(&self, path: &str) -> Result<()> {
        if self.stick.pairs {
            for end in path.match_indices('/').map(|(at, _)| at).chain([path.len()]) {
                if !self.stick.holds(&path[..end])? {
                    self.bare(&path[..end])?;
                }
            }
        }
        self.stick.folder(path)
    }

    pub fn park(&self, who: Who, path: &str, to: &str, ours: Proof<Error>) -> Result<Answer> {
        let Some(from) = self.stick.at(path)? else { return Ok(Answer::Nothing) };
        self.stick.folder(above(to))?;
        let hold = self.at(to)?;
        let (key, text) = (key(&self.update, path), holder(&self.tag, path));
        let mut hands = Hands { spot: &mut || self.at(to), told: &mut |_| Ok(()), holder: Holder { text: &text, key: &key } };
        let (answer, held) = hand::take(who, &from, Some(&hold), &mut hands, ours)?;
        if held.is_some() && hold.strange_pair()? {
            self.put("Found", &beside(to), &beside(path))?;
        }
        Ok(answer)
    }

    pub fn place(&self, who: Who, from: &str, to: &str) -> Result<bool> {
        if [Who::Place, Who::Journal].contains(&who) {
            self.bare(from)?;
            self.bare(to)?;
        }
        let (key, text) = (key(&self.update, to), holder(&self.tag, to));
        let holder = Holder { text: &text, key: &key };
        let (from, at) = (self.at(from)?, self.at(to)?);
        let was = self.over(to);
        self.free(to)?;
        for again in [true, false] {
            match hand::place(who, &from, &at, &holder)? {
                Shift::Done => return Ok(true),
                Shift::Missing => return Err(format!("{} is missing on the USB", from.path().display()).into()),
                Shift::Taken => {}
            }
            if !again || hand::discard(Who::Holder, &at, &mut |seen, _| -> Result<bool> { Ok(holder.ours(seen)?) })? != Answer::Done {
                break;
            }
        }
        if was {
            self.close(to)?;
        }
        Ok(false)
    }

    pub fn trade(&self, who: Who, from: &str, to: &str, old: Proof<Error>) -> Result<Trade> {
        self.bare(from)?;
        self.bare(to)?;
        let done = hand::trade(who, &self.at(from)?, &self.at(to)?, old)?;
        if done != Trade::Kept {
            self.free(to)?;
        }
        Ok(done)
    }

    pub fn land(&self, who: Who, from: &str, to: &str) -> Result<()> {
        for _ in 0..TRIES {
            self.folder(above(to))?;
            self.bare(to)?;
            if self.place(who, from, to)? {
                return Ok(());
            }
            self.put("Changed", to, to)?;
        }
        Err(format!("Another program keeps writing to {to}").into())
    }

    pub fn put(&self, group: &str, from: &str, path: &str) -> Result<()> {
        if !self.stick.holds(from)? {
            return Ok(());
        }
        for n in 1.. {
            let to = if n == 1 { format!("{STAGE}/{group}/{path}") } else { format!("{STAGE}/{group} {n}/{path}") };
            self.stick.folder(above(&to))?;
            if self.place(Who::Aside, from, &to)? {
                break;
            }
        }
        Ok(())
    }

    pub fn discard(&self, who: Who, path: &str, ours: Proof<Error>) -> Result<bool> {
        let Some(at) = self.stick.at(path)? else { return Ok(true) };
        Ok(hand::discard(who, &at, ours)? != Answer::Kept)
    }

    pub fn shut(&self, path: &str, known: Option<&Look>) -> Result<Option<Look>> {
        if self.over(path) {
            return Ok(None);
        }
        let Some(at) = self.stick.at(path)? else { return Ok(None) };
        let up = at.above()?;
        if self.out(path, |hands| hand::remove_folder(Who::Folder, &at, known, hands))?.answer == Answer::Done {
            return Ok(Some(up));
        }
        let Some(now) = at.look()? else { return Ok(None) };
        let mut left = vec![];
        if now.kind != Kind::Folder || known.is_some_and(|known| !known.one(&now)) {
            left.push(path.to_owned());
        } else {
            let inside = self.stick.list(path)?;
            if inside.iter().all(|(name, _)| name.starts_with("._")) {
                left.extend(inside.into_iter().map(|(name, _)| format!("{path}/{name}")));
            }
        }
        self.state.borrow_mut().strange.extend(left);
        Ok(None)
    }

    pub fn prune(&self, floor: &[&str]) -> Result<()> {
        let ups = std::mem::take(&mut self.state.borrow_mut().ups);
        for (folder, look) in ups.into_iter().rev() {
            let (mut path, mut known) = (folder.as_str(), look);
            while !path.is_empty() && !floor.iter().any(|kept| kept.eq_ignore_ascii_case(path)) {
                let Some(up) = self.shut(path, known.as_ref())? else { break };
                (path, known) = (above(path), Some(up));
            }
        }
        Ok(())
    }

    pub fn left(&self) -> Result<Vec<String>> {
        let state = self.state.borrow();
        let mut out = vec![];
        for path in state.strange.iter().chain(state.over.values().filter(|path| !state.strange.contains(*path))) {
            if self.stick.holds(path)? {
                out.push(path.clone());
            }
        }
        Ok(out)
    }
}
