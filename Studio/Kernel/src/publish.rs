use crate::cuenames;
use crate::cuetrail;
use crate::journal::{fold, hand, settle};
use crate::keynames::KeyNames;
use crate::keys::nu_studio_camelot;
use crate::loops::Loops;
use crate::pairs::{self, Spot};
use crate::section::pink;
use crate::tints::Picks;
use serde::Deserialize;
use serde_json::{json, Map, Value as V};
use std::{
    cell::LazyCell,
    collections::{HashMap, HashSet},
    io::Read,
    path::{Path, PathBuf},
};

const HALF: f64 = 0.51;
const NEAR: f64 = 0.002;
const MEMORY: char = 'M';
const ACTIVE: char = 'L';
const PERSONAL: char = 'G';

const HELD: &str = "Rekordbox has another value";
const REPLACED: &str = "The file was replaced";
const ODD: &str = "Has cues only Rekordbox understands";
const GONE: &str = "The audio file is missing";
const LOCKED: &str = "The beatgrid is locked in Rekordbox";
const UNMEASURED: &str = "Rekordbox has no length for this track";
const FLAC: &str = "The FLAC file cannot be read";
const DAY: &str = "The release date needs a day";
const LOOSE: &str = "The album artist needs an album";
const END: &str = "A cue lies outside the track";
const LONG: &str = "A loop ends after the track";
const TEMPO: &str = "The track has no steady grid";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cue {
    slot: char,
    ms: i64,
    code: u8,
    end: i64,
    size: u32,
    active: bool,
}

impl Cue {
    fn new(slot: char, ms: i64, code: u8) -> Self {
        Self { slot, ms, code, end: 0, size: 0, active: false }
    }
    fn entry(&self, code: bool) -> V {
        let mut out = vec![json!(self.slot), json!(self.ms)];
        out.extend(code.then(|| json!(self.code)));
        if self.end > 0 {
            out.extend([json!(self.end), json!(self.size), json!(self.active)]);
        }
        V::Array(out)
    }
}

#[derive(Default)]
pub struct Home {
    first: Vec<(Cue, bool)>,
    hot: HashSet<char>,
    memory: HashSet<i64>,
    looped: bool,
    key: String,
}

fn ms(at: f64) -> i64 {
    (at * 1000.).round().max(0.) as i64
}

fn letter(slot: &str) -> Option<char> {
    let mut all = slot.chars();
    all.next().filter(|c| ('A'..='H').contains(c) && all.next().is_none())
}

fn picks(track: &V) -> Picks {
    Picks::deserialize(&track["cueColors"]).unwrap_or_default()
}

fn hot(track: &V) -> Vec<(char, f64)> {
    track["hot"].as_object().into_iter().flatten().filter_map(|(slot, at)| Some((letter(slot)?, at.as_f64()?))).collect()
}

fn near(list: &[f64], at: f64) -> bool {
    list.iter().any(|t| (t - at).abs() < NEAR)
}

fn times(track: &V, field: &str) -> Vec<f64> {
    track[field].as_array().into_iter().flatten().filter_map(V::as_f64).collect()
}

fn lit(track: &V) -> HashSet<char> {
    pink(track).as_array().into_iter().flatten().filter_map(|slot| letter(slot.as_str()?)).collect()
}

fn kind(slot: char) -> i64 {
    match slot {
        MEMORY => 0,
        ACTIVE => 4,
        _ => slot as i64 - 64 + i64::from(slot > 'C'),
    }
}

fn point(slot: char, cue: &V) -> Option<Cue> {
    let field = if [MEMORY, ACTIVE].contains(&slot) { "color_id" } else { "color_code" };
    let (at, part) = (cue["time_ms"].as_i64()?, |name: &str| cue[name].as_u64().unwrap_or(0) as u32);
    let end = cue["loop_time_ms"].as_i64().filter(|end| *end > at).unwrap_or(0);
    let (size, active) = if end > 0 { (part("loop_numerator") << 16 | part("loop_denominator"), cue["active_loop"] == true) } else { (0, false) };
    Some(Cue { slot, ms: at, code: cue[field].as_u64()? as u8, end, size, active })
}

fn raw(track: &V, slot: char, at: i64) -> Option<Cue> {
    let kind = kind(slot);
    point(slot, track["rawCues"].as_array()?.iter().find(|cue| cue["kind"] == kind && cue["time_ms"] == at)?)
}

fn held(track: &V) -> Option<Vec<Cue>> {
    let slot = |kind: i64| [MEMORY, ACTIVE].into_iter().chain('A'..='H').find(|slot| self::kind(*slot) == kind);
    let known = track["rawCues"].as_array()?.iter().filter_map(|cue| Some((slot(cue["kind"].as_i64()?)?, cue)));
    let mut out: Vec<Cue> = known.map(|(slot, cue)| point(slot, cue)).collect::<Option<_>>()?;
    out.sort();
    Some(out)
}

fn count(size: u32) -> f64 {
    pairs::beats((size >> 16) as u16, size as u16)
}

fn sized(beats: f64) -> u32 {
    let (up, down) = pairs::sized(beats);
    u32::from(up) << 16 | u32::from(down)
}

fn plain(slot: char, pink: bool) -> u8 {
    match (slot == MEMORY, pink) {
        (true, true) => 1,
        (true, false) => 7,
        (false, true) => 45,
        (false, false) => 1,
    }
}

fn odd(slot: char, code: u8) -> bool {
    code != plain(slot, true) && code != plain(slot, false)
}

impl Home {
    pub fn new<'a>(states: impl Iterator<Item = &'a V>) -> Self {
        let mut home = Self::default();
        for (n, state) in states.enumerate() {
            if n == 0 {
                home.key = text(state, "key").into();
                let (lit, sung) = (lit(state), times(state, "pinkMemory"));
                home.first = actual(state).into_iter().map(|cue| (cue, if cue.slot == MEMORY { near(&sung, cue.ms as f64 / 1000.) } else { lit.contains(&cue.slot) })).collect();
            }
            home.looped |= !state["cueLoops"].is_null();
            let picked = picks(state);
            let manual = state["manualColors"].as_object().into_iter().flatten().map(|(slot, _)| slot);
            home.hot.extend(picked.hot.keys().chain(manual).filter_map(|slot| letter(slot)));
            home.memory.extend(picked.memory.iter().map(|mark| ms(mark.at)));
        }
        home
    }
    fn touched(&self, slot: char, at: i64) -> bool {
        if slot == MEMORY { self.memory.contains(&at) } else { self.hot.contains(&slot) }
    }
    fn code(&self, slot: char, at: i64, pink: bool) -> Option<u8> {
        self.first.iter().find(|(cue, was)| cue.slot == slot && cue.ms == at && *was == pink)
            .or_else(|| self.first.iter().find(|(cue, _)| slot != MEMORY && cue.slot == slot && self.hot.contains(&slot) && odd(slot, cue.code)))
            .map(|(cue, _)| cue.code)
    }
}

fn actual(base: &V) -> Vec<Cue> {
    let (lit, sung) = (lit(base), times(base, "pinkMemory"));
    let hot = hot(base).into_iter().map(|(slot, at)| (slot, ms(at), lit.contains(&slot)));
    let memory = times(base, "memory").into_iter().map(|at| (MEMORY, ms(at), near(&sung, at)));
    let mut out: Vec<Cue> = hot.chain(memory).map(|(slot, at, pink)| raw(base, slot, at).unwrap_or(Cue::new(slot, at, plain(slot, pink)))).collect();
    let active = base["rawCues"].as_array().into_iter().flatten().rev().filter(|cue| cue["kind"] == kind(ACTIVE)).find_map(|cue| point(ACTIVE, cue));
    out.extend(active.filter(|cue| cue.end > 0));
    out.sort();
    out
}

fn loops(base: &V, new: &V, home: &Home) -> Loops {
    if home.looped || !new["cueLoops"].is_null() { Loops::of(new) } else { shown(base, new) }
}

fn shown(base: &V, new: &V) -> Loops {
    if base["rawCues"].is_null() {
        return Loops::default();
    }
    Loops::raw(&json!({"hot": new["hot"], "memory": new["memory"], "rawCues": base["rawCues"]}))
}

pub fn restored(base: &V, new: &V, home: &Home) -> Option<Loops> {
    if !home.looped || !new["cueLoops"].is_null() {
        return None;
    }
    Some(Loops::raw(new)).filter(|own| *own != shown(base, new))
}

fn stretch(out: &mut Vec<Cue>, loops: &Loops, now: &[Cue], home: &Home) {
    let known: Vec<Cue> = now.iter().chain(home.first.iter().map(|(cue, _)| cue)).filter(|cue| cue.end > 0).copied().collect();
    let size = |slot: char, beats: f64| known.iter().find(|cue| cue.slot == slot && (count(cue.size) - beats).abs() < 1e-6).map_or_else(|| sized(beats), |cue| cue.size);
    for cue in out.iter_mut().filter(|cue| cue.slot != MEMORY) {
        if let Some(span) = loops.hot.get(&cue.slot.to_string()).filter(|span| ms(span.end) > cue.ms) {
            (cue.end, cue.size) = (ms(span.end), size(cue.slot, span.beats));
        }
    }
    for mark in &loops.memory {
        let far = |cue: &Cue| (cue.ms - ms(mark.at)).abs();
        let cue = out.iter_mut().filter(|cue| cue.slot == MEMORY && cue.end == 0 && far(cue) <= 2).min_by_key(|cue| far(cue));
        if let Some(cue) = cue.filter(|cue| ms(mark.end) > cue.ms) {
            (cue.end, cue.size) = (ms(mark.end), size(MEMORY, mark.beats));
        }
    }
    let Some(mark) = loops.active.filter(|mark| ms(mark.end) > ms(mark.at)) else { return };
    let mut lead = Cue { end: ms(mark.end), size: size(ACTIVE, mark.beats), active: true, ..Cue::new(ACTIVE, ms(mark.at), 0) };
    let fits = |cue: &Cue| cue.end > 0 && (cue.ms - lead.ms).abs() <= 1 && (cue.end - lead.end).abs() <= 1;
    let own = now.iter().find(|cue| cue.slot == ACTIVE);
    let first = || home.first.iter().map(|(cue, _)| cue);
    let returns = home.looped && !first().any(|cue| cue.slot == ACTIVE) && out.iter().any(|cue| fits(cue) && first().any(|was| was.active && was.slot == cue.slot));
    let stays = !returns && own.map_or_else(|| now.iter().any(|cue| cue.active && fits(cue)), fits);
    if stays {
        for cue in out.iter_mut() {
            cue.active = now.iter().any(|was| was.active && (was.slot, was.ms, was.end) == (cue.slot, cue.ms, cue.end));
        }
    }
    if own.is_none() || !stays {
        if out.iter().any(|cue| cue.active && fits(cue)) {
            return;
        }
        if let Some(cue) = out.iter_mut().find(|cue| fits(cue) && known.iter().any(|was| was.slot == cue.slot && was.active)) {
            cue.active = true;
            return;
        }
    }
    lead.code = known.iter().find(|cue| cue.slot == ACTIVE).map_or(0, |cue| cue.code);
    out.push(lead);
}

fn pair(now: &[Cue], next: &[Cue]) -> Vec<Option<usize>> {
    let spots = |cues: &[Cue]| cues.iter().map(|cue| Spot { kind: kind(cue.slot) as u8, ms: cue.ms, noted: false }).collect::<Vec<_>>();
    pairs::pair(&spots(now), &spots(next))
}

fn wanted(base: &V, new: &V, home: &Home) -> Vec<Cue> {
    let (now, before) = (actual(base), (lit(base), times(base, "pinkMemory")));
    let (lit, sung, picks) = (lit(new), times(new, "pinkMemory"), picks(new));
    let kept = |slot: char, at: i64| now.iter().find(|cue| cue.slot == slot && cue.ms == at).map(|cue| cue.code);
    let listed = |slot: &str| new["pinkHot"].as_array().is_some_and(|list| list.iter().any(|v| v == slot));
    let guarded = base["protected"] == true && new["protected"] != true;
    let mut out = vec![];
    for (slot, at) in hot(new) {
        let (name, at) = (slot.to_string(), ms(at));
        let own = picks.hot.get(&name).copied().or_else(|| new["manualColors"][&name].as_bool().map(|pink| plain(slot, pink)));
        let pink = lit.contains(&slot);
        let stays = !home.touched(slot, at) && (slot == PERSONAL || pink == before.0.contains(&slot) || guarded && listed(&name) == before.0.contains(&slot));
        out.push((slot, at, own.or_else(|| kept(slot, at).filter(|_| stays)).or_else(|| home.code(slot, at, pink)), pink));
    }
    for time in times(new, "memory") {
        let (at, pink) = (ms(time), near(&sung, time));
        let stays = !home.touched(MEMORY, at) && pink == near(&before.1, at as f64 / 1000.);
        out.push((MEMORY, at, picks.memory(time).or_else(|| kept(MEMORY, at).filter(|_| stays)).or_else(|| home.code(MEMORY, at, pink)), pink));
    }
    if base["protected"] == true || new["protected"] == true {
        let next: Vec<Cue> = out.iter().map(|(slot, at, ..)| Cue::new(*slot, *at, 0)).collect();
        let was: Vec<_> = now.iter().map(|cue| (*cue, if cue.slot == MEMORY { near(&before.1, cue.ms as f64 / 1000.) } else { before.0.contains(&cue.slot) })).collect();
        for old in [&was, &home.first] {
            let from = pair(&old.iter().map(|(cue, _)| *cue).collect::<Vec<_>>(), &next);
            for ((_, _, code, pink), from) in out.iter_mut().zip(from) {
                let from = from.map(|at| old[at]).filter(|(cue, was)| was == pink && !home.touched(cue.slot, cue.ms));
                *code = code.or(from.map(|(cue, _)| cue.code));
            }
        }
    }
    let mut out = out.into_iter().map(|(slot, at, code, pink)| Cue::new(slot, at, code.unwrap_or(plain(slot, pink)))).collect();
    stretch(&mut out, &loops(base, new, home), &now, home);
    out.sort();
    out
}

fn tempo(track: &V) -> i64 {
    (track["bpm"].as_f64().unwrap_or(0.) * 100.).round() as i64
}

fn bent(new: &V) -> bool {
    !new["beats"].is_null()
}

fn gridless(track: &V) -> bool {
    track["gridless"] == true
}

fn same_grid(base: &V, new: &V) -> bool {
    if bent(new) {
        return base["beats"] == new["beats"];
    }
    let bpm = tempo(new);
    if gridless(new) || gridless(base) {
        return gridless(new) || bpm <= 0;
    }
    if bpm != tempo(base) {
        return false;
    }
    let (Some(a), Some(b)) = (base["first"].as_f64(), new["first"].as_f64()) else { return base["first"] == new["first"] };
    if bpm <= 0 {
        return true;
    }
    let bar = 24_000_000. / bpm as f64;
    let gap = ((b - a) * 1000.).rem_euclid(bar);
    gap.min(bar - gap) <= HALF
}

fn camelot(track: &V) -> (u8, String) {
    let text = track["key"].as_str().unwrap_or("");
    let code = if text.is_empty() { 0 } else { unsafe { nu_studio_camelot(text.as_ptr(), text.len(), 0) } };
    (code, if code == 0 { text.into() } else { format!("{}{}", (code - 1) % 12 + 1, if code > 12 { 'B' } else { 'A' }) })
}

pub fn lands(group: &str, base: &V, new: &V, home: &Home) -> bool {
    match group {
        "cues" => same_grid(base, new) && actual(base) == wanted(base, new, home),
        "key" => camelot(base) == camelot(new),
        "color" => base["color"].as_i64() == new["color"].as_i64(),
        _ => false,
    }
}

pub fn recolored(base: &V, old: &V, home: &Home) -> bool {
    let (now, before) = (actual(base), wanted(old, old, home));
    let looped = |cues: &[Cue]| cues.iter().filter(|cue| cue.end > 0).map(|cue| Cue { code: 0, ..*cue }).collect::<Vec<_>>();
    home.looped && looped(&now) != looped(&before) || now.iter().any(|cue| {
        home.touched(cue.slot, cue.ms) && before.iter().any(|was| was.slot == cue.slot && was.ms == cue.ms && was.code != cue.code)
    })
}

pub fn list_id(id: &str) -> u32 {
    let hash = id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    let short = (hash ^ hash >> 32) as u32 & 0x0fff_ffff;
    if short < 100 { short + 100 } else { short }
}

fn file_grid(path: &Path) -> Option<(u32, bool)> {
    let data = std::fs::read(path).ok()?;
    let word = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize);
    let mut at = word(4)?;
    while data.get(at..at + 4)? != b"PQTZ" {
        at += word(at + 8).filter(|size| *size >= 12)?;
    }
    let (head, count) = (word(at + 4)?, word(at + 20)?);
    let beats = data.get(at + head..at + head + count * 8)?;
    let last = beats.chunks_exact(8).last()?;
    let steady = beats.chunks_exact(8).all(|beat| beat[2..4] == last[2..4]);
    Some((u32::from_be_bytes(last[4..8].try_into().ok()?), steady))
}

fn beats(first: f64, bpm: i64, end: f64) -> Vec<(u8, i64)> {
    let (step, anchor) = (6_000_000. / bpm as f64, first * 1000.);
    let start = (-anchor / step).floor() as i64;
    (start..).map(|i| (i, (anchor + i as f64 * step).round())).skip_while(|(_, time)| *time < 0.).take_while(|(_, time)| *time < end)
        .map(|(i, time)| (i.rem_euclid(4) as u8 + 1, time as i64)).collect()
}

fn flac(path: &Path) -> bool {
    let mut head = [0; 4];
    std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut head)).is_ok() && head == *b"fLaC"
}

fn cues(past: &[&V], base: &V, new: &V, home: &Home, out: &mut Map<String, V>) -> Result<(), &'static str> {
    let path = base["path"].as_str().unwrap_or("");
    let (now, next, bpm) = (actual(base), wanted(base, new, home), tempo(new));
    let length = base["duration"].as_f64().filter(|own| *own > 0.).map_or(f64::INFINITY, |own| own * 1000.);
    if now != next {
        if base["protected"] == true && held(base).unwrap_or_default() != wanted(base, base, &Home::default()) {
            return Err(ODD);
        }
        let still = |cue: &Cue| now.iter().any(|was| (was.slot, was.ms, was.end) == (cue.slot, cue.ms, cue.end));
        if path.to_lowercase().ends_with(".flac") && !next.iter().all(still) && !flac(Path::new(path)) {
            return Err(FLAC);
        }
        if next.iter().any(|cue| cue.ms as f64 >= length + 1000.) || next.iter().filter(|cue| cue.slot == MEMORY).count() > 10.max(now.iter().filter(|cue| cue.slot == MEMORY).count()) {
            return Err(END);
        }
        if next.iter().any(|cue| cue.end as f64 >= length + 1000. && !now.iter().any(|was| (was.slot, was.ms, was.end) == (cue.slot, cue.ms, cue.end))) {
            return Err(LONG);
        }
    }
    if bent(new) {
        return Err("This changing grid stays in NU CRATE");
    }
    if !same_grid(base, new) {
        if base["gridLocked"] == true {
            return Err(LOCKED);
        }
        if !base["varies"].is_null() {
            return Err(TEMPO);
        }
        let first = new["first"].as_f64().filter(|first| first.is_finite() && first.abs() * 1000. < length).ok_or(TEMPO)?;
        if !(2000..=40000).contains(&bpm) {
            return Err(TEMPO);
        }
        let last = match file_grid(Path::new(text(base, "anlz"))).filter(|_| !gridless(base)) {
            Some((last, true)) => last,
            Some(_) => return Err(TEMPO),
            None if !Path::new(path).is_file() => return Err(GONE),
            None if !length.is_finite() => return Err(UNMEASURED),
            None => {
                out.insert("fresh".into(), json!(true));
                0
            }
        };
        out.insert("beats".into(), json!(beats(first, bpm, Some(length).filter(|own| own.is_finite()).unwrap_or(0.).max(f64::from(last) + 1.))));
        out.insert("bpm".into(), json!([tempo(base), bpm]));
    }
    if now != next {
        let spots = |cues: &[Cue]| cues.iter().map(|cue| cuenames::Cue { kind: kind(cue.slot) as u8, ms: cue.ms, end: cue.end }).collect::<Vec<_>>();
        let held = cuetrail::settle(past, base, &spots(&now), &spots(&next));
        let mut change = json!({
            "was": now.iter().map(|cue| cue.entry(false)).collect::<Vec<_>>(),
            "now": next.iter().map(|cue| cue.entry(true)).collect::<Vec<_>>(),
            "from": held.from,
        });
        if !held.names.is_empty() {
            change["names"] = json!(held.names);
        }
        out.insert("cues".into(), change);
    }
    Ok(())
}

fn text<'a>(track: &'a V, field: &str) -> &'a str {
    track[field].as_str().unwrap_or("")
}

fn titled(track: &V) -> &str {
    let (title, path) = (text(track, "title"), Path::new(text(track, "path")));
    let shown = track["untitled"] == true && path.file_stem().or(Some(path.as_os_str())).is_some_and(|name| name.to_string_lossy() == title);
    if shown { "" } else { title }
}

fn place(group: &'static str, past: &[&V], base: &V, new: &V, home: &Home, names: &dyn Fn(u8) -> Option<String>, out: &mut Map<String, V>) -> Result<(), &'static str> {
    match group {
        "cues" => return cues(past, base, new, home, out),
        "title" => {
            if titled(base) != titled(new) {
                out.insert(group.into(), json!([titled(base), titled(new)]));
            }
        }
        "artist" | "genre" | "comment" | "album" | "albumArtist" | "remixer" | "label" | "originalArtist" | "composer" | "lyricist"
        | "subtitle" | "isrc" => {
            if text(base, group) != text(new, group) {
                out.insert(group.into(), json!([text(base, group), text(new, group)]));
            }
        }
        "released" => {
            let date = text(new, group);
            if !(date.is_empty() || date.len() == 10) {
                return Err(DAY);
            }
            if text(base, group) != date {
                out.insert(group.into(), json!([text(base, group), date]));
            }
        }
        "key" => {
            let ((was, _), (code, plain)) = (camelot(base), camelot(new));
            if was != code {
                let own = text(new, group);
                out.insert(group.into(), json!([text(base, group), if own == home.key { own.into() } else { names(code).unwrap_or(plain) }]));
            }
        }
        "rating" | "year" | "track" | "disc" => {
            let (was, now) = (base[group].as_i64().unwrap_or(0), new[group].as_i64().unwrap_or(0));
            if was != now {
                out.insert(group.into(), json!([was, now]));
            }
        }
        "color" => {
            let (was, now) = (base[group].as_i64().unwrap_or(0), new[group].as_i64().unwrap_or(0));
            if was != now {
                out.insert(group.into(), json!([was, now]));
            }
        }
        _ => {}
    }
    Ok(())
}

#[derive(Deserialize)]
struct Shelf {
    id: String,
    name: String,
    parent: String,
    kind: i64,
    ids: Vec<String>,
}

#[derive(Deserialize)]
struct Request {
    history: Vec<V>,
    bases: Vec<V>,
    #[serde(default)]
    custom: Vec<Shelf>,
    #[serde(default)]
    shelves: Vec<Shelf>,
    only: Option<HashSet<String>>,
    #[serde(default)]
    keys: HashMap<String, i64>,
    #[serde(default)]
    fresh: Vec<String>,
    home: Option<PathBuf>,
    table: Option<PathBuf>,
}

fn lists(request: &Request) -> Vec<V> {
    let ours: HashMap<&str, &Shelf> = request.custom.iter().map(|shelf| (shelf.id.as_str(), shelf)).collect();
    let theirs: HashMap<&str, &Shelf> = request.shelves.iter().map(|shelf| (shelf.id.as_str(), shelf)).collect();
    let mut wanted: Vec<&Shelf> = vec![];
    for shelf in request.custom.iter().rev().filter(|shelf| shelf.kind == 0 && !shelf.ids.is_empty()) {
        let (mut path, mut next) = (vec![shelf], shelf.parent.as_str());
        while let Some(folder) = ours.get(next).filter(|folder| folder.kind == 1 && path.len() < 10) {
            path.push(folder);
            next = &folder.parent;
        }
        wanted.extend(path.into_iter().rev());
    }
    let mut seen = HashSet::new();
    wanted.into_iter().filter(|shelf| seen.insert(shelf.id.as_str())).filter_map(|shelf| {
        let id = list_id(&shelf.id).to_string();
        let parent = match ours.get(shelf.parent.as_str()) {
            Some(folder) if folder.kind == 1 => list_id(&folder.id).to_string(),
            _ => theirs.get(shelf.parent.as_str()).filter(|folder| folder.kind == 1).map_or("root".into(), |folder| folder.id.clone()),
        };
        let twin = theirs.get(id.as_str());
        if twin.is_some_and(|twin| twin.name == shelf.name && (shelf.kind == 1 || twin.ids == shelf.ids)) {
            return None;
        }
        let was = twin.map(|twin| json!({"name": twin.name, "ids": twin.ids}));
        let left = twin.map_or(0, |twin| {
            let mut count: HashMap<&str, i64> = HashMap::new();
            shelf.ids.iter().for_each(|id| *count.entry(id).or_default() += 1);
            twin.ids.iter().for_each(|id| *count.entry(id).or_default() -= 1);
            count.values().filter(|n| **n < 0).map(|n| -n).sum()
        });
        Some(json!({"id": shelf.id, "list": id, "name": shelf.name, "parent": parent, "kind": shelf.kind, "ids": shelf.ids, "was": was, "gone": left}))
    }).collect()
}

fn plan(request: &Request) -> V {
    let known: HashMap<_, _> = request.bases.iter().map(|base| (base["id"].as_str().unwrap_or(""), base)).collect();
    let rows = &request.history;
    let chosen = |id: &str| request.only.as_ref().is_none_or(|only| only.contains(id));
    let (mut tracks, mut blocked) = (vec![], vec![]);
    let names = LazyCell::new(|| {
        let mut keys = request.keys.clone();
        let table = request.table.as_ref().and_then(|path| serde_json::from_slice::<V>(&std::fs::read(path).ok()?).ok());
        for name in table.iter().filter_map(|table| table["keys"].as_array()).flatten().filter_map(V::as_str) {
            keys.entry(name.into()).or_insert(0);
        }
        KeyNames::new(&keys, request.home.as_deref().and_then(crate::takeover::notation))
    });
    let mut edits = fold(rows);
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.rows.last().copied()));
    for edit in edits.iter().filter(|edit| chosen(&edit.id)) {
        let Some(base) = known.get(edit.id.as_str()) else { continue };
        let mut stop = |groups: Vec<&'static str>, reason: &str| {
            let groups: Vec<_> = groups.into_iter().filter(|group| !["analysisNote", "artOverride"].contains(group)).collect();
            if !groups.is_empty() {
                blocked.push(json!({"id": edit.id, "groups": groups, "reason": reason}));
            }
        };
        let outcome = settle(edit, rows, base);
        if base["uuid"] != edit.uuid.as_str() {
            if !edits.iter().any(|other| other.id == edit.id && base["uuid"] == other.uuid.as_str()) {
                stop(outcome.take.iter().map(|take| take.0).chain(outcome.held.iter().copied()).collect(), REPLACED);
            }
            continue;
        }
        let home = edit.home(rows);
        let past: Vec<&V> = edit.rows.iter().map(|n| &rows[*n]).collect();
        let last = |group: &str| edit.last(group).map(|row| &rows[row]["proposed"]);
        let (longer, other): (Vec<_>, Vec<_>) = outcome.held.iter().copied()
            .partition(|group| *group == "cues" && last(group).is_some_and(|new| new["duration"].as_f64() != base["duration"].as_f64()));
        stop(longer, REPLACED);
        stop(other, HELD);
        let (mut groups, mut out) = (vec![], Map::new());
        for (group, row) in &outcome.take {
            let mut found = Map::new();
            match place(group, &past, base, &rows[*row]["proposed"], &home, &|code| names.name(code), &mut found) {
                Err(reason) => stop(vec![group], reason),
                Ok(()) if found.is_empty() => {}
                Ok(()) => {
                    groups.push(*group);
                    out.append(&mut found);
                }
            }
        }
        let ends = |out: &Map<String, V>, group: &str| out.get(group).map_or_else(|| text(base, group).to_owned(), |pair| pair[1].as_str().unwrap_or("").to_owned());
        if ends(&out, "album").is_empty() && !ends(&out, "albumArtist").is_empty() {
            let loose: Vec<_> = ["album", "albumArtist"].into_iter().filter(|group| out.remove(*group).is_some()).collect();
            groups.retain(|group| !loose.contains(group));
            stop(loose, LOOSE);
        }
        if !groups.is_empty() {
            let careful = V::Null;
            let fresh = out.remove("fresh").is_some();
            let mut track = json!({"id": edit.id, "uuid": edit.uuid, "path": base["path"], "anlz": base["anlz"], "groups": groups, "careful": careful, "write": out});
            if fresh {
                track["fresh"] = json!(true);
            }
            tracks.push(track);
        }
    }
    let lists: Vec<V> = lists(request).into_iter().filter(|list| {
        let id = list["id"].as_str().unwrap_or("");
        chosen(id) || request.only.as_ref().is_some_and(|only| request.custom.iter().any(|shelf| only.contains(&shelf.id) && inside(request, shelf, id)))
    }).collect();
    let mut out = json!({"schema": 1, "tracks": tracks, "blocked": blocked, "lists": lists});
    let named: Map<String, V> = request.fresh.iter().filter_map(|key| Some((key.clone(), names.name(crate::keys::code(key))?.into()))).collect();
    if !named.is_empty() {
        out["keys"] = named.into();
    }
    out
}

fn inside(request: &Request, shelf: &Shelf, folder: &str) -> bool {
    let mut next = shelf.parent.as_str();
    for _ in 0..10 {
        if next == folder {
            return true;
        }
        let Some(parent) = request.custom.iter().find(|other| other.id == next) else { return false };
        next = &parent.parent;
    }
    false
}

/// # Safety
/// input points to length readable bytes and size is writable. The result is null or
/// belongs to the caller, who releases it with nu_journal_release.
#[no_mangle]
pub unsafe extern "C" fn nu_publish_plan(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let input = std::slice::from_raw_parts(input, length);
    let made = std::panic::catch_unwind(|| serde_json::to_vec(&plan(&serde_json::from_slice(input).ok()?)).ok());
    made.ok().flatten().map_or(std::ptr::null_mut(), |bytes| hand(bytes, size))
}

/// # Safety
/// input points to length readable bytes.
#[no_mangle]
pub unsafe extern "C" fn nu_publish_list(input: *const u8, length: usize) -> u32 {
    if input.is_null() {
        return 0;
    }
    std::str::from_utf8(std::slice::from_raw_parts(input, length)).map_or(0, list_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::current;

    fn base() -> V {
        json!({"id": "1", "uuid": "u", "stamp": "r1", "path": "/a.aiff", "duration": 200, "title": "T", "artist": "A", "genre": "DNB", "key": "8A",
               "label": "", "comment": "", "rating": 0, "color": 0, "released": "2026-01-02", "bpm": 174.0, "first": 0.1, "anlz": "",
               "hot": {"C": 60.1, "E": 104.238, "G": 12.0}, "memory": [0.1, 60.1, 104.238], "pinkHot": ["C"], "pinkMemory": [60.1], "protected": false})
    }
    fn with(base: &V, fields: V) -> V {
        let mut next = base.clone();
        next.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        next
    }
    fn row(old: &V, new: &V) -> V {
        json!({"original": old, "proposed": new, "action": "x"})
    }
    fn made(rows: &[V], base: &V) -> V {
        plan(&serde_json::from_value(json!({"history": rows, "bases": [base]})).unwrap())
    }
    fn write(rows: &[V], base: &V) -> V {
        made(rows, base)["tracks"][0]["write"].clone()
    }
    fn written(base: &V, write: &V) -> V {
        let mut next = with(base, json!({"stamp": "r9"}));
        for name in ["title", "artist", "genre", "comment", "released", "key", "rating", "color", "album", "albumArtist", "remixer", "label",
                     "originalArtist", "composer", "lyricist", "subtitle", "isrc", "year", "track", "disc"] {
            if !write[name].is_null() {
                assert!(write[name][0] == base[name] || base[name].is_null() && (write[name][0] == "" || write[name][0] == 0));
                next[name] = write[name][1].clone();
            }
        }
        if let Some(beat) = write["beats"].get(0) {
            next["bpm"] = json!(write["bpm"][1].as_f64().unwrap() / 100.);
            let period = 60_000. / next["bpm"].as_f64().unwrap();
            next["first"] = json!((beat[1].as_f64().unwrap() + (1 - beat[0].as_i64().unwrap()).rem_euclid(4) as f64 * period) / 1000.);
        }
        if let Some(cues) = write["cues"]["now"].as_array() {
            let (mut hot, mut memory, mut raw, mut lit, mut sung) = (Map::new(), vec![], vec![], vec![], vec![]);
            let from = write["cues"]["from"].as_array().unwrap();
            assert_eq!(from.len(), cues.len());
            for (cue, from) in cues.iter().zip(from) {
                let (name, at, code) = (cue[0].as_str().unwrap(), cue[1].as_i64().unwrap(), cue[2].as_u64().unwrap());
                let (slot, seconds) = (name.chars().next().unwrap(), at as f64 / 1000.);
                let was = from.as_u64().map(|at| &write["cues"]["was"][at as usize]);
                let note = was.and_then(|was| base["rawCues"].as_array()?.iter().find(|row| row["kind"] == kind(was[0].as_str().unwrap().chars().next().unwrap()) && row["time_ms"] == was[1]));
                let note = write["cues"]["names"].as_array().map_or_else(|| note.map_or("", |row| text(row, "comment")), |names| names[raw.len()].as_str().unwrap());
                let (id, color) = if [MEMORY, ACTIVE].contains(&slot) { (code, 0) } else { (0, code) };
                let size = cue[4].as_u64().unwrap_or(0);
                raw.push(json!({"kind": kind(slot), "time_ms": at, "color_id": id, "color_code": color, "loop_time_ms": cue[3], "loop_numerator": size >> 16, "loop_denominator": size & 0xffff,
                                "active_loop": slot == ACTIVE || cue[5] == true, "comment": note}));
                if slot == MEMORY {
                    memory.push(json!(seconds));
                    if code == 1 { sung.push(json!(seconds)) }
                } else if slot != ACTIVE {
                    hot.insert(name.into(), json!(seconds));
                    if code == 45 { lit.push(json!(name)) }
                }
            }
            let guarded = raw.iter().any(|row| row["loop_time_ms"].is_i64() || row["comment"] != "");
            next = with(&next, json!({"hot": hot, "memory": memory, "rawCues": raw, "pinkHot": lit, "pinkMemory": sung, "protected": guarded}));
            next["pinkHot"] = pink(&next);
        }
        next
    }
    fn settles(rows: &[V], base: &V) -> V {
        let first = write(rows, base);
        assert!(!first.is_null());
        let after = written(base, &first);
        assert_eq!(made(rows, &after), json!({"schema": 1, "tracks": [], "blocked": [], "lists": []}), "{first}");
        for (now, next) in current(rows, std::slice::from_ref(&after)) {
            assert_eq!(now, next);
        }
        after
    }

    #[test]
    fn unrounded_times_land_and_come_back() {
        let a = base();
        for (bpm, first) in [(174.0, 0.1123456), (140.03, 0.4), (87.0, 57.3331), (174.0, -0.2), (174.0, 0.1 + 60. / 174.)] {
            let file = std::env::temp_dir().join(format!("nu-publish-{}-{bpm}-{first}", std::process::id()));
            let mut data = b"PMAI\0\0\0\x1c\0\0\0\0................PQTZ\0\0\0\x18\0\0\0\x20\0\0\0\0\0\x08\0\0\0\0\0\x01".to_vec();
            data.extend([0, 1, 0x43, 0xf8, 0, 0, 0, 100]);
            std::fs::write(&file, data).unwrap();
            let a = with(&a, json!({"anlz": file.to_str()}));
            let t = 27.428571428571427;
            let b = with(&a, json!({"bpm": bpm, "first": first, "hot": {"C": t, "E": 104.238, "G": 12.0}, "memory": [0.1, t, 104.238], "pinkMemory": [t]}));
            let rows = [row(&a, &b)];
            let after = settles(&rows, &a);
            let undo = [row(&a, &b), row(&b, &a)];
            assert!(made(&undo, &a)["tracks"].as_array().unwrap().is_empty());
            let back = settles(&undo, &after);
            assert_eq!((back["bpm"].as_f64(), &back["hot"], &back["memory"]), (a["bpm"].as_f64(), &a["hot"], &a["memory"]));
            assert!(same_grid(&back, &a));
            std::fs::remove_file(file).unwrap();
        }
    }

    #[test]
    fn changing_grids_stay_local_and_imported_grids_survive_cue_edits() {
        let a = base();
        let b = with(&a, json!({"beats": [[0, 0.1], [4, 2.0], [8, 4.1]]}));
        assert!(!lands("cues", &a, &b, &Home::default()));
        assert_eq!(made(&[row(&a, &b)], &a)["blocked"][0]["reason"], "This changing grid stays in NU CRATE");
        let imported = with(&a, json!({"varies": 121.5}));
        let edit = with(&imported, json!({"hot": {"C": 61.1}}));
        let plan = write(&[row(&imported, &edit)], &imported);
        assert!(plan.get("cues").is_some() && plan.get("beats").is_none() && plan.get("bpm").is_none());
    }

    #[test]
    fn colors_are_written_and_given_back() {
        let a = base();
        let red = with(&a, json!({"cueColors": {"hot": {"C": 42}, "memory": [{"at": 104.238, "color": 3}]}}));
        let sung = with(&red, json!({"manualColors": {"E": true}, "pinkHot": ["C", "E"]}));
        let rows = [row(&a, &red), row(&red, &sung)];
        let cues = &write(&rows, &a)["cues"]["now"];
        assert_eq!(*cues, json!([["C", 60100, 42], ["E", 104238, 45], ["G", 12000, 1], ["M", 100, 7], ["M", 60100, 1], ["M", 104238, 3]]));
        let after = settles(&rows, &a);
        let undo = [rows[0].clone(), rows[1].clone(), row(&sung, &a)];
        let cues = &write(&undo, &after)["cues"]["now"];
        assert_eq!(*cues, json!([["C", 60100, 45], ["E", 104238, 1], ["G", 12000, 1], ["M", 100, 7], ["M", 60100, 1], ["M", 104238, 7]]));
        settles(&undo, &after);
        let mut green = after.clone();
        green["rawCues"][0]["color_code"] = json!(22);
        assert_eq!(made(&rows, &green)["blocked"], json!([{"id": "1", "groups": ["cues"], "reason": HELD}]));
        assert_eq!(made(&undo[..1], &a)["tracks"][0]["groups"], json!(["cues"]));
    }

    #[test]
    fn colors_from_rekordbox_and_g_stay() {
        let cue = |kind: i64, at: i64, id: i64, code: i64| json!({"kind": kind, "time_ms": at, "color_id": id, "color_code": code});
        let a = with(&base(), json!({"rawCues": [cue(3, 60100, 0, 45), cue(6, 104238, 0, 22), cue(8, 12000, 0, 60), cue(0, 100, 0, 0), cue(0, 60100, 1, 0), cue(0, 104238, 5, 0)]}));
        let b = with(&a, json!({"hot": {"C": 60.1, "E": 104.238, "G": 12.0, "H": 150.0}, "memory": [0.1, 60.1, 104.238], "pinkMemory": [0.1, 60.1]}));
        let rows = [row(&a, &b)];
        assert_eq!(write(&rows, &a)["cues"]["now"], json!([["C", 60100, 45], ["E", 104238, 22], ["G", 12000, 60], ["H", 150000, 1], ["M", 100, 1], ["M", 60100, 1], ["M", 104238, 5]]));
        settles(&rows, &a);
        let c = with(&a, json!({"cueColors": {"hot": {"E": 42}, "memory": []}}));
        let after = settles(&[row(&a, &c)], &a);
        assert_eq!(write(&[row(&a, &c), row(&c, &a)], &after)["cues"]["now"][1], json!(["E", 104238, 22]));
    }

    #[test]
    fn a_shown_file_name_is_never_written() {
        let a = with(&base(), json!({"path": "/m/01 one.two.aiff", "title": "01 one.two", "untitled": true}));
        let b = with(&a, json!({"title": "One"}));
        assert_eq!(write(&[row(&a, &with(&a, json!({"rating": 3})))], &a), json!({"rating": [0, 3]}));
        assert_eq!(write(&[row(&a, &b)], &a), json!({"title": ["", "One"]}));
        let mut after = with(&b, json!({"stamp": "r2"}));
        after.as_object_mut().unwrap().remove("untitled");
        assert_eq!(write(&[row(&a, &b), row(&after, &with(&after, json!({"title": "01 one.two", "untitled": true})))], &after), json!({"title": ["One", ""]}));
        assert_eq!(write(&[row(&after, &with(&after, json!({"title": "01 one.two"})))], &after), json!({"title": ["One", "01 one.two"]}));
    }

    #[test]
    fn cues_of_a_song_without_a_length_can_be_written() {
        let a = with(&base(), json!({"duration": 0}));
        let b = with(&a, json!({"hot": {"C": 71.1, "E": 104.238, "G": 12.0}}));
        assert!(write(&[row(&a, &b)], &a)["cues"].is_object());
        let late = with(&base(), json!({"hot": {"C": 271.1, "E": 104.238, "G": 12.0}}));
        assert!(!write(&[row(&base(), &late)], &base())["cues"].is_object());
    }

    #[test]
    fn every_field_lands_and_only_what_differs_is_written() {
        let a = base();
        let b = with(&a, json!({"title": "T2", "artist": "", "genre": "UKG", "key": "Am", "rating": 4, "color": 3, "comment": "x", "released": ""}));
        let rows = [row(&a, &b)];
        assert_eq!(write(&rows, &a), json!({"title": ["T", "T2"], "artist": ["A", ""], "genre": ["DNB", "UKG"], "rating": [0, 4], "color": [0, 3], "comment": ["", "x"], "released": ["2026-01-02", ""]}));
        let after = settles(&rows, &a);
        settles(&[rows[0].clone(), row(&b, &a)], &after);
        let c = with(&a, json!({"key": "F#m", "style": "Dancefloor"}));
        assert_eq!(write(&[row(&c, &a), row(&a, &c)], &a)["key"], json!(["8A", "F#m"]));
        assert_eq!(write(&[row(&a, &c)], &a), json!({"key": ["8A", "11A"]}));
    }

    #[test]
    fn further_tags_land_and_come_back() {
        let a = with(&base(), json!({"album": "L", "albumArtist": "VA", "composer": "C", "year": 2026, "track": 3}));
        let b = with(&a, json!({"album": "L2", "remixer": "R", "label": "New", "originalArtist": "O", "composer": null, "lyricist": "Y", "subtitle": "VIP",
                                "isrc": "USABC2600001", "year": 2025, "track": null, "disc": 2}));
        let rows = [row(&a, &b)];
        assert_eq!(write(&rows, &a), json!({"album": ["L", "L2"], "remixer": ["", "R"], "label": ["", "New"], "originalArtist": ["", "O"], "composer": ["C", ""],
            "lyricist": ["", "Y"], "subtitle": ["", "VIP"], "isrc": ["", "USABC2600001"], "year": [2026, 2025], "track": [3, 0], "disc": [0, 2]}));
        let mut after = written(&a, &write(&rows, &a));
        for name in ["track", "composer"] {
            after[name] = V::Null;
        }
        assert_eq!(made(&rows, &after)["tracks"], json!([]));
        assert_eq!(current(&rows, std::slice::from_ref(&after))[0].1["album"], "L2");
        let back = write(&[rows[0].clone(), row(&b, &a)], &after);
        assert_eq!((&back["track"], &back["composer"], &back["year"], &back["remixer"]), (&json!([0, 3]), &json!(["", "C"]), &json!([2025, 2026]), &json!(["R", ""])));
        let theirs = with(&a, json!({"label": "Other"}));
        assert_eq!(made(&rows, &theirs)["blocked"], json!([{"id": "1", "groups": ["label"], "reason": HELD}]));
    }

    #[test]
    fn an_album_artist_needs_an_album() {
        let a = base();
        let b = with(&a, json!({"albumArtist": "VA", "title": "T2"}));
        let plan = made(&[row(&a, &b)], &a);
        assert_eq!((&plan["tracks"][0]["write"], &plan["tracks"][0]["groups"]), (&json!({"title": ["T", "T2"]}), &json!(["title"])));
        assert_eq!(plan["blocked"], json!([{"id": "1", "groups": ["albumArtist"], "reason": LOOSE}]));
        let whole = with(&b, json!({"album": "L"}));
        assert_eq!(made(&[row(&a, &b), row(&b, &whole)], &a)["blocked"], json!([]));
        let had = with(&a, json!({"album": "L", "albumArtist": "VA"}));
        assert_eq!(made(&[row(&had, &with(&had, json!({"album": ""})))], &had)["blocked"][0]["groups"], json!(["album"]));
        assert_eq!(write(&[row(&had, &with(&had, json!({"album": "", "albumArtist": null})))], &had), json!({"album": ["L", ""], "albumArtist": ["VA", ""]}));
    }

    #[test]
    fn what_cannot_go_says_why() {
        let a = base();
        let reason = |old: &V, new: V, base: &V| {
            let made = made(&[row(old, &with(old, new))], base);
            (made["tracks"].as_array().unwrap().len(), made["blocked"][0]["reason"].as_str().unwrap_or("").to_string())
        };
        assert_eq!(reason(&a, json!({"released": "2026"}), &a), (0, DAY.into()));
        assert_eq!(reason(&a, json!({"key": "1A"}), &with(&a, json!({"key": "2A"}))), (0, HELD.into()));
        assert_eq!(reason(&a, json!({"key": "1A"}), &with(&a, json!({"uuid": "x"}))), (0, REPLACED.into()));
        assert_eq!(reason(&a, json!({"hot": {}}), &with(&a, json!({"duration": 300}))), (0, REPLACED.into()));
        assert_eq!(reason(&a, json!({"hot": {"C": 230.0}}), &a), (0, END.into()));
        assert_eq!(reason(&a, json!({"first": 0.2}), &a), (0, GONE.into()));
        let flac = with(&a, json!({"path": "/a.FLAC"}));
        assert_eq!(reason(&flac, json!({"hot": {"C": 70.0}}), &flac), (0, FLAC.into()));
        assert_eq!(reason(&flac, json!({"hot": {}}), &flac), (1, String::new()));
        let file = std::env::temp_dir().join(format!("nu-publish-{}.flac", std::process::id()));
        let here = with(&a, json!({"path": file}));
        for (head, count) in [(&b"fLaC\0"[..], 1), (b"ID3\x04\0", 0), (b"fL", 0)] {
            std::fs::write(&file, head).unwrap();
            assert_eq!(reason(&here, json!({"hot": {"C": 70.0}}), &here).0, count);
        }
        std::fs::remove_file(file).unwrap();
        let odd = |rows: V| with(&a, json!({"protected": true, "hot": {"C": 60.1}, "memory": [], "rawCues": rows}));
        for (rows, text) in [(json!([]), ODD), (V::Null, ODD), (json!([point(3, 60100, 0, 0), point(10, 5000, 0, 0)]), ""), (json!([point(3, 60100, 0, 0), point(-1, 0, 0, 0)]), ""),
                             (json!([point(3, 60100, 0, 0), point(4, 5000, 0, 0)]), ODD), (json!([point(3, 60100, 0, 0), point(4, 5000, 9000, 0), point(4, 6000, 9000, 0)]), ODD)] {
            assert_eq!(reason(&odd(rows.clone()), json!({"hot": {}, "rating": 3}), &odd(rows)), (1, text.into()));
        }
        assert_eq!(reason(&a, json!({"cueLoops": {"hot": {"C": {"end": 201.5, "beats": 0}}}}), &a), (0, LONG.into()));
        assert_eq!(reason(&a, json!({"rating": 1}), &a), (1, String::new()));
        assert_eq!(reason(&a, json!({"analysisNote": "x", "artOverride": "y"}), &a), (0, String::new()));
    }

    #[test]
    fn a_song_without_analysis_gets_a_grid_and_files() {
        let file = std::env::temp_dir().join(format!("nu-publish-bare-{}.mp3", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let a = with(&base(), json!({"path": file, "gridless": true, "protected": true, "bpm": 0.0, "first": 0.0, "hot": {}, "memory": [], "pinkHot": [], "pinkMemory": [], "key": ""}));
        let analyzed = json!({"gridless": null, "bpm": 128.0, "first": 0.0, "hot": {"A": 7.5}, "memory": [0.0], "key": "8A"});
        let b = with(&a, analyzed.clone());
        let rows = [row(&a, &b)];
        let plan = made(&rows, &a);
        let track = &plan["tracks"][0];
        assert_eq!((&plan["blocked"], &track["fresh"], &track["groups"]), (&json!([]), &json!(true), &json!(["cues", "key"])));
        assert_eq!((&track["write"]["bpm"], &track["write"]["beats"][0], track["write"]["beats"].as_array().unwrap().len()), (&json!([0, 12800]), &json!([1, 0]), 427));
        assert_eq!(track["write"]["cues"], json!({"from": [null, null], "was": [], "now": [["A", 7500, 1], ["M", 0, 7]]}));
        let after = with(&b, json!({"gridless": null, "protected": false, "stamp": "r2", "anlz": "/a/ANLZ0000.DAT"}));
        assert_eq!(made(&rows, &after)["tracks"], json!([]));
        let tagged = with(&a, json!({"bpm": 128.0}));
        let same = row(&tagged, &with(&tagged, json!({"gridless": null})));
        assert_eq!(made(&[same], &tagged)["tracks"][0]["write"]["bpm"], json!([12800, 12800]));
        assert_eq!(made(&rows, &with(&a, json!({"duration": 0})))["blocked"][0]["reason"], UNMEASURED);
        assert_eq!(made(&rows, &with(&a, json!({"gridLocked": true})))["blocked"][0]["reason"], LOCKED);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(made(&rows, &a)["blocked"], json!([{"id": "1", "groups": ["cues"], "reason": GONE}]));
        let undone = [rows[0].clone(), row(&b, &a)];
        let back = made(&undone, &after);
        assert_eq!((&back["tracks"][0]["write"]["beats"], &back["tracks"][0]["write"]["cues"]["now"], &back["tracks"][0]["write"]["key"]), (&V::Null, &json!([]), &json!(["8A", ""])));
        let shown = &current(&undone, std::slice::from_ref(&after))[0].1;
        assert_eq!((&shown["bpm"], &shown["gridless"], &shown["hot"]), (&json!(128.0), &V::Null, &json!({})));
    }

    #[test]
    fn cues_can_be_set_without_a_grid() {
        let a = with(&base(), json!({"gridless": true, "protected": true, "bpm": 0.0, "first": 0.0, "hot": {}, "memory": [], "pinkHot": [], "pinkMemory": []}));
        let b = with(&a, json!({"hot": {"A": 7.5}}));
        let rows = [row(&a, &b)];
        let plan = made(&rows, &a);
        assert_eq!((&plan["blocked"], &plan["tracks"][0]["fresh"], &plan["tracks"][0]["write"]["beats"]), (&json!([]), &V::Null, &V::Null));
        assert_eq!(plan["tracks"][0]["write"]["cues"]["now"], json!([["A", 7500, 1]]));
        let since = with(&a, json!({"gridless": null, "protected": false, "bpm": 127.99, "first": 0.31}));
        assert_eq!(made(&rows, &since)["tracks"][0]["write"], plan["tracks"][0]["write"]);
        let shown = &current(&rows, std::slice::from_ref(&since))[0].1;
        assert_eq!((&shown["bpm"], &shown["first"], &shown["hot"]), (&json!(127.99), &json!(0.31), &json!({"A": 7.5})));
    }

    #[test]
    fn a_locked_grid_keeps_only_the_grid() {
        let a = with(&base(), json!({"gridLocked": true}));
        let plan = made(&[row(&a, &with(&a, json!({"first": 0.2, "rating": 3})))], &a);
        assert_eq!((&plan["tracks"][0]["groups"], &plan["blocked"]), (&json!(["rating"]), &json!([{"id": "1", "groups": ["cues"], "reason": LOCKED}])));
        assert_eq!(made(&[row(&a, &with(&a, json!({"hot": {"C": 61.0}})))], &a)["blocked"], json!([]));
    }

    #[test]
    fn keys_are_written_like_the_library_does() {
        let a = with(&base(), json!({"key": "Am"}));
        let rows = [row(&a, &with(&a, json!({"key": "11A"})))];
        let run = |keys: V, fresh: V| plan(&serde_json::from_value(json!({"history": rows, "bases": [a], "keys": keys, "fresh": fresh})).unwrap());
        assert_eq!(run(json!({"Am": 40}), json!([]))["tracks"][0]["write"]["key"], json!(["Am", "F#m"]));
        assert_eq!(run(json!({"A minor": 40, "Gb minor": 0}), json!([]))["tracks"][0]["write"]["key"], json!(["Am", "Gb minor"]));
        assert_eq!(run(json!({"1m": 40}), json!([]))["tracks"][0]["write"]["key"], json!(["Am", "4m"]));
        assert_eq!(run(json!({}), json!([]))["tracks"][0]["write"]["key"], json!(["Am", "11A"]));
        let named = run(json!({"Am": 40}), json!(["8A", "", "odd", "8B"]));
        assert_eq!(named["keys"], json!({"8A": "Am", "8B": "C"}));
        assert!(run(json!({"Am": 40}), json!([])).get("keys").is_none());
        let table = std::env::temp_dir().join(format!("nu-publish-keys-{}.json", std::process::id()));
        std::fs::write(&table, json!({"keys": ["Gbm", "Am"]}).to_string()).unwrap();
        let known = plan(&serde_json::from_value(json!({"history": rows, "bases": [a], "keys": {"Am": 40}, "table": table})).unwrap());
        assert_eq!(known["tracks"][0]["write"]["key"], json!(["Am", "Gbm"]));
        std::fs::remove_file(&table).unwrap();
    }

    fn point(kind: i64, at: i64, end: i64, beats: i64) -> V {
        json!({"kind": kind, "time_ms": at, "color_id": 0, "color_code": 0, "loop_time_ms": Some(end).filter(|end| *end > 0), "loop_numerator": beats, "loop_denominator": i64::from(beats > 0), "active_loop": kind == 4, "comment": ""})
    }
    fn looped() -> V {
        let mut rows = [point(3, 60100, 71134, 32), point(6, 104238, 0, 0), point(8, 12000, 0, 0), point(0, 100, 0, 0), point(0, 60100, 65617, 0), point(0, 104238, 0, 0), point(4, 104238, 126307, 64)];
        for (row, (field, value)) in [(0, ("color_code", json!(45))), (1, ("comment", json!("x"))), (2, ("color_code", json!(22))), (4, ("color_id", json!(5))), (5, ("comment", json!("y")))] {
            rows[row][field] = value;
        }
        with(&base(), json!({"protected": true, "pinkMemory": [], "rawCues": rows}))
    }
    fn mark(at: f64, end: f64, beats: f64) -> V {
        json!({"at": at, "end": end, "beats": beats})
    }

    #[test]
    fn loops_are_written_moved_and_given_back() {
        let a = looped();
        assert!(lands("cues", &a, &a, &Home::new([&a].into_iter())));
        assert_eq!(made(&[row(&a, &with(&a, json!({"title": "T2"})))], &a)["tracks"][0]["write"], json!({"title": ["T", "T2"]}));
        let b = with(&a, json!({"hot": {"C": 60.1, "E": 104.238, "G": 12.0, "H": 150.0}, "cueLoops": {"hot": {"C": {"end": 65.617, "beats": 16.0}, "H": {"end": 150.043, "beats": 0.125}},
            "memory": [mark(104.238, 104.9, 0.)], "active": mark(150., 161.034, 32.)}}));
        let rows = [row(&a, &b)];
        let cues = &write(&rows, &a)["cues"];
        assert_eq!(cues["was"], json!([["C", 60100, 71134, 32 << 16 | 1, false], ["E", 104238], ["G", 12000], ["L", 104238, 126307, 64 << 16 | 1, true], ["M", 100], ["M", 60100, 65617, 0, false], ["M", 104238]]));
        assert_eq!(cues["now"], json!([["C", 60100, 45, 65617, 16 << 16 | 1, false], ["E", 104238, 0], ["G", 12000, 22], ["H", 150000, 1, 150043, 1 << 16 | 8, false], ["L", 150000, 0, 161034, 32 << 16 | 1, true],
                                        ["M", 100, 0], ["M", 60100, 5], ["M", 104238, 0, 104900, 0, false]]));
        assert_eq!(cues["from"], json!([0, 1, 2, null, 3, 4, 5, 6]));
        let after = settles(&rows, &a);
        assert_eq!(Loops::of(&after), Loops::of(&b));
        let undo = [rows[0].clone(), row(&b, &a)];
        let (_, shown) = &current(&undo, std::slice::from_ref(&after))[0];
        assert_eq!(Loops::of(shown), Loops::of(&a));
        let back = settles(&undo, &after);
        assert_eq!((actual(&back), &back["protected"]), (actual(&a), &json!(true)));
        let gone = with(&a, json!({"cueLoops": {"hot": {}, "memory": [], "active": null}}));
        assert!(write(&[row(&a, &gone)], &a)["cues"]["now"].as_array().unwrap().iter().all(|cue| cue.as_array().unwrap().len() == 3));
        settles(&[row(&a, &gone)], &a);
    }

    #[test]
    fn a_first_loop_reaches_a_plain_track() {
        let a = base();
        let b = with(&a, json!({"cueLoops": {"hot": {"C": {"end": 65.617, "beats": 16.0018}}, "memory": [mark(0.1, 1.2, 0.77)], "active": mark(60.1, 65.617, 16.)}}));
        let rows = [row(&a, &b)];
        assert_eq!(write(&rows, &a)["cues"]["now"], json!([["C", 60100, 45, 65617, 16 << 16 | 1, false], ["E", 104238, 1], ["G", 12000, 1], ["L", 60100, 0, 65617, 16 << 16 | 1, true],
                                                          ["M", 100, 7, 1200, 0, false], ["M", 60100, 1], ["M", 104238, 7]]));
        let after = settles(&rows, &a);
        settles(&[rows[0].clone(), row(&b, &a)], &after);
    }

    #[test]
    fn the_active_mark_stays_on_its_cue() {
        let mut a = looped();
        a["rawCues"].as_array_mut().unwrap().pop();
        a["rawCues"][0]["active_loop"] = json!(true);
        let active = |rows: &[V], base: &V| write(rows, base)["cues"]["now"].as_array().unwrap().iter().filter(|cue| cue[5] == true).map(|cue| cue[0].clone()).collect::<Vec<_>>();
        let own = |at: f64, end: f64, active: V| json!({"cueLoops": {"hot": {"C": {"end": end, "beats": 32.}}, "memory": [mark(60.1, 65.617, 0.)], "active": active}, "hot": {"C": at, "E": 104.238, "G": 12.0}});
        let nudged = with(&a, own(60.112, 71.146, mark(60.112, 71.146, 32.)));
        assert_eq!(active(&[row(&a, &nudged)], &a), ["C"]);
        settles(&[row(&a, &nudged)], &a);
        let other = with(&a, own(60.1, 71.134, mark(12., 17.517, 16.)));
        let rows = [row(&a, &other)];
        assert_eq!(active(&rows, &a), ["L"]);
        let after = settles(&rows, &a);
        let undo = [rows[0].clone(), row(&other, &a)];
        assert_eq!(active(&undo, &after), ["C"]);
        settles(&undo, &after);
        let short = with(&a, own(60.1, 60.6, mark(60.1, 71.134, 32.)));
        let rows = [row(&a, &short)];
        assert_eq!(active(&rows, &a), ["L"]);
        let after = settles(&rows, &a);
        let undo = [rows[0].clone(), row(&short, &a)];
        assert_eq!(active(&undo, &after), ["C"]);
        settles(&undo, &after);
        let none = with(&a, own(60.1, 71.134, V::Null));
        assert!(active(&[row(&a, &none)], &a).is_empty());
        settles(&[row(&a, &none)], &a);
    }

    #[test]
    fn a_moved_cue_keeps_its_note_and_color() {
        let a = looped();
        let b = with(&a, json!({"hot": {"C": 60.1, "F": 104.238, "G": 14.0}, "memory": [0.1, 61.0, 110.0, 120.0],
            "cueLoops": {"hot": {"C": {"end": 71.134, "beats": 32.}}, "memory": [mark(61., 66.517, 0.)], "active": mark(104.238, 126.307, 64.)}}));
        let cues = &write(&[row(&a, &b)], &a)["cues"];
        assert_eq!(cues["now"], json!([["C", 60100, 45, 71134, 32 << 16 | 1, false], ["F", 104238, 1], ["G", 14000, 22], ["L", 104238, 0, 126307, 64 << 16 | 1, true],
                                        ["M", 100, 0], ["M", 61000, 5, 66517, 0, false], ["M", 110000, 0], ["M", 120000, 7]]));
        assert_eq!(cues["from"], json!([0, 1, 2, 3, 4, 5, 6, null]));
        let after = settles(&[row(&a, &b)], &a);
        let notes: Vec<_> = after["rawCues"].as_array().unwrap().iter().map(|row| text(row, "comment")).filter(|note| !note.is_empty()).collect();
        assert_eq!(notes, ["x", "y"]);
    }

    #[test]
    fn names_return_with_an_undo_after_publish() {
        let a = looped();
        let b = with(&a, json!({"hot": {"C": 60.1, "G": 12.0}, "memory": [0.1, 60.1]}));
        let first = row(&a, &b);
        assert_eq!(write(std::slice::from_ref(&first), &a)["cues"]["names"], json!(["", "", "", "", ""]));
        let after = settles(std::slice::from_ref(&first), &a);
        assert!(after["rawCues"].as_array().unwrap().iter().all(|row| text(row, "comment").is_empty()));
        let undo = [first.clone(), json!({"original": after, "proposed": with(&after, json!({"hot": a["hot"], "memory": a["memory"]})), "action": "Undo"})];
        let back = settles(&undo, &after);
        let notes = |song: &V| song["rawCues"].as_array().unwrap().iter().filter(|row| !text(row, "comment").is_empty()).map(|row| (row["kind"].clone(), row["time_ms"].clone(), row["comment"].clone())).collect::<Vec<_>>();
        assert_eq!(notes(&back), notes(&a));
        let again = json!({"original": b, "proposed": with(&b, json!({"hot": {"C": 60.1, "E": 90.0, "G": 12.0}})), "action": "Set E"});
        let cues = &write(&[first, again], &a)["cues"];
        assert_eq!((&cues["now"][1], &cues["from"][1], &cues["names"][1]), (&json!(["E", 90000, 0]), &V::Null, &json!("")));
    }

    #[test]
    fn colors_stay_when_the_only_name_returns() {
        let mut rows = [point(3, 60100, 0, 0), point(6, 104238, 0, 0), point(8, 12000, 0, 0), point(0, 100, 0, 0), point(0, 60100, 0, 0), point(0, 104238, 0, 0)];
        for (row, field, value) in [(0, "color_code", 45), (1, "color_code", 45), (2, "color_code", 1), (3, "color_id", 7), (4, "color_id", 1), (5, "color_id", 7)] {
            rows[row][field] = json!(value);
        }
        rows[3]["comment"] = json!("y");
        let a = with(&base(), json!({"protected": true, "pinkHot": ["C", "E"], "rawCues": rows}));
        let first = row(&a, &with(&a, json!({"memory": [60.1, 104.238]})));
        let after = settles(std::slice::from_ref(&first), &a);
        assert_eq!((&after["protected"], &after["pinkHot"]), (&json!(false), &json!(["C"])));
        let undo = [first, json!({"original": after, "proposed": with(&after, json!({"memory": a["memory"], "pinkHot": a["pinkHot"]})), "action": "Undo"})];
        let back = settles(&undo, &after);
        assert_eq!((&back["protected"], &back["pinkHot"], actual(&back)), (&a["protected"], &a["pinkHot"], actual(&a)));
        assert!(back["rawCues"].as_array().unwrap().iter().any(|row| row["kind"] == 0 && row["time_ms"] == 100 && row["comment"] == "y"));
    }

    #[test]
    fn a_name_alone_is_no_change() {
        let a = looped();
        let b = with(&a, json!({"hot": {"C": 60.1, "G": 12.0}}));
        let rows = [row(&a, &b), json!({"original": b, "proposed": a, "action": "Set E"})];
        assert_eq!(made(&rows, &a), json!({"schema": 1, "tracks": [], "blocked": [], "lists": []}));
        let mut theirs = a.clone();
        theirs["rawCues"][1]["comment"] = json!("other");
        assert_eq!(made(&rows, &theirs), json!({"schema": 1, "tracks": [], "blocked": [], "lists": []}));
        assert_eq!(current(&rows, std::slice::from_ref(&theirs))[0].1["rawCues"], theirs["rawCues"]);
    }

    #[test]
    fn a_loop_set_in_rekordbox_is_not_overwritten() {
        let a = looped();
        let mut theirs = a.clone();
        theirs["rawCues"][0]["loop_time_ms"] = json!(82168);
        let ours = with(&a, json!({"cueLoops": {"hot": {}, "memory": [], "active": null}}));
        assert_eq!(made(&[row(&a, &ours)], &theirs)["blocked"][0]["reason"], HELD);
        let cue = with(&a, json!({"hot": {"C": 60.1, "E": 104.238, "G": 13.0}}));
        let cues = &write(&[row(&a, &cue)], &theirs)["cues"]["now"];
        assert_eq!((&cues[0][3], &cues[2]), (&json!(82168), &json!(["G", 13000, 22])));
        settles(&[row(&a, &cue)], &theirs);
        assert_eq!(current(&[row(&a, &cue)], std::slice::from_ref(&theirs))[0].1["cueLoops"], V::Null);
    }

    #[test]
    fn beats_match_the_usb_export() {
        let grid = beats(1.0, 12000, 4000.);
        assert_eq!((grid[0], grid[2], grid.len()), ((3, 0), (1, 1000), 8));
        assert_eq!(beats(0.171, 17400, 600_000.)[1653].1, 570_171);
        assert_eq!(beats(-1.0, 12000, 4000.), grid);
    }

    #[test]
    fn a_playlist_goes_once_and_follows_its_changes() {
        let shelf = |id: &str, name: &str, parent: &str, kind: i64, ids: &[&str]| json!({"id": id, "name": name, "parent": parent, "kind": kind, "ids": ids});
        let run = |custom: V, shelves: V, only: V| plan(&serde_json::from_value(json!({"history": [], "bases": [], "custom": custom, "shelves": shelves, "only": only})).unwrap())["lists"].clone();
        let custom = json!([shelf("b", "Two", "f", 0, &["2", "1", "2"]), shelf("a", "One", "root", 0, &["1"]), shelf("e", "Empty", "root", 0, &[]),
                            shelf("s", "Smart", "root", 4, &["1"]), shelf("f", "Folder", "77", 1, &[])]);
        let made = run(custom.clone(), json!([shelf("77", "Old", "root", 1, &[])]), V::Null);
        let names: Vec<_> = made.as_array().unwrap().iter().map(|list| list["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["One", "Folder", "Two"]);
        assert_eq!((&made[1]["parent"], &made[2]["parent"]), (&json!("77"), &json!(list_id("f").to_string())));
        assert_eq!(run(custom.clone(), json!([]), json!(["b"])).as_array().unwrap().len(), 2);
        let twin = |id: &str, name: &str, kind: i64, ids: &[&str]| shelf(&list_id(id).to_string(), name, "root", kind, ids);
        let done = json!([twin("a", "One", 0, &["1"]), twin("b", "Two", 0, &["2", "1", "2"]), twin("f", "Folder", 1, &[])]);
        assert_eq!(run(custom.clone(), done, V::Null), json!([]));
        let changed = run(custom, json!([twin("a", "Won", 0, &["1", "3"]), twin("b", "Two", 0, &["2", "1", "2"]), twin("f", "Folder", 1, &[])]), V::Null);
        assert_eq!((changed.as_array().unwrap().len(), &changed[0]["gone"], &changed[0]["was"]["name"]), (1, &json!(1), &json!("Won")));
        assert!((100..1 << 28).contains(&list_id("")) && list_id("a") != list_id("b"));
    }
}
