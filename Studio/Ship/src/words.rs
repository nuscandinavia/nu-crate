use crate::{read, Result};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    process::Command,
};

const HEAD: usize = 3;
const LONG: usize = 14;
const SHORT: usize = 5;
const RUN: usize = 16;

pub struct Word {
    pub text: Vec<u8>,
    pub kind: String,
    pub whole: bool,
}

pub struct Words {
    pub all: Vec<Word>,
    heads: HashMap<u32, Vec<usize>>,
    bits: Vec<u64>,
}

fn head(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], 0])
}

fn slot(key: u32) -> (usize, u64) {
    let mixed = key.wrapping_mul(0x9E37_79B1) >> 12;
    ((mixed >> 6) as usize, 1 << (mixed & 63))
}

fn written(bytes: &[u8], at: usize, long: usize) -> bool {
    let legible = |b: &&u8| matches!(b, 0 | b'\t' | b'\n' | b'\r' | 0x20..=0x7E);
    let end = at + long;
    let left = bytes[..at].iter().rev().take(RUN).take_while(legible).count();
    let right = bytes[end..].iter().take(RUN).take_while(legible).count();
    left + long + right >= RUN || left == at && right == bytes.len() - end
}

impl Words {
    pub fn new(all: Vec<Word>) -> Self {
        let all: Vec<Word> = all.into_iter().filter(|word| word.text.len() >= HEAD).collect();
        let mut heads: HashMap<u32, Vec<usize>> = HashMap::new();
        let mut bits = vec![0; 1 << 14];
        for (n, word) in all.iter().enumerate() {
            let key = head(&word.text);
            heads.entry(key).or_default().push(n);
            let (at, bit) = slot(key);
            bits[at] |= bit;
        }
        Self { all, heads, bits }
    }

    pub fn find(&self, bytes: &[u8]) -> BTreeMap<usize, usize> {
        let mut out = BTreeMap::new();
        for at in 0..bytes.len().saturating_sub(HEAD - 1) {
            let key = head(&bytes[at..]);
            let (place, bit) = slot(key);
            if self.bits[place] & bit == 0 {
                continue;
            }
            for &n in self.heads.get(&key).into_iter().flatten() {
                let word = &self.all[n];
                let letter = |i: Option<&u8>| i.is_some_and(|b| b.is_ascii_alphanumeric() || *b >= 0x80);
                if bytes[at..].starts_with(&word.text)
                    && (word.text.len() >= SHORT || written(bytes, at, word.text.len()))
                    && !(word.whole && (at > 0 && letter(bytes.get(at - 1)) || letter(bytes.get(at + word.text.len()))))
                {
                    out.entry(n).or_insert(at);
                }
            }
        }
        out
    }
}

fn said(tool: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(tool).args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?.trim().to_owned();
    (out.status.success() && !text.is_empty()).then_some(text)
}

pub fn telling(text: &str) -> bool {
    let words = text.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count();
    let dated = words == 1 && (5..=8).contains(&text.len()) && text.contains(' ') && text.chars().any(|c| c.is_ascii_digit());
    words >= 3 && text.len() > 4 || words == 2 && text.len() >= LONG || text.starts_with('/') && words > 0 && text.len() > LONG || dated
}

fn plain(name: &str) -> bool {
    name.chars().all(char::is_alphabetic)
}

pub fn owner() -> Vec<Word> {
    let mut out = Vec::new();
    let mut put = |text: String, kind: &str, whole: bool| {
        if !whole || !plain(&text) {
            out.push(Word { text: text.into_bytes(), kind: kind.into(), whole });
        }
    };
    let home = std::env::var("HOME").unwrap_or_default();
    if let Some(name) = Path::new(&home).file_name() {
        put(name.to_string_lossy().into_owned(), "user name", true);
    }
    put(home, "home folder", false);
    for (tool, args, kind) in [
        ("/usr/bin/id", ["-F"].as_slice(), "full name"),
        ("/usr/sbin/scutil", &["--get", "ComputerName"], "name of this Mac"),
        ("/usr/sbin/scutil", &["--get", "LocalHostName"], "name of this Mac"),
    ] {
        if let Some(text) = said(tool, args) {
            put(text, kind, true);
        }
    }
    put("/private/tmp/".into(), "place on this Mac", false);
    out
}

pub fn listed(file: &Path) -> Result<Vec<Word>> {
    let groups: Value = serde_json::from_slice(&read(file)?).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut out = Vec::new();
    for group in groups["words"].as_array().ok_or(format!("{}: no words", file.display()))? {
        let items = group["list"].as_array().ok_or("Invalid private word group")?;
        if items.is_empty() { return Err("Empty private word group".into()); }
        for item in items {
            let text = item.as_str().filter(|s| s.len() >= HEAD).ok_or("Invalid private word")?;
            out.push(Word { text: text.into(), kind: group["kind"].as_str().unwrap_or("listed").into(), whole: group["whole"] == true });
        }
    }
    Ok(out)
}

pub fn songs(file: &Path) -> Result<Vec<Word>> {
    let catalog: Value = serde_json::from_slice(&read(file)?).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut out = Vec::new();
    for (group, fields, kind) in [("tracks", ["title", "path"].as_slice(), "song"), ("lists", &["name"], "playlist")] {
        for row in catalog[group].as_array().into_iter().flatten() {
            for field in fields {
                let text = row[field].as_str().unwrap_or("").trim();
                if telling(text) {
                    out.push(Word { text: text.into(), kind: kind.into(), whole: true });
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_words_tell_nothing() {
        assert!(["Section 9", "Protection", "/////", "New playlist", "Rock & Roll"].iter().all(|t| !telling(t)));
        assert!(["may 31", "Songs For A Long Night", "Extraordinary Evening", "/Music/One/Two.aiff"].iter().all(|t| telling(t)));
    }

    #[test]
    fn a_name_that_is_a_plain_word_is_only_looked_for_as_a_folder() {
        assert!(["home", "max", "Studio", ""].iter().all(|t| plain(t)));
        assert!(["max.power", "max2", "Max Power", "Max’s MacBook"].iter().all(|t| !plain(t)));
    }

    #[test]
    fn a_short_name_counts_in_text_and_not_in_machine_code() {
        let words = Words::new(vec![Word { text: b"AB7".to_vec(), kind: "drive".into(), whole: false }]);
        for text in [b"AB7".as_slice(), b"the drive AB7 is here", b"\x90\x01let name = \"AB7\";\0", b"\x90\x01\0\0\0\0\0\0AB7\0\0\0\0\0\0\0\0\x90"] {
            assert_eq!(words.find(text).len(), 1, "{text:?}");
        }
        for code in [b"\x18\x92\x01AB7\x94\x18\x07".as_slice(), b"\x92(!AB7==\x94............................"] {
            assert!(words.find(code).is_empty(), "{code:?}");
        }
    }

    #[test]
    fn whole_words_only() {
        let word = |text: &str, whole| Word { text: text.into(), kind: "song".into(), whole };
        let all = Words::new(vec![word("Deep Water", true), word("/Users/x", false)]);
        assert_eq!(all.find(b"..Deep Waters..").len(), 0);
        assert_eq!(all.find(b"..Deep Water..").len(), 1);
        assert_eq!(all.find(b"a/Users/xyz").len(), 1);
    }
}
