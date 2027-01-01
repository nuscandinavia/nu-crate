use super::{billed, Entry, Letters, Note, Opinion, Place, Plan, Verdict, USUAL};
use cue_kernel::second::{
    account::{self, Account},
    budget,
    level::Level,
    models,
    run::{Count, Issue},
    store::now,
    usage::Usage,
};
use std::{collections::VecDeque, sync::atomic::AtomicBool};

pub struct Spent {
    before: Option<Account>,
    total: Count,
}

impl Spent {
    pub fn new(place: &Place, cancel: &AtomicBool) -> Result<Self, Issue> {
        Ok(Self { before: billed(place, cancel)?, total: Count::default() })
    }

    pub fn effort(&self, level: Level, model: Option<&str>) -> &'static str {
        let wanted = level.depth().effort;
        let known = self.before.iter().flat_map(|account| &account.models).find(|known| Some(known.id.as_str()) == model);
        match (known, model) {
            (Some(known), _) => models::effort(Some(known), wanted).unwrap_or("high"),
            (None, Some(_)) => wanted,
            (None, None) => if wanted == "xhigh" { "high" } else { wanted },
        }
    }

    pub fn add(&mut self, place: &Place, songs: usize, count: Count) {
        self.total += count;
        let level = if USUAL == Level::Manual { USUAL } else { place.level };
        let _ = Usage::change(&place.data, |usage| usage.add(level, songs, count));
    }

    pub fn room(&self) -> bool {
        self.before.as_ref().is_none_or(|account| budget::full(account, now()).is_none())
    }

    pub fn close(self, place: &Place, cancel: &AtomicBool) {
        let Some((before, path)) = self.before.as_ref().zip(place.codex.as_deref()).filter(|_| self.total != Count::default()) else { return };
        if let Ok(after) = account::read(path, cancel) {
            let _ = Usage::change(&place.data, |usage| usage.follow(before, &after, self.total));
        }
    }
}

pub fn saw(place: &Place, plan: &Plan) {
    let fresh = plan.jobs.iter().filter(|job| job.fresh);
    let _ = Usage::change(&place.data, |usage| usage.saw(fresh.clone().count(), fresh.filter(|job| job.auto).count()));
}

pub fn groups(open: &[usize], plan: &Plan, level: Level, again: bool) -> VecDeque<(Letters, Vec<usize>, bool)> {
    let mut kinds: Vec<(Letters, Vec<usize>)> = vec![];
    for i in open {
        let own = plan.jobs[*i].letters;
        match kinds.iter_mut().find(|kind| kind.0 == own) {
            Some(kind) => kind.1.push(*i),
            None => kinds.push((own, vec![*i])),
        }
    }
    kinds.iter().flat_map(|(own, list)| list.chunks(level.depth().songs).map(|part| (*own, part.to_vec(), again))).collect()
}

pub fn contested(entry: &Entry) -> bool {
    entry.astra.as_ref().is_some_and(|second| match second.verdict {
        Verdict::Disagrees => entry.local.verdict != Verdict::Disagrees,
        Verdict::Agrees => entry.local.verdict == Verdict::Disagrees,
        _ => false,
    })
}

pub fn both(first: &Opinion, second: &Opinion) -> Opinion {
    let fields: Vec<Note> = first.fields.iter().map(|note| match second.fields.iter().find(|other| other.field == note.field) {
        Some(other) if other.verdict == note.verdict => note.clone(),
        Some(other) => {
            let worse = if other.verdict > note.verdict { other } else { note };
            Note { field: note.field.clone(), verdict: Verdict::Unsure, reason: super::line(&format!("Two checks differ. {}", worse.reason)) }
        }
        None => Note { verdict: Verdict::Unsure, ..note.clone() },
    }).collect();
    let verdict = if first.verdict == second.verdict { first.verdict } else { Verdict::Unsure };
    let pattern = if verdict == Verdict::Disagrees { first.pattern.clone() } else { String::new() };
    Opinion::new(verdict, fields, pattern)
}
