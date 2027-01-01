use crate::keys::code;
use std::collections::{BTreeMap, HashMap};

const NOTES: [&str; 24] = ["Abm", "Ebm", "Bbm", "Fm", "Cm", "Gm", "Dm", "Am", "Em", "Bm", "F#m", "Dbm", "B", "F#", "Db", "Ab", "Eb", "Bb", "F", "C", "G", "D", "A", "E"];
const SHARPS: [(&str, &str); 5] = [("Db", "C#"), ("Eb", "D#"), ("Gb", "F#"), ("Ab", "G#"), ("Bb", "A#")];
const MODES: [(&str, &str); 7] = [("m", ""), ("min", "maj"), ("Min", "Maj"), ("minor", "major"), ("Minor", "Major"), ("MIN", "MAJ"), ("MINOR", "MAJOR")];
const FEW: i64 = 20;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Form {
    Notes,
    Camelot,
    Open,
}

fn form(name: &str) -> Option<(Form, u8)> {
    let code = code(name);
    let digits = name.trim().starts_with(|c: char| c.is_ascii_digit());
    (code > 0).then(|| match name.trim().chars().next_back() {
        Some('A' | 'a' | 'B' | 'b') if digits => (Form::Camelot, code),
        _ if digits => (Form::Open, code),
        _ => (Form::Notes, code),
    })
}

fn parted(name: &str) -> (&str, &str) {
    let mark = name.chars().nth(1).filter(|c| ['#', 'b', '♯', '♭'].contains(c)).map_or(0, char::len_utf8);
    name.split_at(name.chars().next().map_or(0, char::len_utf8) + mark)
}

pub(crate) struct KeyNames {
    form: Form,
    rows: Vec<(String, u8, i64)>,
}

impl KeyNames {
    pub(crate) fn new(names: &HashMap<String, i64>, setting: Option<i64>) -> KeyNames {
        let mut all: Vec<(Form, String, u8, i64)> = names.iter().filter_map(|(name, count)| form(name).map(|(form, code)| (form, name.clone(), code, (*count).max(0)))).collect();
        all.sort_by(|a, b| b.3.cmp(&a.3).then_with(|| a.1.cmp(&b.1)));
        let mut uses: BTreeMap<Form, (i64, i64)> = BTreeMap::new();
        for (form, _, _, count) in &all {
            let own = uses.entry(*form).or_default();
            *own = (own.0 + count, own.1 + 1);
        }
        let total: i64 = uses.values().map(|own| own.0).sum();
        let asked = match setting {
            Some(1) => Some(Form::Notes),
            Some(2) => Some(Form::Camelot),
            _ => None,
        };
        let asked = asked.filter(|form| total < FEW || uses.get(form).is_some_and(|own| own.0 * 10 >= total));
        let most = || uses.iter().rev().max_by_key(|(_, own)| **own).map(|(form, _)| *form);
        let form = asked.or_else(most).unwrap_or(Form::Camelot);
        KeyNames { form, rows: all.into_iter().filter(|row| row.0 == form).map(|(_, name, code, count)| (name, code, count)).collect() }
    }

    pub(crate) fn name(&self, code: u8) -> Option<String> {
        let built = self.built(code)?;
        let own = || self.rows.iter().filter(|row| row.1 == code);
        let Some(first) = own().next() else { return Some(built) };
        Some(own().find(|row| row.2 == first.2 && row.0 == built).unwrap_or(first).0.clone())
    }

    fn built(&self, code: u8) -> Option<String> {
        let plain = NOTES.get(usize::from(code.checked_sub(1)?))?;
        let (number, major) = ((code - 1) % 12 + 1, code > 12);
        let same = |row: &&(String, u8, i64)| (row.1 > 12) == major;
        match self.form {
            Form::Notes => {
                let (tonic, _) = parted(plain);
                Some(format!("{}{}", self.tonic(tonic), self.mode(major)))
            }
            form => {
                let number = if form == Form::Open { (number + 4) % 12 + 1 } else { number };
                let usual = match (form, major) {
                    (Form::Camelot, false) => 'A',
                    (Form::Camelot, true) => 'B',
                    (_, false) => 'm',
                    (_, true) => 'd',
                };
                let last = |row: &(String, u8, i64)| row.0.trim().chars().next_back();
                let mode = match self.rows.iter().find(same).and_then(last) {
                    Some(own) => own,
                    None if form == Form::Camelot && self.rows.first().and_then(last).is_some_and(|c| c.is_ascii_lowercase()) => usual.to_ascii_lowercase(),
                    None => usual,
                };
                let wide = self.rows.iter().any(|row| row.0.trim().starts_with('0'));
                Some(if wide { format!("{number:02}{mode}") } else { format!("{number}{mode}") })
            }
        }
    }

    fn tonic(&self, usual: &str) -> String {
        let tonics = || self.rows.iter().map(|row| parted(&row.0).0);
        let count = |marks: [char; 2]| tonics().filter(|tonic| tonic.ends_with(marks)).count();
        let signs = |name: &str| if tonics().any(|tonic| tonic.ends_with(['♯', '♭'])) { name.replace('#', "♯").replace('b', "♭") } else { name.into() };
        let Some((flat, sharp)) = SHARPS.iter().find(|pair| pair.0 == usual || pair.1 == usual) else { return usual.into() };
        let has = |name: &str| tonics().any(|tonic| tonic == signs(name));
        signs(match (has(sharp), has(flat)) {
            (true, false) => sharp,
            (false, true) => flat,
            _ if count(['#', '♯']) > count(['b', '♭']) => sharp,
            _ => usual,
        })
    }

    fn mode(&self, major: bool) -> String {
        let own = |major: bool| self.rows.iter().find(|row| (row.1 > 12) == major).map(|row| parted(&row.0).1.to_string());
        if let Some(own) = own(major) {
            return own;
        }
        let usual = if major { "" } else { "m" };
        let Some(other) = own(!major) else { return usual.into() };
        let (gap, word) = other.split_at(other.len() - other.trim_start().len());
        MODES.iter().find(|mode| word == if major { mode.0 } else { mode.1 }).map_or_else(|| usual.into(), |mode| format!("{gap}{}", if major { mode.1 } else { mode.0 }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(rows: &[(&str, i64)], setting: Option<i64>) -> KeyNames {
        KeyNames::new(&rows.iter().map(|(name, count)| (name.to_string(), *count)).collect(), setting)
    }
    fn told(rows: &[(&str, i64)], setting: Option<i64>, codes: [u8; 4]) -> [String; 4] {
        let names = names(rows, setting);
        codes.map(|code| names.name(code).unwrap())
    }
    const SOME: [u8; 4] = [8, 11, 20, 14];

    #[test]
    fn every_form_says_the_same_key() {
        for rows in [&[][..], &[("Am", 30)], &[("A minor", 30)], &[("Amin", 9), ("Cmaj", 3)], &[("8A", 30)], &[("08a", 30)], &[("1m", 30)], &[("C#m", 4)], &[("G♭", 4)], &[("odd", 90)]] {
            for setting in [None, Some(1), Some(2), Some(7)] {
                let names = names(rows, setting);
                for key in 1..=24 {
                    assert_eq!(code(&names.name(key).unwrap()), key, "{rows:?} {setting:?}");
                }
                assert_eq!((names.name(0), names.name(25)), (None, None));
            }
        }
    }

    #[test]
    fn the_library_decides_how_a_key_is_written() {
        assert_eq!(told(&[], None, SOME), ["8A", "11A", "8B", "2B"]);
        assert_eq!(told(&[("Am", 40), ("8A", 3)], None, SOME), ["Am", "F#m", "C", "F#"]);
        assert_eq!(told(&[("A minor", 40)], None, SOME), ["A minor", "F# minor", "C major", "F# major"]);
        assert_eq!(told(&[("Cmaj", 40)], None, SOME), ["Amin", "F#min", "Cmaj", "F#maj"]);
        assert_eq!(told(&[("1m", 40)], None, SOME), ["1m", "4m", "1d", "7d"]);
        assert_eq!(told(&[("08A", 40)], None, SOME), ["08A", "11A", "08B", "02B"]);
        assert_eq!(told(&[("8a", 40)], None, SOME), ["8a", "11a", "8b", "2b"]);
        assert_eq!(told(&[("Gbm", 9), ("Bbm", 9)], None, SOME), ["Am", "Gbm", "C", "Gb"]);
        assert_eq!(names(&[("C#m", 9), ("G#m", 5), ("Bb", 1)], None).name(13 + 2).unwrap(), "C#");
    }

    #[test]
    fn names_of_the_key_table_are_used_as_they_are() {
        let rows = [("Am", 40), ("Gbm", 0), ("F#m", 0), ("C#m", 2), ("Dbm", 7)];
        assert_eq!(told(&rows, None, [8, 11, 12, 20]), ["Am", "F#m", "Dbm", "C"]);
        assert_eq!(names(&[("Am", 0), ("Cm", 0), ("8A", 0)], None).name(9).unwrap(), "Em");
    }

    #[test]
    fn the_setting_counts_unless_the_library_never_uses_it() {
        assert_eq!(told(&[("8A", 5)], Some(1), SOME), ["Am", "F#m", "C", "F#"]);
        assert_eq!(told(&[("8A", 50), ("Am", 30)], Some(1), SOME)[0], "Am");
        assert_eq!(told(&[("8A", 500), ("Am", 3)], Some(1), SOME)[0], "8A");
        assert_eq!(told(&[("A minor", 500)], Some(1), SOME)[1], "F# minor");
        assert_eq!(told(&[("Am", 500)], Some(2), SOME)[1], "F#m");
        assert_eq!(told(&[], Some(2), SOME)[1], "11A");
    }
}
