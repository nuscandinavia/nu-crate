use crate::turns::{self, Ways};
use crate::upkeep::store;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

const VERSION: u64 = 1;
const PART: &str = "sets";

pub const NEW: u8 = 0;
pub const THERE: u8 = 1;
pub const GONE: u8 = 2;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Sent {
    pub history: String,
    pub when: i64,
    #[serde(default)]
    pub undone: bool,
    #[serde(default, skip_serializing_if = "none")]
    pub plays: usize,
}

fn none(count: &usize) -> bool {
    *count == 0
}

#[derive(Serialize, Deserialize, Default)]
pub struct Book {
    version: u64,
    sent: BTreeMap<String, Sent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    last: Vec<(String, Option<Sent>)>,
}

impl Book {
    pub fn load(path: &Path) -> Self {
        store::load(path, VERSION).ok().flatten().unwrap_or_default()
    }

    pub fn of(&self, at: i64) -> Option<&Sent> {
        self.sent.get(&at.to_string())
    }

    pub fn named(&self, id: &str) -> Option<&Sent> {
        self.sent.get(id)
    }

    pub fn change(path: &Path, key: String, sent: Option<Sent>) -> io::Result<()> {
        store::change(path, VERSION, |book: &mut Self| {
            book.version = VERSION;
            match sent {
                Some(sent) => book.sent.insert(key, sent.clone()) != Some(sent),
                None => book.sent.remove(&key).is_some(),
            }
        })
        .map(|_| ())
    }
}

impl Book {
    pub fn publish(path: &Path, made: Vec<(String, Sent)>, turn: Option<&str>) -> io::Result<()> {
        let mut moves: Moves = vec![];
        store::change(path, VERSION, |book: &mut Self| {
            book.version = VERSION;
            book.last = made.iter().map(|(id, _)| (id.clone(), book.sent.get(id).cloned())).collect();
            moves = book.last.iter().zip(&made).map(|((id, was), (_, now))| (id.clone(), was.clone(), now.clone())).collect();
            book.sent.extend(made);
            true
        })?;
        if !moves.is_empty() {
            turns::keep(path.parent(), turn, PART, &moves);
        }
        Ok(())
    }

    pub fn restore(path: &Path, when: i64) -> io::Result<()> {
        store::change(path, VERSION, |book: &mut Self| {
            for (id, was) in &book.last {
                let now = book.sent.get(id).map(|s| s.history.clone()).unwrap_or_default();
                let back = was.clone().map_or(Sent { history: now, when, undone: true, plays: 0 }, |was| Sent { when, ..was });
                book.sent.insert(id.clone(), back);
            }
            !std::mem::take(&mut book.last).is_empty()
        })
        .map(|_| ())
    }
}

type Moves = Vec<(String, Option<Sent>, Sent)>;

impl Book {
    pub fn back(path: &Path, since: i64, when: i64, ways: &Ways) -> io::Result<()> {
        store::change(path, VERSION, |book: &mut Self| {
            let before = (std::mem::take(&mut book.last).is_empty(), book.sent.clone());
            for sent in book.sent.values_mut().filter(|sent| sent.when >= since && !sent.undone) {
                (sent.undone, sent.when) = (true, when);
            }
            ways.walk(path.parent(), PART, |turn: Moves, out| {
                for (id, was, now) in turn {
                    match (out, was) {
                        (true, Some(was)) => book.sent.insert(id, Sent { when, ..was }),
                        (true, None) => book.sent.insert(id, Sent { when, undone: true, plays: 0, ..now }),
                        (false, _) => book.sent.insert(id, Sent { when, ..now }),
                    };
                }
            });
            before != (true, book.sent.clone())
        })
        .map(|_| ())
    }
}

pub fn state(sent: Option<&Sent>, twin: bool, read: i64) -> u8 {
    match sent {
        Some(sent) if sent.undone && !(twin && read > sent.when) => NEW,
        _ if twin => THERE,
        Some(sent) if read > sent.when => GONE,
        Some(_) => THERE,
        None => NEW,
    }
}
