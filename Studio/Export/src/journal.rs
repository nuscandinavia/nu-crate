use crate::{
    finger::Print,
    grip::{self, Grip},
    proof::{self, Seal},
    stage,
    stick::{Stamp, Stick},
    trail, Result,
};
use ::stick::hand::{Answer, Seen, Who};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const STAGE: &str = ".nu-crate-update";
pub const JOURNAL: &str = ".nu-crate-update/journal";
pub const NEXT: &str = ".nu-crate-update/journal.next";
pub const LAST: &str = ".nu-crate-update/journal.last";
pub const SCHEMA: u32 = 2;
pub const BIG: u64 = 512 * 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    #[default]
    Copy,
    Swap,
    Back,
    Clean,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Proof {
    Sound(Print),
    Whole(String),
    Seal(Seal),
}

impl Proof {
    fn seal(&self) -> Seal {
        match self {
            Self::Whole(hash) => Seal { mark: None, sum: proof::sum(hash) },
            Self::Sound(_) => Seal::default(),
            Self::Seal(seal) => *seal,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Move {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    pub new: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aside: Option<String>,
    #[serde(skip)]
    pub was: Option<Stamp>,
    #[serde(skip)]
    pub now: Option<Stamp>,
    #[serde(skip)]
    pub skip: bool,
}

const TRIES: usize = 8;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Journal {
    pub schema: u32,
    pub update: String,
    pub tag: String,
    pub phase: Phase,
    pub backup: String,
    pub start: i64,
    pub adds: Vec<String>,
    pub folders: Vec<String>,
    pub wipe: Vec<(String, String)>,
    pub moves: Vec<Move>,
    pub late: Vec<(String, String)>,
    pub gone: Vec<String>,
    pub proofs: Vec<Proof>,
}

pub enum Note {
    Whole(Box<Journal>),
    Torn,
    Unborn,
}

impl Journal {
    pub fn seal(&self, at: usize) -> Option<Seal> {
        self.proofs.get(at).filter(|_| self.proofs.len() == self.gone.len()).map(Proof::seal)
    }

    pub fn loose(&self) -> &[String] {
        if self.schema < 2 { &self.adds } else { &[] }
    }

    pub fn held(&self, part: &Move, seen: &mut Seen) -> Result<bool> {
        Ok(seen.is(grip::holder(&self.tag, &part.to).as_bytes())? || seen.untouched(&grip::key(&self.update, &part.to)))
    }

    pub fn wrote(&self, seen: &mut Seen) -> Result<bool> {
        Ok(waits(seen, self)? || seen.text(BIG)?.and_then(|data| whole(&data)).is_some_and(|there| there.update == self.update))
    }

    pub fn rejoin(&self, grip: &Grip) -> Result<()> {
        let stick = grip.stick;
        if stick.holds(JOURNAL)? && !waiting(stick, grip.folder)? {
            return Ok(());
        }
        for name in [NEXT, LAST] {
            let there = stick.read(name, BIG).ok().flatten().and_then(|data| whole(&data));
            if there.is_some_and(|there| there.update == self.update) && grip.place(Who::Journal, name, JOURNAL)? {
                return stick.settle(JOURNAL);
            }
        }
        Ok(())
    }

    pub fn save(&self, grip: &Grip) -> Result<()> {
        let (stick, folder) = (grip.stick, grip.folder);
        self.rejoin(grip)?;
        let body = serde_json::to_vec(self)?;
        let mut data = blake3::hash(&body).to_hex().to_string().into_bytes();
        data.push(b'\n');
        data.extend(body);
        if !grip.discard(Who::Next, NEXT, &mut |seen, _| trail::next(folder, seen))? {
            grip.put("Found", NEXT, "journal.next")?;
        }
        if !grip.discard(Who::Last, LAST, &mut |seen, _| self.wrote(seen))? {
            grip.put("Found", LAST, "journal.last")?;
        }
        trail::note(folder, &data)?;
        stick.write(NEXT, &data, &self.update)?;
        stick.settle(NEXT)?;
        for _ in 0..TRIES {
            if !matches!(grip.park(Who::Journal, JOURNAL, LAST, &mut |seen, _| self.wrote(seen))?, Answer::Done | Answer::Nothing) {
                grip.put("Found", JOURNAL, "journal")?;
            }
            if grip.place(Who::Journal, NEXT, JOURNAL)? {
                stick.settle(JOURNAL)?;
                if !grip.discard(Who::Last, LAST, &mut |seen, _| self.wrote(seen))? {
                    grip.put("Found", LAST, "journal.last")?;
                }
                return Ok(());
            }
        }
        Err("Another program keeps writing into the work folder on the USB".into())
    }

    pub fn turn(&mut self, grip: &Grip, phase: Phase) -> Result<()> {
        if self.phase != phase {
            self.phase = phase;
            self.save(grip)?;
        }
        Ok(())
    }

    fn park(&mut self) {
        for part in self.moves.iter_mut().filter(|part| part.old.is_some() && part.aside.is_none()) {
            part.aside = stage::park_of(&part.from);
        }
    }
}

pub fn whole(data: &[u8]) -> Option<Journal> {
    let split = data.iter().position(|byte| *byte == b'\n')?;
    let (hash, body) = (&data[..split], &data[split + 1..]);
    if hash != blake3::hash(body).to_hex().as_bytes() {
        return None;
    }
    serde_json::from_slice(body).ok()
}

fn waits(seen: &mut Seen, journal: &Journal) -> Result<bool> {
    Ok(seen.is(grip::holder(&journal.tag, JOURNAL).as_bytes())? || seen.untouched(&grip::key(&journal.update, JOURNAL)))
}

fn waiting(stick: &Stick, folder: &Path) -> Result<bool> {
    let Some(note) = trail::kept(folder) else { return Ok(false) };
    Ok(stick.at(JOURNAL)?.map(|at| at.open()).transpose()?.flatten().map(|mut seen| waits(&mut seen, &note)).transpose()?.unwrap_or(false))
}

fn noted(stick: &Stick, folder: &Path) -> Result<bool> {
    Ok(stick.at(NEXT)?.map(|at| at.open()).transpose()?.flatten().map(|mut seen| trail::next(folder, &mut seen)).transpose()?.unwrap_or(false))
}

pub fn load(stick: &Stick, folder: &Path) -> Result<Note> {
    for name in [JOURNAL, NEXT, LAST] {
        let data = match stick.read(name, BIG) {
            Ok(data) => data,
            Err(error) if error.is::<std::io::Error>() => return Err(error),
            Err(_) => return Ok(Note::Torn),
        };
        if let Some(mut journal) = data.as_deref().and_then(whole) {
            if journal.schema > SCHEMA {
                return Err("A newer NU CRATE was updating this USB. Finish it there".into());
            }
            if journal.tag.is_empty() {
                journal.tag = "old".into();
            }
            journal.park();
            return Ok(Note::Whole(Box::new(journal)));
        }
        if data.is_some() && !(name == NEXT && noted(stick, folder)? || name == JOURNAL && waiting(stick, folder)?) {
            return Ok(Note::Torn);
        }
    }
    let names = stick.list(STAGE)?;
    let own = |name: &str| NEXT.strip_prefix(STAGE).and_then(|rest| rest.strip_prefix('/')) == Some(name);
    let next = names.iter().any(|(name, _)| own(name));
    let bare = |(name, folder): &(String, bool)| !folder && (own(name) || next && name.strip_prefix("._").is_some_and(own));
    let unborn = stick.stamp(STAGE)?.is_none() && names.iter().all(bare);
    Ok(if unborn { Note::Unborn } else { Note::Torn })
}
