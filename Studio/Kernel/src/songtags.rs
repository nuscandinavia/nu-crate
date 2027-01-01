use crate::journal::hand;
use crate::keys::nu_studio_camelot;
use crate::smart::library;
use crate::tagfile::Tags;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

pub type Texts = BTreeMap<String, String>;

pub const FIELDS: [&str; 18] = [
    "title", "artist", "album", "albumArtist", "remixer", "originalArtist", "composer", "lyricist", "subtitle", "label", "genre", "key", "comment", "isrc",
    "released", "year", "track", "disc",
];

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SongTags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub remixer: String,
    pub original_artist: String,
    pub composer: String,
    pub lyricist: String,
    pub subtitle: String,
    pub label: String,
    pub genre: String,
    pub key: String,
    pub comment: String,
    pub isrc: String,
    pub released: String,
    pub year: u32,
    pub track: u32,
    pub disc: u32,
}

impl From<&Tags> for SongTags {
    fn from(tags: &Tags) -> Self {
        let tags = tags.clone();
        Self {
            title: tags.title, artist: tags.artist, album: tags.album, album_artist: tags.album_artist, remixer: tags.remixer, original_artist: tags.original_artist,
            composer: tags.composer, lyricist: tags.lyricist, subtitle: tags.subtitle, label: tags.label, genre: tags.genre, key: tags.key, comment: tags.comment,
            isrc: tags.isrc, released: tags.released, year: tags.year, track: tags.track, disc: tags.disc,
        }
    }
}

enum Slot<'a> {
    Text(&'a mut String),
    Number(&'a mut u32),
}

impl SongTags {
    fn slot(&mut self, field: &str) -> Option<Slot<'_>> {
        Some(match field {
            "title" => Slot::Text(&mut self.title),
            "artist" => Slot::Text(&mut self.artist),
            "album" => Slot::Text(&mut self.album),
            "albumArtist" => Slot::Text(&mut self.album_artist),
            "remixer" => Slot::Text(&mut self.remixer),
            "originalArtist" => Slot::Text(&mut self.original_artist),
            "composer" => Slot::Text(&mut self.composer),
            "lyricist" => Slot::Text(&mut self.lyricist),
            "subtitle" => Slot::Text(&mut self.subtitle),
            "label" => Slot::Text(&mut self.label),
            "genre" => Slot::Text(&mut self.genre),
            "key" => Slot::Text(&mut self.key),
            "comment" => Slot::Text(&mut self.comment),
            "isrc" => Slot::Text(&mut self.isrc),
            "released" => Slot::Text(&mut self.released),
            "year" => Slot::Number(&mut self.year),
            "track" => Slot::Number(&mut self.track),
            "disc" => Slot::Number(&mut self.disc),
            _ => return None,
        })
    }
    pub fn get(&self, field: &str) -> String {
        match self.clone().slot(field) {
            Some(Slot::Text(text)) => text.clone(),
            Some(Slot::Number(n)) if *n > 0 => n.to_string(),
            _ => String::new(),
        }
    }
    pub fn put(&mut self, field: &str, value: &str) {
        match self.slot(field) {
            Some(Slot::Text(text)) => value.clone_into(text),
            Some(Slot::Number(n)) => *n = value.parse().unwrap_or(0),
            None => {}
        }
    }
    fn shown(&self, field: &str) -> String {
        if field == "year" && self.year == 0 { year(&self.released).map(|year| year.to_string()).unwrap_or_default() } else { self.get(field) }
    }
}

fn fold(text: &str) -> String {
    let text = library::fold(text);
    if text.is_ascii() { text } else { text.replace(['ø', 'Ø'], "o").replace(['đ', 'ð', 'Đ', 'Ð'], "d").replace(['ł', 'Ł'], "l").replace(['ı', 'İ'], "i") }
}

fn year(day: &str) -> Option<u32> {
    day.get(..4)?.parse().ok().filter(|year| *year > 0)
}

fn day(text: &str, month_first: bool) -> Option<String> {
    let parts: Vec<&str> = if text.len() == 8 && text.bytes().all(|c| c.is_ascii_digit()) {
        vec![&text[..4], &text[4..6], &text[6..]]
    } else {
        text.split(['-', '/', '.']).map(str::trim).collect()
    };
    let [a, b, c] = parts[..] else { return None };
    let (y, m, d) = if a.len() == 4 { (a, b, c) } else if month_first && text.contains('/') { (c, a, b) } else { (c, b, a) };
    if y.len() != 4 || [m, d].iter().any(|part| !(1..=2).contains(&part.len())) || [y, m, d].iter().any(|part| !part.bytes().all(|c| c.is_ascii_digit())) {
        return None;
    }
    let (y, m, d): (u32, u32, u32) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = y % 4 == 0 && y % 100 != 0 || y % 400 == 0;
    let last = match m {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    (y > 0 && (1..=last).contains(&d)).then(|| format!("{y:04}-{m:02}-{d:02}"))
}

fn part(text: &str) -> bool {
    let digits = |text: &str, n: usize| text.len() == n && text.bytes().all(|c| c.is_ascii_digit());
    digits(text, 4) || text.split_once('-').is_some_and(|(y, m)| digits(y, 4) && digits(m, 2))
}

pub fn clean(field: &str, text: &str) -> Result<String, &'static str> {
    clean_in(field, text, false)
}

fn clean_in(field: &str, text: &str, month_first: bool) -> Result<String, &'static str> {
    let text = if field == "comment" { text.trim().to_owned() } else { text.split_whitespace().collect::<Vec<_>>().join(" ") };
    let count = |most: u32| {
        let first = text.split('/').next().unwrap_or("").trim();
        first.parse::<u32>().ok().filter(|n| *n <= most).map(|n| if n == 0 { String::new() } else { n.to_string() }).ok_or("Use a whole number.")
    };
    match field {
        "title" if text.is_empty() => Err("A track needs a title."),
        _ if text.is_empty() => Ok(text),
        "released" if part(&text) => Err("Add the day too, like 2026-03-26."),
        "released" => day(&text, month_first).ok_or("Write the date like 2026-03-26."),
        "year" => text.parse::<u32>().ok().filter(|year| (1000..=9999).contains(year)).map(|year| year.to_string()).ok_or("Use four digits for the year."),
        "track" => count(9999),
        "disc" => count(999),
        "isrc" => {
            let code: String = text.chars().filter(|c| !matches!(c, '-' | ' ')).collect::<String>().to_ascii_uppercase();
            let fits = code.len() == 12 && code.bytes().enumerate().all(|(at, c)| if at < 2 { c.is_ascii_uppercase() } else if at < 5 { c.is_ascii_alphanumeric() } else { c.is_ascii_digit() });
            if fits { Ok(code) } else { Err("An ISRC looks like USABC2600001.") }
        }
        "key" if unsafe { nu_studio_camelot(text.as_ptr(), text.len(), 0) } == 0 => Err("Use a key such as 8A or Am."),
        _ => Ok(text),
    }
}

#[derive(Deserialize, Clone, Debug)]
pub struct Row {
    id: String,
    tags: SongTags,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Ask {
    set: Texts,
    #[serde(rename = "monthFirst")]
    month_first: bool,
    count: bool,
    changes: bool,
    values: Option<String>,
}

#[derive(Serialize, Debug, PartialEq, Default)]
struct Shared {
    text: String,
    mixed: bool,
}

#[derive(Serialize, Debug, PartialEq)]
struct Change {
    id: String,
    set: Texts,
}

#[derive(Serialize, Debug, Default)]
struct Answer {
    fields: BTreeMap<&'static str, Shared>,
    problems: BTreeMap<String, &'static str>,
    note: Option<&'static str>,
    changed: usize,
    changes: Vec<Change>,
    values: Vec<String>,
}

fn edited(tags: &SongTags, wants: &Texts, number: Option<u32>) -> SongTags {
    let mut next = tags.clone();
    for (field, value) in wants {
        next.put(field, value);
    }
    if let Some(number) = number {
        next.track = number;
    }
    if wants.contains_key("released") && !wants.contains_key("year") && next.released != tags.released && [None, year(&tags.released)].contains(&Some(tags.year).filter(|n| *n > 0)) {
        next.year = year(&next.released).unwrap_or(next.year);
    }
    if next.album.is_empty() && !tags.album.is_empty() && !wants.contains_key("albumArtist") {
        next.album_artist.clear();
    }
    next
}

const MOST: usize = 4;

fn answer(rows: &[Row], ask: &Ask) -> Answer {
    let mut out = Answer::default();
    let mut wants = Texts::new();
    for (field, text) in &ask.set {
        match clean_in(field, text, ask.month_first) {
            Ok(value) => drop(wants.insert(field.clone(), value)),
            Err(problem) => drop(out.problems.insert(field.clone(), problem)),
        }
    }
    let first = ask.count.then(|| wants.remove("track").and_then(|n| n.parse().ok()).unwrap_or(1));
    let next: Vec<SongTags> = rows.iter().zip(0..).map(|(row, at)| edited(&row.tags, &wants, first.map(|first| first + at))).collect();
    for field in FIELDS {
        let mut all = next.iter().map(|tags| tags.shown(field));
        let text = all.next().unwrap_or_default();
        out.fields.insert(field, if all.all(|other| other == text) { Shared { text, mixed: false } } else { Shared { text: String::new(), mixed: true } });
    }
    let loose = |tags: &SongTags| tags.album.is_empty() && !tags.album_artist.is_empty();
    if rows.iter().zip(&next).any(|(row, next)| loose(next) && !loose(&row.tags)) {
        out.note = Some("Rekordbox keeps an album artist only with an album.");
    }
    out.changed = rows.iter().zip(&next).filter(|(row, next)| row.tags != **next).count();
    if let Some(field) = &ask.values {
        let mut seen = HashMap::<String, usize>::new();
        for row in rows {
            *seen.entry(row.tags.shown(field)).or_default() += 1;
        }
        let mut all: Vec<_> = seen.into_iter().filter(|(text, _)| !text.is_empty()).collect();
        all.sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out.values = all.into_iter().take(MOST).map(|(text, _)| text).collect();
    }
    if ask.changes && out.problems.is_empty() {
        out.changes = rows.iter().zip(&next).filter_map(|(row, next)| {
            let set: Texts = FIELDS.iter().filter(|field| row.tags.get(field) != next.get(field)).map(|field| ((*field).to_owned(), next.get(field))).collect();
            (!set.is_empty()).then(|| Change { id: row.id.clone(), set })
        }).collect();
    }
    out
}

struct Name {
    text: String,
    plain: String,
    count: [u32; 5],
}

#[derive(Default)]
pub struct Shelf {
    kinds: [Vec<Name>; 4],
}

#[derive(Serialize, Debug, PartialEq)]
struct Hint {
    text: String,
    lead: bool,
}

const COLUMNS: [(usize, usize); 8] = [(0, 0), (0, 1), (0, 2), (0, 3), (0, 4), (1, 0), (2, 0), (3, 0)];
const BREAKS: [&str; 6] = [", ", " & ", " x ", " feat. ", " ft. ", " vs. "];

impl Shelf {
    fn new(text: &str) -> Self {
        let mut seen: [HashMap<&str, [u32; 5]>; 4] = Default::default();
        for song in text.split('\u{1e}') {
            for (value, (kind, role)) in song.split('\u{1f}').zip(COLUMNS) {
                if !value.trim().is_empty() {
                    seen[kind].entry(value).or_default()[role] += 1;
                }
            }
        }
        Self { kinds: seen.map(|names| names.into_iter().map(|(text, count)| Name { plain: fold(text), text: text.to_owned(), count }).collect()) }
    }
    fn find(&self, kind: usize, role: usize, query: &str, most: usize) -> Vec<&Name> {
        let mut found: Vec<_> = self.kinds[kind].iter().filter_map(|name| {
            let rank = if name.plain == query {
                0
            } else if name.plain.starts_with(query) {
                1
            } else if name.plain.match_indices(query).any(|(at, _)| name.plain[..at].chars().next_back().is_some_and(|c| !c.is_alphanumeric())) {
                2
            } else {
                return None;
            };
            Some((rank, Reverse(name.count[role]), Reverse(name.count.iter().sum::<u32>()), &name.plain, name))
        }).collect();
        found.sort_unstable_by(|a, b| (a.0, a.1, a.2, a.3, &a.4.text).cmp(&(b.0, b.1, b.2, b.3, &b.4.text)));
        found.into_iter().take(most).map(|row| row.4).collect()
    }
    fn hints(&self, kind: usize, role: usize, typed: &str, most: usize) -> Vec<Hint> {
        let query = fold(typed.trim());
        if query.is_empty() || kind >= self.kinds.len() || role >= 5 {
            return vec![];
        }
        let known = self.kinds[kind].iter().any(|name| name.text == typed.trim());
        let lead = |plain: &str, query: &str| !known && plain.starts_with(query);
        let mut out: Vec<Hint> = self.find(kind, role, &query, most + 1).into_iter().filter(|name| name.text != typed.trim())
            .map(|name| Hint { text: name.text.clone(), lead: lead(&name.plain, &query) }).take(most).collect();
        let split = BREAKS.iter().filter_map(|mark| typed.rfind(mark).map(|at| at + mark.len())).max();
        if let Some((head, tail)) = split.filter(|_| kind == 0 && out.is_empty() && !known).map(|at| typed.split_at(at)) {
            let query = fold(tail.trim());
            if !query.is_empty() {
                out = self.find(kind, role, &query, most).into_iter().map(|name| Hint { text: format!("{head}{}", name.text), lead: name.plain.starts_with(&query) && name.text != tail.trim() })
                    .filter(|hint| hint.text != typed.trim()).collect();
            }
        }
        for (at, hint) in out.iter_mut().enumerate() {
            hint.lead &= at == 0;
        }
        out
    }
}

unsafe fn bytes<'a>(input: *const u8, length: usize) -> &'a [u8] {
    if input.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(input, length) }
}

/// # Safety
/// input points to length readable bytes. The result is null or goes to nu_songtags_close once.
#[no_mangle]
pub unsafe extern "C" fn nu_songtags_open(input: *const u8, length: usize) -> *mut Vec<Row> {
    let rows = std::panic::catch_unwind(|| serde_json::from_slice::<Vec<Row>>(bytes(input, length)).ok());
    rows.ok().flatten().map_or(std::ptr::null_mut(), |rows| Box::into_raw(Box::new(rows)))
}

/// # Safety
/// rows came from nu_songtags_open, input points to length readable bytes and size is writable.
/// The result is null or goes to nu_journal_release.
#[no_mangle]
pub unsafe extern "C" fn nu_songtags_ask(rows: *const Vec<Row>, input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if rows.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let made = std::panic::catch_unwind(|| serde_json::to_vec(&answer(&*rows, &serde_json::from_slice(bytes(input, length)).ok()?)).ok());
    made.ok().flatten().map_or(std::ptr::null_mut(), |bytes| hand(bytes, size))
}

/// # Safety
/// rows came from nu_songtags_open and is not used again.
#[no_mangle]
pub unsafe extern "C" fn nu_songtags_close(rows: *mut Vec<Row>) {
    if !rows.is_null() {
        drop(Box::from_raw(rows));
    }
}

/// # Safety
/// input points to length readable bytes. The result goes to nu_songtags_clear once.
#[no_mangle]
pub unsafe extern "C" fn nu_songtags_shelf(input: *const u8, length: usize) -> *mut Shelf {
    let shelf = std::panic::catch_unwind(|| Shelf::new(&String::from_utf8_lossy(bytes(input, length)))).unwrap_or_default();
    Box::into_raw(Box::new(shelf))
}

/// # Safety
/// shelf came from nu_songtags_shelf, input points to length readable bytes and size is writable.
/// The result is null or goes to nu_journal_release.
#[no_mangle]
pub unsafe extern "C" fn nu_songtags_suggest(shelf: *const Shelf, kind: usize, role: usize, most: usize, input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if shelf.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let made = std::panic::catch_unwind(|| serde_json::to_vec(&(*shelf).hints(kind, role, std::str::from_utf8(bytes(input, length)).ok()?, most)).ok());
    made.ok().flatten().map_or(std::ptr::null_mut(), |bytes| hand(bytes, size))
}

/// # Safety
/// shelf came from nu_songtags_shelf and is not used again.
#[no_mangle]
pub unsafe extern "C" fn nu_songtags_clear(shelf: *mut Shelf) {
    if !shelf.is_null() {
        drop(Box::from_raw(shelf));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rows(songs: serde_json::Value) -> Vec<Row> {
        songs.as_array().unwrap().iter().enumerate().map(|(n, tags)| Row { id: n.to_string(), tags: serde_json::from_value(tags.clone()).unwrap() }).collect()
    }
    fn ask(rows: &[Row], set: serde_json::Value, count: bool) -> Answer {
        answer(rows, &Ask { set: serde_json::from_value(set).unwrap(), count, changes: true, ..Default::default() })
    }
    fn changes(answer: &Answer) -> serde_json::Value {
        serde_json::to_value(answer.changes.iter().map(|change| &change.set).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn slash_dates_follow_the_editors_region() {
        let songs = rows(json!([{}, {}]));
        let edit = |date: &str, first: bool| {
            answer(&songs, &serde_json::from_value(json!({"set": {"released": date}, "monthFirst": first, "changes": true})).unwrap())
        };
        for (date, first, expected) in [("03/04/2026", true, "2026-03-04"), ("03/04/2026", false, "2026-04-03"),
                                       ("2/29/2024", true, "2024-02-29"), ("2026/3/4", false, "2026-03-04")] {
            let result = edit(date, first);
            assert_eq!(result.fields["released"].text, expected);
            assert_eq!(result.changes.len(), 2);
            assert!(result.changes.iter().all(|change| change.set["released"] == expected));
        }
        assert!(edit("13/04/2026", true).problems.contains_key("released"));
        assert!(edit("04/13/2026", false).problems.contains_key("released"));
    }

    #[test]
    fn values_are_checked_and_tidied() {
        for (field, typed, value) in [
            ("title", "  A   song ", "A song"), ("album", "", ""), ("comment", " two\nlines ", "two\nlines"), ("album", "two\nlines", "two lines"),
            ("released", "2021-03-26", "2021-03-26"), ("released", "26/03/2021", "2021-03-26"), ("released", "6.3.2021", "2021-03-06"), ("released", "20210326", "2021-03-26"),
            ("released", "2024-02-29", "2024-02-29"), ("released", "", ""), ("year", "1999", "1999"), ("track", "3/12", "3"), ("track", " 07 ", "7"), ("track", "0", ""), ("disc", "2", "2"),
            ("isrc", "no-x01-26-00001", "NOX012600001"), ("key", "Am", "Am"), ("key", "8a", "8a"), ("key", "", ""),
        ] {
            assert_eq!(clean(field, typed), Ok(value.to_owned()), "{field} {typed}");
        }
        for (field, typed) in [
            ("title", "  "), ("released", "2021"), ("released", "2021-03"), ("released", "2023-02-29"), ("released", "2021-13-01"), ("released", "soon"), ("released", "1-2-3"),
            ("released", "2021-03-26-1"), ("year", "99"), ("year", "20211"), ("year", "x"), ("track", "x"), ("track", "-1"), ("track", "10000"), ("disc", "1000"),
            ("isrc", "NOX01260000"), ("isrc", "1OX012600001"), ("key", "H9"),
        ] {
            assert!(clean(field, typed).is_err(), "{field} {typed}");
        }
        assert_eq!(clean("released", "2021"), Err("Add the day too, like 2026-03-26."));
    }

    #[test]
    fn several_songs_share_what_they_share_and_only_touched_fields_change() {
        let songs = rows(json!([
            {"title": "One", "artist": "A", "album": "L", "albumArtist": "VA", "year": 2021, "track": 3, "comment": "x"},
            {"title": "Two", "artist": "A", "album": "M", "albumArtist": "VA", "year": 2021, "comment": "x"},
            {"title": "Three", "artist": "A", "album": "", "released": "2021-04-05", "comment": "y"}]));
        let start = ask(&songs, json!({}), false);
        assert_eq!((start.changes.len(), start.problems.len()), (0, 0));
        assert_eq!(start.fields["artist"], Shared { text: "A".into(), mixed: false });
        assert_eq!(start.fields["year"], Shared { text: "2021".into(), mixed: false });
        assert!(start.fields["title"].mixed && start.fields["album"].mixed && start.fields["comment"].mixed && !start.fields["label"].mixed);
        let next = ask(&songs, json!({"label": "New", "album": "M"}), false);
        assert_eq!(changes(&next), json!([{"album": "M", "label": "New"}, {"label": "New"}, {"album": "M", "label": "New"}]));
        let none = ask(&songs, json!({"artist": "A"}), false);
        assert_eq!(none.changes.len(), 0);
        let counted = ask(&songs, json!({"track": "7"}), true);
        assert_eq!(changes(&counted), json!([{"track": "7"}, {"track": "8"}, {"track": "9"}]));
        assert_eq!(changes(&ask(&songs, json!({}), true)), json!([{"track": "1"}, {"track": "2"}, {"track": "3"}]));
        let wrong = ask(&songs, json!({"year": "99", "label": "New"}), false);
        assert_eq!((next.changed, none.changed, counted.changed), (3, 0, 3));
        let values = |field: &str| answer(&songs, &Ask { values: Some(field.into()), ..Default::default() }).values;
        assert_eq!((values("comment"), values("year"), values("album"), values("label")), (vec!["x".to_owned(), "y".into()], vec!["2021".into()], vec!["L".into(), "M".into()], vec![]));
        assert_eq!((wrong.changes.len(), wrong.problems.keys().map(String::as_str).collect::<Vec<_>>()), (0, vec!["year"]));
    }

    #[test]
    fn a_year_follows_its_release_and_an_album_artist_its_album() {
        let songs = rows(json!([{"title": "T", "released": "2021-04-05", "year": 2021}, {"title": "T", "released": "2021-04-05", "year": 1999}, {"title": "T"}]));
        let next = ask(&songs, json!({"released": "2023-01-02"}), false);
        assert_eq!(changes(&next), json!([{"released": "2023-01-02", "year": "2023"}, {"released": "2023-01-02"}, {"released": "2023-01-02", "year": "2023"}]));
        assert_eq!(changes(&ask(&songs[..1], json!({"released": ""}), false)), json!([{"released": ""}]));
        assert_eq!(changes(&ask(&songs[..1], json!({"released": "2023-01-02", "year": "2020"}), false)), json!([{"released": "2023-01-02", "year": "2020"}]));
        let songs = rows(json!([{"title": "T", "album": "L", "albumArtist": "VA"}, {"title": "T", "albumArtist": "VA"}]));
        assert_eq!(changes(&ask(&songs, json!({"album": ""}), false)), json!([{"album": "", "albumArtist": ""}]));
        let loose = ask(&songs[..1], json!({"album": "", "albumArtist": "VA"}), false);
        assert_eq!((changes(&loose), loose.note.is_some()), (json!([{"album": ""}]), true));
        assert_eq!(ask(&songs, json!({"label": "New"}), false).note, None);
    }

    #[test]
    fn a_file_gives_the_same_tags() {
        let file = Tags { title: "T".into(), album_artist: "VA".into(), year: 2020, track: 4, tracks: 12, ..Default::default() };
        let tags = SongTags::from(&file);
        assert_eq!((tags.get("title"), tags.get("albumArtist"), tags.get("year"), tags.get("track"), tags.get("disc")), ("T".into(), "VA".into(), "2020".into(), "4".into(), String::new()));
        assert!(FIELDS.iter().all(|field| tags.clone().slot(field).is_some()) && tags.clone().slot("bpm").is_none());
    }

    #[test]
    fn suggestions_come_from_the_library() {
        let song = |values: [&str; 8]| values.join("\u{1f}");
        let shelf = Shelf::new(&[
            song(["Nørth Line", "", "", "", "", "Blue Hour", "Own Label", "DNB"]),
            song(["Nørth Line", "", "", "", "", "Blue Hour", "Own Label", "DNB"]),
            song(["Northern Kid", "", "Line Out", "", "", "Bluebird", "Other", "TECHNO"]),
            song(["Line Out", "", "North Only Remix", "", "", "", "", ""]),
        ].join("\u{1e}"));
        let texts = |kind, role, typed: &str| shelf.hints(kind, role, typed, 6).into_iter().map(|hint| (hint.text, hint.lead)).collect::<Vec<_>>();
        assert_eq!(texts(0, 0, "nor"), [("Nørth Line".to_owned(), true), ("Northern Kid".into(), false), ("North Only Remix".into(), false)]);
        assert_eq!(texts(0, 2, "nor")[0].0, "North Only Remix");
        assert_eq!(texts(0, 0, "line"), [("Line Out".to_owned(), true), ("Nørth Line".into(), false)]);
        assert_eq!(texts(0, 0, "kid"), [("Northern Kid".to_owned(), false)]);
        assert_eq!(texts(0, 0, "line out"), [("Line Out".to_owned(), true)]);
        assert_eq!(texts(0, 0, "Line Out"), []);
        assert_eq!(texts(0, 0, "Someone, north l"), [("Someone, Nørth Line".to_owned(), true)]);
        assert_eq!(texts(1, 0, "blue"), [("Blue Hour".to_owned(), true), ("Bluebird".into(), false)]);
        assert_eq!(texts(1, 0, "ue"), []);
        assert_eq!(texts(2, 0, " "), []);
        assert_eq!(shelf.hints(0, 0, "n", 1).len(), 1);
    }

    #[test]
    fn a_large_library_answers_at_once() {
        let text = (0..12_000).map(|n| format!("Artist {} Ståle\u{1f}VA {}\u{1f}\u{1f}\u{1f}Writer {n}\u{1f}Album {}\u{1f}Label {}\u{1f}G{}", n / 2, n % 50, n / 3, n % 900, n % 20)).collect::<Vec<_>>().join("\u{1e}");
        let began = std::time::Instant::now();
        let shelf = Shelf::new(&text);
        let built = began.elapsed();
        let began = std::time::Instant::now();
        for typed in ["a", "ar", "art", "arti", "artist 1", "stale", "wri", "zzz", "va, artist 3", "å"] {
            shelf.hints(0, 0, typed, 6);
        }
        let asked = began.elapsed() / 10;
        println!("suggestions: built in {built:?}, one answer in {asked:?}");
        assert!(asked.as_millis() < 60, "{asked:?}");
    }
}
