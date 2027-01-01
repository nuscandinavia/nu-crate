use super::library::days;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Text,
    Bpm,
    Number,
    Time,
    Stars,
    Date,
    Color,
    Tag,
}

pub struct Property {
    pub name: &'static str,
    pub label: &'static str,
    pub kind: Kind,
    pub column: usize,
}

const fn property(name: &'static str, label: &'static str, kind: Kind, column: usize) -> Property {
    Property { name, label, kind, column }
}

pub const TEXTS: usize = 13;
pub const NUMBERS: usize = 6;
pub const DATES: usize = 3;
pub const NAME: usize = 0;
pub const ARTIST: usize = 1;
pub const ALBUM: usize = 2;
pub const ALBUM_ARTIST: usize = 3;
pub const PRODUCER: usize = 4;
pub const REMIXED_BY: usize = 5;
pub const GENRE: usize = 6;
pub const LABEL: usize = 7;
pub const KEY: usize = 8;
pub const COMMENTS: usize = 9;
pub const MIX_NAME: usize = 11;
pub const ORIGINAL_ARTIST: usize = 12;
pub const BPM: usize = 0;
pub const RATING: usize = 2;
pub const PLAYS: usize = 4;
pub const YEAR: usize = 5;
pub const COLOR: usize = 3;
pub const RELEASED: usize = 2;

pub const PROPERTIES: [Property; 23] = [
    property("album", "Album", Kind::Text, 2),
    property("albumArtist", "Album artist", Kind::Text, 3),
    property("artist", "Artist", Kind::Text, ARTIST),
    property("bpm", "BPM", Kind::Bpm, BPM),
    property("grouping", "Color", Kind::Color, COLOR),
    property("comments", "Comments", Kind::Text, COMMENTS),
    property("producer", "Composer", Kind::Text, 4),
    property("stockDate", "Date added", Kind::Date, 0),
    property("dateCreated", "Date created", Kind::Date, 1),
    property("counter", "Play count", Kind::Number, PLAYS),
    property("fileName", "File name", Kind::Text, 10),
    property("genre", "Genre", Kind::Text, GENRE),
    property("key", "Key", Kind::Text, KEY),
    property("label", "Label", Kind::Text, LABEL),
    property("mixName", "Mix name", Kind::Text, 11),
    property("myTag", "My Tag", Kind::Tag, 0),
    property("originalArtist", "Original artist", Kind::Text, 12),
    property("rating", "Rating", Kind::Stars, RATING),
    property("dateReleased", "Release date", Kind::Date, RELEASED),
    property("remixedBy", "Remixer", Kind::Text, 5),
    property("duration", "Time", Kind::Time, 1),
    property("name", "Track title", Kind::Text, NAME),
    property("year", "Year", Kind::Number, 5),
];

pub fn named(name: &str) -> Option<&'static Property> {
    PROPERTIES.iter().find(|p| p.name == name)
}

impl Kind {
    pub fn operators(self) -> &'static [u8] {
        match self {
            Kind::Text => &[1, 2, 8, 9, 10, 11],
            Kind::Bpm | Kind::Number | Kind::Time | Kind::Stars => &[1, 2, 3, 4, 5],
            Kind::Date => &[1, 2, 3, 4, 6, 7, 5],
            Kind::Color => &[1, 2],
            Kind::Tag => &[8, 9],
        }
    }
    pub fn word(self) -> &'static str {
        match self {
            Kind::Text => "text",
            Kind::Bpm => "bpm",
            Kind::Number => "number",
            Kind::Time => "time",
            Kind::Stars => "stars",
            Kind::Date => "date",
            Kind::Color => "color",
            Kind::Tag => "tag",
        }
    }
    pub fn says(self, operator: u8) -> &'static str {
        match (operator, self) {
            (1, _) => "is",
            (2, _) => "is not",
            (3, Kind::Date) => "is after",
            (4, Kind::Date) => "is before",
            (3, _) => "is more than",
            (4, _) => "is less than",
            (5, _) => "is in the range",
            (6, _) => "is in the last",
            (7, _) => "is not in the last",
            (8, _) => "contains",
            (9, _) => "does not contain",
            (10, _) => "starts with",
            (11, _) => "ends with",
            _ => "",
        }
    }
}

type Pair = (String, String);

#[derive(Clone, PartialEq, Debug)]
pub enum Part {
    Condition(Vec<Pair>),
    Other(String),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rule {
    pub head: Vec<Pair>,
    pub parts: Vec<Part>,
}

pub fn value<'a>(pairs: &'a [Pair], name: &str) -> &'a str {
    pairs.iter().find(|p| p.0 == name).map_or("", |p| &p.1)
}

pub fn set(pairs: &mut Vec<Pair>, name: &str, to: &str) {
    match pairs.iter_mut().find(|p| p.0 == name) {
        Some(pair) => pair.1 = to.to_owned(),
        None => pairs.push((name.to_owned(), to.to_owned())),
    }
}

pub fn int(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.as_bytes().first() {
        Some(b'-') => (-1i32, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    digits.bytes().take_while(u8::is_ascii_digit).fold(0i32, |n, b| n.wrapping_mul(10).wrapping_add(i32::from(b - b'0'))).wrapping_mul(sign)
}

pub fn clamped(text: &str) -> i32 {
    let text = text.trim();
    let end = text.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || i == 0 && (c == '-' || c == '+'))).map_or(text.len(), |(i, _)| i);
    match text[..end].parse::<i64>() {
        Ok(n) => n.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        Err(_) if end > 12 => if text.starts_with('-') { i32::MIN } else { i32::MAX },
        Err(_) => 0,
    }
}

fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(12).position(|b| b == b';');
        let letter = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            code => code.strip_prefix('#').and_then(|n| match n.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok(),
                None => n.parse().ok(),
            }).and_then(char::from_u32),
        });
        match (letter, end) {
            (Some(letter), Some(end)) => {
                out.push(letter);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn escaped(text: &str) -> Cow<'_, str> {
    if text.chars().all(|c| matches!(c, ' '..='~') && !matches!(c, '"' | '&' | '<' | '>' | '^' | '`')) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        match c {
            '"' => out.push_str("&quot;"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '^' | '`' => out.push_str(&format!("&#{};", c as u32)),
            ' '..='~' => out.push(c),
            _ => out.push_str(&format!("&#{};", c as u32)),
        }
    }
    Cow::Owned(out)
}

struct Tag<'a> {
    name: &'a str,
    pairs: Vec<Pair>,
    closed: bool,
    end: usize,
}

fn tag(text: &str, start: usize) -> Option<Tag<'_>> {
    let bytes = text.as_bytes();
    let space = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) { at += 1; }
        at
    };
    let word = |at: usize| at + bytes[at..].iter().take_while(|b| !b.is_ascii_whitespace() && !b"=/>\"'<".contains(b)).count();
    let from = start + 1;
    let mut at = word(from);
    let name = &text[from..at];
    if name.is_empty() {
        return None;
    }
    let mut pairs = Vec::new();
    loop {
        at = space(at);
        match bytes.get(at)? {
            b'>' => return Some(Tag { name, pairs, closed: false, end: at + 1 }),
            b'/' if bytes.get(at + 1) == Some(&b'>') => return Some(Tag { name, pairs, closed: true, end: at + 2 }),
            _ => {}
        }
        let end = word(at);
        if end == at {
            return None;
        }
        let key = &text[at..end];
        at = space(end);
        if bytes.get(at) != Some(&b'=') {
            return None;
        }
        at = space(at + 1);
        let quote = *bytes.get(at).filter(|q| b"\"'".contains(q))?;
        let stop = at + 1 + bytes[at + 1..].iter().position(|&b| b == quote)?;
        pairs.push((key.to_owned(), decoded(&text[at + 1..stop])));
        at = stop + 1;
    }
}

fn skipped(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    for (open, close) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>"), ("<!", ">")] {
        if rest.starts_with(open) {
            return rest[open.len()..].find(close).map(|n| at + open.len() + n + close.len());
        }
    }
    None
}

fn closing(text: &str, at: usize) -> Option<usize> {
    text[at..].starts_with("</").then(|| text[at..].find('>').map(|n| at + n + 1)).flatten()
}

fn whole(text: &str, start: usize) -> Option<usize> {
    let first = tag(text, start)?;
    let (mut at, mut depth) = (first.end, usize::from(!first.closed));
    while depth > 0 {
        at += text[at..].find('<')?;
        if let Some(end) = skipped(text, at) {
            at = end;
        } else if let Some(end) = closing(text, at) {
            at = end;
            depth -= 1;
        } else {
            let next = tag(text, at)?;
            at = next.end;
            depth += usize::from(!next.closed);
        }
    }
    Some(at)
}

impl Rule {
    pub fn parse(text: &str) -> Option<Self> {
        let mut at = text.find('<')?;
        while let Some(end) = skipped(text, at) {
            at = end + text[end..].find('<')?;
        }
        let head = tag(text, at)?;
        if head.name != "NODE" {
            return None;
        }
        let mut parts = Vec::new();
        at = head.end;
        while !head.closed {
            let next = at + text[at..].find('<')?;
            if !text[at..next].trim().is_empty() {
                parts.push(Part::Other(text[at..next].to_owned()));
            }
            if closing(text, next).is_some() {
                break;
            }
            let end = match skipped(text, next) {
                Some(end) => end,
                None => whole(text, next)?,
            };
            match tag(text, next).filter(|t| t.name == "CONDITION") {
                Some(found) if found.closed => parts.push(Part::Condition(found.pairs)),
                Some(found) if text[found.end..end].trim() == "</CONDITION>" => parts.push(Part::Condition(found.pairs)),
                _ => parts.push(Part::Other(text[next..end].to_owned())),
            }
            at = end;
        }
        Some(Self { head: head.pairs, parts })
    }

    pub fn new(id: &str, all: bool) -> Self {
        let head = [("Id", signed(id)), ("LogicalOperator", if all { "1" } else { "2" }.to_owned()), ("AutomaticUpdate", "0".to_owned())];
        Self { head: head.map(|(k, v)| (k.to_owned(), v)).into(), parts: Vec::new() }
    }

    pub fn write(&self) -> String {
        fn pairs(out: &mut String, pairs: &[Pair]) {
            for (name, value) in pairs {
                out.push(' ');
                out.push_str(name);
                out.push_str("=\"");
                out.push_str(&escaped(value));
                out.push('"');
            }
        }
        let mut out = String::from("<NODE");
        pairs(&mut out, &self.head);
        if self.parts.is_empty() {
            out.push_str("/>");
            return out;
        }
        out.push('>');
        for part in &self.parts {
            match part {
                Part::Condition(values) => {
                    out.push_str("<CONDITION");
                    pairs(&mut out, values);
                    out.push_str("/>");
                }
                Part::Other(raw) => out.push_str(raw),
            }
        }
        out.push_str("</NODE>");
        out
    }

    pub fn all(&self) -> bool {
        int(value(&self.head, "LogicalOperator")) != 2
    }

    pub fn conditions(&self) -> impl Iterator<Item = &Vec<Pair>> {
        self.parts.iter().filter_map(|p| match p {
            Part::Condition(pairs) => Some(pairs),
            Part::Other(_) => None,
        })
    }
}

pub fn signed(id: &str) -> String {
    (id.parse::<i64>().unwrap_or(0) as i32).to_string()
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub property: String,
    pub operator: u8,
    pub left: String,
    pub right: String,
    pub unit: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kept: Option<usize>,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub name: String,
    pub all: bool,
    pub rows: Vec<Row>,
}

fn hundredths(text: &str) -> Option<i32> {
    let text = text.trim().replace(',', ".");
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() && part.is_empty() || !digits(whole) || !digits(part) || whole.len() > 6 || part.len() > 2 {
        return None;
    }
    Some(whole.parse().unwrap_or(0) * 100 + format!("{part:0<2}").parse::<i32>().ok()?)
}

fn tempo(stored: &str) -> String {
    let n = clamped(stored);
    let text = format!("{}.{:02}", n / 100, (n % 100).abs());
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn seconds(text: &str) -> Option<i32> {
    let digits = |s: &str| (!s.is_empty() && s.len() < 7 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<i32>().ok()).flatten();
    match text.trim().split(':').collect::<Vec<_>>()[..] {
        [minutes, rest] => Some(digits(minutes)? * 60 + digits(rest).filter(|&s| s < 60)?),
        [minutes] => Some(digits(minutes)? * 60),
        _ => None,
    }
}

pub fn clock(stored: &str) -> String {
    let n = clamped(stored).max(0);
    format!("{}:{:02}", n / 60, n % 60)
}

fn plain(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.len() < 10 && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse::<i32>().map_or(String::new(), |n| n.to_string()))
}

impl Row {
    pub fn shown(pairs: &[Pair], kept: usize) -> Self {
        let get = |name| value(pairs, name).to_owned();
        let mut row = Row { property: get("PropertyName"), operator: int(value(pairs, "Operator")).clamp(0, 255) as u8,
                            left: get("ValueLeft"), right: get("ValueRight"), unit: get("ValueUnit"), kept: Some(kept) };
        let Some(kind) = named(&row.property).map(|p| p.kind) else { return row };
        let range = row.operator == 5;
        match kind {
            Kind::Bpm => {
                row.left = tempo(&row.left);
                row.right = if range { tempo(&row.right) } else { String::new() };
            }
            Kind::Time => {
                row.left = clock(&row.left);
                row.right = if range { clock(&row.right) } else { String::new() };
            }
            Kind::Date if matches!(row.operator, 6 | 7) => {
                row.unit = if row.unit.eq_ignore_ascii_case("month") { "month" } else { "day" }.to_owned();
                row.right = String::new();
                return row;
            }
            Kind::Stars | Kind::Number => {
                row.left = clamped(&row.left).to_string();
                row.right = if range { clamped(&row.right).to_string() } else { String::new() };
            }
            Kind::Color => (row.left, row.right) = (int(&row.left).to_string(), String::new()),
            Kind::Tag => (row.left, row.right) = ((int(&row.left) as u32).to_string(), String::new()),
            Kind::Text | Kind::Date => if !range { row.right = String::new() },
        }
        row.unit = String::new();
        row
    }

    pub fn stored(&self) -> Option<[String; 3]> {
        let kind = named(&self.property)?.kind;
        if !kind.operators().contains(&self.operator) {
            return None;
        }
        let range = self.operator == 5;
        let numbers = |read: &dyn Fn(&str) -> Option<i32>| {
            let left = read(&self.left)?;
            let right = if range { Some(read(&self.right)?) } else { None };
            let (low, high) = right.map_or((left, None), |r| (left.min(r), Some(left.max(r))));
            Some((low.to_string(), high.map(|n| n.to_string())))
        };
        let (left, right, unit) = match kind {
            Kind::Text if self.operator >= 8 && self.left.is_empty() => return None,
            Kind::Text => (self.left.clone(), String::new(), ""),
            Kind::Bpm => {
                let (left, right) = numbers(&hundredths)?;
                (left, right.unwrap_or_else(|| "0".to_owned()), "0")
            }
            Kind::Time => {
                let (left, right) = numbers(&seconds)?;
                (left, right.unwrap_or_default(), "")
            }
            Kind::Number => {
                let (left, right) = numbers(&|t| plain(t)?.parse().ok())?;
                (left, right.unwrap_or_default(), "")
            }
            Kind::Stars => {
                let (left, right) = numbers(&|t| plain(t)?.parse().ok().filter(|n| (0..=5).contains(n)))?;
                (left, right.unwrap_or_else(|| "0".to_owned()), "")
            }
            Kind::Color => (plain(&self.left).filter(|t| t.len() == 1 && t.as_str() < "9")?, String::new(), ""),
            Kind::Tag => {
                let id = self.left.trim();
                id.parse::<i64>().ok().filter(|&n| n != 0)?;
                (signed(id), String::new(), "")
            }
            Kind::Date if matches!(self.operator, 6 | 7) => {
                let count = plain(&self.left).filter(|t| t != "0")?;
                (count, String::new(), if self.unit == "month" { "month" } else { "day" })
            }
            Kind::Date => {
                let day = |t: &str| (t.len() == 10).then(|| days(t)).flatten().map(|_| t.to_owned());
                let left = day(&self.left)?;
                if range {
                    let right = day(&self.right)?;
                    if left > right { (right, left, "") } else { (left, right, "") }
                } else {
                    (left, String::new(), "")
                }
            }
        };
        Some([unit.to_owned(), left, right])
    }
}

impl Draft {
    pub fn of(name: &str, rule: &Rule) -> Self {
        Self { name: name.to_owned(), all: rule.all(), rows: rule.conditions().enumerate().map(|(i, pairs)| Row::shown(pairs, i)).collect() }
    }

    pub fn missing(&self, old: Option<&Rule>) -> Vec<usize> {
        self.rows.iter().enumerate().filter(|(_, row)| !row.untouched(old) && row.stored().is_none()).map(|(i, _)| i).collect()
    }

    pub fn rule(&self, id: &str, old: Option<&Rule>) -> Rule {
        let mut rule = Rule::new(id, self.all);
        if let Some(old) = old {
            rule.head = old.head.clone();
            set(&mut rule.head, "Id", &signed(id));
            if old.all() != self.all {
                set(&mut rule.head, "LogicalOperator", if self.all { "1" } else { "2" });
            }
        }
        let before: Vec<&Vec<Pair>> = old.map_or_else(Vec::new, |old| old.conditions().collect());
        for row in &self.rows {
            let from = row.kept.and_then(|at| before.get(at));
            let mut pairs = from.map_or_else(Vec::new, |p| (*p).clone());
            if !row.untouched(old) {
                let Some([unit, left, right]) = row.stored() else { continue };
                for (name, to) in [("PropertyName", row.property.as_str()), ("Operator", &row.operator.to_string()),
                                   ("ValueUnit", &unit), ("ValueLeft", &left), ("ValueRight", &right)] {
                    set(&mut pairs, name, to);
                }
            }
            rule.parts.push(Part::Condition(pairs));
        }
        if let Some(old) = old {
            rule.parts.extend(old.parts.iter().filter(|p| matches!(p, Part::Other(_))).cloned());
        }
        rule
    }
}

impl Row {
    fn untouched(&self, old: Option<&Rule>) -> bool {
        self.kept.is_some_and(|at| old.is_some_and(|old| old.conditions().nth(at).is_some_and(|pairs| Row::shown(pairs, at) == *self)))
    }
}
