use std::collections::{BTreeMap, HashMap};

pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const OPTION: u8 = 4;
pub const COMMAND: u8 = 8;

#[rustfmt::skip]
const PLACES: &[(u16, &str)] = &[
    (0, "a"), (1, "s"), (2, "d"), (3, "f"), (4, "h"), (5, "g"), (6, "z"), (7, "x"), (8, "c"), (9, "v"), (10, "§"), (11, "b"),
    (12, "q"), (13, "w"), (14, "e"), (15, "r"), (16, "y"), (17, "t"), (18, "1"), (19, "2"), (20, "3"), (21, "4"), (22, "6"), (23, "5"),
    (24, "="), (25, "9"), (26, "7"), (27, "-"), (28, "8"), (29, "0"), (30, "]"), (31, "o"), (32, "u"), (33, "["), (34, "i"), (35, "p"),
    (37, "l"), (38, "j"), (39, "'"), (40, "k"), (41, ";"), (42, "\\"), (43, ","), (44, "/"), (45, "n"), (46, "m"), (47, "."), (50, "`"),
    (36, "return"), (48, "tab"), (49, "spacebar"), (51, "backspace"), (53, "escape"), (71, "clear"), (76, "enter"),
    (65, "numpad ."), (67, "numpad *"), (69, "numpad +"), (75, "numpad /"), (78, "numpad -"), (81, "numpad ="),
    (82, "numpad 0"), (83, "numpad 1"), (84, "numpad 2"), (85, "numpad 3"), (86, "numpad 4"), (87, "numpad 5"), (88, "numpad 6"),
    (89, "numpad 7"), (91, "numpad 8"), (92, "numpad 9"),
    (122, "F1"), (120, "F2"), (99, "F3"), (118, "F4"), (96, "F5"), (97, "F6"), (98, "F7"), (100, "F8"), (101, "F9"), (109, "F10"),
    (103, "F11"), (111, "F12"), (105, "F13"), (107, "F14"), (113, "F15"), (106, "F16"), (64, "F17"), (79, "F18"), (80, "F19"), (90, "F20"),
    (114, "insert"), (115, "home"), (116, "page up"), (117, "delete"), (119, "end"), (121, "page down"),
    (123, "cursor left"), (124, "cursor right"), (125, "cursor down"), (126, "cursor up"),
];
const SHIFTED: (&str, &str) = ("!@#$%^&*()_{}|:\"<>?~", "1234567890-[]\\;',./`");

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Stroke {
    pub mods: u8,
    pub key: String,
}

impl Stroke {
    pub fn read(text: &str, typed: &HashMap<char, String>) -> Option<Self> {
        let mut rest = text.trim();
        let mut mods = 0;
        while let Some((word, more)) = rest.split_once('+').filter(|(word, more)| !word.trim().is_empty() && !more.trim().is_empty()) {
            mods |= match word.trim().to_lowercase().as_str() {
                "ctrl" => CTRL,
                "shift" => SHIFT,
                "option" | "alt" => OPTION,
                "command" => COMMAND,
                _ => break,
            };
            rest = more.trim();
        }
        name(rest, typed).map(|key| Self { mods, key })
    }

    pub fn write(&self) -> String {
        let mut out = String::new();
        for (flag, word) in [(CTRL, "ctrl + "), (SHIFT, "shift + "), (OPTION, "option + "), (COMMAND, "command + ")] {
            if self.mods & flag != 0 {
                out += word;
            }
        }
        out + if self.mods & COMMAND != 0 && self.key == "=" { "+" } else { &self.key }
    }
}

fn name(key: &str, typed: &HashMap<char, String>) -> Option<String> {
    let low = key.to_lowercase();
    if let Some((_, known)) = PLACES.iter().find(|(_, known)| known.to_lowercase() == low) {
        return Some((*known).into());
    }
    let mut chars = low.chars();
    let c = chars.next().filter(|_| chars.next().is_none())?;
    if c == '+' {
        return Some("=".into());
    }
    if let Some(at) = SHIFTED.0.chars().position(|shifted| shifted == c) {
        return SHIFTED.1.chars().nth(at).map(String::from);
    }
    typed.get(&c).cloned()
}

#[derive(Default)]
pub struct Layout {
    pub names: BTreeMap<u16, String>,
    pub caps: BTreeMap<String, String>,
    pub typed: HashMap<char, String>,
}

impl Layout {
    pub fn new(types: &HashMap<u16, char>) -> Self {
        let typing: Vec<_> = PLACES.iter().take_while(|(code, _)| *code != 36).collect();
        let mut names = BTreeMap::new();
        let mut taken: Vec<&str> = vec![];
        for (code, own) in &typing {
            let meant = match types.get(code) {
                Some('+' | '=') => "=",
                Some('-') => "-",
                Some(c) if c.is_ascii_lowercase() => typing.iter().find(|(_, name)| name.starts_with(*c)).map_or(*own, |found| found.1),
                _ => continue,
            };
            if !own.starts_with(|c: char| c.is_ascii_digit()) && !taken.contains(&meant) {
                names.insert(*code, meant);
                taken.push(meant);
            }
        }
        for (code, own) in &typing {
            if !names.contains_key(code) && !taken.contains(own) {
                names.insert(*code, own);
                taken.push(own);
            }
        }
        for (code, _) in &typing {
            if !names.contains_key(code) {
                if let Some((_, spare)) = typing.iter().find(|(_, name)| !taken.contains(name)) {
                    names.insert(*code, spare);
                    taken.push(spare);
                }
            }
        }
        let mut layout = Self::default();
        for (code, name) in names {
            if let Some(c) = types.get(&code).filter(|c| !c.is_whitespace() && !c.is_control() && !name.starts_with(|c: char| c.is_ascii_digit())) {
                let mut upper = c.to_uppercase();
                let cap = upper.next().filter(|_| upper.next().is_none()).unwrap_or(*c);
                layout.caps.insert(name.into(), cap.into());
                layout.typed.insert(*c, name.into());
            }
            layout.names.insert(code, name.into());
        }
        for (code, name) in PLACES {
            layout.names.entry(*code).or_insert_with(|| (*name).into());
        }
        layout
    }
}

pub fn refused(stroke: &Stroke, deck: bool) -> Option<&'static str> {
    Some(match (stroke.mods, stroke.key.as_str()) {
        (_, "escape") => "Escape always goes back.",
        (_, "tab") => "Tab moves between fields.",
        (COMMAND, "q") => "⌘ Q quits NU CRATE.",
        (COMMAND, "w") => "⌘ W closes the window.",
        (COMMAND, "h") => "⌘ H hides NU CRATE.",
        (COMMAND, "m") => "⌘ M minimizes the window.",
        (COMMAND, ",") => "⌘ , opens Settings.",
        (COMMAND, "z") => "⌘ Z always undoes.",
        (COMMAND, "r") if !deck => "⌘ R refreshes the library.",
        _ => return None,
    })
}
