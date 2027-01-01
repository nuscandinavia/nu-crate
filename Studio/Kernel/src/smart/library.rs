use super::rule::*;
use memchr::memmem::Finder;
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null;

pub const NO_DAY: i32 = i32::MIN;

#[derive(Clone, PartialEq, Debug)]
pub struct Track {
    pub texts: [u32; TEXTS],
    pub numbers: [i32; NUMBERS],
    pub dates: [i32; DATES],
}

#[derive(Clone, PartialEq, Debug)]
pub struct Shelf {
    pub id: String,
    pub name: String,
    pub parent: String,
    pub seq: i64,
    pub kind: i64,
    pub rule: String,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Label {
    pub id: String,
    pub name: String,
    pub group: String,
    pub gone: bool,
}

#[derive(Default)]
pub struct Library {
    pub ids: Vec<String>,
    pub tracks: Vec<Track>,
    pub places: HashMap<String, u32>,
    tag_ends: Vec<u32>,
    tag_ids: Vec<i32>,
    marks: HashMap<u32, Vec<i32>>,
    labels: Vec<Label>,
    raw: Vec<String>,
    folded: Vec<String>,
    known: HashMap<String, u32>,
    pub tags: Vec<Label>,
    pub colors: Vec<(i32, String)>,
    pub keys: Vec<String>,
    pub shelves: Vec<Shelf>,
    pub taken: Vec<String>,
    pub base: HashMap<u32, Track>,
    pub extra: HashMap<u32, i32>,
    pub gone: Vec<bool>,
    guests: Vec<u32>,
    left: Vec<bool>,
}

#[derive(Deserialize)]
struct Words<'a>(#[serde(borrow)] Cow<'a, str>);

type Row<'a> = (Words<'a>, [Words<'a>; TEXTS], [i64; NUMBERS], [Words<'a>; DATES], Vec<i64>);

#[derive(Deserialize)]
struct File<'a> {
    version: u32,
    #[serde(borrow)]
    tracks: Vec<Row<'a>>,
    tags: Vec<(String, String, String, bool)>,
    colors: Vec<(i32, String)>,
    keys: Vec<String>,
    lists: Vec<(String, String, String, i64, i64, String)>,
    taken: Vec<String>,
}

#[repr(C)]
struct Span {
    start: isize,
    count: isize,
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithBytes(a: *const c_void, bytes: *const u8, count: isize, encoding: u32, external: u8) -> *const c_void;
    fn CFStringCreateMutableCopy(a: *const c_void, limit: isize, text: *const c_void) -> *mut c_void;
    fn CFStringNormalize(text: *mut c_void, form: isize);
    fn CFStringGetLength(text: *const c_void) -> isize;
    fn CFStringGetCharacters(text: *const c_void, range: Span, out: *mut u16);
    fn CFRelease(item: *const c_void);
}

pub(crate) fn split(text: &str) -> String {
    unsafe {
        let first = CFStringCreateWithBytes(null(), text.as_ptr(), text.len() as isize, 0x0800_0100, 0);
        if first.is_null() {
            return text.to_owned();
        }
        let copy = CFStringCreateMutableCopy(null(), 0, first);
        CFRelease(first);
        if copy.is_null() {
            return text.to_owned();
        }
        CFStringNormalize(copy, 0);
        let count = CFStringGetLength(copy);
        let mut units = vec![0u16; count as usize];
        CFStringGetCharacters(copy, Span { start: 0, count }, units.as_mut_ptr());
        CFRelease(copy);
        String::from_utf16_lossy(&units)
    }
}

pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    for c in split(text).chars() {
        match c {
            '\u{300}'..='\u{36f}' | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}'
            | '\u{fe20}'..='\u{fe2f}' | '\u{3099}' | '\u{309a}' => {}
            '\u{ff01}'..='\u{ff5e}' => out.push(char::from((c as u32 - 0xfee0) as u8).to_ascii_lowercase()),
            '\u{3000}' => out.push(' '),
            '\u{3041}'..='\u{3096}' | '\u{309d}'..='\u{309e}' => out.push(char::from_u32(c as u32 + 0x60).unwrap_or(c)),
            'ß' | 'ẞ' => out.push_str("ss"),
            'œ' | 'Œ' => out.push_str("oe"),
            'æ' | 'Æ' => out.push_str("ae"),
            'ﬀ' => out.push_str("ff"),
            'ﬁ' => out.push_str("fi"),
            'ﬂ' => out.push_str("fl"),
            'ﬃ' => out.push_str("ffi"),
            'ﬄ' => out.push_str("ffl"),
            'ﬅ' | 'ﬆ' => out.push_str("st"),
            _ => out.push(c.to_ascii_lowercase()),
        }
    }
    out
}

pub fn civil(year: i64, month: i64, day: i64) -> i32 {
    let year = year + (month - 1).div_euclid(12);
    let month = (month - 1).rem_euclid(12) + 1;
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    (era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468) as i32
}

pub fn days(text: &str) -> Option<i32> {
    let bytes = text.as_bytes().get(..10)?;
    let part = |from: usize, to: usize| {
        bytes[from..to].iter().try_fold(0i64, |n, b| b.is_ascii_digit().then(|| n * 10 + i64::from(b - b'0')))
    };
    let (year, month, day) = (part(0, 4)?, part(5, 7)?, part(8, 10)?);
    let found = civil(year, month, day);
    (found > 0 && year <= 3000).then_some(found)
}

pub fn date(day: i32) -> (i64, i64) {
    let z = i64::from(day) + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (year + era * 400 + i64::from(month <= 2), month)
}

pub fn since(count: &str, unit: &str, today: i32) -> i32 {
    let count = count.trim().parse::<i64>().unwrap_or(0).clamp(0, 100_000);
    if unit.eq_ignore_ascii_case("month") {
        let (year, month) = date(today);
        civil(year, month - (count - 1).max(0), 0)
    } else {
        today - (count.max(1) - 1) as i32
    }
}

enum Test<'a> {
    Never,
    Same(usize, String, bool),
    Holds(usize, Finder<'a>, bool),
    Starts(usize, String),
    Ends(usize, String),
    Number(usize, u8, i32, i32),
    Date(usize, u8, Option<i32>, Option<i32>),
    Tag(i32, bool),
}

fn compare(op: u8, x: i32, a: i32, b: i32) -> bool {
    match op {
        1 => x == a,
        2 => x != a,
        3 => x > a,
        4 => x < a,
        5 => (a..=b).contains(&x),
        _ => false,
    }
}

fn test(pairs: &[(String, String)], today: i32) -> Test<'static> {
    let Some(property) = named(value(pairs, "PropertyName")) else { return Test::Never };
    let op = int(value(pairs, "Operator")).clamp(0, 255) as u8;
    let (left, right, unit) = (value(pairs, "ValueLeft"), value(pairs, "ValueRight"), value(pairs, "ValueUnit"));
    let column = property.column;
    match property.kind {
        Kind::Text => {
            let text = fold(left);
            match op {
                1 | 2 => Test::Same(column, text, op == 1),
                _ if text.is_empty() => Test::Never,
                8 | 9 => Test::Holds(column, Finder::new(text.as_bytes()).into_owned(), op == 8),
                10 => Test::Starts(column, text),
                11 => Test::Ends(column, text),
                _ => Test::Never,
            }
        }
        Kind::Tag if matches!(op, 8 | 9) => Test::Tag(int(left), op == 8),
        Kind::Tag => Test::Never,
        Kind::Color if matches!(op, 1 | 2) => Test::Number(column, op, int(left), 0),
        Kind::Color => Test::Never,
        Kind::Time if left.contains(':') || right.contains(':') => {
            let read = |t: &str| t.split_once(':').map_or_else(|| clamped(t), |(m, s)| clamped(m) * 60 + clamped(s));
            Test::Number(column, op, read(left), read(right))
        }
        Kind::Bpm | Kind::Number | Kind::Time | Kind::Stars => Test::Number(column, op, clamped(left), clamped(right)),
        Kind::Date => match op {
            6 | 7 => Test::Date(column, op, Some(since(left, unit, today)), None),
            1..=5 => Test::Date(column, op, days(left), days(right)),
            _ => Test::Never,
        },
    }
}

fn dated(op: u8, day: i32, a: Option<i32>, b: Option<i32>) -> bool {
    if day == NO_DAY {
        return false;
    }
    match (op, a, b) {
        (2, None, _) => true,
        (6, Some(start), _) => day >= start,
        (7, Some(start), _) => day < start,
        (5, Some(a), Some(b)) => compare(5, day, a, b),
        (5, ..) | (_, None, _) => false,
        (op, Some(a), _) => compare(op, day, a, 0),
    }
}

pub struct Matcher {
    all: bool,
    tests: Vec<Test<'static>>,
    pub dated: bool,
}

impl Matcher {
    pub fn new(rule: Option<&Rule>, today: i32) -> Self {
        let tests: Vec<_> = rule.into_iter().flat_map(Rule::conditions).map(|c| test(c, today)).collect();
        let dated = tests.iter().any(|t| matches!(t, Test::Date(_, 6 | 7, ..)));
        Self { all: rule.is_none_or(Rule::all), tests, dated }
    }
}

impl Library {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let file: File = serde_json::from_slice(bytes).ok()?;
        if file.version != 1 {
            return None;
        }
        let mut lib = Library { colors: file.colors, taken: file.taken, ..Default::default() };
        lib.known.reserve(file.tracks.len() * 4);
        for row in file.tracks {
            lib.push(row);
        }
        lib.tags = file.tags.into_iter().map(|(id, name, group, gone)| Label { id, name, group, gone }).collect();
        lib.labels = lib.tags.clone();
        lib.keys = file.keys;
        lib.keys.sort_by_key(|k| {
            let digits = k.bytes().take_while(u8::is_ascii_digit).count();
            (digits == 0, k[..digits].parse::<u32>().unwrap_or(0), k.clone())
        });
        lib.keys.dedup();
        lib.shelves = file.lists.into_iter().map(|(id, name, parent, seq, kind, rule)| Shelf { id, name, parent, seq, kind, rule }).collect();
        lib.shelves.sort_by_key(|s| s.seq);
        Some(lib)
    }

    fn push(&mut self, (id, texts, numbers, dates, tags): Row) -> u32 {
        let row = Track {
            texts: texts.map(|t| self.word(&t.0)),
            numbers: numbers.map(|n| n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32),
            dates: dates.map(|d| days(&d.0).unwrap_or(NO_DAY)),
        };
        let known = self.places.get(id.0.as_ref()).copied().filter(|at| self.guests.contains(at));
        if let Some(at) = known {
            self.tracks[at as usize] = row;
            self.base.remove(&at);
            return at;
        }
        let at = self.tracks.len() as u32;
        self.places.insert(id.0.clone().into_owned(), at);
        self.ids.push(id.0.into_owned());
        self.tracks.push(row);
        self.tag_ids.extend(tags.iter().map(|&t| t as i32));
        self.tag_ends.push(self.tag_ids.len() as u32);
        at
    }

    pub fn host(&mut self, rows: &str) -> Vec<u32> {
        let rows: Vec<Row> = serde_json::from_str(rows).unwrap_or_default();
        let mut now = Vec::new();
        for row in rows {
            if self.places.get(row.0 .0.as_ref()).is_none_or(|at| self.guests.contains(at)) {
                now.push(self.push(row));
            }
        }
        let was = std::mem::take(&mut self.guests);
        self.guests = was.iter().chain(&now).copied().collect();
        self.guests.sort_unstable();
        self.guests.dedup();
        self.left = vec![false; self.ids.len()];
        for at in self.guests.iter().filter(|at| !now.contains(at)) {
            self.left[*at as usize] = true;
        }
        self.guests.clone()
    }

    pub fn word(&mut self, text: &str) -> u32 {
        if let Some(&at) = self.known.get(text) {
            return at;
        }
        let at = self.raw.len() as u32;
        self.raw.push(text.to_owned());
        self.folded.push(fold(text));
        self.known.insert(text.to_owned(), at);
        at
    }

    fn tags_of(&self, at: usize) -> &[i32] {
        match self.marks.get(&(at as u32)) {
            Some(own) => own,
            None => self.linked(at),
        }
    }

    pub fn mark(&mut self, groups: &[(String, Vec<(u32, String)>)], links: &[(String, Vec<u32>, Vec<u32>)]) -> Vec<u32> {
        let live: Vec<Label> = groups.iter().flat_map(|(group, tags)| tags.iter().map(move |(id, name)| Label { id: id.to_string(), name: name.clone(), group: group.clone(), gone: false })).collect();
        let rest: Vec<Label> = self.labels.iter().filter(|old| live.iter().all(|new| new.id != old.id)).map(|old| Label { gone: true, ..old.clone() }).collect();
        self.tags = live.into_iter().chain(rest).collect();
        let marks: HashMap<u32, Vec<i32>> = links.iter().filter_map(|(id, on, off)| {
            let at = *self.places.get(id)?;
            let kept = self.linked(at as usize).iter().copied().filter(|tag| !off.contains(&(*tag as u32)));
            Some((at, kept.chain(on.iter().map(|&tag| tag as i32)).collect()))
        }).collect();
        let was = std::mem::replace(&mut self.marks, marks);
        was.keys().chain(self.marks.keys()).copied().filter(|at| was.get(at) != self.marks.get(at)).collect()
    }

    fn linked(&self, at: usize) -> &[i32] {
        let start = if at == 0 { 0 } else { self.tag_ends[at - 1] as usize };
        &self.tag_ids[start..self.tag_ends[at] as usize]
    }

    fn passes(&self, test: &Test, at: usize) -> bool {
        let row = &self.tracks[at];
        let text = |column: usize| self.folded[row.texts[column] as usize].as_str();
        match test {
            Test::Never => false,
            Test::Same(column, wanted, same) => (text(*column) == wanted) == *same,
            Test::Holds(column, finder, inside) => {
                let text = text(*column);
                !text.is_empty() && finder.find(text.as_bytes()).is_some() == *inside
            }
            Test::Starts(column, wanted) => text(*column).starts_with(wanted.as_str()),
            Test::Ends(column, wanted) => text(*column).ends_with(wanted.as_str()),
            Test::Number(column, op, a, b) => compare(*op, row.numbers[*column], *a, *b),
            Test::Date(column, op, a, b) => dated(*op, row.dates[*column], *a, *b),
            Test::Tag(id, inside) => self.tags_of(at).contains(id) == *inside,
        }
    }

    pub fn holds(&self, matcher: &Matcher, at: usize) -> bool {
        !matcher.tests.is_empty() && self.gone.get(at) != Some(&true) && self.left.get(at) != Some(&true)
            && if matcher.all { matcher.tests.iter().all(|t| self.passes(t, at)) } else { matcher.tests.iter().any(|t| self.passes(t, at)) }
    }

    pub fn members(&self, matcher: &Matcher) -> Vec<u32> {
        (0..self.tracks.len()).filter(|&at| self.holds(matcher, at)).map(|at| at as u32).collect()
    }

    pub fn words(&self, column: usize) -> Vec<&str> {
        let mut counts: HashMap<u32, usize> = HashMap::new();
        for row in &self.tracks {
            *counts.entry(row.texts[column]).or_default() += 1;
        }
        let mut found: Vec<_> = counts.into_iter().map(|(at, n)| (n, self.raw[at as usize].as_str())).filter(|(_, t)| !t.is_empty()).collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        found.into_iter().map(|(_, t)| t).collect()
    }
}
