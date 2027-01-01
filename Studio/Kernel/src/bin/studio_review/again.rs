use super::{budget, now, wire, Desk};
use cue_kernel::second::{
    account::{self, Account, Kind},
    answer::Choice,
    level::Level,
    question::Question,
    run::{Count, Issue},
    sheet::Facts,
    store::State,
    usage::Usage,
};
use std::{path::Path, sync::atomic::{AtomicBool, Ordering}};

pub struct Asking<'a> {
    pub desk: &'a Desk<'a>,
    pub path: &'a Path,
    pub brief: &'a str,
    pub schema: &'a str,
    pub level: Level,
}

pub struct Asked {
    pub reply: Result<String, Issue>,
    pub after: Option<Account>,
    pub count: Count,
    pub sent: usize,
}

impl Asking<'_> {
    pub fn ask(&self, facts: &[Facts], account: &Account, state: &mut State, cancel: &AtomicBool) -> Asked {
        let message = wire::message(facts);
        let question = Question { program: self.path, brief: self.brief, schema: self.schema, message: &message, effort: self.level.depth().effort, limit: self.desk.limit };
        let reply = question.ask(&account.models, state, now(), cancel);
        let after = if account.kind == Kind::Plan && !cancel.load(Ordering::Relaxed) { account::read(self.path, cancel).ok() } else { None };
        let moved = after.as_ref().and_then(budget::long).zip(budget::long(account)).map_or(0., |(new, old)| (new - old).max(0.));
        state.spent.push([now() as f64, moved]);
        let count = reply.as_ref().map(|reply| reply.count).unwrap_or_default();
        if let Some(after) = &after {
            let _ = Usage::change(self.desk.data, |usage| usage.follow(account, after, count));
        }
        Asked { reply: reply.map(|reply| reply.text), after, count, sent: message.len() + self.brief.len() + self.schema.len() }
    }
}

pub fn both(first: &Choice, second: Option<&Choice>) -> Choice {
    let Some(second) = second else { return Choice::default() };
    let same = first.agreed && second.agreed && first.bpm == second.bpm && first.spots == second.spots;
    Choice {
        agreed: same,
        bpm: first.bpm.filter(|_| same),
        spots: first.spots.clone().filter(|_| same),
        key: first.key.filter(|_| first.key == second.key),
        genre: first.genre.filter(|_| first.genre == second.genre),
    }
}
