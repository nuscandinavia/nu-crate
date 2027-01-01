use crate::model::{refuse, Result};
use std::collections::HashSet;
use unicode_normalization::{is_nfc, UnicodeNormalization};

const FOLDER: usize = 48;
const FILE: usize = 120;
const TRIES: u32 = 10_000;

pub fn composed(text: &str) -> String {
    if is_nfc(text) { text.to_owned() } else { text.nfc().collect() }
}

pub fn fold(path: &str) -> String {
    composed(path).to_lowercase().to_uppercase()
}

fn trimmed(text: &str) -> &str {
    text.trim_end_matches(['.', ' '])
}

fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ').to_uppercase();
    let port = |digit: Option<char>, rest: Option<char>| rest.is_none() && digit.is_some_and(|c| c.is_ascii_digit() || "¹²³".contains(c));
    match stem.as_str() {
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" => true,
        other => other.strip_prefix("COM").or_else(|| other.strip_prefix("LPT")).is_some_and(|tail| {
            let mut tail = tail.chars();
            port(tail.next(), tail.next())
        }),
    }
}

pub fn clean(part: &str) -> String {
    let swapped = part.nfc().map(|c| if c < ' ' || r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect::<String>();
    let kept = trimmed(&swapped);
    match kept {
        "" => "Unknown".to_owned(),
        _ if reserved(kept) => format!("_{kept}"),
        _ => kept.to_owned(),
    }
}

fn folder(name: &str, other: &str) -> String {
    let whole = if name.is_empty() { other.to_owned() } else { clean(name) };
    match whole.char_indices().nth(FOLDER) {
        Some((end, _)) => clean(&whole[..end]),
        None => whole,
    }
}

fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(at) if at > 0 => name.split_at(at),
        _ => (name, ""),
    }
}

fn within(stem: &str, room: usize) -> &str {
    &stem[..(0..=room.min(stem.len())).rev().find(|end| stem.is_char_boundary(*end)).unwrap_or(0)]
}

fn cut(stem: &str, room: usize) -> String {
    let kept = trimmed(within(stem, room));
    if kept.is_empty() { "Unknown".to_owned() } else { kept.to_owned() }
}

fn fitted(name: &str) -> String {
    if name.len() <= FILE {
        return name.to_owned();
    }
    let (stem, extension) = split(name);
    if extension.len() > FILE {
        return cut(name, FILE);
    }
    let room = FILE - extension.len();
    let short = cut(stem, room);
    let short = if reserved(&short) { cut(&format!("_{short}"), room) } else { short };
    format!("{short}{extension}")
}

pub fn turned(name: &str, extension: &str) -> String {
    format!("{}.{extension}", split(name).0)
}

pub fn unmarked(stem: &str, song: u32) -> &str {
    let number = |tail: &str| tail.is_empty() || tail.strip_prefix('-').is_some_and(|tail| !tail.is_empty() && tail.bytes().all(|byte| byte.is_ascii_digit()));
    stem.rsplit_once(&format!("-rbx-cdj-{song}")).filter(|(_, tail)| number(tail)).map_or(stem, |(stem, _)| stem)
}

fn marked(name: &str, tail: &str) -> String {
    let (stem, extension) = split(name);
    format!("{stem}{tail}{extension}")
}

pub fn analysis_folder(audio: &str) -> String {
    let sum = audio.encode_utf16().take_while(|unit| *unit != 0).fold(0_u32, |sum, unit| sum.wrapping_mul(0x34f5_501d).wrapping_add(u32::from(unit).wrapping_mul(0x93b6)));
    let slot = sum % 200_003;
    let shelf = [0, 2, 6, 7, 9, 13, 16].iter().enumerate().fold(0, |shelf, (to, from)| shelf | (slot >> from & 1) << to);
    format!("/PIONEER/USBANLZ/P{shelf:03X}/{slot:08X}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub audio: String,
    pub analysis: String,
}

#[derive(Clone, Debug, Default)]
pub struct Places {
    files: HashSet<String>,
    folders: HashSet<String>,
}

impl Places {
    pub fn hold_file(&mut self, path: &str) -> bool {
        self.files.insert(fold(path))
    }

    pub fn hold_folder(&mut self, path: &str) -> bool {
        self.folders.insert(fold(path))
    }

    pub fn holds(&self, path: &str) -> bool {
        self.files.contains(&fold(path))
    }

    pub fn leave(&mut self, path: &str) {
        self.files.remove(&fold(path));
        self.folders.remove(&fold(&analysis_folder(path)));
    }

    pub fn give(&mut self, artist: &str, album: &str, file: &str, song: u32) -> Result<Place> {
        self.placed(artist, album, &clean(file), song)
    }

    fn first(&mut self, mut paths: impl Iterator<Item = String>) -> Option<Place> {
        let (audio, analysis) = paths.find_map(|audio| {
            let analysis = analysis_folder(&audio);
            (!self.holds(&audio) && !self.folders.contains(&fold(&analysis))).then_some((audio, analysis))
        })?;
        self.hold_file(&audio);
        self.hold_folder(&analysis);
        Some(Place { audio, analysis })
    }

    fn placed(&mut self, artist: &str, album: &str, file: &str, song: u32) -> Result<Place> {
        let shelf = format!("/Contents/{}/{}", folder(artist, "UnknownArtist"), folder(album, "UnknownAlbum"));
        let name = fitted(file);
        let path = |tail: String| format!("{shelf}/{}", marked(&name, &tail));
        let numbered = || (1..=TRIES).map(|n| path(format!("-{song}-{n}")));
        let plain = [path(String::new()), path(format!("-{song}"))].into_iter().chain(numbered()).find(|audio| !self.holds(audio));
        self.first(plain.into_iter().chain(numbered())).map_or_else(|| refuse(format!("Too many songs are called {name}")), Ok)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn give(places: &mut Places, artist: &str, album: &str, file: &str, song: u32) -> String {
        places.give(artist, album, file, song).unwrap().audio
    }

    #[test]
    fn x_21_to_x_24_folders() {
        let mut places = Places::default();
        for (n, (artist, album, wanted)) in [
            ("", "", "UnknownArtist/UnknownAlbum"),
            (" ", ".", "Unknown/Unknown"),
            ("AUX", "con. x", "_AUX/_con. x"),
            ("A/B", "C:D?", "A_B/C_D_"),
            ("Name. .", "lpt\u{b9} ", "Name/_lpt\u{b9}"),
            ("com10", "  lead", "com10/  lead"),
        ].into_iter().enumerate() {
            assert_eq!(give(&mut places, artist, album, "a.wav", n as u32 + 1), format!("/Contents/{wanted}/a.wav"));
        }
        assert_eq!(folder(&format!("{} z", "x".repeat(47)), ""), "x".repeat(47));
        assert_eq!(folder(&"\u{65}\u{301}".repeat(60), "").chars().count(), 48);
    }

    #[test]
    fn x_22_and_x_25_files() {
        let mut places = Places::default();
        let mut one = |file: &str| give(&mut places, "A", "B", file, 9).split_off("/Contents/A/B/".len());
        assert_eq!(one("aux.wav"), "_aux.wav");
        assert_eq!(one("end. .wav"), "end. .wav");
        assert_eq!(one("a\tb\u{7f}.wav"), "a_b\u{7f}.wav");
        assert_eq!(one("Ko\u{308}ln.wav"), "K\u{f6}ln.wav");
        assert_eq!(one(&format!("{}.wav", "\u{e9}".repeat(70))), format!("{}.wav", "\u{e9}".repeat(58)));
        assert_eq!(one(&format!("{}.wav", "\u{e9}".repeat(71))), format!("{}-9.wav", "\u{e9}".repeat(58)));
        assert_eq!(one(&format!("short.{}", "e".repeat(130))), format!("short.{}", "e".repeat(114)));
        assert_eq!(one(&format!("s.{}", "e".repeat(119))), format!("Unknown.{}", "e".repeat(119)));
    }

    #[test]
    fn x_26_the_same_name_twice() {
        let mut places = Places::default();
        let names = ["\u{3c3}\u{3b1}\u{3c2}.wav", "\u{3a3}\u{391}\u{3a3}.WAV", "\u{3c3}\u{3b1}\u{3c3}.wav"].map(|file| give(&mut places, "A", "B", file, 7));
        assert_eq!(names, ["\u{3c3}\u{3b1}\u{3c2}.wav", "\u{3a3}\u{391}\u{3a3}-7.WAV", "\u{3c3}\u{3b1}\u{3c3}-7-1.wav"].map(|file| format!("/Contents/A/B/{file}")));
        assert!(places.holds("/CONTENTS/a/b/\u{3a3}\u{391}\u{3a3}.wav"));
    }

    #[test]
    fn x_23_converted_songs() {
        let mut places = Places::default();
        let mut one = |file: &str, song: u32| give(&mut places, "A", "B", &turned(file, "aiff"), song).split_off("/Contents/A/B/".len());
        assert_eq!(one("a.flac", 1), "a.aiff");
        assert_eq!(one("A.m4a", 2), "A-2.aiff");
        assert_eq!(one("a.b.c.flac", 3), "a.b.c.aiff");
        assert_eq!(one("dots..flac", 4), "dots..aiff");
        assert_eq!(one("aux.flac", 5), "_aux.aiff");
        assert_eq!(one("a/b.flac", 6), "a_b.aiff");
        assert_eq!(one("Ko\u{308}ln.wave", 7), "K\u{f6}ln.aiff");
        assert_eq!(one("K\u{d6}LN.flac", 8), "K\u{d6}LN-8.aiff");
        assert_eq!(one("bare", 9), "bare.aiff");
        assert_eq!(one(&format!("{}.flac", "\u{f8}".repeat(60)), 10), format!("{}.aiff", "\u{f8}".repeat(57)));
        assert_eq!(one(&format!("{}.wav", "\u{f8}".repeat(70)), 11), format!("{}-11.aiff", "\u{f8}".repeat(57)));
    }

    #[test]
    fn x_23_a_name_that_is_given_back_is_free_again() {
        let mut places = Places::default();
        let place = places.give("A", "B", "a.aiff", 1).unwrap();
        places.leave(&place.audio);
        assert_eq!(places.give("A", "B", "A.aiff", 2).unwrap().audio, "/Contents/A/B/A.aiff");
        assert_eq!(places.give("A", "B", "a.aiff", 1).unwrap().audio, "/Contents/A/B/a-1.aiff");
        places.leave(&place.audio);
        assert_eq!(places.give("A", "B", "a.aiff", 1).unwrap(), place);
    }

    #[test]
    fn x_23_the_old_mark_is_read() {
        for (stem, wanted) in [
            ("a-rbx-cdj-7", "a"), ("a-rbx-cdj-7-2", "a"), ("a-7-rbx-cdj-7", "a-7"), ("a-rbx-cdj-71", "a-rbx-cdj-71"),
            ("a-rbx-cdj-8", "a-rbx-cdj-8"), ("a-rbx-cdj-7-", "a-rbx-cdj-7-"), ("a-rbx-cdj-7-x", "a-rbx-cdj-7-x"), ("a", "a"),
        ] {
            assert_eq!(unmarked(stem, 7), wanted);
        }
    }

    #[test]
    fn x_30_the_folder_a_player_looks_in() {
        assert_eq!(analysis_folder("/Contents/UnknownArtist/UnknownAlbum/tone 1013.wav"), "/PIONEER/USBANLZ/P040/00019928");
    }

    #[test]
    fn x_32_a_folder_that_is_taken_moves_the_song() {
        let mut places = Places::default();
        let free = places.clone().give("", "", "tone 1013.wav", 2).unwrap();
        places.hold_folder(&free.analysis);
        assert_eq!(give(&mut places, "", "", "tone 1013.wav", 2), "/Contents/UnknownArtist/UnknownAlbum/tone 1013-2-1.wav");
    }
}
