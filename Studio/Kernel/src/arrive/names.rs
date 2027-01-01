use super::text::mend;
use crate::smart::fold;
use crate::tagfile::Tags;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const MIXES: [&str; 20] = [
    "original mix", "extended mix", "radio edit", "radio mix", "club mix", "extended version", "original version", "dub mix", "extended remix", "vip mix", "instrumental mix", "extended", "instrumental",
    "acapella", "vip", "dub", "remix", "rework", "bootleg", "edit",
];
const HEARD: [&str; 14] = ["mix", "remix", "edit", "version", "dub", "vip", "rework", "bootleg", "flip", "instrumental", "acapella", "feat", "ft", "remaster"];
const NOISE: [&str; 40] = [
    "free download", "free dl", "freedl", "free", "download", "out now", "official audio", "official video", "official music video", "official lyric video", "official visualizer", "official visualiser", "lyric video", "lyrics", "audio",
    "hq", "hd", "4k", "320", "320kbps", "320 kbps", "mp3", "wav", "aiff", "flac", "premiere", "exclusive", "preview", "hypeddit", "buy = free download", "buy = free dl", "click buy for free download", "free download in description",
    "music video", "visualizer", "visualiser", "with lyrics", "high quality", "free release", "supported by",
];
const POOL: [&str; 24] = [
    "clean", "dirty", "explicit", "intro", "outro", "quick hit", "short edit", "clean intro", "dirty intro", "clean extended", "dirty extended", "intro clean", "intro dirty", "intro - clean", "intro - dirty", "clean short edit", "dirty short edit",
    "acap in", "acap out", "main", "super clean", "clap in", "aca in", "aca out",
];
const SITES: [&str; 26] = [".com", ".net", ".org", ".me", ".io", ".ru", ".fm", ".pm", ".cc", ".info", ".to", ".co", ".is", ".pro", ".club", ".xyz", ".vip", ".dj", ".music", ".biz", ".nu", ".de", ".uk", ".link", ".site", ".store"];
const SMALL: [&str; 10] = ["a", "an", "and", "the", "of", "in", "on", "to", "for", "or"];
const SHORT: [&str; 34] = [
    "DJ", "MC", "VIP", "UK", "US", "USA", "NYC", "LA", "EP", "LP", "II", "III", "IV", "VI", "VII", "VIII", "IX", "XX", "XXL", "TV", "FM", "AM", "PM", "UKG", "DNB", "BPM", "OK", "SOS", "XTC", "NY", "ID", "MDMA", "LSD", "TBT",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Names {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub artist: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub genre: String,
    #[serde(skip_serializing_if = "none")]
    pub track: u32,
    #[serde(skip_serializing_if = "none")]
    pub year: u32,
    pub sure: bool,
}

fn none(n: &u32) -> bool {
    *n == 0
}

#[derive(Default)]
pub struct People(HashMap<String, (String, u32)>);

impl People {
    pub fn put(&mut self, artist: &str) {
        for name in std::iter::once(artist).chain(artist.split([',', '&'])).map(str::trim).filter(|n| n.chars().count() > 1) {
            let count = &mut self.0.entry(fold(name)).or_insert_with(|| (name.to_owned(), 0)).1;
            *count += 1;
            if artist == name && !artist.contains(',') && loud(&self.0[&fold(name)].0) && !loud(name) {
                if let Some(held) = self.0.get_mut(&fold(name)) {
                    name.clone_into(&mut held.0);
                }
            }
        }
    }
    pub fn knows(&self, name: &str) -> bool {
        let name = name.trim();
        !name.is_empty() && (self.0.contains_key(&fold(name)) || lead(name).is_some_and(|lead| self.0.contains_key(&fold(lead))))
    }
    fn spelled(&self, name: &str) -> Option<&str> {
        self.0.get(&fold(name.trim())).filter(|held| held.1 > 1).map(|held| held.0.as_str())
    }
}

fn lead(name: &str) -> Option<&str> {
    let low = name.to_ascii_lowercase();
    let end = [",", " & ", " feat", " ft.", " ft ", " vs", " x ", " and "].iter().filter_map(|cut| low.find(cut)).min()?;
    name.get(..end).map(str::trim).filter(|n| n.chars().count() > 1)
}

fn loud(text: &str) -> bool {
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    letters > 1 && text.chars().all(|c| !c.is_lowercase())
}

fn shouted(text: &str) -> bool {
    loud(text) && text.chars().filter(|c| c.is_alphabetic()).count() >= 8 && text.split_whitespace().filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() > 1).count() >= 2
}

fn calm(text: &str) -> String {
    text.split(' ')
        .enumerate()
        .map(|(n, word)| {
            let core: String = word.chars().filter(|c| c.is_alphanumeric()).collect();
            let low = word.to_lowercase();
            let vowels = core.chars().any(|c| "AEIOUYÆØÅÄÖÜÉ".contains(c));
            if SHORT.contains(&core.as_str()) || core.chars().any(|c| c.is_ascii_digit()) || core.contains('.') || (core.len() <= 4 && !vowels && core.len() > 1) || word.matches('.').count() > 1 {
                return word.to_owned();
            }
            if n > 0 && SMALL.contains(&low.as_str()) {
                return low;
            }
            let mut up = true;
            low.chars()
                .flat_map(|c| {
                    let out: Vec<char> = if up && c.is_alphabetic() { c.to_uppercase().collect() } else { vec![c] };
                    up = matches!(c, '(' | '[' | '-' | '/' | '&') || up && !c.is_alphabetic();
                    out
                })
                .collect()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn site(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric()).to_ascii_lowercase();
    word.starts_with("www.") || word.starts_with("http") || SITES.iter().any(|end| word.strip_suffix(end).is_some_and(|rest| rest.len() > 2 && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')))
}

fn spam(inside: &str) -> bool {
    let low = inside.trim().to_lowercase();
    let low = low.trim_matches(|c: char| !c.is_alphanumeric());
    NOISE.contains(&low) || low.split_whitespace().any(site) || low.starts_with("free download") || low.starts_with("free dl")
}

fn brackets(text: &str) -> Vec<(usize, usize)> {
    let (mut out, mut open) = (Vec::new(), None);
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' if open.is_none() => open = Some(at),
            ')' | ']' | '}' => {
                if let Some(from) = open.take() {
                    out.push((from, at + 1));
                }
            }
            _ => {}
        }
    }
    out
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches(|c: char| c == '-' || c == '|' || c == '_' || c.is_whitespace()).to_owned()
}

fn sweep(text: &str) -> String {
    let mut out = text.to_owned();
    for (from, to) in brackets(text).into_iter().rev() {
        if spam(&text[from + 1..to - 1]) {
            out.replace_range(from..to, " ");
        }
    }
    let parts: Vec<&str> = out.split(" - ").collect();
    if parts.len() > 1 {
        out = parts.iter().filter(|part| !spam(part) || part.trim().chars().count() < 3).copied().collect::<Vec<_>>().join(" - ");
    }
    for tail in ["free download", "free dl", "official video", "official audio", "out now", "**", "||"] {
        while out.trim_end().to_lowercase().ends_with(tail) && out.trim_end().len() > tail.len() + 2 {
            out = out.trim_end()[..out.trim_end().len() - tail.len()].to_owned();
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    if words.len() > 1 && words.iter().any(|w| site(w)) {
        out = words.into_iter().filter(|w| !site(w)).collect::<Vec<_>>().join(" ");
    }
    let out = squeeze(&out);
    if out.is_empty() { squeeze(text) } else { out }
}

fn original(title: &str) -> Option<String> {
    let mut found = None;
    for (from, to) in brackets(title) {
        if fold(title[from + 1..to - 1].trim()) == "original mix" {
            found = Some((from, to));
        }
    }
    let cut = found.map(|(from, to)| format!("{} {}", &title[..from], &title[to..]));
    let cut = cut.or_else(|| title.to_ascii_lowercase().strip_suffix(" - original mix").map(|rest| title[..rest.len()].to_owned()))?;
    Some(squeeze(&cut)).filter(|t| !t.is_empty())
}

pub fn has_original(title: &str) -> bool {
    original(title).is_some()
}

fn mixed(title: &str) -> String {
    if title.contains(['(', '[']) {
        return title.to_owned();
    }
    let low = title.to_ascii_lowercase();
    if let Some(at) = title.rfind(" - ") {
        let tail = &low[at + 3..];
        if HEARD.iter().any(|word| tail.split_whitespace().any(|w| w == *word)) {
            return format!("{} ({})", &title[..at], title[at + 3..].trim());
        }
    }
    for mix in MIXES.iter().filter(|m| m.contains(' ')) {
        if let Some(rest) = low.strip_suffix(mix).filter(|rest| rest.ends_with(' ') && rest.trim().len() > 1) {
            return format!("{} ({})", title[..rest.len()].trim(), &title[rest.len()..]);
        }
    }
    title.to_owned()
}

fn tempo(word: &str) -> bool {
    let word = word.trim_matches(|c: char| "()[],".contains(c)).to_ascii_lowercase();
    let (number, marked) = word.strip_suffix("bpm").map_or((word.as_str(), false), |rest| (rest.trim(), true));
    number.parse::<f64>().is_ok_and(|n| (60.0..=200.0).contains(&n) && (marked || number.len() <= 5)) || word == "bpm"
}

fn wheel(word: &str) -> bool {
    let word = word.trim_matches(|c: char| "()[],".contains(c)).to_ascii_uppercase();
    word.strip_suffix(['A', 'B']).and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n))
}

fn pooled(name: &str) -> String {
    let mut words: Vec<&str> = name.split_whitespace().collect();
    let (mut keys, mut speeds) = (0, 0);
    while let Some(last) = words.last().copied() {
        if words.len() < 3 {
            break;
        }
        if wheel(last) {
            keys += 1;
        } else if tempo(last) && (last.to_ascii_lowercase().contains("bpm") || keys > 0 || words.get(words.len() - 2).is_some_and(|w| wheel(w) || *w == "-")) {
            speeds += 1;
        } else if !(matches!(last, "-" | "," | "|") && keys + speeds > 0) {
            break;
        }
        words.pop();
    }
    let mut out = if keys + speeds > 0 { words.join(" ") } else { name.to_owned() };
    if let Some((from, to)) = brackets(&out).last().copied().filter(|(_, to)| *to == out.len()) {
        let inside = out[from + 1..to - 1].trim().to_lowercase();
        if keys + speeds > 0 && matches!(inside.as_str(), "clean" | "main") {
            out.truncate(from);
        }
    }
    squeeze(&out)
}

fn count(text: &str) -> (u32, &str) {
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &text[digits..];
    if (1..=3).contains(&digits) {
        let cut = rest.trim_start_matches([' ', '.', '-', '_', ')']);
        let marked = rest.starts_with(['.', '-', '_', ')']) || rest.starts_with(" -") || rest.starts_with(' ') && digits == 2 && text.starts_with('0');
        if marked && cut.chars().any(char::is_alphabetic) {
            return (text[..digits].parse().unwrap_or(0), cut);
        }
    }
    (0, text)
}

fn copies(name: &str) -> &str {
    let name = name.trim_end();
    let cut = name.strip_suffix(')').and_then(|rest| rest.rsplit_once(" (")).filter(|(rest, n)| !rest.is_empty() && !n.is_empty() && n.len() <= 2 && n.bytes().all(|b| b.is_ascii_digit()));
    cut.map_or(name, |(rest, _)| copies(rest))
}

fn numbered(name: &str) -> Option<&str> {
    let digits = name.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &name[digits..];
    ((5..=10).contains(&digits) && rest.starts_with(['_', ' ', '-'])).then(|| rest.trim_start_matches(['_', ' ', '-'])).filter(|r| !r.is_empty())
}

#[derive(Default, Debug, PartialEq)]
struct Guess {
    title: String,
    artist: String,
    album: String,
    label: String,
    track: u32,
    clear: bool,
}

fn badge(title: &str) -> (String, String) {
    let Some((from, to)) = brackets(title).last().copied().filter(|(from, to)| *to == title.len() && title[*from..].starts_with('[')) else { return (title.to_owned(), String::new()) };
    let inside = title[from + 1..to - 1].trim();
    let last = inside.rsplit(' ').next().unwrap_or("").to_lowercase();
    if !["records", "recordings", "recs", "music", "label", "audio", "sounds", "rec"].contains(&last.as_str()) || from == 0 {
        return (title.to_owned(), String::new());
    }
    (squeeze(&title[..from]), inside.to_owned())
}

fn guess(stem: &str, folder: &str, people: &People) -> Guess {
    let raw = copies(stem);
    let shop = numbered(raw);
    let name = pooled(&sweep(&mend(shop.unwrap_or(raw))));
    let (track, rest) = count(&name);
    let mut out = Guess { track, ..Guess::default() };
    let spaced = rest.replace(" – ", " - ").replace(" — ", " - ");
    let parts: Vec<&str> = spaced.split(" - ").map(str::trim).filter(|p| !p.is_empty()).collect();
    let heard = |text: &str| HEARD.iter().any(|word| fold(text).split(|c: char| !c.is_alphanumeric()).any(|w| w == *word));
    match parts[..] {
        [] => {}
        [title] => {
            out.title = mixed(title);
            let home = mend(folder);
            let shelf: Vec<&str> = home.split(" - ").map(str::trim).collect();
            if track > 0 && shelf.len() == 2 {
                (out.artist, out.album) = (shelf[0].to_owned(), shelf[1].to_owned());
            }
        }
        [artist, title] => {
            let turned = !people.knows(artist) && people.knows(title) && !heard(title);
            let (artist, title) = if turned { (title, artist) } else { (artist, title) };
            (out.artist, out.title) = (artist.to_owned(), mixed(title));
            out.clear = !out.artist.chars().all(|c| c.is_ascii_digit() || c.is_whitespace());
        }
        [artist, album, last] if count(last).0 > 0 => {
            let (track, title) = count(last);
            out = Guess { title: mixed(title), artist: artist.to_owned(), album: album.to_owned(), track, clear: true, ..out };
        }
        [artist, title, mix] if heard(mix) => out = Guess { artist: artist.to_owned(), title: format!("{title} ({mix})"), clear: true, ..out },
        [first, second, third] if count(first).0 > 0 || first.chars().all(|c| c.is_ascii_digit()) => out = Guess { artist: second.to_owned(), title: mixed(third), clear: true, ..out },
        [artist, ref more @ ..] => out = Guess { artist: artist.to_owned(), title: more.join(" - "), ..out },
    }
    let (title, label) = badge(&out.title);
    (out.title, out.label) = (title, label);
    out
}

fn versioned(text: &str) -> bool {
    brackets(text).iter().any(|(from, to)| {
        let inside = fold(&text[from + 1..to - 1]);
        MIXES.iter().any(|mix| inside.ends_with(mix)) || POOL.contains(&inside.as_str())
    })
}

fn turned(names: &Names, guess: &Guess, people: &People) -> bool {
    let same = |a: &str, b: &str| !a.is_empty() && loosened(a) == loosened(b);
    let mut points = 0;
    if versioned(&names.artist) && !versioned(&names.title) {
        points += 2;
    }
    if people.knows(&names.title) && !people.knows(&names.artist) {
        points += 2;
    }
    if guess.clear && same(&guess.artist, &names.title) && same(&guess.title, &names.artist) {
        points += 1;
    }
    if people.knows(&names.artist) || versioned(&names.title) {
        points -= 2;
    }
    points >= 2
}

fn loosened(text: &str) -> String {
    let text = original(text).unwrap_or_else(|| text.to_owned());
    fold(&text).chars().filter(|c| c.is_alphanumeric()).collect()
}

pub struct About<'a> {
    pub stem: &'a str,
    pub folder: &'a str,
    pub people: &'a People,
    pub plain: bool,
}

pub fn read(tags: &Tags, about: &About) -> Names {
    let guess = guess(about.stem, about.folder, about.people);
    let mut out = Names {
        title: sweep(&mend(&tags.title)),
        artist: sweep(&mend(&tags.artist)),
        album: mend(&tags.album),
        label: mend(&tags.label),
        genre: mend(&tags.genre),
        track: tags.track,
        year: if tags.year > 0 { tags.year } else { tags.released.get(..4).or(tags.date.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0) },
        sure: true,
    };
    if site(&out.artist) || ["unknown artist", "unknown", "various artists", "artist"].contains(&fold(&out.artist).as_str()) && !guess.artist.is_empty() {
        out.artist.clear();
    }
    let blank = |title: &str| title.is_empty() || fold(title) == "untitled" || fold(title).strip_prefix("track ").is_some_and(|n| n.trim().bytes().all(|b| b.is_ascii_digit()));
    if blank(&out.title) {
        out.title.clone_from(&guess.title);
        out.sure &= guess.clear || !out.artist.is_empty();
        if out.artist.is_empty() {
            out.artist.clone_from(&guess.artist);
        }
        if out.track == 0 {
            out.track = guess.track;
        }
    } else if out.artist.is_empty() {
        let inner = self::guess(&out.title.replace('/', "∕"), "", about.people);
        if inner.clear && !inner.artist.is_empty() {
            (out.artist, out.title) = (inner.artist, inner.title.replace('∕', "/"));
        } else if !guess.artist.is_empty() {
            out.artist.clone_from(&guess.artist);
            out.sure = guess.clear && loosened(&guess.title) == loosened(&out.title);
        } else {
            out.artist = mend(&tags.album_artist);
        }
    } else if turned(&out, &guess, about.people) {
        std::mem::swap(&mut out.title, &mut out.artist);
    } else if let Some(rest) = out.title.get(..out.artist.len()).filter(|start| fold(start) == fold(&out.artist)).and_then(|_| out.title[out.artist.len()..].strip_prefix(" - ")) {
        out.title = rest.trim().to_owned();
    }
    if out.album.is_empty() {
        out.album.clone_from(&guess.album);
    }
    if out.label.is_empty() {
        out.label.clone_from(&guess.label);
    }
    if site(&out.album) {
        out.album.clear();
    }
    if shouted(&out.title) || shouted(&out.artist) && loud(&out.title) && out.title.contains(' ') {
        out.title = calm(&out.title);
    }
    match about.people.spelled(&out.artist).map(str::to_owned) {
        Some(known) if loud(&out.artist) || out.artist.to_lowercase() == out.artist => out.artist = known,
        None if shouted(&out.artist) => out.artist = calm(&out.artist),
        _ => {}
    }
    if about.plain {
        if let Some(cut) = original(&out.title) {
            out.title = cut;
        }
    }
    if out.title.is_empty() {
        out.title = squeeze(&mend(about.stem));
        out.sure = false;
    }
    if out.title.is_empty() {
        about.stem.clone_into(&mut out.title);
    }
    out.sure &= !out.artist.is_empty();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people() -> People {
        let mut all = People::default();
        for name in ["Nora Vale", "Nora Vale", "KAIRO", "KAIRO", "Oslo Machine", "Oslo Machine", "Mira & Jon"] {
            all.put(name);
        }
        all
    }

    fn seen(title: &str, artist: &str, stem: &str, folder: &str) -> (String, String, bool) {
        let tags = Tags { title: title.into(), artist: artist.into(), ..Tags::default() };
        let names = read(&tags, &About { stem, folder, people: &people(), plain: true });
        (names.artist, names.title, names.sure)
    }

    fn check(rows: &[(&str, &str, &str, &str, &str, &str, bool)]) {
        let wrong: Vec<String> = rows
            .iter()
            .filter_map(|&(title, artist, stem, folder, a, t, sure)| {
                let found = seen(title, artist, stem, folder);
                (found != (a.into(), t.into(), sure)).then(|| format!("{title:?} {artist:?} {stem:?} gave {found:?}, wanted {:?}", (a, t, sure)))
            })
            .collect();
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn file_names_of_shops_and_pools_are_read() {
        check(&[
            ("", "", "400868823_Paper_Harbor_Extended_Mix", "", "", "Paper Harbor (Extended Mix)", false),
            ("", "", "400868823_Paper_Harbor_Original_Mix", "", "", "Paper Harbor", false),
            ("", "", "Nora Vale - Paper Harbor (Extended Mix)", "", "Nora Vale", "Paper Harbor (Extended Mix)", true),
            ("", "", "Nora Vale - Paper Harbor (Original Mix)", "", "Nora Vale", "Paper Harbor", true),
            ("", "", "Lune Atlas - Tidal Rooms - 03 Paper Harbor", "", "Lune Atlas", "Paper Harbor", true),
            ("", "", "03 Paper Harbor", "Lune Atlas - Tidal Rooms", "Lune Atlas", "Paper Harbor", false),
            ("", "", "03 - Lune Atlas - Paper Harbor", "", "Lune Atlas", "Paper Harbor", true),
            ("", "", "A Quiet Arc - Paper Harbor (Clean) 7A 103bpm", "", "A Quiet Arc", "Paper Harbor", true),
            ("", "", "A Quiet Arc - Paper Harbor (Dirty) 7A 103bpm", "", "A Quiet Arc", "Paper Harbor (Dirty)", true),
            ("", "", "Lune Atlas - Paper Harbor - 8A - 126", "", "Lune Atlas", "Paper Harbor", true),
            ("", "", "Lune_Atlas_-_Paper_Harbor", "", "Lune Atlas", "Paper Harbor", true),
            ("", "", "Lune Atlas - Paper Harbor (1)", "", "Lune Atlas", "Paper Harbor", true),
            ("", "", "Paper Harbor - KAIRO", "", "KAIRO", "Paper Harbor", true),
            ("", "", "Lune Atlas - Paper Harbor (Nora Vale Remix) [Tidal Records]", "", "Lune Atlas", "Paper Harbor (Nora Vale Remix)", true),
            ("", "", "Lune Atlas - Paper Harbor - Extended Mix", "", "Lune Atlas", "Paper Harbor (Extended Mix)", true),
            ("", "", "Lune Atlas - Paper Harbor [FREE DOWNLOAD]", "", "Lune Atlas", "Paper Harbor", true),
            ("", "", "Lune Atlas - 1999", "", "Lune Atlas", "1999", true),
            ("", "", "99 Problems in Oslo", "", "", "99 Problems in Oslo", false),
            ("", "", "final_master_v3", "", "", "final master v3", false),
        ]);
    }

    #[test]
    fn broken_tags_are_mended() {
        check(&[
            ("Nora Vale", "Paper Harbor", "x", "", "Nora Vale", "Paper Harbor", true),
            ("Lune Atlas", "Paper Harbor (Extended Mix)", "x", "", "Lune Atlas", "Paper Harbor (Extended Mix)", true),
            ("Lune Atlas - Paper Harbor", "", "x", "", "Lune Atlas", "Paper Harbor", true),
            ("Lune Atlas - Paper Harbor", "Lune Atlas", "x", "", "Lune Atlas", "Paper Harbor", true),
            ("PAPER HARBOR (EXTENDED MIX)", "NORA VALE", "x", "", "Nora Vale", "Paper Harbor (Extended Mix)", true),
            ("GLASS", "KAIRO", "x", "", "KAIRO", "GLASS", true),
            ("DJ VIP RMX OF THE NIGHT", "ANTARCTIC NIGHT SHIFT", "x", "", "Antarctic Night Shift", "DJ VIP RMX of the Night", true),
            ("KjÃ¦rlighet i Ã…sgÃ¥rd", "Lune Atlas", "x", "", "Lune Atlas", "Kjærlighet i Åsgård", true),
            ("Donâ€™t Look", "Lune Atlas", "x", "", "Lune Atlas", "Don’t Look", true),
            ("Áåëàÿ íî÷ü", "Lune Atlas", "x", "", "Lune Atlas", "Белая ночь", true),
            ("Rock &amp; Water", "Lune Atlas", "x", "", "Lune Atlas", "Rock & Water", true),
            ("Paper Harbor (Free Download)", "Lune Atlas", "x", "", "Lune Atlas", "Paper Harbor", true),
            ("Paper Harbor www.songsite.com", "Lune Atlas", "x", "", "Lune Atlas", "Paper Harbor", true),
            ("Track 04", "Unknown Artist", "Lune Atlas - Paper Harbor", "", "Lune Atlas", "Paper Harbor", true),
            ("Paper Harbor", "", "Lune Atlas - Paper Harbor", "", "Lune Atlas", "Paper Harbor", true),
        ]);
    }

    #[test]
    fn good_tags_stay_as_they_are() {
        check(&[
            ("Free", "Lune Atlas", "x", "", "Lune Atlas", "Free", true),
            ("Ænima øde", "Ólafur", "x", "", "Ólafur", "Ænima øde", true),
            ("São Paulo à noite", "José", "x", "", "José", "São Paulo à noite", true),
            ("Ночь", "Кино", "x", "", "Кино", "Ночь", true),
            ("夜に駆ける", "よる", "x", "", "よる", "夜に駆ける", true),
            ("U.S.A. NO STRINGS", "KAIRO", "x", "", "KAIRO", "U.S.A. No Strings", true),
            ("R.I.P.", "SBTRKT", "x", "", "SBTRKT", "R.I.P.", true),
            ("I.O.U.", "will.i.am", "x", "", "will.i.am", "I.O.U.", true),
            ("Radio (Live - 2004)", "Lune Atlas", "x", "", "Lune Atlas", "Radio (Live - 2004)", true),
            ("Oslo Machine", "Mira & Jon", "x", "", "Mira & Jon", "Oslo Machine", true),
            ("Self - Titled", "Lune Atlas", "x", "", "Lune Atlas", "Self - Titled", true),
            ("1999", "2 Chairs", "x", "", "2 Chairs", "1999", true),
            ("Ångström", "Åse", "x", "", "Åse", "Ångström", true),
        ]);
    }
}
