use crate::keys::{nu_studio_camelot, nu_studio_key_relation};
use serde::Deserialize;
use serde_json::{json, Value};
use std::cmp::Reverse;
use std::slice;

const TEMPOS: usize = 512;
const KEYS: usize = 25;
const RATINGS: usize = 6;
const COLORS: usize = 9;
const PLACES: usize = TEMPOS + KEYS + RATINGS + COLORS;
const STRIP: [u8; 8] = [2, 3, 4, 5, 6, 7, 8, 1];
const NAMES: [&str; COLORS] = ["none", "pink", "red", "orange", "yellow", "green", "aqua", "blue", "purple"];

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Quick {
    low: u16,
    high: u16,
    keys: u32,
    colors: u16,
    ratings: u8,
    halves: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Columns {
    bpm: *const u16,
    key: *const u8,
    rating: *const u8,
    color: *const u8,
    genre: *const u16,
    count: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Cell {
    bpm: u32,
    from: f32,
    to: f32,
}

fn whole(bpm: u32) -> usize {
    ((bpm + 50) / 100) as usize
}

impl Quick {
    fn tempo(&self, bpm: u16) -> bool {
        if self.low == 0 {
            return true;
        }
        let near = |bpm: u32| (usize::from(self.low)..=usize::from(self.high)).contains(&whole(bpm));
        let bpm = u32::from(bpm);
        bpm > 0 && (near(bpm) || self.halves != 0 && (near(bpm * 2) || near(bpm / 2)))
    }
}

struct Songs<'a> {
    bpm: &'a [u16],
    key: &'a [u8],
    rating: &'a [u8],
    color: &'a [u8],
    genre: &'a [u16],
}

impl Columns {
    unsafe fn read<'a>(&self) -> Option<Songs<'a>> {
        if self.count == 0 {
            return Some(Songs { bpm: &[], key: &[], rating: &[], color: &[], genre: &[] });
        }
        if self.bpm.is_null() || self.key.is_null() || self.rating.is_null() || self.color.is_null() || self.genre.is_null() {
            return None;
        }
        let n = self.count;
        Some(Songs {
            bpm: slice::from_raw_parts(self.bpm, n),
            key: slice::from_raw_parts(self.key, n),
            rating: slice::from_raw_parts(self.rating, n),
            color: slice::from_raw_parts(self.color, n),
            genre: slice::from_raw_parts(self.genre, n),
        })
    }
}

fn sift(songs: &Songs, rows: &[u32], quick: &Quick, genres: &[u8], counts: &mut [u32], mut hit: impl FnMut(u32)) {
    counts.fill(0);
    let (bpms, rest) = counts.split_at_mut(TEMPOS);
    let (keys, rest) = rest.split_at_mut(KEYS);
    let (ratings, rest) = rest.split_at_mut(RATINGS);
    let (colors, by_genre) = rest.split_at_mut(COLORS);
    let any = genres.contains(&1);
    for (row, &slot) in rows.iter().enumerate() {
        let at = slot as usize;
        let (bpm, key, rating, color, genre) = if at < songs.bpm.len() {
            (songs.bpm[at], usize::from(songs.key[at]).min(KEYS - 1), usize::from(songs.rating[at]).min(RATINGS - 1),
             usize::from(songs.color[at]).min(COLORS - 1), usize::from(songs.genre[at]))
        } else {
            (0, 0, 0, 0, 0)
        };
        let out = u8::from(!quick.tempo(bpm))
            | u8::from(quick.keys != 0 && quick.keys >> key & 1 == 0) << 1
            | u8::from(quick.ratings != 0 && quick.ratings >> rating & 1 == 0) << 2
            | u8::from(quick.colors != 0 && quick.colors >> color & 1 == 0) << 3
            | u8::from(any && genres.get(genre) != Some(&1)) << 4;
        if out == 0 {
            hit(row as u32);
        }
        let count = |part: u8, list: &mut [u32], place: usize| {
            if out & !(1 << part) == 0 {
                if let Some(n) = list.get_mut(place) {
                    *n += 1;
                }
            }
        };
        count(0, bpms, whole(u32::from(bpm)).min(TEMPOS - 1));
        count(1, keys, key);
        count(2, ratings, rating);
        count(3, colors, color);
        count(4, by_genre, genre);
    }
}

fn hill(songs: &[u32], at: u16) -> (u16, u16) {
    let at = usize::from(at);
    let count = |n: isize| usize::try_from(n).ok().filter(|&n| n > 0).and_then(|n| songs.get(n)).copied().unwrap_or(0);
    let middle = at as isize;
    let peak = (middle - 3..=middle + 3).max_by_key(|&n| (count(n), Reverse(n.abs_diff(middle)))).unwrap_or(middle);
    let top = count(peak);
    let edge = |way: isize| {
        let (mut end, mut least) = (peak, top);
        for step in 1..=5 {
            let n = count(peak + way * step);
            if step > 2 && (n <= top / 20 || n > least * 2 && least * 4 < top) {
                break;
            }
            end = peak + way * step;
            least = least.min(n);
        }
        end
    };
    let (low, high) = (edge(-1).min(middle).max(1), edge(1).max(middle));
    (low as u16, high.min(TEMPOS as isize - 1) as u16)
}

fn kin(key: u8) -> u32 {
    (1..KEYS as u8).filter(|&k| nu_studio_key_relation(k, key) != 0).fold(0, |keys, k| keys | 1 << k)
}

fn center(keys: u32) -> u8 {
    (1..KEYS as u8).find(|&key| kin(key) == keys).unwrap_or(0)
}

fn upward(rating: u8) -> u8 {
    if rating == 0 { 1 } else { 0x3f << rating & 0x3f }
}

fn press(quick: Quick, part: u8, value: u16, add: bool, bpms: &[u32]) -> Quick {
    let mut next = quick;
    match part {
        0 if value > 0 => {
            let (now, near) = ((quick.low, quick.high), hill(bpms, value));
            (next.low, next.high) = if now == (value, value) { (0, 0) } else if now == near { (value, value) } else { near };
        }
        1 if (1..KEYS as u16).contains(&value) => {
            let (only, near) = (1 << value, kin(value as u8));
            next.keys = if add { quick.keys ^ only } else if quick.keys == only { 0 } else if quick.keys == near { only } else { near };
        }
        2 if usize::from(value) < RATINGS => {
            let (only, up) = (1 << value, upward(value as u8));
            next.ratings = if quick.ratings == only { 0 } else if quick.ratings == up { only } else { up };
        }
        3 if usize::from(value) < COLORS => next.colors = quick.colors ^ 1 << value,
        _ => {}
    }
    next
}

fn span(quick: Quick, part: u8, from: u16, to: u16) -> Quick {
    let mut next = quick;
    match part {
        0 => (next.low, next.high) = (from.min(to).max(1), from.max(to).max(1)),
        1 if (1..KEYS as u16).contains(&from) && (1..KEYS as u16).contains(&to) => {
            let (a, b) = ((from - 1) % 12, (to - 1) % 12);
            let columns = (a.min(b)..=a.max(b)).fold(0u32, |keys, n| keys | 2 << n);
            let ring = |key: u16| if key > 12 { columns << 12 } else { columns };
            next.keys = ring(from) | ring(to);
        }
        2 if usize::from(to) < RATINGS => next.ratings = upward(to as u8),
        3 => {
            let place = |color: u16| STRIP.iter().position(|&c| u16::from(c) == color);
            if let (Some(a), Some(b)) = (place(from), place(to)) {
                next.colors |= STRIP[a.min(b)..=a.max(b)].iter().fold(0, |colors, &c| colors | 1 << c);
            }
        }
        _ => {}
    }
    next
}

fn fit(bpm: f64, percent: f64, key: u8) -> Quick {
    let mut next = Quick::default();
    if bpm.is_finite() && (1.0..=500.0).contains(&bpm) {
        let edge = |by: f64| (bpm * (1.0 + by / 100.0)).round().clamp(1.0, TEMPOS as f64 - 1.0) as u16;
        (next.low, next.high) = (edge(-percent), edge(percent));
    }
    next.keys = kin(key);
    next
}

fn axis(songs: &[u32]) -> Vec<Cell> {
    let top = songs.iter().skip(1).copied().max().unwrap_or(0).max(1) as f32;
    let shares: Vec<(u32, f32)> =
        songs.iter().enumerate().skip(1).filter(|(_, &n)| n > 0).map(|(bpm, &n)| (bpm as u32, 1.0 + 14.0 * (n as f32 / top).sqrt())).collect();
    let total: f32 = shares.iter().map(|s| s.1).sum();
    let mut at = 0.0;
    shares.iter().map(|&(bpm, share)| {
        let from = at / total;
        at += share;
        Cell { bpm, from, to: at / total }
    }).collect()
}

enum Word {
    Tempo(u16, u16),
    Stars(u8),
    Key(u32),
    Loose(Loose),
    Open,
    Text,
}

enum Loose {
    Tempo(u16),
    Key(u32),
    Color(u8),
    Genre(usize),
}

fn number(text: &str, digits: std::ops::RangeInclusive<usize>) -> Option<u16> {
    (digits.contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok()).flatten()
}

fn word(text: &str, genres: &[&str]) -> Word {
    let low = text.to_lowercase();
    let bpm = low.strip_suffix("bpm");
    let (plain, plus) = low.strip_suffix('+').map_or((low.as_str(), false), |rest| (rest, true));
    let tempo = |n: &u16| (40..=300).contains(n);
    if let Some((a, b)) = bpm.unwrap_or(&low).split_once(['-', '–']) {
        let ends = (number(a, 2..=3).filter(tempo), number(b, 2..=3).filter(tempo));
        return match ends {
            (Some(a), Some(b)) if a < b => Word::Tempo(a, b),
            (Some(a), _) if b.is_empty() || number(b, 1..=2).is_some_and(|n| [(n * 10, 9), (n * 100, 99)][..3 - b.len()].iter().any(|&(low, more)| a < low + more && low <= 300)) => Word::Open,
            _ => Word::Text,
        };
    }
    if let Some(n) = bpm.and_then(|n| number(n, 2..=3)).filter(tempo) {
        return Word::Tempo(n, n);
    }
    if let Some(n) = plain.strip_suffix(['*', '★']).and_then(|n| number(n, 1..=1)).filter(|&n| usize::from(n) < RATINGS) {
        return Word::Stars(if plus { upward(n as u8) } else { 1 << n });
    }
    let key = |name: &str| match unsafe { nu_studio_camelot(name.as_ptr(), name.len(), 0) } {
        0 => None,
        key => Some(if plus { kin(key) } else { 1 << key }),
    };
    if plain.starts_with(|c: char| c.is_ascii_digit()) && plain.ends_with(['a', 'b']) {
        if let Some(keys) = key(plain) {
            return Word::Key(keys);
        }
    }
    if let Some(n) = number(&low, 2..=3).filter(|n| (60..=200).contains(n)) {
        return Word::Loose(Loose::Tempo(n));
    }
    if let Some(color) = NAMES.iter().skip(1).position(|name| *name == low) {
        return Word::Loose(Loose::Color(color as u8 + 1));
    }
    if let Some(genre) = genres.iter().position(|name| !name.is_empty() && name.to_lowercase() == low) {
        return Word::Loose(Loose::Genre(genre));
    }
    if text.starts_with(|c: char| c.is_ascii_uppercase()) {
        if let Some(keys) = key(text.trim_end_matches('+')) {
            return Word::Loose(Loose::Key(keys));
        }
    }
    Word::Text
}

fn understand(text: &str, enter: bool, genres: &[&str]) -> Option<(Quick, Vec<u8>, String)> {
    let words: Vec<(&str, Word)> = text.split_whitespace().map(|text| (text, word(text, genres))).collect();
    let sure = words.iter().any(|(_, word)| matches!(word, Word::Tempo(..) | Word::Stars(_) | Word::Key(_)));
    let whole = enter && sure && !words.iter().any(|(_, word)| matches!(word, Word::Text | Word::Open));
    let (mut quick, mut chosen, mut rest, mut found) = (Quick::default(), vec![0; genres.len()], Vec::new(), false);
    for (text, word) in words {
        match word {
            Word::Tempo(a, b) => (quick.low, quick.high) = (a, b),
            Word::Stars(stars) => quick.ratings |= stars,
            Word::Key(keys) if enter => quick.keys |= keys,
            Word::Loose(Loose::Tempo(n)) if whole => (quick.low, quick.high) = (n, n),
            Word::Loose(Loose::Key(keys)) if whole => quick.keys |= keys,
            Word::Loose(Loose::Color(color)) if whole => quick.colors |= 1 << color,
            Word::Loose(Loose::Genre(genre)) if whole => chosen[genre] = 1,
            Word::Open if !enter => {}
            _ => {
                rest.push(text);
                continue;
            }
        }
        found = true;
    }
    found.then(|| (quick, chosen, rest.join(" ")))
}

fn name(key: u8) -> String {
    format!("{}{}", (key - 1) % 12 + 1, if key > 12 { "B" } else { "A" })
}

fn without(kept: &[String], other: &[String]) -> Vec<(u8, String)> {
    let kept: Vec<String> = kept.iter().map(|name| name.to_lowercase()).collect();
    let mut left: Vec<&str> = other.iter().map(String::as_str).filter(|name| !kept.contains(&name.to_lowercase())).collect();
    let holds = |name: &str, part: &str| name.to_lowercase().contains(&part.to_lowercase());
    let mut rules = Vec::new();
    loop {
        let parts = left.iter().flat_map(|&name| name.char_indices().flat_map(move |(at, _)| (1..=2).filter_map(move |size| name.get(at..at + size))));
        let part = parts.filter(|part| !kept.iter().any(|name| holds(name, part)))
            .map(|part| (left.iter().filter(|name| holds(name, part)).count(), Reverse(part.len()), Reverse(part))).max();
        match part {
            Some((count, _, Reverse(part))) if count > 1 => {
                left.retain(|name| !holds(name, part));
                rules.push((9, part.to_owned()));
            }
            _ => break,
        }
    }
    rules.extend(left.into_iter().map(|name| (2, name.to_owned())));
    rules
}

fn spellings(names: &[String], codes: &[u8]) -> Vec<(String, u8)> {
    let mut all: Vec<(String, u8)> = (1..KEYS as u8).map(|key| (name(key), key)).collect();
    for (text, &key) in names.iter().zip(codes).chain([(&String::new(), &0)]) {
        if !all.iter().any(|(known, _)| known.eq_ignore_ascii_case(text)) {
            all.push((text.clone(), key));
        }
    }
    all[KEYS - 1..].sort();
    all
}

#[derive(Deserialize)]
struct Ask {
    low: u16,
    high: u16,
    keys: u32,
    colors: u16,
    ratings: u8,
    names: Vec<String>,
    codes: Vec<u8>,
    genres: Vec<String>,
    others: Vec<String>,
    tags: Vec<String>,
    every: bool,
}

fn draft(ask: &Ask) -> Value {
    let row = |property: &str, operator: u8, left: String, right: String| json!({"property": property, "operator": operator, "left": left, "right": right, "unit": ""});
    let is = |property: &str, value: String| row(property, 1, value, String::new());
    let mut sure = Vec::new();
    if ask.low > 0 {
        sure.push(row("bpm", 5, format!("{}.5", ask.low - 1), format!("{}.5", ask.high)));
    }
    if ask.ratings != 0 {
        let (low, high) = (ask.ratings.trailing_zeros(), 7 - ask.ratings.leading_zeros());
        sure.push(if low == high { is("rating", low.to_string()) } else { row("rating", 5, low.to_string(), high.to_string()) });
    }
    let not = |property: &str, rules: Vec<(u8, String)>| rules.into_iter().map(|(operator, text)| row(property, operator, text, String::new())).collect::<Vec<_>>();
    let (mut picks, mut spelled) = (Vec::<(Vec<Value>, Vec<Value>)>::new(), Vec::new());
    let bits = |mask: u32, count: usize| (0..count).partition::<Vec<_>, _>(|&n| mask >> n & 1 == 1);
    if ask.keys != 0 {
        let split = |on: bool| spellings(&ask.names, &ask.codes).into_iter().filter(|(_, key)| (ask.keys >> key & 1 == 1) == on).map(|(text, _)| text).collect::<Vec<_>>();
        let (chosen, other) = (split(true), split(false));
        let one = ask.keys.count_ones() == 1;
        let rules = if one { vec![is("key", chosen[0].clone())] } else { not("key", without(&chosen, &other)) };
        if one {
            spelled = chosen[1..].to_vec();
        }
        picks.push((chosen.into_iter().map(|text| is("key", text)).collect(), rules));
    }
    if ask.colors != 0 {
        let (chosen, other) = bits(ask.colors.into(), COLORS);
        picks.push((chosen.iter().map(|c| is("grouping", c.to_string())).collect(), other.iter().map(|c| row("grouping", 2, c.to_string(), String::new())).collect()));
    }
    if !ask.genres.is_empty() {
        let same = |other: &&String| !ask.genres.iter().any(|genre| genre.to_lowercase() == other.to_lowercase());
        picks.push((ask.genres.iter().map(|g| is("genre", g.clone())).collect(), not("genre", ask.others.iter().filter(same).map(|g| (2, g.clone())).collect())));
    }
    let tags: Vec<Value> = ask.tags.iter().map(|tag| row("myTag", 8, tag.clone(), String::new())).collect();
    let mut left = false;
    if ask.every || tags.len() < 2 {
        sure.extend(tags);
    } else if sure.is_empty() && picks.is_empty() {
        picks.push((tags, Vec::new()));
    } else {
        left = true;
    }
    let loose = sure.is_empty() && picks.len() == 1 && picks[0].0.len() > 1;
    if loose {
        spelled.clear();
    }
    for (chosen, other) in picks {
        sure.extend(if loose || chosen.len() == 1 { chosen } else { other });
    }
    json!({"draft": {"name": "", "all": !loose, "rows": sure}, "left": left, "spelled": spelled})
}

unsafe fn list<'a, T>(data: *const T, count: usize) -> &'a [T] {
    if data.is_null() || count == 0 { &[] } else { slice::from_raw_parts(data, count) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_quick_sift(
    columns: *const Columns, rows: *const u32, count: usize, quick: *const Quick, genres: *const u8, kinds: usize,
    hits: *mut u32, counts: *mut u32, size: usize,
) -> isize {
    if columns.is_null() || quick.is_null() || counts.is_null() || size != PLACES + kinds {
        return -1;
    }
    let Some(songs) = (*columns).read() else { return -1 };
    let mut found = 0;
    sift(&songs, list(rows, count), &*quick, list(genres, kinds), slice::from_raw_parts_mut(counts, size), |row| {
        if !hits.is_null() {
            hits.add(found).write(row);
        }
        found += 1;
    });
    found as isize
}

#[no_mangle]
pub unsafe extern "C" fn nu_quick_axis(bpms: *const u32, cells: *mut Cell) -> usize {
    let found = axis(list(bpms, TEMPOS));
    if !cells.is_null() {
        std::ptr::copy_nonoverlapping(found.as_ptr(), cells, found.len());
    }
    found.len()
}

#[no_mangle]
pub unsafe extern "C" fn nu_quick_press(quick: *mut Quick, part: u8, value: u16, add: bool, bpms: *const u32) {
    if let Some(quick) = quick.as_mut() {
        *quick = press(*quick, part, value, add, list(bpms, TEMPOS));
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_quick_span(quick: *mut Quick, part: u8, from: u16, to: u16) {
    if let Some(quick) = quick.as_mut() {
        *quick = span(*quick, part, from, to);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_quick_fit(bpm: f64, percent: f64, key: u8, quick: *mut Quick) {
    if let Some(quick) = quick.as_mut() {
        *quick = fit(bpm, percent, key);
    }
}

#[no_mangle]
pub extern "C" fn nu_quick_center(keys: u32) -> u8 {
    center(keys)
}

#[no_mangle]
pub unsafe extern "C" fn nu_quick_read(
    text: *const u8, size: usize, enter: bool, names: *const u8, length: usize, quick: *mut Quick, chosen: *mut u8, kinds: usize, rest: *mut u8,
) -> isize {
    let (Ok(text), Ok(names)) = (std::str::from_utf8(list(text, size)), std::str::from_utf8(list(names, length))) else { return -1 };
    let genres: Vec<&str> = names.split('\0').collect();
    let Some((found, picked, left)) = understand(text, enter, &genres) else { return -1 };
    if quick.is_null() || chosen.is_null() || rest.is_null() || picked.len() != kinds || left.len() > size {
        return -1;
    }
    *quick = found;
    std::ptr::copy_nonoverlapping(picked.as_ptr(), chosen, kinds);
    std::ptr::copy_nonoverlapping(left.as_ptr(), rest, left.len());
    left.len() as isize
}

#[no_mangle]
pub unsafe extern "C" fn nu_quick_draft(ask: *const u8, size: usize, out: *mut u8, room: usize) -> usize {
    let Ok(ask) = serde_json::from_slice::<Ask>(list(ask, size)) else { return 0 };
    let text = draft(&ask).to_string();
    if !out.is_null() && text.len() <= room {
        std::ptr::copy_nonoverlapping(text.as_ptr(), out, text.len());
    }
    text.len()
}

#[cfg(test)]
#[path = "quick_tests.rs"]
mod tests;
