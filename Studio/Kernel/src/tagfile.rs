use crate::art::{be, describe, image, small, synchsafe, unstuff};
use serde::Serialize;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

pub(crate) mod edit;
pub(crate) mod layout;
mod store;
pub(crate) mod swap;

pub(crate) const TAG: usize = 64 * 1024 * 1024;
pub(crate) const PARTS: usize = 4096;
const SCAN: u64 = 1 << 20;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub genre: String,
    pub date: String,
    pub year: u32,
    pub released: String,
    pub track: u32,
    pub tracks: u32,
    pub disc: u32,
    pub discs: u32,
    pub comment: String,
    pub bpm: f64,
    pub key: String,
    pub label: String,
    pub remixer: String,
    pub composer: String,
    pub original_artist: String,
    pub lyricist: String,
    pub isrc: String,
    pub subtitle: String,
    pub rating: u8,
    pub color: String,
    pub cover: bool,
    pub kind: String,
    pub codec: String,
    pub seconds: f64,
    pub sample_rate: u32,
    pub bits: u32,
    pub channels: u32,
    pub bitrate: u32,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Aiff,
    Wav,
    Flac,
    M4a,
    Mp3,
    Aac,
}

pub(crate) type Raw = Vec<(String, String)>;

pub(crate) struct Frame {
    pub id: [u8; 4],
    pub flags: [u8; 2],
    pub body: Vec<u8>,
}

pub(crate) struct Id3 {
    pub version: u8,
    pub revision: u8,
    pub frames: Vec<Frame>,
    pub spots: Vec<usize>,
    pub end: usize,
    pub rest: Vec<u8>,
    pub simple: bool,
}

impl Frame {
    pub fn sealed(&self, v: u8) -> bool {
        let f = self.flags[1];
        v == 3 && f & 0xc0 != 0 || v == 4 && f & 0x0c != 0
    }
    pub fn plain(&self, v: u8) -> Option<Vec<u8>> {
        if self.sealed(v) {
            return None;
        }
        let f = self.flags[1];
        let mut body = self.body.clone();
        if v == 4 && f & 2 != 0 {
            unstuff(&mut body);
        }
        let skip = usize::from(v == 3 && f & 0x20 != 0 || v == 4 && f & 0x40 != 0) + if v == 4 && f & 1 != 0 { 4 } else { 0 };
        body.get(skip..).map(<[u8]>::to_vec)
    }
}

fn split(all: &[u8], v: u8, read: fn(&[u8]) -> Option<usize>) -> Option<(Vec<Frame>, Vec<usize>, usize)> {
    let (mut out, mut spots, mut b) = (vec![], vec![], all);
    let (head, name) = if v == 2 { (6, 3) } else { (10, 4) };
    while b.first().is_some_and(|&c| c != 0) {
        if out.len() == PARTS {
            return None;
        }
        let top = b.get(..head)?;
        if !top[..name].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
            return None;
        }
        let n = if v == 2 { small(&top[3..])? } else { read(&top[4..])? };
        let mut id = [0; 4];
        id[..name].copy_from_slice(&top[..name]);
        out.push(Frame { id, flags: if v == 2 { [0; 2] } else { [top[8], top[9]] }, body: b.get(head..head + n)?.to_vec() });
        spots.push(all.len() - b.len());
        b = &b[head + n..];
    }
    Some((out, spots, all.len() - b.len()))
}

impl Id3 {
    pub fn parse(raw: &[u8]) -> Option<Self> {
        let v = *raw.get(3)?;
        if !raw.starts_with(b"ID3") || !(2..=4).contains(&v) {
            return None;
        }
        let n = synchsafe(raw.get(6..)?)?;
        let (flags, mut body) = (raw[5], raw.get(10..10 + n)?.to_vec());
        if v < 4 && flags & 0x80 != 0 {
            unstuff(&mut body);
        }
        if flags & 0x40 != 0 {
            let start = match v {
                3 => be(&body).map(|n| n + 4),
                4 => synchsafe(&body),
                _ => None,
            };
            body = start.filter(|n| *n >= 6).and_then(|n| body.get(n..))?.to_vec();
        }
        let mut simple = flags & 0x40 == 0 && (v == 4 || flags & 0x80 == 0) && flags & 0x10 == 0;
        let (mut frames, mut spots, end) = match v {
            4 => split(&body, v, synchsafe).or_else(|| {
                simple = false;
                split(&body, v, be)
            }),
            _ => split(&body, v, be),
        }?;
        spots.iter_mut().for_each(|at| *at += 10);
        if v == 4 && flags & 0x80 != 0 {
            for frame in &mut frames {
                unstuff(&mut frame.body);
                frame.flags[1] &= !2;
            }
        }
        Some(Id3 { version: v, revision: raw[4], frames, spots, end: end + 10, rest: body[end..].to_vec(), simple })
    }
}

fn utf16(b: &[u8], big: bool) -> String {
    let (b, big) = match b {
        [0xff, 0xfe, rest @ ..] => (rest, false),
        [0xfe, 0xff, rest @ ..] => (rest, true),
        _ => (b, big),
    };
    let words: Vec<u16> = b.chunks_exact(2).map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
    String::from_utf16_lossy(&words)
}

fn latin(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

fn loose(b: &[u8]) -> String {
    let b = &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())];
    std::str::from_utf8(b).map_or_else(|_| latin(b), str::to_owned).trim().to_owned()
}

pub(crate) fn words(encoding: u8, b: &[u8]) -> Vec<String> {
    match encoding {
        1 | 2 => {
            let (mut out, mut from) = (vec![], 0);
            let big = encoding == 2 || b.starts_with(&[0xfe, 0xff]);
            for at in (0..b.len().saturating_sub(1)).step_by(2) {
                if b[at..at + 2] == [0, 0] {
                    out.push(utf16(&b[from..at], big));
                    from = at + 2;
                }
            }
            if from < b.len() {
                out.push(utf16(&b[from..], big));
            }
            out
        }
        _ => {
            let mut out: Vec<_> = b.split(|&c| c == 0).map(|b| if encoding == 3 { String::from_utf8_lossy(b).into_owned() } else { latin(b) }).collect();
            if b.last() == Some(&0) || b.is_empty() {
                out.pop();
            }
            out
        }
    }
}

pub(crate) fn text(body: &[u8]) -> String {
    let Some((&encoding, b)) = body.split_first() else { return String::new() };
    let all = words(encoding, b);
    let mut out: Vec<&str> = all.iter().map(|s| s.trim()).collect();
    while out.last().is_some_and(|s| s.is_empty()) {
        out.pop();
    }
    out.join(" / ")
}

pub(crate) fn described(body: &[u8]) -> Option<(String, String)> {
    let (&encoding, b) = body.split_first()?;
    let all = words(encoding, b);
    let mut all = all.into_iter();
    Some((all.next()?, all.collect::<Vec<_>>().join(" / ").trim().to_owned()))
}

pub(crate) fn long(id: &[u8; 4]) -> &[u8] {
    match id {
        b"TT2\0" => b"TIT2",
        b"TT3\0" => b"TIT3",
        b"TP1\0" => b"TPE1",
        b"TP2\0" => b"TPE2",
        b"TP4\0" => b"TPE4",
        b"TAL\0" => b"TALB",
        b"TCO\0" => b"TCON",
        b"TYE\0" => b"TYER",
        b"TDA\0" => b"TDAT",
        b"TRK\0" => b"TRCK",
        b"TPA\0" => b"TPOS",
        b"COM\0" => b"COMM",
        b"TBP\0" => b"TBPM",
        b"TKE\0" => b"TKEY",
        b"TPB\0" => b"TPUB",
        b"TCM\0" => b"TCOM",
        b"TOA\0" => b"TOPE",
        b"TXT\0" => b"TEXT",
        b"TRC\0" => b"TSRC",
        b"POP\0" => b"POPM",
        b"TXX\0" => b"TXXX",
        b"PIC\0" => b"APIC",
        _ => id,
    }
}

fn stars(owner: &str, n: u8) -> u8 {
    if owner.to_ascii_lowercase().contains("traktor") {
        return n.div_ceil(51).min(5);
    }
    match n {
        _ if n % 51 == 0 => n / 51,
        1..=31 => 1,
        32..=95 => 2,
        96..=159 => 3,
        160..=223 => 4,
        _ => 5,
    }
}

const GENRES: &str = "Blues|Classic Rock|Country|Dance|Disco|Funk|Grunge|Hip-Hop|Jazz|Metal|New Age|Oldies|Other|Pop|R&B|Rap|Reggae|Rock|Techno|Industrial|Alternative|Ska|Death Metal|Pranks|Soundtrack|Euro-Techno|Ambient|Trip-Hop|Vocal|Jazz+Funk|Fusion|Trance|Classical|Instrumental|Acid|House|Game|Sound Clip|Gospel|Noise|Alternative Rock|Bass|Soul|Punk|Space|Meditative|Instrumental Pop|Instrumental Rock|Ethnic|Gothic|Darkwave|Techno-Industrial|Electronic|Pop-Folk|Eurodance|Dream|Southern Rock|Comedy|Cult|Gangsta|Top 40|Christian Rap|Pop/Funk|Jungle|Native American|Cabaret|New Wave|Psychedelic|Rave|Showtunes|Trailer|Lo-Fi|Tribal|Acid Punk|Acid Jazz|Polka|Retro|Musical|Rock & Roll|Hard Rock|Folk|Folk-Rock|National Folk|Swing|Fast Fusion|Bebop|Latin|Revival|Celtic|Bluegrass|Avantgarde|Gothic Rock|Progressive Rock|Psychedelic Rock|Symphonic Rock|Slow Rock|Big Band|Chorus|Easy Listening|Acoustic|Humour|Speech|Chanson|Opera|Chamber Music|Sonata|Symphony|Booty Bass|Primus|Porn Groove|Satire|Slow Jam|Club|Tango|Samba|Folklore|Ballad|Power Ballad|Rhythmic Soul|Freestyle|Duet|Punk Rock|Drum Solo|A Cappella|Euro-House|Dance Hall|Goa|Drum & Bass|Club-House|Hardcore|Terror|Indie|BritPop|Afro-Punk|Polsk Punk|Beat|Christian Gangsta Rap|Heavy Metal|Black Metal|Crossover|Contemporary Christian|Christian Rock|Merengue|Salsa|Thrash Metal|Anime|JPop|Synthpop";

pub(crate) fn genre(raw: &str) -> String {
    let named = |n: &str| n.parse::<usize>().ok().and_then(|n| GENRES.split('|').nth(n));
    if raw == "140" {
        return raw.into();
    }
    if let Some(name) = named(raw) {
        return name.into();
    }
    let Some((code, rest)) = raw.strip_prefix('(').and_then(|r| r.split_once(')')) else { return raw.into() };
    match named(code) {
        Some(name) if rest.is_empty() => name.into(),
        Some(_) => rest.into(),
        None => raw.into(),
    }
}

fn first(raw: &str) -> (u32, u32) {
    let mut parts = raw.split('/').map(|s| s.trim().parse().unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

pub(crate) fn day(raw: &str) -> String {
    let raw = raw.trim();
    let part = raw.split(['T', ' ']).next().unwrap_or("");
    let shape = part.bytes().enumerate().all(|(n, c)| if n == 4 || n == 7 { c == b'-' } else { c.is_ascii_digit() });
    if shape && matches!(part.len(), 4 | 7 | 10) { part.into() } else { String::new() }
}

pub(crate) fn number(raw: &str) -> f64 {
    raw.trim().replace(',', ".").parse::<f64>().ok().filter(|n| n.is_finite() && *n > 0.0).unwrap_or(0.0)
}

impl Tags {
    fn put(&mut self, name: &str, value: &str) {
        let value = value.trim();
        if value.is_empty() {
            return;
        }
        let field = match name {
            "title" => &mut self.title,
            "artist" => &mut self.artist,
            "album" => &mut self.album,
            "albumartist" => &mut self.album_artist,
            "genre" => &mut self.genre,
            "comment" => &mut self.comment,
            "key" => &mut self.key,
            "label" => &mut self.label,
            "remixer" => &mut self.remixer,
            "composer" => &mut self.composer,
            "originalartist" => &mut self.original_artist,
            "lyricist" => &mut self.lyricist,
            "isrc" => &mut self.isrc,
            "subtitle" => &mut self.subtitle,
            "color" => &mut self.color,
            "released" => {
                if self.released.is_empty() {
                    self.released = day(value);
                }
                return;
            }
            "date" => {
                let date = day(value);
                if date.len() > self.date.len() {
                    self.date = date;
                }
                self.year = self.date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
                return;
            }
            "track" | "disc" => {
                let (n, of) = first(value);
                let (a, b) = if name == "track" { (&mut self.track, &mut self.tracks) } else { (&mut self.disc, &mut self.discs) };
                if *a == 0 {
                    *a = n;
                }
                if *b == 0 {
                    *b = of;
                }
                return;
            }
            "tracks" | "discs" => {
                let n = first(value).0;
                let of = if name == "tracks" { &mut self.tracks } else { &mut self.discs };
                if *of == 0 {
                    *of = n;
                }
                return;
            }
            "bpm" => {
                if self.bpm == 0.0 {
                    self.bpm = number(value);
                }
                return;
            }
            "rating" => {
                if self.rating == 0 {
                    self.rating = value.parse().unwrap_or(0).min(5);
                }
                return;
            }
            _ => return,
        };
        if field.is_empty() {
            *field = value.into();
        }
    }

    fn all(&mut self, raw: Raw) {
        raw.iter().for_each(|(name, value)| self.put(name, value));
    }
}

pub(crate) fn id3(tag: &Id3) -> (Raw, bool) {
    let v = tag.version;
    let (mut out, mut late, mut cover) = (Raw::new(), Raw::new(), false);
    let (mut years, mut days) = (String::new(), String::new());
    for frame in &tag.frames {
        let id = long(&frame.id);
        let Some(body) = frame.plain(v) else { continue };
        let name = match id {
            b"TIT2" => "title",
            b"TIT3" => "subtitle",
            b"TPE1" => "artist",
            b"TALB" => "album",
            b"TPE2" => "albumartist",
            b"TCON" => {
                out.push(("genre".into(), genre(&text(&body))));
                continue;
            }
            b"TDRC" => "date",
            b"TYER" => {
                years = text(&body);
                continue;
            }
            b"TDAT" => {
                days = text(&body);
                continue;
            }
            b"TDRL" => "released",
            b"TRCK" => "track",
            b"TPOS" => "disc",
            b"TBPM" => "bpm",
            b"TKEY" => "key",
            b"TPUB" => "label",
            b"TPE4" => "remixer",
            b"TCOM" => "composer",
            b"TOPE" => "originalartist",
            b"TEXT" => "lyricist",
            b"TSRC" => "isrc",
            b"COMM" => {
                if let Some((about, words)) = body.split_first().and_then(|(e, b)| {
                    let mut rest = vec![*e];
                    rest.extend(b.get(3..)?);
                    described(&rest)
                }) {
                    match about.as_str() {
                        "" => out.push(("comment".into(), words)),
                        "ID3v1 Comment" => late.push(("comment".into(), words)),
                        _ => {}
                    }
                }
                continue;
            }
            b"TXXX" => {
                let Some((about, words)) = described(&body) else { continue };
                let name = match about.to_ascii_lowercase().as_str() {
                    "initialkey" | "initial key" => "key",
                    "bpm" | "bpm (beats per minute)" => "bpm",
                    "isrc" => "isrc",
                    "tracktotal" => "tracks",
                    "disctotal" => "discs",
                    "label" | "publisher" => "label",
                    _ => continue,
                };
                late.push((name.into(), words));
                continue;
            }
            b"POPM" => {
                if let Some(at) = body.iter().position(|&c| c == 0) {
                    let n = stars(&latin(&body[..at]), body.get(at + 1).copied().unwrap_or(0));
                    if n > 0 {
                        out.push(("rating".into(), n.to_string()));
                    }
                }
                continue;
            }
            b"APIC" => {
                cover |= describe(&body, v).is_some_and(|(_, at)| body.get(at..).is_some_and(image));
                continue;
            }
            _ => continue,
        };
        out.push((name.into(), text(&body)));
    }
    if years.len() == 4 {
        let full = match days.as_bytes() {
            [a, b, c, d] if days.bytes().all(|c| c.is_ascii_digit()) && days != "0000" => format!("{years}-{}{}-{}{}", *c as char, *d as char, *a as char, *b as char),
            _ => years,
        };
        out.push(("date".into(), full));
    }
    out.extend(late);
    (out, cover)
}

pub(crate) fn v1(b: &[u8]) -> Raw {
    let mut out = Raw::new();
    let mut add = |name: &str, value: String| out.push((name.into(), value));
    add("title", loose(&b[3..33]));
    add("artist", loose(&b[33..63]));
    add("album", loose(&b[63..93]));
    add("date", loose(&b[93..97]));
    let numbered = b[125] == 0 && b[126] != 0;
    add("comment", loose(&b[97..if numbered { 125 } else { 127 }]));
    if numbered {
        add("track", b[126].to_string());
    }
    if let Some(name) = GENRES.split('|').nth(b[127] as usize) {
        add("genre", name.into());
    }
    out
}

pub(crate) struct Vorbis {
    pub vendor: Vec<u8>,
    pub rows: Vec<Vec<u8>>,
    pub tail: Vec<u8>,
}

impl Vorbis {
    pub fn parse(b: &[u8]) -> Option<Self> {
        let le = |b: &[u8]| Some(u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize);
        let n = le(b)?;
        let vendor = b.get(4..4 + n)?.to_vec();
        let mut b = &b[4 + n..];
        let count = le(b)?;
        b = &b[4..];
        let mut rows = vec![];
        for _ in 0..count {
            let n = le(b)?;
            rows.push(b.get(4..4 + n)?.to_vec());
            b = &b[4 + n..];
        }
        Some(Vorbis { vendor, rows, tail: b.to_vec() })
    }
    pub fn name(row: &[u8]) -> String {
        latin(&row[..row.iter().position(|&c| c == b'=').unwrap_or(row.len())]).to_ascii_uppercase()
    }
    pub fn value(row: &[u8]) -> String {
        row.iter().position(|&c| c == b'=').map_or(String::new(), |at| String::from_utf8_lossy(&row[at + 1..]).into_owned())
    }
}

pub(crate) fn vorbis(tag: &Vorbis) -> Raw {
    let (mut out, mut late): (Vec<(&str, String)>, Vec<(&str, String)>) = (vec![], vec![]);
    for row in &tag.rows {
        let (label, value) = (Vorbis::name(row), Vorbis::value(row));
        let name = match label.as_str() {
            "TITLE" => "title",
            "ARTIST" => "artist",
            "ALBUM" => "album",
            "ALBUMARTIST" | "ALBUM ARTIST" => "albumartist",
            "GENRE" => "genre",
            "DATE" | "YEAR" => "date",
            "RELEASEDATE" => "released",
            "TRACKNUMBER" => "track",
            "TRACKTOTAL" | "TOTALTRACKS" => "tracks",
            "DISCNUMBER" => "disc",
            "DISCTOTAL" | "TOTALDISCS" => "discs",
            "COMMENT" | "DESCRIPTION" => "comment",
            "BPM" | "TEMPO" => "bpm",
            "INITIALKEY" | "KEY" => "key",
            "ORGANIZATION" | "LABEL" | "PUBLISHER" => "label",
            "REMIXER" | "MIXARTIST" => "remixer",
            "COMPOSER" => "composer",
            "ORIGINALARTIST" | "ORIGINAL ARTIST" => "originalartist",
            "LYRICIST" => "lyricist",
            "ISRC" => "isrc",
            "SUBTITLE" | "VERSION" => "subtitle",
            "RATING" | "RATING WMP" => {
                let n = number(&value);
                let n = if label == "RATING WMP" || n > 100.0 { stars("", n as u8) } else if n > 5.0 { (n / 20.0).ceil() as u8 } else { n.ceil() as u8 };
                if n > 0 {
                    out.push(("rating", n.to_string()));
                }
                continue;
            }
            _ => continue,
        };
        match label.as_str() {
            "DESCRIPTION" | "KEY" | "YEAR" | "TEMPO" => late.push((name, value)),
            _ => match out.iter_mut().find(|(old, _)| *old == name && matches!(name, "artist" | "genre" | "albumartist" | "composer" | "remixer")) {
                Some((_, old)) => *old = format!("{old} / {}", value.trim()),
                None => out.push((name, value)),
            },
        }
    }
    out.into_iter().chain(late).map(|(name, value)| (name.into(), value)).collect()
}

pub(crate) fn info(b: &[u8]) -> Raw {
    let mut out = Raw::new();
    let mut at = 4;
    while let Some(top) = b.get(at..at + 8) {
        let n = u32::from_le_bytes(top[4..].try_into().unwrap()) as usize;
        let Some(body) = b.get(at + 8..at + 8 + n) else { break };
        let name = match &top[..4] {
            b"INAM" => "title",
            b"IART" => "artist",
            b"IPRD" => "album",
            b"IGNR" => "genre",
            b"ICRD" => "date",
            b"ICMT" => "comment",
            b"ITRK" | b"IPRT" => "track",
            b"IPUB" => "label",
            b"IMUS" => "composer",
            b"IBPM" => "bpm",
            b"IKEY" => "",
            b"ISRC" => "",
            _ => "",
        };
        if !name.is_empty() {
            out.push((name.into(), loose(body)));
        }
        at += 8 + n + n % 2;
    }
    out
}

pub(crate) fn take(file: &File, at: u64, n: usize) -> io::Result<Vec<u8>> {
    if n > TAG {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut out = vec![0; n];
    file.read_exact_at(&mut out, at)?;
    Ok(out)
}

pub(crate) struct Atom {
    pub name: [u8; 4],
    pub at: u64,
    pub head: u64,
    pub size: u64,
}

pub(crate) fn atoms(file: &File, mut at: u64, end: u64) -> io::Result<Vec<Atom>> {
    let mut out = vec![];
    while at + 8 <= end {
        if out.len() == PARTS {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let top = take(file, at, 8)?;
        let (mut head, mut size) = (8, be(&top).unwrap() as u64);
        if size == 1 {
            size = u64::from_be_bytes(take(file, at + 8, 8)?.try_into().unwrap());
            head = 16;
        } else if size == 0 {
            size = end - at;
        }
        if size < head || size > end - at {
            return Err(io::ErrorKind::InvalidData.into());
        }
        out.push(Atom { name: top[4..8].try_into().unwrap(), at, head, size });
        at += size;
    }
    Ok(out)
}

pub(crate) fn boxes(b: &[u8]) -> Option<Vec<(&[u8], &[u8])>> {
    let (mut out, mut at) = (vec![], 0);
    while at + 8 <= b.len() {
        let n = be(&b[at..])?;
        if n < 8 || out.len() == PARTS {
            return None;
        }
        out.push((&b[at + 4..at + 8], b.get(at + 8..at + n)?));
        at += n;
    }
    Some(out)
}

pub(crate) fn find<'a>(b: &'a [u8], name: &[u8]) -> Option<&'a [u8]> {
    boxes(b)?.into_iter().find(|(n, _)| *n == name).map(|(_, b)| b)
}

pub(crate) fn metadata(moov: &[u8]) -> Option<&[u8]> {
    let meta = find(find(moov, b"udta")?, b"meta")?;
    find(meta.get(4..)?, b"ilst").or_else(|| find(meta, b"ilst"))
}

pub(crate) fn freeform(item: &[u8]) -> Option<String> {
    Some(String::from_utf8_lossy(find(item, b"name")?.get(4..)?).to_ascii_lowercase())
}

pub(crate) fn ilst(b: &[u8]) -> (Raw, bool) {
    let (mut out, mut late, mut cover) = (Raw::new(), Raw::new(), false);
    for (name, item) in boxes(b).unwrap_or_default() {
        let values: Vec<&[u8]> = boxes(item).unwrap_or_default().into_iter().filter(|(n, _)| *n == b"data").filter_map(|(_, b)| b.get(8..)).collect();
        let Some(&data) = values.first() else { continue };
        let words = || values.iter().map(|b| String::from_utf8_lossy(b).trim().to_owned()).collect::<Vec<_>>().join(" / ");
        let mut add = |name: &str, value: String| out.push((name.into(), value));
        match name {
            b"\xa9nam" => add("title", words()),
            b"\xa9ART" => add("artist", words()),
            b"\xa9alb" => add("album", words()),
            b"aART" => add("albumartist", words()),
            b"\xa9gen" => add("genre", words()),
            b"gnre" => {
                if let Some(name) = data.get(..2).and_then(|b| (u16::from_be_bytes([b[0], b[1]]) as usize).checked_sub(1)).and_then(|n| GENRES.split('|').nth(n)) {
                    late.push(("genre".into(), name.into()));
                }
            }
            b"\xa9day" => add("date", words()),
            b"\xa9cmt" => add("comment", words()),
            b"\xa9wrt" => add("composer", words()),
            b"\xa9pub" => add("label", words()),
            b"tmpo" => {
                let n = data.iter().take(8).fold(0u64, |n, b| n << 8 | u64::from(*b));
                late.push(("bpm".into(), n.to_string()));
            }
            b"trkn" | b"disk" => {
                if let Some(b) = data.get(..6) {
                    let pair = format!("{}/{}", u16::from_be_bytes([b[2], b[3]]), u16::from_be_bytes([b[4], b[5]]));
                    add(if name == b"trkn" { "track" } else { "disc" }, pair);
                }
            }
            b"rate" => {
                let n = (number(&words()) / 20.0).ceil() as u8;
                if n > 0 {
                    add("rating", n.to_string());
                }
            }
            b"covr" => cover |= values.iter().any(|b| image(b)),
            b"----" => {
                let name = match freeform(item).as_deref() {
                    Some("initialkey" | "key") => "key",
                    Some("bpm") => "bpm",
                    Some("label" | "publisher" | "organization") => "label",
                    Some("remixer") => "remixer",
                    Some("isrc") => "isrc",
                    Some("lyricist") => "lyricist",
                    Some("original artist" | "originalartist") => "originalartist",
                    Some("subtitle") => "subtitle",
                    _ => continue,
                };
                add(name, words());
            }
            b"isrc" => late.push(("isrc".into(), words())),
            _ => {}
        }
    }
    out.extend(late);
    (out, cover)
}

struct Stop(String);
impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        Stop(match e.kind() {
            io::ErrorKind::NotFound => "The track file was not found.",
            io::ErrorKind::PermissionDenied => "The track file cannot be opened.",
            io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData => "The track file is damaged.",
            _ => "The track file could not be read.",
        }.into())
    }
}
fn damaged() -> Stop {
    io::Error::from(io::ErrorKind::InvalidData).into()
}

fn chunked(file: &File, len: u64, little: bool, head: &[u8], out: &mut Tags) -> Result<(), Stop> {
    let number = |b: &[u8]| {
        let b: [u8; 4] = b[..4].try_into().unwrap();
        u64::from(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let short = |b: &[u8]| if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) };
    let wide = head.starts_with(b"RF64");
    let end = if wide { len } else { (8 + number(&head[4..])).min(len) };
    let (mut at, mut parts, mut frames, mut sound, mut rate, mut known) = (12, 0, 0u64, 0u64, 0u32, None);
    let (mut listed, mut words) = (Raw::new(), Raw::new());
    while at + 8 <= end {
        parts += 1;
        if parts > PARTS {
            return Err(damaged());
        }
        let top = take(file, at, 8)?;
        let mut size = number(&top[4..]);
        if &top[..4] == b"data" && size == u64::from(u32::MAX) {
            size = known.unwrap_or(end - at - 8);
        }
        let room = size.min(end - at - 8);
        let body = |n: u64| take(file, at + 8, room.min(n) as usize);
        match &top[..4] {
            b"COMM" if !little => {
                let b = body(22)?;
                if b.len() < 18 {
                    return Err(damaged());
                }
                (out.channels, frames, out.bits) = (short(&b).into(), number(&b[2..]), short(&b[6..]).into());
                let power = (i32::from(short(&b[8..])) & 0x7fff) - 16383 - 63;
                rate = (u64::from_be_bytes(b[10..18].try_into().unwrap()) as f64 * 2f64.powi(power)) as u32;
                out.codec = match b.get(18..22) {
                    None | Some(b"NONE" | b"sowt" | b"twos") => "PCM".into(),
                    Some(b"fl32" | b"FL32" | b"fl64" | b"FL64") => "Float".into(),
                    Some(other) => latin(other).trim().into(),
                };
            }
            b"SSND" if !little => sound = room.saturating_sub(8),
            b"fmt " if little => {
                let b = body(40)?;
                if b.len() < 16 {
                    return Err(damaged());
                }
                let kind = if short(&b) == 0xfffe && b.len() >= 26 { short(&b[24..]) } else { short(&b) };
                (out.channels, rate, out.bitrate, out.bits) = (short(&b[2..]).into(), number(&b[4..]) as u32, (number(&b[8..]) / 125) as u32, short(&b[14..]).into());
                out.codec = match kind { 1 => "PCM", 3 => "Float", 2 => "ADPCM", 0x55 => "MP3", _ => "Other" }.into();
            }
            b"ds64" if wide => known = body(16)?.get(8..16).map(|b| u64::from_le_bytes(b.try_into().unwrap())),
            b"data" if little => sound = room,
            b"LIST" if little && room >= 4 && body(4)? == b"INFO" => listed.extend(info(&body(TAG as u64)?)),
            b"NAME" if !little => words.push(("title".into(), loose(&body(4096)?))),
            b"AUTH" if !little => words.push(("artist".into(), loose(&body(4096)?))),
            b"ANNO" if !little => words.push(("comment".into(), loose(&body(65536)?))),
            id if id.eq_ignore_ascii_case(b"ID3 ") => {
                if let Some(tag) = Id3::parse(&body(TAG as u64)?) {
                    let (raw, cover) = id3(&tag);
                    out.all(raw);
                    out.cover |= cover;
                }
            }
            _ => {}
        }
        at += 8 + size + size % 2;
    }
    out.all(listed);
    out.all(words);
    if rate == 0 || out.channels == 0 {
        return Err(damaged());
    }
    out.sample_rate = rate;
    if little {
        out.seconds = if out.bitrate > 0 { sound as f64 / f64::from(out.bitrate) / 125.0 } else { 0.0 };
    } else {
        out.seconds = frames as f64 / f64::from(rate);
        out.bitrate = if out.codec == "PCM" || out.codec == "Float" { (u64::from(rate) * u64::from(out.channels) * u64::from(out.bits.div_ceil(8)) / 125) as u32 } else { (sound as f64 / out.seconds.max(0.001) / 125.0) as u32 };
    }
    Ok(())
}

fn flac(file: &File, len: u64, start: u64, out: &mut Tags) -> Result<(), Stop> {
    let (mut at, mut last, mut parts) = (start + 4, false, 0);
    while !last {
        parts += 1;
        let top = take(file, at, 4)?;
        let (kind, n) = (top[0] & 0x7f, small(&top[1..]).ok_or_else(damaged)?);
        last = top[0] & 0x80 != 0;
        if at + 4 + n as u64 > len || parts > PARTS {
            return Err(damaged());
        }
        match kind {
            0 => {
                let b = take(file, at + 4, n)?;
                if n < 18 {
                    return Err(damaged());
                }
                let word = u64::from_be_bytes(b[10..18].try_into().unwrap());
                out.sample_rate = (word >> 44) as u32;
                out.channels = (word >> 41 & 7) as u32 + 1;
                out.bits = (word >> 36 & 31) as u32 + 1;
                out.seconds = (word & 0xf_ffff_ffff) as f64 / f64::from(out.sample_rate.max(1));
            }
            4 => {
                if let Some(tag) = Vorbis::parse(&take(file, at + 4, n)?) {
                    out.all(vorbis(&tag));
                }
            }
            6 => out.cover = true,
            _ => {}
        }
        at += 4 + n as u64;
    }
    if out.sample_rate == 0 {
        return Err(damaged());
    }
    out.codec = "FLAC".into();
    out.bitrate = ((len - at) as f64 / out.seconds.max(0.001) / 125.0) as u32;
    Ok(())
}

const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

fn wider(esds: &[u8]) -> Option<u32> {
    let part = |b: &[u8], tag: u8| -> Option<usize> {
        let end = b.get(1..5)?.iter().position(|c| c & 0x80 == 0)? + 2;
        (b[0] == tag).then_some(end)
    };
    let b = esds.get(4..)?;
    let b = b.get(part(b, 3)? + 3..)?;
    let b = b.get(part(b, 4)? + 13..)?;
    let from = part(b, 5)?;
    let b = b.get(from..(from + b[from - 1] as usize).min(b.len()))?;
    let bits = b.iter().take(12).fold(0u128, |n, c| n << 8 | u128::from(*c)) << (96 - 8 * b.len().min(12));
    let get = |at: u32, n: u32| (bits >> (96 - at - n) & ((1 << n) - 1)) as usize;
    let index = if matches!(get(0, 5), 5 | 29) {
        get(13, 4)
    } else if get(16, 11) == 0x2b7 && get(27, 5) == 5 && get(32, 1) == 1 {
        get(33, 4)
    } else {
        return None;
    };
    RATES.get(index).copied()
}

fn m4a(file: &File, len: u64, out: &mut Tags) -> Result<(), Stop> {
    let all = atoms(file, 0, len)?;
    let moov = all.iter().find(|a| &a.name == b"moov").ok_or_else(damaged)?;
    let sound: u64 = all.iter().filter(|a| &a.name == b"mdat").map(|a| a.size - a.head).sum();
    let moov = take(file, moov.at + moov.head, (moov.size - moov.head) as usize)?;
    if let Some(b) = metadata(&moov) {
        let (raw, cover) = ilst(b);
        out.all(raw);
        out.cover = cover;
    }
    let track = boxes(&moov).ok_or_else(damaged)?.into_iter().filter(|(n, _)| *n == b"trak").find_map(|(_, trak)| {
        let media = find(trak, b"mdia")?;
        (find(media, b"hdlr")?.get(8..12)? == b"soun").then_some(media)
    }).ok_or_else(|| Stop("The file has no sound.".into()))?;
    (|| {
        let clock = find(track, b"mdhd")?;
        let (rate, count) = if *clock.first()? == 1 {
            (be(clock.get(20..)?)? as f64, u64::from_be_bytes(clock.get(24..32)?.try_into().ok()?) as f64)
        } else {
            (be(clock.get(12..)?)? as f64, be(clock.get(16..)?)? as f64)
        };
        out.seconds = count / rate.max(1.0);
        let table = find(find(find(track, b"minf")?, b"stbl")?, b"stsd")?;
        let (name, entry) = *boxes(table.get(8..)?)?.first()?;
        out.channels = u16::from_be_bytes(entry.get(16..18)?.try_into().ok()?).into();
        out.bits = u16::from_be_bytes(entry.get(18..20)?.try_into().ok()?).into();
        out.sample_rate = be(entry.get(24..)?)? as u32 >> 16;
        out.codec = match name { b"mp4a" => "AAC".into(), b"alac" => "ALAC".into(), other => latin(other).trim().to_owned() };
        if let Some(rate) = entry.get(28..).filter(|_| name == b"mp4a").and_then(|b| wider(find(b, b"esds")?)) {
            out.sample_rate = rate;
        }
        if name == b"alac" {
            if let Some(cookie) = entry.get(28..).and_then(|b| find(b, b"alac")) {
                out.bits = (*cookie.get(9)?).into();
                out.channels = (*cookie.get(13)?).into();
                out.sample_rate = be(cookie.get(24..)?)? as u32;
            }
        }
        if out.sample_rate == 0 {
            out.sample_rate = rate as u32;
        }
        Some(())
    })().ok_or_else(damaged)?;
    out.bitrate = (sound as f64 / out.seconds.max(0.001) / 125.0) as u32;
    Ok(())
}

struct Beat {
    kbps: u32,
    rate: u32,
    channels: u32,
    samples: u32,
    size: usize,
    side: usize,
}

fn beat(b: &[u8]) -> Option<Beat> {
    let &[0xff, a, c, d, ..] = b else { return None };
    if a & 0xe0 != 0xe0 {
        return None;
    }
    let (version, layer) = (a >> 3 & 3, 4 - (a >> 1 & 3));
    if version == 1 || layer == 4 {
        return None;
    }
    let first = version == 3;
    let table: [u32; 15] = match (first, layer) {
        (true, 1) => [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        (true, 2) => [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        (true, _) => [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        (false, 1) => [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        _ => [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    };
    let kbps = *table.get((c >> 4) as usize)?;
    let rate = *[44100, 48000, 32000].get((c >> 2 & 3) as usize)? >> match version { 3 => 0, 2 => 1, _ => 2 };
    if kbps == 0 {
        return None;
    }
    let pad = usize::from(c >> 1 & 1);
    let samples = match (layer, first) { (1, _) => 384, (3, false) => 576, _ => 1152 };
    let size = if layer == 1 { (12_000 * kbps / rate) as usize * 4 + pad * 4 } else { (samples / 8 * 1000 * kbps / rate) as usize + pad };
    let channels = if d >> 6 == 3 { 1 } else { 2 };
    let side = match (first, channels) { (true, 1) | (false, 2) => 17, (true, _) => 32, _ => 9 };
    Some(Beat { kbps, rate, channels, samples, size, side })
}

fn mp3(file: &File, start: u64, end: u64, out: &mut Tags) -> Result<(), Stop> {
    let b = take(file, start, (end - start).min(SCAN) as usize)?;
    let at = (0..b.len().saturating_sub(4)).find(|&at| {
        let Some(one) = beat(&b[at..]) else { return false };
        match b.get(at + one.size..) {
            Some(rest) if rest.len() >= 4 => beat(rest).is_some_and(|two| two.rate == one.rate),
            _ => true,
        }
    }).ok_or_else(|| Stop("NU CRATE cannot read this kind of file.".into()))?;
    let one = beat(&b[at..]).unwrap();
    let sound = end - start - at as u64;
    (out.sample_rate, out.channels, out.bits, out.codec) = (one.rate, one.channels, 16, "MP3".into());
    let frame = &b[at..(at + one.size).min(b.len())];
    let xing = frame.get(4 + one.side..).filter(|x| x.starts_with(b"Xing") || x.starts_with(b"Info"));
    let count = xing.and_then(|x| if be(x.get(4..)?)? & 1 == 1 { be(x.get(8..)?) } else { None })
        .or_else(|| frame.get(36..).filter(|x| x.starts_with(b"VBRI")).and_then(|x| be(x.get(14..)?)));
    match count.filter(|n| *n > 0) {
        Some(count) => {
            out.seconds = count as f64 * f64::from(one.samples) / f64::from(one.rate);
            out.bitrate = if frame.windows(4).any(|w| w == b"Info") { one.kbps } else { (sound as f64 / out.seconds / 125.0).round() as u32 };
        }
        None => (out.bitrate, out.seconds) = (one.kbps, sound as f64 / f64::from(one.kbps) / 125.0),
    }
    Ok(())
}

fn aac(file: &File, start: u64, end: u64, out: &mut Tags) -> Result<(), Stop> {
    let b = take(file, start, (end - start).min(SCAN) as usize)?;
    let (mut at, mut count) = (0, 0u64);
    while let Some(&[0xff, a, c, d, e, f, ..]) = b.get(at..) {
        let size = usize::from(d & 3) << 11 | usize::from(e) << 3 | usize::from(f) >> 5;
        if a & 0xf6 != 0xf0 || size < 7 {
            break;
        }
        if count == 0 {
            out.sample_rate = *RATES.get((c >> 2 & 15) as usize).ok_or_else(damaged)?;
            out.channels = u32::from((c & 1) << 2 | d >> 6);
        }
        (at, count) = (at + size, count + 1);
    }
    if count == 0 {
        return Err(damaged());
    }
    let share = count as f64 * 1024.0 / f64::from(out.sample_rate);
    let speed = at as f64 / share;
    (out.codec, out.bits, out.seconds, out.bitrate) = ("AAC".into(), 16, (end - start) as f64 / speed, (speed / 125.0) as u32);
    Ok(())
}

pub(crate) fn kind(file: &File, len: u64) -> io::Result<Option<(Kind, u64)>> {
    if len < 12 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let head = take(file, 0, 12)?;
    Ok(match (&head[..4], &head[4..]) {
        (b"FORM", [_, _, _, _, b'A', b'I', b'F', b'F' | b'C']) => Some((Kind::Aiff, 0)),
        (b"RIFF" | b"RF64", [_, _, _, _, b'W', b'A', b'V', b'E']) => Some((Kind::Wav, 0)),
        (b"fLaC", _) => Some((Kind::Flac, 0)),
        (_, [b'f', b't', b'y', b'p', ..]) => Some((Kind::M4a, 0)),
        _ => {
            let mut start = 0;
            if head.starts_with(b"ID3") {
                start = 10 + synchsafe(&head[6..]).ok_or(io::ErrorKind::InvalidData)? as u64 + if head[3] == 4 && head[5] & 0x10 != 0 { 10 } else { 0 };
            }
            if start + 4 > len {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            let next = take(file, start, 4)?;
            if next == b"fLaC" {
                Some((Kind::Flac, start))
            } else if next[0] == 0xff && next[1] & 0xf6 == 0xf0 {
                Some((Kind::Aac, start))
            } else if next[0] == 0xff && next[1] & 0xe0 == 0xe0 || start > 0 && !next.starts_with(b"ID3") {
                Some((Kind::Mp3, start))
            } else {
                None
            }
        }
    })
}

fn scan(path: &Path) -> Result<Tags, Stop> {
    let info = std::fs::metadata(path)?;
    if !info.is_file() {
        return Err(io::Error::from(io::ErrorKind::NotFound).into());
    }
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let (kind, start) = kind(&file, len)?.ok_or_else(|| Stop("NU CRATE cannot read this kind of file.".into()))?;
    let mut out = Tags { size: len, ..Tags::default() };
    out.kind = match kind { Kind::Aiff => "AIFF", Kind::Wav => "WAV", Kind::Flac => "FLAC", Kind::M4a => "M4A", Kind::Mp3 => "MP3", Kind::Aac => "AAC" }.into();
    match kind {
        Kind::Aiff | Kind::Wav => chunked(&file, len, kind == Kind::Wav, &take(&file, 0, 12)?, &mut out)?,
        Kind::Flac => flac(&file, len, start, &mut out)?,
        Kind::M4a => m4a(&file, len, &mut out)?,
        Kind::Mp3 | Kind::Aac => {
            let mut end = len;
            if start > 0 {
                if let Some(tag) = Id3::parse(&take(&file, 0, start as usize)?) {
                    let (raw, cover) = id3(&tag);
                    out.all(raw);
                    out.cover = cover;
                }
            }
            if len >= start + 128 {
                let old = take(&file, len - 128, 128)?;
                if old.starts_with(b"TAG") {
                    out.all(v1(&old));
                    end -= 128;
                }
            }
            if kind == Kind::Mp3 { mp3(&file, start, end, &mut out)? } else { aac(&file, start, end, &mut out)? }
        }
    }
    Ok(out)
}

pub fn read(path: impl AsRef<Path>) -> Result<Tags, String> {
    scan(path.as_ref()).map_err(|stop| stop.0)
}

pub(crate) fn write(folder: &Path, act: &str, step: &str, uuid: &str, path: &str, was: serde_json::Value, now: serde_json::Value) -> bool {
    let request = serde_json::json!({"do": act, "step": step, "songs": [{"uuid": uuid, "path": path, "was": was, "now": now}]});
    store::run(folder, request.to_string().as_bytes()).is_ok_and(|done| done["failed"].as_array().is_some_and(Vec::is_empty))
}

#[no_mangle]
unsafe extern "C" fn nu_studio_tagfile_read(path: *const u8, count: usize, size: *mut usize) -> *mut u8 {
    let found = std::panic::catch_unwind(|| {
        if path.is_null() || !(1..=16384).contains(&count) {
            return None;
        }
        let path = std::str::from_utf8(std::slice::from_raw_parts(path, count)).ok()?;
        serde_json::to_vec(&match read(path) {
            Ok(tags) => serde_json::json!({ "tags": tags }),
            Err(reason) => serde_json::json!({ "error": reason }),
        }).ok()
    });
    let Some(data) = found.ok().flatten() else { return std::ptr::null_mut() };
    size.write(data.len());
    Box::into_raw(data.into_boxed_slice()) as *mut u8
}
