use crate::{
    audio::Facts,
    look::{self, fold, sibling, Held},
    mirror::{Item, ANLZ},
    plan::{Act, Plan},
    pool::Song,
    stick::Stick,
    Result,
};
use ::stick::{anlz, model::{Cue, Session}, receipt::View};
use std::collections::{BTreeMap, BTreeSet};

pub struct Case<'a> {
    pub before: &'a Held,
    pub plan: &'a Plan,
    pub songs: &'a [Song],
    pub ids: &'a [u32],
    pub db: u64,
}

fn wrong(title: &str, part: &str) -> Box<dyn std::error::Error> {
    format!("The new library did not verify. {title} — {part}").into()
}

fn exact(found: &[Cue], wanted: &[Cue]) -> bool {
    let plain = |cues: &[Cue]| {
        let mut out = cues.iter().cloned().map(|mut cue| { cue.shade = 0; cue }).collect::<Vec<_>>();
        out.sort_by_key(|cue| (cue.kind, cue.at));
        out
    };
    plain(found) == plain(wanted)
}

fn facts(song: &Song, fallback: &BTreeMap<u32, Facts>, id: u32) -> Option<Facts> {
    song.checked().and_then(|(_, facts)| facts.clone()).or_else(|| fallback.get(&id).cloned())
}

pub fn library(case: &Case, now: &Held) -> Result<()> {
    let (plan, before) = (case.plan, case.before);
    let (Some(old), Some(new)) = (&now.old, &now.one) else { return Err("The new library did not verify".into()) };
    let (old_view, new_view) = (View::of(old), View::of(&new.library));
    if old_view != new_view {
        let other = old_view.songs.iter().zip(&new_view.songs).find(|(a, b)| a != b).map_or("lists", |(song, _)| song.title.as_str());
        return Err(wrong(other, "the two libraries differ"));
    }
    let then = View::of(&before.library).songs.into_iter().map(|line| (line.id, line)).collect::<BTreeMap<_, _>>();
    let lines = new_view.songs.iter().map(|line| (line.id, line)).collect::<BTreeMap<_, _>>();
    if new.library.songs.len() != plan.rows.len() || case.ids.len() != plan.rows.len() || case.ids.iter().collect::<BTreeSet<_>>().len() != plan.rows.len() {
        return Err("The new library did not verify. Song count".into());
    }
    let after = new.library.songs.iter().map(|song| (song.id, song)).collect::<BTreeMap<_, _>>();
    let known = plan.rows.iter().zip(case.ids).filter_map(|(row, id)| Some((*id, row.entry.as_ref()?.facts.clone()))).collect::<BTreeMap<_, _>>();
    let mut paths = BTreeSet::new();
    for (row, id) in plan.rows.iter().zip(case.ids) {
        let track = after.get(id).ok_or("The new library did not verify. A song is missing")?;
        if !paths.insert(fold(&track.path)) {
            return Err(wrong(&track.title, "two songs share a file"));
        }
        if row.id.is_some_and(|old| old != *id) {
            return Err(wrong(&track.title, "song ID"));
        }
        let cues = now.cues.get(id).map_or(&[][..], Vec::as_slice);
        match &row.act {
            Act::Keep => {
                let was = before.track(*id).ok_or("The new library did not verify. A song is missing")?;
                if then.get(id) != lines.get(id).copied() {
                    return Err(wrong(&track.title, "a song that should stay changed"));
                }
                if before.one.is_some() && !exact(cues, before.cues.get(id).map_or(&[][..], Vec::as_slice)) {
                    return Err(wrong(&track.title, "cues of a song that should stay"));
                }
                if was.tags != track.tags {
                    return Err(wrong(&track.title, "My Tags of a song that should stay"));
                }
                if was.owner != 0 && (track.owner, track.content) != (was.owner, was.content) {
                    return Err(wrong(&track.title, "library ID"));
                }
            }
            Act::Put(put) => {
                let want = facts(&case.songs[put.song], &known, *id).ok_or("Missing facts")?;
                let words = [
                    (&track.title, &want.title),
                    (&track.artist, &want.artist),
                    (&track.album, &want.album),
                    (&track.genre, &want.genre),
                    (&track.label, &want.label),
                    (&track.key, &want.key),
                    (&track.comment, &want.comment),
                ];
                if words.iter().any(|(a, b)| a.trim_end() != b.trim_end()) || track.tempo != want.bpm {
                    return Err(wrong(&track.title, "song details"));
                }
                if !now.names(*id).fits(&put.names, &track.album) {
                    return Err(wrong(&track.title, "song details"));
                }
                if (track.rating, track.color) != (put.rating, put.color) {
                    return Err(wrong(&track.title, "rating or color"));
                }
                if !exact(cues, put.cues.as_deref().unwrap_or_default()) {
                    return Err(wrong(&track.title, "cues"));
                }
                if case.db != 0 && (track.owner, track.content) != (case.db, row.content) {
                    return Err(wrong(&track.title, "library ID"));
                }
                if let Some(tags) = &want.tags {
                    let mut found = track.tags.iter().map(|tag| u64::from(*tag)).collect::<Vec<_>>();
                    found.sort_unstable();
                    if found != *tags {
                        return Err(wrong(&track.title, "My Tags"));
                    }
                }
            }
        }
    }
    let shelves = new_view.lists.iter().map(|list| (list.id, list)).collect::<BTreeMap<_, _>>();
    if shelves.len() != plan.lists.len() {
        return Err("The new library did not verify. Playlist count".into());
    }
    let mut last = BTreeMap::<u32, i64>::new();
    for list in &plan.lists {
        let found = shelves.get(&list.id).ok_or_else(|| wrong(&list.name, "playlist"))?;
        let rows = list.rows.iter().map(|row| case.ids[*row]).collect::<Vec<_>>();
        if (found.parent, &found.name, found.folder) != (list.parent, &list.name, list.folder) || found.songs != rows {
            return Err(wrong(&list.name, "playlist"));
        }
        if last.insert(list.parent, found.order).is_some_and(|last| last >= found.order) {
            return Err(wrong(&list.name, "playlist order"));
        }
    }
    type Play = (String, bool, Vec<u32>);
    let plays = |lists: &[Session]| lists.iter().map(|list| (list.name.clone(), list.folder, list.songs.clone())).collect::<BTreeSet<Play>>();
    let all = plays(&before.library.sessions);
    if [&old.sessions, &new.library.sessions].iter().any(|sessions| plays(sessions) != all) {
        return Err("The new library did not verify. Play history".into());
    }
    for list in old.sessions.iter().chain(&new.library.sessions) {
        if list.songs.iter().any(|id| !after.contains_key(id)) {
            return Err(wrong(&list.name, "play history"));
        }
    }
    Ok(())
}

pub fn files(case: &Case, stick: &Stick, now: &Held, items: &[Item]) -> Result<()> {
    let made = items.iter().map(|item| (fold(&item.path), item)).collect::<BTreeMap<_, _>>();
    let had = crate::swap::used(case.before);
    let there = |path: &str| -> Result<bool> { Ok(made.contains_key(&fold(path)) || stick.mark(path)?.is_some()) };
    for (row, id) in case.plan.rows.iter().zip(case.ids) {
        let Act::Put(put) = &row.act else { continue };
        let track = now.track(*id).ok_or("The new library did not verify. A song is missing")?;
        if !there(&track.path)? {
            return Err(wrong(&track.title, "missing audio"));
        }
        if !there(&sibling(&track.analysis, "DAT"))? {
            return Err(wrong(&track.title, "missing analysis"));
        }
        if !put.anlz {
            continue;
        }
        let bytes = |ext: &str| -> Result<Option<Vec<u8>>> {
            let path = sibling(&track.analysis, ext);
            match made.get(&fold(&path)).map(|item| item.from.read()).transpose()? {
                Some(data) => Ok(Some(data)),
                None => stick.read(&path, ANLZ),
            }
        };
        let [dat, ext] = [bytes("DAT")?, bytes("EXT")?].map(|data| data.ok_or_else(|| wrong(&track.title, "missing analysis")));
        let (dat, ext) = (dat?, ext?);
        let (dat, ext) = (anlz::File::read(&dat)?, anlz::File::read(&ext)?);
        if dat.path().as_deref().map(fold) != Some(fold(&track.path)) {
            return Err(wrong(&track.title, "analysis path"));
        }
        let entry = row.entry.as_ref().ok_or("Missing record")?;
        if crate::audio::beats(&dat.beats().unwrap_or_default()) != entry.grid {
            return Err(wrong(&track.title, "beat grid"));
        }
        let found = ext.cues().into_iter().map(look::cue).collect::<Vec<_>>();
        if !look::same(&found, put.cues.as_deref().unwrap_or_default(), true) {
            return Err(wrong(&track.title, "cues in the analysis"));
        }
    }
    for path in now.library.covers.values().filter(|path| !path.is_empty()) {
        if !there(path)? && !had.contains(&fold(path)) {
            return Err("The new library did not verify. A cover is missing".into());
        }
    }
    Ok(())
}
