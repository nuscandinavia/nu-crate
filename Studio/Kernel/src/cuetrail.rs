use crate::cuenames::{heirs, Cue};
use crate::journal::hand;
use crate::letters::Letters;
use crate::loops::Loops;
use crate::pairs::{self, Spot};
use crate::tints::{drift, Cues};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as V};
use std::collections::BTreeMap;

const ACTIVE: u8 = 4;

type Place = (u8, i64);
type Raw = Vec<(Place, String)>;

#[derive(Default)]
struct Label {
    place: Option<Place>,
    name: String,
}

#[derive(Clone)]
struct State {
    cues: Vec<Cue>,
    ids: Vec<usize>,
}

impl State {
    fn is(&self, cues: &[Cue]) -> bool {
        self.cues.iter().map(spot).eq(cues.iter().map(spot))
    }
}

#[derive(Default)]
struct Trail {
    labels: Vec<Label>,
    path: Vec<State>,
    left: Vec<State>,
    raw: Option<Raw>,
    turned: Vec<usize>,
}

#[derive(Debug, PartialEq)]
pub struct Named {
    pub from: Vec<Option<usize>>,
    pub names: Vec<String>,
}

fn spot(cue: &Cue) -> Place {
    (cue.kind, cue.ms)
}

fn ms(at: f64) -> i64 {
    (at * 1000.).round().max(0.) as i64
}

fn kind(slot: &str) -> Option<u8> {
    match slot.as_bytes() {
        [letter @ b'A'..=b'H'] => Some(letter - b'@' + u8::from(*letter > b'C')),
        _ => None,
    }
}

fn turned(cue: &Cue, turn: impl Fn(char) -> char) -> Cue {
    let slot = "ABCDEFGH".chars().find(|slot| kind(&slot.to_string()) == Some(cue.kind));
    Cue { kind: slot.and_then(|slot| kind(&turn(slot).to_string())).unwrap_or(cue.kind), ..*cue }
}

fn change(old: &V, new: &V) -> Option<(Letters, Letters)> {
    let hot = |song: &V| song["hot"].as_object().into_iter().flatten().filter_map(|(slot, at)| Some((slot.chars().next()?, at.as_f64()?))).collect();
    let bpm = |song: &V| song["bpm"].as_f64().unwrap_or_default();
    Letters::change((&hot(old), bpm(old)), (&hot(new), bpm(new)))
}

fn list<'a>(value: &'a V) -> impl Iterator<Item = &'a V> + Clone {
    value.as_array().into_iter().flatten()
}

fn cues(song: &V) -> Vec<Cue> {
    let hot = song["hot"].as_object().into_iter().flatten().filter_map(|(slot, at)| Some(Cue { kind: kind(slot)?, ms: ms(at.as_f64()?), end: 0 }));
    let memory = list(&song["memory"]).filter_map(|at| Some(Cue { kind: 0, ms: ms(at.as_f64()?), end: 0 }));
    let lead = if song["cueLoops"].is_null() {
        list(&song["rawCues"]).filter(|cue| cue["kind"] == ACTIVE).filter_map(|cue| Some((cue["time_ms"].as_i64()?, cue["loop_time_ms"].as_i64()?))).last()
    } else {
        let mark = &song["cueLoops"]["active"];
        mark["at"].as_f64().zip(mark["end"].as_f64()).map(|(at, end)| (ms(at), ms(end)))
    };
    let lead = lead.filter(|(at, end)| end > at).map(|(ms, end)| Cue { kind: ACTIVE, ms, end });
    let mut out: Vec<Cue> = hot.chain(memory).chain(lead).collect();
    out.sort_by_key(spot);
    out
}

fn rows(song: &V) -> Option<Vec<Cue>> {
    let cue = |cue: &V| Some(Cue { kind: u8::try_from(cue["kind"].as_i64()?).ok()?, ms: cue["time_ms"].as_i64()?, end: cue["loop_time_ms"].as_i64().unwrap_or(0) });
    let mut out: Vec<Cue> = song["rawCues"].as_array()?.iter().filter_map(cue).collect();
    out.sort_by_key(spot);
    Some(out)
}

fn raw(song: &V) -> Option<Raw> {
    let cue = |cue: &V| Some(((u8::try_from(cue["kind"].as_i64()?).ok()?, cue["time_ms"].as_i64()?), cue["comment"].as_str().unwrap_or("").to_string()));
    song["rawCues"].as_array().map(|cues| cues.iter().filter_map(cue).collect())
}

fn noted(song: &V) -> bool {
    list(&song["rawCues"]).any(|cue| cue["comment"].as_str().is_some_and(|name| !name.is_empty()))
}

fn carried(from: &V, to: &V) -> impl Fn(i64) -> i64 {
    let step = Cues::deserialize(from).ok().zip(Cues::deserialize(to).ok()).map(|(a, b)| drift(&a, &b));
    move |at| step.map_or(at, |step| (step.at(at as f64 / 1000.) * 1000.).round() as i64)
}

impl Trail {
    fn fresh(&mut self) -> usize {
        self.labels.push(Label::default());
        self.labels.len() - 1
    }
    fn start(&mut self, cues: Vec<Cue>) {
        let ids = cues.iter().map(|_| self.fresh()).collect();
        self.path.push(State { cues, ids });
    }
    fn step(&mut self, cues: Vec<Cue>, shift: impl Fn(i64) -> i64, replaced: bool) {
        let Some(now) = self.path.last().cloned() else { return self.start(cues) };
        if now.is(&cues) {
            return;
        }
        let from = heirs(&now.cues, &cues, shift, replaced);
        let ids = from.into_iter().map(|at| at.map_or_else(|| self.fresh(), |at| now.ids[at])).collect();
        self.path.push(State { cues, ids });
    }
    fn turn(&mut self, (from, to): (Letters, Letters)) {
        let Some(now) = self.path.last().cloned() else { return };
        let cues: Vec<Cue> = now.cues.iter().map(|cue| turned(cue, from.turn(to))).collect();
        self.turned.extend(cues.iter().zip(&now.cues).zip(&now.ids).filter(|((a, b), _)| a.kind != b.kind).map(|(_, id)| *id));
        self.path.push(State { cues, ids: now.ids });
    }
    fn back(&mut self, cues: &[Cue]) -> bool {
        if self.path.last().is_some_and(|now| now.is(cues)) {
            return true;
        }
        if let Some(at) = self.path.iter().rposition(|old| old.is(cues)) {
            self.left.extend(self.path.drain(at + 1..));
            return true;
        }
        let found = self.left.iter().rposition(|old| old.is(cues)).map(|at| self.left.remove(at));
        self.path.extend(found.clone());
        found.is_some()
    }
    fn settle(&mut self, raw: &Raw) {
        let mut places: Vec<Place> = raw.iter().map(|(place, _)| *place).collect();
        places.sort();
        let same = |old: &State, lead: bool| {
            let part = |place: &Place| lead || place.0 != ACTIVE;
            old.cues.iter().map(spot).filter(part).eq(places.iter().copied().filter(part))
        };
        let states = || self.path.iter().rev().chain(self.left.iter().rev());
        let Some(known) = states().find(|old| same(old, true)).or_else(|| states().find(|old| same(old, false))) else { return };
        self.labels.iter_mut().for_each(|label| label.place = None);
        let mut open: Vec<_> = raw.iter().collect();
        for (cue, id) in known.cues.iter().zip(&known.ids) {
            if let Some(at) = open.iter().position(|(place, _)| *place == spot(cue)) {
                let (place, name) = open.remove(at);
                self.labels[*id] = Label { place: Some(*place), name: name.clone() };
            }
        }
    }
    fn sync(&mut self, raw: Raw) {
        self.settle(&raw);
        let Some(now) = self.path.last() else { return };
        let mut met = vec![false; now.cues.len()];
        let (mut held, mut open) = (vec![], vec![]);
        for (n, (place, _)) in raw.iter().enumerate() {
            match (0..met.len()).find(|at| !met[*at] && self.labels[now.ids[*at]].place == Some(*place)) {
                Some(at) => {
                    met[at] = true;
                    held.push((now.ids[at], n));
                }
                None => open.push(n),
            }
        }
        for n in open {
            let place = raw[n].0;
            let own = (0..met.len()).find(|at| !met[*at] && spot(&now.cues[*at]) == place).map(|at| {
                met[at] = true;
                now.ids[at]
            });
            held.extend(own.or_else(|| self.labels.iter().rposition(|label| label.place == Some(place))).map(|id| (id, n)));
        }
        for (id, n) in held {
            self.labels[id] = Label { place: Some(raw[n].0), name: raw[n].1.clone() };
        }
        self.raw = Some(raw);
    }
    fn meet(&mut self, song: &V, last: Option<&V>) {
        let own = cues(song);
        match last {
            Some(last) if !self.back(&own) => self.step(own, carried(last, song), false),
            None => {
                self.start(rows(song).unwrap_or_else(|| own.clone()));
                self.sync(raw(song).unwrap_or_default());
                self.step(own, |at| at, false);
            }
            _ => {}
        }
        if let Some(raw) = raw(song).filter(|raw| self.raw.as_ref() != Some(raw)) {
            self.sync(raw);
        }
    }
    fn walk<'a>(rows: impl Iterator<Item = &'a V>) -> (Self, Option<&'a V>) {
        let (mut trail, mut last) = (Self::default(), None);
        for row in rows {
            let (old, new, action) = (&row["original"], &row["proposed"], row["action"].as_str().unwrap_or(""));
            trail.meet(old, last);
            let next = cues(new);
            if !["Undo", "Redo"].iter().any(|word| action.starts_with(word)) || !trail.back(&next) {
                let analyzed = ["Analyze", "Analyse"].iter().any(|word| action.starts_with(word));
                if let Some(both) = change(old, new).filter(|_| analyzed) {
                    trail.turn(both);
                }
                trail.step(next, carried(old, new), analyzed);
            }
            last = Some(new);
        }
        (trail, last)
    }
    fn end(mut self, base: &V, next: Vec<Cue>, shift: impl Fn(i64) -> i64) -> (Vec<Option<Place>>, Vec<String>) {
        if self.path.is_empty() {
            self.meet(base, None);
        }
        if !self.back(&next) {
            self.step(next, shift, false);
        }
        self.sync(raw(base).unwrap_or_else(|| cues(base).iter().map(|cue| (spot(cue), String::new())).collect()));
        let Some(now) = self.path.pop() else { return (vec![], vec![]) };
        let name = |id: usize, cue: &Cue| {
            let label = &self.labels[id];
            let other = self.turned.contains(&id) && label.place.is_some_and(|place| place.0 != cue.kind);
            if other && plain(&label.name) { String::new() } else { label.name.clone() }
        };
        now.ids.iter().zip(&now.cues).map(|(id, cue)| (self.labels[*id].place, name(*id, cue))).unzip()
    }
}

pub fn settle(rows: &[&V], base: &V, was: &[Cue], next: &[Cue]) -> Named {
    let spots = |cues: &[Cue], list: &[usize]| list.iter().map(|n| Spot { kind: cues[*n].kind, ms: cues[*n].ms, noted: false }).collect::<Vec<_>>();
    let all = |cues: &[Cue]| (0..cues.len()).collect::<Vec<_>>();
    if !noted(base) && !rows.iter().any(|row| noted(&row["original"])) {
        return Named { from: pairs::pair(&spots(was, &all(was)), &spots(next, &all(next))), names: vec![] };
    }
    let mut order = all(next);
    order.sort_by_key(|n| spot(&next[*n]));
    let (trail, _) = Trail::walk(rows.iter().copied());
    let (places, names) = trail.end(base, order.iter().map(|n| next[*n]).collect(), |at| at);
    let (mut out, mut used) = (Named { from: vec![None; next.len()], names: vec![String::new(); next.len()] }, vec![false; was.len()]);
    for ((n, place), name) in order.into_iter().zip(places).zip(names) {
        out.names[n] = name;
        out.from[n] = (0..was.len()).find(|at| !used[*at] && Some(spot(&was[*at])) == place);
        out.from[n].iter().for_each(|at| used[*at] = true);
    }
    let held: Vec<Place> = raw(base).into_iter().flatten().filter(|(_, name)| !name.is_empty()).map(|(place, _)| place).collect();
    let left: Vec<_> = (0..was.len()).filter(|at| !used[*at] && !held.contains(&spot(&was[*at]))).collect();
    let open: Vec<_> = (0..next.len()).filter(|n| out.from[*n].is_none()).collect();
    for (from, to) in pairs::pair(&spots(was, &left), &spots(next, &open)).into_iter().zip(open) {
        out.from[to] = from.map(|at| left[at]);
    }
    if held.is_empty() && out.names.iter().all(String::is_empty) {
        out.names.clear();
    }
    out
}

#[derive(Serialize, Debug, PartialEq)]
struct Entry {
    kind: u8,
    ms: i64,
    name: String,
}

#[derive(Deserialize)]
struct Song {
    #[serde(default)]
    rows: Vec<V>,
    base: V,
    now: V,
}

fn read(song: &Song) -> Vec<Entry> {
    let (trail, last) = Trail::walk(song.rows.iter());
    let next = cues(&song.now);
    let names = trail.end(&song.base, next.clone(), carried(last.unwrap_or(&song.base), &song.now)).1;
    next.into_iter().zip(names).map(|(cue, name)| Entry { kind: cue.kind, ms: cue.ms, name }).collect()
}

#[derive(Deserialize)]
struct Swap {
    #[serde(default)]
    rows: Vec<V>,
    base: V,
    now: V,
    next: V,
}

#[derive(Serialize, Debug, PartialEq)]
struct Lost {
    names: usize,
    loops: usize,
}

fn plain(name: &str) -> bool {
    name.is_empty() || matches!(name.as_bytes(), [b'A'..=b'H'])
}

fn lost(swap: Swap) -> Lost {
    let names = |song: &Song| read(song).iter().filter(|entry| !plain(&entry.name)).count();
    let loops = |song: &V| {
        let own = Loops::of(song);
        own.hot.len() + own.memory.len()
    };
    let loops = loops(&swap.now).saturating_sub(loops(&swap.next));
    let mut song = Song { rows: swap.rows, base: swap.base, now: swap.now };
    let had = names(&song);
    let now = std::mem::replace(&mut song.now, swap.next);
    song.rows.push(json!({"action": "Analyze", "original": now, "proposed": song.now}));
    Lost { names: had.saturating_sub(names(&song)), loops }
}

#[no_mangle]
pub unsafe extern "C" fn nu_cue_lost(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let input = std::slice::from_raw_parts(input, length);
    let made = std::panic::catch_unwind(|| serde_json::to_vec(&lost(serde_json::from_slice(input).ok()?)).ok());
    made.ok().flatten().map_or(std::ptr::null_mut(), |bytes| hand(bytes, size))
}

/// # Safety
/// input points to length readable bytes and size is writable. The result is null or
/// belongs to the caller, who releases it with nu_journal_release.
#[no_mangle]
pub unsafe extern "C" fn nu_cue_names(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let input = std::slice::from_raw_parts(input, length);
    let made = std::panic::catch_unwind(|| {
        let songs: BTreeMap<String, Song> = serde_json::from_slice(input).ok()?;
        serde_json::to_vec(&songs.iter().map(|(id, song)| (id, read(song))).collect::<BTreeMap<_, _>>()).ok()
    });
    made.ok().flatten().map_or(std::ptr::null_mut(), |bytes| hand(bytes, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(cues: &[(&str, f64, &str)]) -> V {
        on(cues, Some(cues))
    }
    fn on(cues: &[(&str, f64, &str)], raw: Option<&[(&str, f64, &str)]>) -> V {
        let hot: BTreeMap<_, _> = cues.iter().filter(|cue| cue.0 != "M").map(|cue| (cue.0, cue.1)).collect();
        let memory: Vec<_> = cues.iter().filter(|cue| cue.0 == "M").map(|cue| cue.1).collect();
        let raw = raw.map(|raw| raw.iter().map(|(slot, at, name)| json!({"kind": kind(slot).unwrap_or(0), "time_ms": ms(*at), "loop_time_ms": null, "comment": name})).collect::<Vec<_>>());
        json!({"bpm": 120.0, "first": 0.0, "hot": hot, "memory": memory, "rawCues": raw})
    }
    fn with(song: &V, fields: V) -> V {
        let mut next = song.clone();
        next.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        next
    }
    fn row(action: &str, old: &V, new: &V) -> V {
        json!({"action": action, "original": old, "proposed": new})
    }
    fn path(steps: &[(&str, V)]) -> Vec<V> {
        steps.windows(2).map(|pair| row(pair[1].0, &pair[0].1, &pair[1].1)).collect()
    }
    fn names(rows: &[V], base: &V, now: &V) -> Vec<(u8, i64, String)> {
        read(&Song { rows: rows.to_vec(), base: base.clone(), now: now.clone() }).into_iter().map(|cue| (cue.kind, cue.ms, cue.name)).collect()
    }
    fn is(found: Vec<(u8, i64, String)>, wanted: &[(u8, i64, &str)]) {
        assert_eq!(found.iter().map(|(kind, ms, name)| (*kind, *ms, name.as_str())).collect::<Vec<_>>(), wanted);
    }
    fn start() -> V {
        song(&[("C", 32., "drop"), ("E", 64., "Überløp 🎛"), ("M", 1., "in"), ("M", 32., ""), ("M", 64., "ラスト")])
    }

    #[test]
    fn a_cleared_cue_takes_its_name_along() {
        let a = start();
        let b = with(&a, json!({"hot": {"E": 64.}}));
        let c = with(&a, json!({"hot": {"C": 48., "E": 64.}}));
        let back = path(&[("", a.clone()), ("Clear C", b.clone()), ("Set C", c.clone())]);
        is(names(&back, &a, &c), &[(0, 1000, "in"), (0, 32000, ""), (0, 64000, "ラスト"), (3, 48000, ""), (6, 64000, "Überløp 🎛")]);
        let moved = path(&[("", a.clone()), ("Set C", c.clone())]);
        is(names(&moved, &a, &c)[3..].to_vec(), &[(3, 48000, "drop"), (6, 64000, "Überløp 🎛")]);
        let undone = path(&[("", a.clone()), ("Clear C", b.clone()), ("Set C", c), ("Undo", b), ("Undo", a.clone())]);
        is(names(&undone, &a, &a), &[(0, 1000, "in"), (0, 32000, ""), (0, 64000, "ラスト"), (3, 32000, "drop"), (6, 64000, "Überløp 🎛")]);
    }

    #[test]
    fn a_memory_removed_and_another_added_are_two_cues() {
        let a = start();
        let b = with(&a, json!({"memory": [32., 64.]}));
        let c = with(&a, json!({"memory": [2., 32., 64.]}));
        is(names(&path(&[("", a.clone()), ("Clear memory", b), ("Add memory", c.clone())]), &a, &c)[..3].to_vec(), &[(0, 2000, ""), (0, 32000, ""), (0, 64000, "ラスト")]);
        is(names(&path(&[("", a.clone()), ("Memory loop", c.clone())]), &a, &c)[..3].to_vec(), &[(0, 2000, "in"), (0, 32000, ""), (0, 64000, "ラスト")]);
    }

    #[test]
    fn another_letter_and_then_a_new_grid_keep_the_name() {
        let a = start();
        let b = with(&a, json!({"hot": {"F": 32., "E": 64.}}));
        let c = with(&a, json!({"first": 0.02, "hot": {"F": 32.02, "E": 64.02}, "memory": [1.02, 32.02, 64.02]}));
        let rows = path(&[("", a.clone()), ("Reassign C → F", b), ("Align beat", c.clone())]);
        is(names(&rows, &a, &c), &[(0, 1020, "in"), (0, 32020, ""), (0, 64020, "ラスト"), (6, 64020, "Überløp 🎛"), (7, 32020, "drop")]);
    }

    #[test]
    fn an_analysis_replaces_names_and_undo_brings_them_back_after_publish() {
        let a = start();
        let b = with(&a, json!({"hot": {"C": 40., "E": 64.}, "memory": [1., 40.]}));
        let rows = path(&[("", a.clone()), ("Analyze", b.clone())]);
        is(names(&rows, &a, &b), &[(0, 1000, "in"), (0, 40000, ""), (3, 40000, ""), (6, 64000, "Überløp 🎛")]);
        let sent = song(&[("C", 40., ""), ("E", 64., "Überløp 🎛"), ("M", 1., "in"), ("M", 40., "")]);
        let undone = with(&sent, json!({"hot": a["hot"], "memory": a["memory"]}));
        let rows = [rows[0].clone(), row("Undo", &sent, &undone)];
        is(names(&rows, &sent, &undone), &[(0, 1000, "in"), (0, 32000, ""), (0, 64000, "ラスト"), (3, 32000, "drop"), (6, 64000, "Überløp 🎛")]);
        let bare = |song: &V| with(song, json!({"rawCues": null}));
        let plain = bare(&with(&b, json!({"hot": {"C": 40.}, "memory": [40.]})));
        let gone = path(&[("", a.clone()), ("Analyze", plain.clone())]);
        let rows = [gone[0].clone(), row("Undo", &plain, &bare(&a))];
        is(names(&rows, &plain, &bare(&a)), &[(0, 1000, "in"), (0, 32000, ""), (0, 64000, "ラスト"), (3, 32000, "drop"), (6, 64000, "Überløp 🎛")]);
    }

    #[test]
    fn the_present_name_in_rekordbox_wins() {
        let a = start();
        let b = with(&a, json!({"hot": {"C": 33., "E": 64.}}));
        let rows = path(&[("", a.clone()), ("Set C", b.clone())]);
        let renamed = song(&[("C", 32., "main"), ("E", 64., ""), ("M", 1., "in"), ("M", 32., "new"), ("M", 64., "ラスト")]);
        is(names(&rows, &renamed, &b), &[(0, 1000, "in"), (0, 32000, "new"), (0, 64000, "ラスト"), (3, 33000, "main"), (6, 64000, "")]);
        let sent = song(&[("C", 33., "later"), ("E", 64., ""), ("M", 1., "in"), ("M", 32., ""), ("M", 64., "ラスト")]);
        let undone = with(&sent, json!({"hot": a["hot"]}));
        is(names(&[rows[0].clone(), row("Undo", &sent, &undone)], &sent, &undone)[3..].to_vec(), &[(3, 32000, "later"), (6, 64000, "")]);
        let none = on(&[("C", 32., ""), ("E", 64., "")], None);
        let moved = with(&none, json!({"hot": {"C": 33., "E": 64.}}));
        is(names(&path(&[("", with(&none, json!({"rawCues": a["rawCues"]}))), ("Set C", moved.clone())]), &none, &moved), &[(3, 33000, ""), (6, 64000, "")]);
    }

    #[test]
    fn a_name_stays_with_the_cue_that_moved_to_another_letter() {
        let a = start();
        let b = with(&a, json!({"hot": {"F": 32., "E": 64.}}));
        let c = with(&a, json!({"hot": {"C": 32., "F": 32., "E": 64.}}));
        let rows = path(&[("", a.clone()), ("Reassign C → F", b), ("Set C", c.clone())]);
        is(names(&rows, &a, &c)[3..].to_vec(), &[(3, 32000, ""), (6, 64000, "Überløp 🎛"), (7, 32000, "drop")]);
        let spots = |cues: &V| super::cues(cues);
        let past: Vec<&V> = rows.iter().collect();
        let held = settle(&past, &a, &spots(&a), &spots(&c));
        assert_eq!(held.from, [Some(0), Some(1), Some(2), None, Some(4), Some(3)]);
        assert_eq!(held.names, ["in", "", "ラスト", "", "Überløp 🎛", "drop"]);
    }

    #[test]
    fn an_undo_told_before_the_library_was_read_moves_the_same_rows_back() {
        let a = start();
        let b = with(&a, json!({"hot": {"C": 33., "E": 64.}, "memory": [1., 33., 65.]}));
        let sent = song(&[("C", 33., "drop"), ("E", 64., "Überløp 🎛"), ("M", 1., "in"), ("M", 33., ""), ("M", 65., "ラスト")]);
        let rows = path(&[("", a.clone()), ("Set C", b), ("Undo", a.clone())]);
        let held = settle(&rows.iter().collect::<Vec<_>>(), &sent, &cues(&sent), &cues(&a));
        assert_eq!(held.from, [Some(0), Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(held.names, ["in", "", "ラスト", "drop", "Überløp 🎛"]);
    }

    #[test]
    fn cues_that_took_the_place_of_another_keep_their_own_names() {
        let a = song(&[("M", 10., "x"), ("M", 20., "y")]);
        let (b, c) = (with(&a, json!({"memory": [20., 30.]})), with(&a, json!({"memory": [10., 30.]})));
        let rows = path(&[("", a.clone()), ("Memory loop", b), ("Memory loop", c)]);
        let sent = song(&[("M", 10., "y"), ("M", 30., "x")]);
        let d = with(&sent, json!({"memory": [10., 31.]}));
        is(names(&[&rows[..], &[row("Memory loop", &sent, &d)]].concat(), &sent, &d), &[(0, 10000, "y"), (0, 31000, "x")]);
        let back = with(&sent, json!({"memory": a["memory"]}));
        let undone = [&rows[..], &[row("Undo", &sent, &back)]].concat();
        is(names(&undone, &sent, &back), &[(0, 10000, "x"), (0, 20000, "y")]);
        let held = settle(&undone.iter().collect::<Vec<_>>(), &sent, &cues(&sent), &cues(&a));
        assert_eq!(held.from, [Some(1), Some(0)]);
    }

    #[test]
    fn an_active_loop_that_moved_a_little_stays_the_same_row() {
        let mut a = song(&[("C", 32., "hook")]);
        a["rawCues"].as_array_mut().unwrap().push(json!({"kind": 4, "time_ms": 50000, "loop_time_ms": 58000, "comment": "loop"}));
        let b = with(&a, json!({"cueLoops": {"hot": {}, "memory": [], "active": {"at": 51., "end": 59., "beats": 16.}}}));
        let rows = path(&[("", a.clone()), ("Active loop", b.clone())]);
        let held = settle(&rows.iter().collect::<Vec<_>>(), &a, &cues(&a), &cues(&b));
        assert_eq!((held.from, held.names), (vec![Some(0), Some(1)], vec!["hook".into(), "loop".into()]));
    }

    #[test]
    fn a_song_without_names_pairs_as_before() {
        let a = on(&[("C", 32., ""), ("M", 1., "")], None);
        let b = with(&a, json!({"hot": {"C": 33.}}));
        let rows = path(&[("", a.clone()), ("Set C", b.clone())]);
        let past: Vec<&V> = rows.iter().collect();
        assert_eq!(settle(&past, &a, &cues(&a), &cues(&b)), Named { from: vec![Some(0), Some(1)], names: vec![] });
    }

    #[test]
    fn loops_and_twins_keep_their_names() {
        let mut a = song(&[("C", 32., "hook"), ("M", 4., "one"), ("M", 4., "two")]);
        let lead = json!({"kind": 4, "time_ms": 32000, "loop_time_ms": 40000, "comment": "loop"});
        a["rawCues"].as_array_mut().unwrap().push(lead);
        let b = with(&a, json!({"cueLoops": {"hot": {"C": {"end": 36., "beats": 8.}}, "memory": [], "active": {"at": 32., "end": 36., "beats": 8.}}}));
        let c = with(&a, json!({"cueLoops": {"hot": {}, "memory": [], "active": {"at": 60., "end": 64., "beats": 8.}}}));
        let d = with(&a, json!({"cueLoops": {"hot": {}, "memory": [], "active": null}}));
        let all = |name| [(0, 4000, "one"), (0, 4000, "two"), (3, 32000, "hook"), (4, 32000, name)];
        is(names(&path(&[("", a.clone()), ("Loop C", b.clone())]), &a, &b), &all("loop"));
        is(names(&path(&[("", a.clone()), ("Active loop", c.clone())]), &a, &c)[3..].to_vec(), &[(4, 60000, "")]);
        is(names(&path(&[("", a.clone()), ("Clear loop", d.clone())]), &a, &d), &all("")[..3]);
        is(names(&path(&[("", a.clone()), ("Clear loop", d), ("Undo", a.clone())]), &a, &a), &all("loop"));
    }

    #[test]
    fn replacing_cues_counts_the_names_and_loops_that_go() {
        let a = start();
        let b = with(&a, json!({"hot": {"A": 4., "E": 64.}, "memory": [4., 64.]}));
        let count = |rows: &[V], now: &V, next: &V| lost(Swap { rows: rows.to_vec(), base: a.clone(), now: now.clone(), next: next.clone() });
        assert_eq!(count(&[], &a, &b), Lost { names: 2, loops: 0 });
        assert_eq!(count(&[], &a, &a), Lost { names: 0, loops: 0 });
        let none = json!({"cueLoops": {"hot": {}, "memory": [], "active": null}});
        let looped = with(&a, json!({"cueLoops": {"hot": {"C": {"end": 40., "beats": 16.}}, "memory": [{"at": 1., "end": 2., "beats": 4.}], "active": null}}));
        assert_eq!(count(&[row("Loop C", &a, &looped)], &looped, &with(&b, none.clone())), Lost { names: 2, loops: 2 });
        let lettered = song(&[("C", 32., "C"), ("D", 64., "")]);
        assert_eq!(lost(Swap { rows: vec![], base: lettered.clone(), now: lettered.clone(), next: with(&lettered, json!({"hot": {}})) }), Lost { names: 0, loops: 0 });
        let mut size = 0;
        assert!(unsafe { nu_cue_lost(b"{}".as_ptr(), 2, &mut size) }.is_null());
    }

    #[test]
    fn the_answer_holds_every_song() {
        let a = start();
        let b = with(&a, json!({"hot": {"C": 33., "E": 64.}}));
        let input = serde_json::to_vec(&json!({"7": {"rows": path(&[("", a.clone()), ("Set C", b.clone())]), "base": a, "now": b}})).unwrap();
        let mut size = 0;
        let found: V = unsafe {
            let made = nu_cue_names(input.as_ptr(), input.len(), &mut size);
            let found = serde_json::from_slice(std::slice::from_raw_parts(made, size)).unwrap();
            crate::journal::nu_journal_release(made, size);
            found
        };
        assert_eq!(found["7"][3], json!({"kind": 3, "ms": 33000, "name": "drop"}));
        assert!(unsafe { nu_cue_names(b"x".as_ptr(), 1, &mut size) }.is_null());
    }

    #[test]
    fn a_name_follows_its_cue_to_the_letter_of_the_next_profile() {
        let old = song(&[("C", 64.0, "Main"), ("F", 144.0, "Rest"), ("D", 176.0, "D"), ("E", 208.0, "Second"), ("M", 208.0, "m")]);
        let next = on(&[("C", 64.0, ""), ("D", 144.0, ""), ("E", 176.0, ""), ("F", 208.0, ""), ("M", 208.0, "")], None);
        let names = |song: &Song| read(song).into_iter().map(|entry| (entry.kind, entry.name)).collect::<Vec<_>>();
        let made = Song { rows: vec![row("Analyze", &old, &next)], base: old.clone(), now: next.clone() };
        let own = |list: &[(u8, &str)]| list.iter().map(|(kind, name)| (*kind, name.to_string())).collect::<Vec<_>>();
        assert_eq!(names(&made), own(&[(0, "m"), (3, "Main"), (5, "Rest"), (6, ""), (7, "Second")]));
        assert_eq!(lost(Swap { rows: vec![], base: old.clone(), now: old.clone(), next: next.clone() }), Lost { names: 0, loops: 0 });
        let undone = Song { rows: vec![row("Analyze", &old, &next), row("Undo", &next, &old)], base: old.clone(), now: old.clone() };
        assert_eq!(names(&undone), names(&Song { rows: vec![], base: old.clone(), now: old.clone() }));
        let by_hand = Song { rows: vec![row("Set F", &old, &next)], base: old.clone(), now: next };
        assert_ne!(names(&by_hand), names(&made));
    }
}
