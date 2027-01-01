//! Static key labels. The wire format reserves zero for unknown, with
//! 1..=12 for the minor ring and 13..=24 for the major ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    // Zero-based position on the wheel.
    index: u8,
    major: bool,
}

impl Key {
    fn parse(raw: &str) -> Option<Self> {
        let text = raw.trim();
        let mut notes = text.chars();
        let first = notes.next()?;
        if first.is_ascii_digit() {
            let count = text.bytes().take_while(u8::is_ascii_digit).count();
            if count > 2 {
                return None;
            }
            let (digits, suffix) = text.split_at(count);
            let n = digits.parse::<u8>().ok()?;
            if !(1..=12).contains(&n) {
                return None;
            }
            let (major, offset) = match suffix.trim() {
                "A" | "a" => (false, 0),
                "B" | "b" => (true, 0),
                // Open Key 1m = A minor, 1d = C major.
                "m" => (false, 7),
                "d" | "D" => (true, 7),
                _ => return None,
            };
            return Some(Self {
                index: (n - 1 + offset) % 12,
                major,
            });
        }
        let pitch: isize = match first.to_ascii_uppercase() {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let accidental = match notes.clone().next() {
            Some('#' | '♯') => 1,
            Some('b' | '♭') => -1,
            _ => 0,
        };
        if accidental != 0 {
            notes.next();
        }
        let major = match notes.as_str().trim() {
            "" | "M" => true,
            "m" => false,
            s if s.eq_ignore_ascii_case("maj") || s.eq_ignore_ascii_case("major") => true,
            s if s.eq_ignore_ascii_case("min") || s.eq_ignore_ascii_case("minor") => false,
            _ => return None,
        };
        // C major is 8B, C minor is 5A, the wheel starts there.
        Some(
            Self {
                index: if major { 7 } else { 4 },
                major,
            }
            .shift(pitch + accidental),
        )
    }

    fn shift(self, semitones: isize) -> Self {
        // A fifth is seven semitones. Its inverse modulo twelve is seven.
        // Reduce first, including for the smallest signed value.
        Self {
            index: (self.index + 7 * (semitones.rem_euclid(12) as u8)) % 12,
            ..self
        }
    }

    fn wire(self) -> u8 {
        self.index + 1 + if self.major { 12 } else { 0 }
    }

    fn unwire(code: u8) -> Option<Self> {
        (1..=24).contains(&code).then(|| Self { index: (code - 1) % 12, major: code > 12 })
    }

    fn fits(self, master: Self) -> bool {
        matches!((master.index + 12 - self.index) % 12, 0 | 1 | 11)
    }

    fn match_to(self, master: Self) -> isize {
        [0, 1, -1, 2, -2].into_iter().find(|&by| self.shift(by).fits(master)).unwrap_or(0)
    }
}

pub(crate) fn code(text: &str) -> u8 {
    Key::parse(text).map_or(0, Key::wire)
}

pub(crate) fn shifted(key: u8, semitones: i8) -> u8 {
    Key::unwire(key).map_or(0, |k| k.shift(semitones.into()).wire())
}

pub(crate) fn reach(key: u8, master: u8) -> i8 {
    Key::unwire(key).zip(Key::unwire(master)).map_or(0, |(key, master)| key.match_to(master) as i8)
}

/// # Safety
/// The input must be readable for len bytes for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_camelot(input: *const u8, len: usize, shift: isize) -> u8 {
    if input.is_null() || !(1..=96).contains(&len) {
        return 0;
    }
    std::str::from_utf8(std::slice::from_raw_parts(input, len))
        .ok()
        .and_then(Key::parse)
        .map_or(0, |k| k.shift(shift).wire())
}

#[no_mangle]
pub extern "C" fn nu_studio_key_match(key: u8, master: u8) -> i8 {
    match (Key::unwire(key), Key::unwire(master)) {
        (Some(key), Some(master)) => key.match_to(master) as i8,
        _ => 127,
    }
}

#[no_mangle]
pub extern "C" fn nu_studio_key_relation(key: u8, master: u8) -> u8 {
    if !(1..=24).contains(&key) || !(1..=24).contains(&master) {
        return 0;
    }
    match key.abs_diff(master) {
        0 => 1,
        12 => 2,
        1 | 11 if (key <= 12) == (master <= 12) => 3,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn code(s: &str, shift: isize) -> u8 {
        unsafe { nu_studio_camelot(s.as_ptr(), s.len(), shift) }
    }
    #[test]
    fn matches_local_audio_model() {
        let chart = [
            [
                "8B", "3B", "10B", "5B", "12B", "7B", "2B", "9B", "4B", "11B", "6B", "1B",
            ],
            [
                "5A", "12A", "7A", "2A", "9A", "4A", "11A", "6A", "1A", "8A", "3A", "10A",
            ],
        ];
        for (i, n) in [
            "C", "Db", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
        ]
        .iter()
        .enumerate()
        {
            for (mode, suffix) in ["", "m"].into_iter().enumerate() {
                let literal = format!("{n}{suffix}");
                let v = code(&literal, 0);
                assert_ne!(v, 0);
                assert_eq!(v, code(chart[mode][i], 0));
                for shift in -24..=24 {
                    let j = (i as isize + shift).rem_euclid(12) as usize;
                    assert_eq!(code(&literal, shift), code(chart[mode][j], 0));
                }
            }
        }
    }
    #[test]
    fn common_spellings_and_limits() {
        for (name, normalized) in [
            ("1m", "8A"),
            ("1d", "8B"),
            ("12m", "7A"),
            ("06a", "6A"),
            ("  C♯ minor  ", "12A"),
            ("Dbm", "12A"),
            ("C#m", "12A"),
            ("A♭ min", "1A"),
            ("Bb MAJOR", "6B"),
            ("g Maj", "9B"),
            ("Ebm", "2A"),
            ("D#m", "2A"),
            ("C♭", "1B"),
            ("B#", "8B"),
            ("F♯m", "11A"),
            ("FM", "7B"),
        ] {
            assert_eq!(code(name, 0), code(normalized, 0), "{name}");
        }
        for k in [isize::MAX, isize::MIN] {
            assert_eq!(code("Bbm", k), code("Bbm", k.rem_euclid(12)));
        }
    }
    #[test]
    fn key_sync_takes_the_smallest_step_to_a_related_key() {
        let notes = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
        let related = |master: usize, minor: bool| -> Vec<(usize, bool)> {
            let twin = if minor { (master + 3) % 12 } else { (master + 9) % 12 };
            [0, 7, 5].into_iter().flat_map(|step| [((master + step) % 12, minor), ((twin + step) % 12, !minor)]).collect()
        };
        assert_eq!(related(0, false), [(0, false), (9, true), (7, false), (4, true), (5, false), (2, true)]);
        assert_eq!(related(9, true), [(9, true), (0, false), (4, true), (7, false), (2, true), (5, false)]);
        let same = [0, 0, 2, 2, -1, -1, 1, 1, 1, -2, -2, 0];
        let mut counts = [0; 5];
        for (own, minor) in (0..12).flat_map(|n| [(n, false), (n, true)]) {
            for (master, lead) in (0..12).flat_map(|n| [(n, false), (n, true)]) {
                let name = |note: usize, minor: bool| format!("{}{}", notes[note], if minor { "m" } else { "" });
                let (a, b) = (code(&name(own, minor), 0), code(&name(master, lead), 0));
                let by = nu_studio_key_match(a, b) as isize;
                let goals = related(master, lead);
                let there = |by: isize| goals.contains(&((own as isize + by).rem_euclid(12) as usize, minor));
                let least = (0..=6).find(|&far| there(far) || there(-far)).unwrap();
                assert!(there(by) && by.abs() == least, "{} to {}: {by}", name(own, minor), name(master, lead));
                assert!(by >= 0 || !there(-by), "up when both ways are as short");
                assert_eq!(by, same[(b as usize + 24 - a as usize) % 12], "the table goes by the steps on the wheel");
                counts[(by + 2) as usize] += 1;
            }
        }
        assert_eq!(counts, [96, 96, 144, 144, 96], "24 x 24 keys");
        for (a, b) in [(0, 5), (5, 0), (25, 1), (1, 255)] {
            assert_eq!(nu_studio_key_match(a, b), 127);
        }
    }
    #[test]
    fn wheel_neighbors_and_unknowns() {
        let rel = nu_studio_key_relation;
        for k in 1..=24 {
            assert_eq!(rel(k, k), 1);
            assert_eq!((1..=24).filter(|&a| rel(k, a) == 2).count(), 1);
            assert_eq!((1..=24).filter(|&a| rel(k, a) == 3).count(), 2);
            for j in 1..=24 {
                assert_eq!(rel(k, j), rel(j, k));
            }
        }
        assert_eq!(rel(code("C", 0), code("Am", 0)), 2);
        assert_eq!(rel(code("12B", 0), code("1B", 0)), 3);
        assert_eq!(rel(code("12A", 0), code("1B", 0)), 0);
        assert_eq!(rel(0, 0), 0);
        assert_eq!(rel(25, 25), 0);
        for bad in [
            "", "13A", "00B", "8", "-1m", "C7", "Cmaj7", "A\0m", "H", "8A / 9A", "1.0", "1🔥",
            "Unknown",
        ] {
            assert_eq!(code(bad, 0), 0);
        }
        assert_eq!(unsafe { nu_studio_camelot([0xff].as_ptr(), 1, 0) }, 0);
        assert_eq!(unsafe { nu_studio_camelot(std::ptr::null(), 0, 0) }, 0);
    }
}
