use super::borrow::{file, fits, mend, slurp, stores, theirs, widen, Lent, DJAY, REKORDBOX};
use crate::journal::{settled, BARRIER};
use serde_json::{json, Map, Value as V};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA: u64 = 1;
pub const ACTIVE: u8 = 0;
const UNSAID: f64 = 128.0;
pub const WHOLE: u16 = (1 << 14) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Button,
    Knob,
    Step,
    Jog,
}

impl Shape {
    pub fn word(self) -> &'static str {
        match self {
            Self::Button => "button",
            Self::Knob => "knob",
            Self::Step => "step",
            Self::Jog => "jog",
        }
    }
}

pub struct Command {
    pub name: String,
    pub label: String,
    pub group: &'static str,
    pub shape: Shape,
    pub deck: bool,
    pub lit: bool,
    pub middle: bool,
}

pub fn commands() -> &'static [Command] {
    static LIST: OnceLock<Vec<Command>> = OnceLock::new();
    LIST.get_or_init(|| {
        use Shape::*;
        let mut list = vec![];
        let mut add = |group, shape, deck, marks: &str, rows: &[(&str, &str)]| {
            for (name, label) in rows {
                list.push(Command {
                    name: (*name).into(), label: (*label).into(), group, shape, deck,
                    lit: marks.contains('l'), middle: marks.contains('m'),
                });
            }
        };
        add("deck", Button, true, "l", &[("play", "Play / pause"), ("cue", "Cue"), ("sync", "Sync"), ("master", "Master"), ("keylock", "Master tempo"), ("quantize", "Quantize"), ("slip", "Slip"), ("reverse", "Reverse"), ("slip.reverse", "Slip reverse"), ("key.sync", "Key sync")]);
        add("deck", Button, true, "", &[("start", "To the start"), ("load", "Load"), ("double", "Instant double")]);
        add("deck", Button, true, "", &[
            ("eject", "Eject"), ("load.previous", "Load previous track"), ("load.next", "Load next track"),
            ("seek.back", "5 seconds back"), ("seek.forward", "5 seconds forward"),
        ]);
        add("deck", Button, true, "l", &[("active", "Active deck")]);
        add("tempo", Knob, true, "m", &[("tempo", "Tempo")]);
        add("tempo", Button, true, "", &[
            ("tempo.reset", "Tempo reset"), ("tempo.up", "Tempo up"), ("tempo.down", "Tempo down"),
            ("bend.slower", "Bend slower"), ("bend.faster", "Bend faster"),
            ("key.up", "Key up"), ("key.down", "Key down"), ("key.reset", "Key reset"),
        ]);
        add("jog", Jog, true, "", &[("jog", "Jog wheel"), ("jog.bend", "Jog wheel, bend only"), ("jog.search", "Jog wheel, search")]);
        add("jog", Button, true, "", &[("jog.touch", "Jog touch")]);
        let letters = "abcdefgh".chars();
        for letter in letters.clone() {
            add("hotcue", Button, true, "l", &[(&format!("hotcue.{letter}"), &format!("Hot cue {}", letter.to_ascii_uppercase()))]);
        }
        for letter in letters.clone() {
            add("hotcue", Button, true, "", &[(&format!("hotcue.set.{letter}"), &format!("Set hot cue {}", letter.to_ascii_uppercase()))]);
        }
        for letter in letters {
            add("hotcue", Button, true, "", &[(&format!("hotcue.clear.{letter}"), &format!("Clear hot cue {}", letter.to_ascii_uppercase()))]);
        }
        add("hotcue", Button, true, "", &[
            ("memory.previous", "Previous memory cue"), ("memory.next", "Next memory cue"),
            ("memory.set", "Set memory cue"), ("memory.clear", "Clear memory cue"),
        ]);
        add("loop", Button, true, "l", &[("loop", "Loop on / off"), ("reloop", "Reloop")]);
        add("loop", Button, true, "l", &[("loop.in", "Loop In"), ("loop.out", "Loop Out"), ("loop.out.exit", "Loop Out / exit"), ("loop.in.out", "Loop In / Out")]);
        add("loop", Button, true, "", &[("loop.half", "Loop half"), ("loop.double", "Loop double")]);
        add("loop", Step, true, "", &[("loop.size", "Loop size")]);
        let sizes = [("eighth", "1/8"), ("quarter", "1/4"), ("half", "1/2"), ("1", "1"), ("2", "2"), ("4", "4"), ("8", "8"), ("16", "16"), ("32", "32"), ("64", "64")];
        for (name, label) in sizes {
            let word = if label.len() == 3 || name == "1" { "beat" } else { "beats" };
            add("loop", Button, true, "l", &[(&format!("loop.beats.{name}"), &format!("Loop {label} {word}"))]);
        }
        add("jump", Step, true, "", &[("jump", "Beat jump")]);
        add("jump", Button, true, "", &[
            ("jump.back", "Jump back"), ("jump.forward", "Jump forward"),
            ("jump.small.back", "Small jump back"), ("jump.small.forward", "Small jump forward"),
        ]);
        for (way, title) in [("back", "Jump back"), ("forward", "Jump forward")] {
            for (name, label) in &sizes[2..9] {
                let word = if matches!(*name, "half" | "1") { "beat" } else { "beats" };
                add("jump", Button, true, "", &[(&format!("jump.{way}.beats.{name}"), &format!("{title} {label} {word}"))]);
            }
        }
        add("mixer", Knob, true, "m", &[("trim", "Trim"), ("high", "High"), ("mid", "Mid"), ("low", "Low"), ("filter", "Filter")]);
        add("mixer", Knob, true, "", &[("fader", "Channel fader")]);
        add("mixer", Button, true, "", &[("channel.reset", "Channel reset")]);
        add("mixer", Knob, false, "m", &[("crossfader", "Crossfader")]);
        add("mixer", Knob, false, "m", &[("crossfader.curve", "Crossfader curve")]);
        add("mixer", Knob, false, "m", &[("filter.resonance", "Filter resonance")]);
        add("browser", Step, false, "", &[("browse", "Browse")]);
        add("browser", Button, false, "", &[("browse.up", "Track up"), ("browse.down", "Track down"), ("browse.open", "Load to active deck")]);
        add("browser", Step, false, "", &[("playlist", "Playlist")]);
        add("browser", Button, false, "", &[("playlist.previous", "Previous playlist"), ("playlist.next", "Next playlist")]);
        add("browser", Button, false, "l", &[("tag", "Tag")]);
        add("browser", Button, false, "", &[("active.next", "Next active deck")]);
        add("browser", Button, false, "", &[("taglist", "Tag List"), ("undo", "Undo")]);
        add("grid", Button, true, "", &[
            ("grid.set", "Set grid"), ("grid.back", "Grid back"), ("grid.forward", "Grid forward"),
            ("bpm.down", "BPM down"), ("bpm.up", "BPM up"),
        ]);
        add("grid", Button, true, "l", &[("grid.show", "BPM panel")]);
        add("view", Button, false, "l", &[("pads", "Pads"), ("decks", "Decks"), ("inspector", "Sidebar")]);
        add("view", Step, true, "", &[("zoom", "Zoom")]);
        add("view", Button, true, "", &[("zoom.in", "Zoom in"), ("zoom.out", "Zoom out")]);
        add("headphone", Button, true, "l", &[("headphone.toggle", "Headphone cue")]);
        add("headphone", Knob, false, "m", &[("headphone.mix", "Headphone mix")]);
        add("headphone", Knob, false, "", &[("headphone.level", "Headphone level")]);
        add("headphone", Button, false, "", &[("headphone.split", "Split cue")]);
        add("headphone", Button, false, "l", &[("preview", "Preview the track")]);
        add("headphone", Button, false, "", &[("preview.back", "Preview back 32 beats"), ("preview.forward", "Preview forward 32 beats")]);
        add("headphone", Knob, false, "", &[("preview.level", "Preview level")]);
        add("mic", Knob, false, "", &[("booth.level", "Booth level")]);
        add("mic", Button, false, "l", &[("mic.toggle", "Mic on / off")]);
        add("mic", Knob, false, "", &[("mic.level", "Mic level")]);
        add("mic", Button, false, "l", &[("mic.talkover", "Talkover")]);
        add("effect", Button, true, "l", &[("effect.toggle", "Effect on / off")]);
        add("effect", Step, true, "", &[("effect.kind", "Effect type")]);
        add("effect", Knob, true, "", &[("effect.amount", "Effect amount")]);
        add("effect", Step, true, "", &[("effect.beats", "Effect beats")]);
        add("record", Button, false, "l", &[("record.toggle", "Record")]);
        let parts = [("vocals", "Vocals"), ("melody", "Inst"), ("bass", "Bass"), ("drums", "Drums"), ("music", "Inst and bass")];
        for (name, label) in parts {
            add("stem", Button, true, "l", &[(&format!("stem.{name}"), &format!("{label} on / off"))]);
        }
        for (name, label) in parts {
            add("stem", Button, true, "l", &[(&format!("stem.solo.{name}"), &format!("{label} solo"))]);
        }
        for (name, label) in parts {
            add("stem", Button, true, "", &[
                (&format!("stem.mute.{name}"), &format!("{label} off while held")),
                (&format!("stem.only.{name}"), &format!("{label} solo while held")),
            ]);
        }
        for (name, label) in &parts[..4] {
            add("stem", Knob, true, "", &[(&format!("stem.level.{name}"), &format!("{label} volume"))]);
        }
        for (name, label) in parts {
            add("stem", Button, true, "l", &[(&format!("stem.fx.{name}"), &format!("Effect on {}", label.to_lowercase()))]);
        }
        for (name, label) in parts {
            add("stem", Button, true, "", &[(&format!("stem.double.{name}"), &format!("{label} to the other deck"))]);
        }
        add("stem", Button, true, "l", &[("stem.instrumental", "Instrumental"), ("stem.acapella", "Acapella")]);
        add("stem", Button, true, "", &[("stem.reset", "Stems reset")]);
        add("stem", Button, false, "l", &[("stem.knobs", "STEMS on the EQ knobs")]);
        add("stem", Knob, true, "m", &[("stem.knob.vocals", "Vocals on an EQ knob"), ("stem.knob.music", "Inst and bass on an EQ knob"), ("stem.knob.drums", "Drums on an EQ knob")]);
        list
    })
}

fn known() -> &'static HashMap<&'static str, u16> {
    static MAP: OnceLock<HashMap<&'static str, u16>> = OnceLock::new();
    MAP.get_or_init(|| commands().iter().enumerate().map(|(n, c)| (c.name.as_str(), n as u16)).collect())
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Goal {
    Do(u16, u8),
    Layer(String),
}

pub fn goal(text: &str) -> Option<Goal> {
    if let Some(layer) = text.strip_prefix("layer.") {
        return plain(layer).then(|| Goal::Layer(layer.into()));
    }
    if let Some(&n) = known().get(text) {
        return (!commands()[n as usize].deck).then_some(Goal::Do(n, ACTIVE));
    }
    let (name, deck) = text.rsplit_once('.')?;
    let n = *known().get(name)?;
    let deck = match deck {
        "active" => ACTIVE,
        _ => deck.parse().ok().filter(|deck| (1..=4).contains(deck))?,
    };
    commands()[n as usize].deck.then_some(Goal::Do(n, deck))
}

pub fn spell(goal: &Goal) -> String {
    match goal {
        Goal::Layer(name) => format!("layer.{name}"),
        Goal::Do(n, deck) => {
            let command = &commands()[*n as usize];
            match (command.deck, *deck) {
                (false, _) => command.name.clone(),
                (true, ACTIVE) => format!("{}.active", command.name),
                (true, deck) => format!("{}.{deck}", command.name),
            }
        }
    }
}

pub fn label(goal: &Goal) -> String {
    match goal {
        Goal::Layer(name) if name == "shift" => "Shift".into(),
        Goal::Layer(name) if name == "stems" => "Stem pads".into(),
        Goal::Layer(name) if name.starts_with("stems-") => format!("Stem pads, deck {}", &name[6..]),
        Goal::Layer(name) => format!("Layer {name}"),
        Goal::Do(n, deck) => {
            let command = &commands()[*n as usize];
            match (command.deck, *deck) {
                (false, _) => command.label.clone(),
                (true, ACTIVE) => format!("{}, active deck", command.label),
                (true, deck) => format!("{}, deck {deck}", command.label),
            }
        }
    }
}

fn plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 24 && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    Note(u8, u8),
    Cc(u8, u8),
    Fine(u8, u8, u8),
    Bend(u8),
    Nrpn(u8, u16),
}

impl Key {
    pub fn read(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        let (kind, channel) = (words.next()?, words.next()?.parse::<u8>().ok().filter(|c| (1..=16).contains(c))? - 1);
        let seven = |text: &str| text.parse::<u8>().ok().filter(|n| *n < 128);
        let key = match (kind, words.next()) {
            ("bend", None) => Self::Bend(channel),
            ("note", Some(n)) => Self::Note(channel, seven(n)?),
            ("nrpn", Some(n)) => Self::Nrpn(channel, n.parse().ok().filter(|n| *n < 1 << 14)?),
            ("cc", Some(n)) => match n.split_once('+') {
                None => Self::Cc(channel, seven(n)?),
                Some((high, low)) => {
                    let (high, low) = (seven(high)?, seven(low)?);
                    if high == low {
                        return None;
                    }
                    Self::Fine(channel, high, low)
                }
            },
            _ => return None,
        };
        words.next().is_none().then_some(key)
    }

    pub fn write(self) -> String {
        match self {
            Self::Note(c, n) => format!("note {} {n}", c + 1),
            Self::Cc(c, n) => format!("cc {} {n}", c + 1),
            Self::Fine(c, h, l) => format!("cc {} {h}+{l}", c + 1),
            Self::Bend(c) => format!("bend {}", c + 1),
            Self::Nrpn(c, n) => format!("nrpn {} {n}", c + 1),
        }
    }

    pub fn say(self) -> String {
        match self {
            Self::Note(c, n) => format!("Note {n}, channel {}", c + 1),
            Self::Cc(c, n) => format!("CC {n}, channel {}", c + 1),
            Self::Fine(c, h, l) => format!("CC {h} + {l}, channel {}", c + 1),
            Self::Bend(c) => format!("Pitch bend, channel {}", c + 1),
            Self::Nrpn(c, n) => format!("NRPN {n}, channel {}", c + 1),
        }
    }

    pub fn meets(self, other: Self) -> bool {
        let parts = |key| match key {
            Self::Cc(c, n) => Some((c, n, n)),
            Self::Fine(c, h, l) => Some((c, h, l)),
            _ => None,
        };
        match (parts(self), parts(other)) {
            (Some((a, h, l)), Some((b, i, m))) => a == b && (h == i || h == m || l == i || l == m),
            _ => self == other,
        }
    }

    pub fn smooth(self) -> bool {
        !matches!(self, Self::Note(..) | Self::Cc(..))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Button,
    Toggle,
    Hold,
    On,
    Off,
    Knob,
    Encoder,
    Jog,
}

const KINDS: [(&str, Kind); 8] = [
    ("button", Kind::Button), ("toggle", Kind::Toggle), ("hold", Kind::Hold), ("on", Kind::On), ("off", Kind::Off),
    ("knob", Kind::Knob), ("encoder", Kind::Encoder), ("jog", Kind::Jog),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steps {
    Twos,
    Sign,
    Offset,
    Position,
}

const STEPS: [(&str, Steps); 4] = [("twos", Steps::Twos), ("sign", Steps::Sign), ("offset", Steps::Offset), ("position", Steps::Position)];

fn word<T: Copy>(list: &[(&str, T)], name: &str) -> Option<T> {
    list.iter().find(|(word, _)| *word == name).map(|(_, value)| *value)
}

pub fn steps(name: &str) -> Option<Steps> {
    word(&STEPS, name)
}

fn name<T: Copy + PartialEq>(list: &[(&'static str, T)], value: T) -> &'static str {
    list.iter().find(|(_, other)| *other == value).map_or("", |(word, _)| word)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Light {
    pub to: Key,
    pub on: u8,
    pub off: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Control {
    pub on: Key,
    pub goal: Goal,
    pub kind: Kind,
    pub steps: Steps,
    pub invert: bool,
    pub takeover: bool,
    pub layer: Option<String>,
    pub speed: f64,
    pub turn: f64,
    pub range: u16,
    pub light: Option<Light>,
    pub dark: bool,
}

impl Control {
    pub fn shape(&self) -> Shape {
        match &self.goal {
            Goal::Layer(_) => Shape::Button,
            Goal::Do(n, _) => commands()[*n as usize].shape,
        }
    }

    pub fn usual(on: Key, goal: &Goal) -> Kind {
        let shape = match goal {
            Goal::Layer(_) => Shape::Button,
            Goal::Do(n, _) => commands()[*n as usize].shape,
        };
        match shape {
            Shape::Button => Kind::Button,
            Shape::Knob => Kind::Knob,
            Shape::Step if matches!(on, Key::Note(..)) => Kind::Button,
            Shape::Step => Kind::Encoder,
            Shape::Jog => Kind::Jog,
        }
    }

    pub fn new(on: Key, goal: Goal) -> Self {
        let kind = Self::usual(on, &goal);
        Self { on, goal, kind, steps: Steps::Twos, invert: false, takeover: true, layer: None, speed: 1.0, turn: UNSAID, range: WHOLE, light: None, dark: false }
    }

    pub fn fits(&self) -> bool {
        let press = !self.on.smooth();
        match (self.shape(), self.kind) {
            (Shape::Button, Kind::Button | Kind::Toggle | Kind::Hold | Kind::On | Kind::Off) | (Shape::Step, Kind::Button) => press,
            (Shape::Knob, Kind::Knob) => !matches!(self.on, Key::Note(..)),
            (Shape::Knob | Shape::Step, Kind::Encoder) | (Shape::Jog, Kind::Jog) => match self.on {
                Key::Cc(..) => true,
                Key::Note(..) => false,
                _ => self.steps != Steps::Sign,
            },
            _ => false,
        }
    }

    fn read(row: &V) -> Option<Self> {
        let text = |field: &str| row.get(field).and_then(V::as_str);
        let mut control = Self::new(Key::read(text("on")?)?, goal(text("do")?)?);
        for (field, value) in row.as_object()? {
            match field.as_str() {
                "on" | "do" => {}
                "as" => control.kind = word(&KINDS, value.as_str()?)?,
                "steps" => control.steps = word(&STEPS, value.as_str()?)?,
                "invert" => control.invert = value.as_bool()?,
                "takeover" => control.takeover = value.as_bool()?,
                "layer" => control.layer = Some(value.as_str().filter(|name| plain(name))?.into()),
                "speed" => control.speed = value.as_f64().filter(|n| *n > 0.0 && *n <= 100.0)?,
                "turn" => control.turn = value.as_f64().filter(|n| *n >= 1.0 && *n <= 1e6)?,
                "range" => control.range = value.as_u64().filter(|n| (128..=u64::from(WHOLE)).contains(n) && matches!(control.on, Key::Fine(..)))? as u16,
                "light" if value.is_boolean() => control.dark = !value.as_bool()?,
                "light" => {
                    let level = |field: &str, usual| value.get(field).map_or(Some(usual), |v| v.as_u64().filter(|n| *n < 128).map(|n| n as u8));
                    let to = value.get("to").map_or(Some(control.on), |to| Key::read(to.as_str()?))?;
                    control.light = Some(Light { to: Some(to).filter(|to| !to.smooth())?, on: level("on", 127)?, off: level("off", 0)? });
                }
                _ => return None,
            }
        }
        (control.fits() && !(matches!(control.goal, Goal::Layer(_)) && control.layer.is_some())).then_some(control)
    }

    fn write(&self) -> Map<String, V> {
        let mut row = Map::new();
        let mut put = |name: &str, value: V| drop(row.insert(name.into(), value));
        put("on", self.on.write().into());
        put("do", spell(&self.goal).into());
        if self.kind != Self::usual(self.on, &self.goal) {
            put("as", name(&KINDS, self.kind).into());
        }
        if matches!(self.kind, Kind::Encoder | Kind::Jog) {
            put("steps", name(&STEPS, self.steps).into());
        }
        if let Some(layer) = &self.layer {
            put("layer", layer.as_str().into());
        }
        if self.invert {
            put("invert", true.into());
        }
        if !self.takeover {
            put("takeover", false.into());
        }
        if self.speed != 1.0 {
            put("speed", self.speed.into());
        }
        if self.kind == Kind::Jog && self.turn != UNSAID {
            put("turn", self.turn.into());
        }
        if self.range != WHOLE {
            put("range", self.range.into());
        }
        if self.dark {
            put("light", false.into());
        } else if let Some(light) = &self.light {
            put("light", json!({"to": light.to.write(), "on": light.on, "off": light.off}));
        }
        row
    }

    pub fn show(&self) -> V {
        json!({
            "on": self.on.write(), "text": self.on.say(), "do": spell(&self.goal), "label": label(&self.goal),
            "as": name(&KINDS, self.kind), "steps": name(&STEPS, self.steps), "layer": self.layer,
            "invert": self.invert, "takeover": self.takeover, "speed": self.speed,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub name: String,
    pub about: String,
    pub matches: Vec<String>,
    pub lights: bool,
    pub kept: bool,
    pub controls: Vec<Control>,
    pub stray: Vec<V>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    Damaged,
    Newer,
}

impl Plan {
    pub fn read(bytes: &[u8]) -> Result<Self, Fault> {
        let file: V = serde_json::from_slice(bytes).map_err(|_| Fault::Damaged)?;
        match file.get("schema").and_then(V::as_u64) {
            Some(SCHEMA) => {}
            Some(n) if n > SCHEMA => return Err(Fault::Newer),
            _ => return Err(Fault::Damaged),
        }
        let text = |field: &str| file.get(field).and_then(V::as_str).unwrap_or_default().trim().to_string();
        let rows = file.get("controls").and_then(V::as_array).ok_or(Fault::Damaged)?;
        let mut plan = Self {
            name: text("name"),
            about: text("about"),
            matches: file.get("match").and_then(V::as_array).into_iter().flatten().filter_map(V::as_str)
                .map(|word| word.trim().to_string()).filter(|word| word.len() > 2).collect(),
            lights: file.get("lights").and_then(V::as_bool).unwrap_or(true),
            kept: file.get("kept").and_then(V::as_bool).unwrap_or(false),
            ..Self::default()
        };
        if plan.name.is_empty() {
            return Err(Fault::Damaged);
        }
        for row in rows {
            match Control::read(row) {
                Some(control) => plan.controls.push(control),
                None => plan.stray.push(row.clone()),
            }
        }
        Ok(plan)
    }

    pub fn write(&self) -> String {
        let quote = |text: &str| V::from(text).to_string();
        let words: Vec<String> = self.matches.iter().map(|word| quote(word)).collect();
        let mut out = format!(
            "{{\n  \"schema\": {SCHEMA},\n  \"name\": {},\n  \"about\": {},\n  \"match\": [{}],\n  \"lights\": {},\n{}  \"controls\": [",
            quote(&self.name), quote(&self.about), words.join(", "), self.lights, if self.kept { "  \"kept\": true,\n" } else { "" },
        );
        let line = |row: &Map<String, V>| {
            let order = ["on", "do", "as", "steps", "layer", "invert", "takeover", "speed", "turn", "range", "light"];
            let rank = |field: &str| order.iter().position(|name| *name == field).unwrap_or(order.len());
            let mut fields: Vec<_> = row.iter().collect();
            fields.sort_by_key(|(field, _)| rank(field));
            let fields: Vec<String> = fields.into_iter().map(|(field, value)| format!("{}: {value}", quote(field))).collect();
            format!("{{{}}}", fields.join(", "))
        };
        let rows: Vec<String> = self.controls.iter().map(|control| line(&control.write()))
            .chain(self.stray.iter().map(|row| row.as_object().map_or_else(|| row.to_string(), &line)))
            .collect();
        for (n, row) in rows.iter().enumerate() {
            out += if n == 0 { "\n    " } else { ",\n    " };
            out += row;
        }
        out += if rows.is_empty() { "]\n}\n" } else { "\n  ]\n}\n" };
        out
    }

    pub fn suits(&self, device: &str) -> Option<usize> {
        self.matches.iter().filter_map(|word| fits(word, device)).max()
    }

    pub fn clashes(&self, new: &Control) -> Vec<usize> {
        self.controls.iter().enumerate()
            .filter(|(_, old)| old.on.meets(new.on) && old.layer == new.layer && old.goal != new.goal)
            .map(|(n, _)| n)
            .collect()
    }

    pub fn bind(&mut self, mut new: Control) {
        let clash = self.clashes(&new);
        if let Some(old) = self.controls.iter().find(|old| old.on == new.on) {
            new.range = old.range;
            if old.turn != UNSAID && (old.kind, old.steps) == (new.kind, new.steps) {
                new.turn = old.turn;
            }
        }
        let mut at = 0;
        self.controls.retain(|old| {
            at += 1;
            !clash.contains(&(at - 1)) && (old.goal != new.goal || old.layer != new.layer)
        });
        self.controls.push(new);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub plan: Plan,
    pub builtin: Option<Plan>,
    pub own: bool,
    pub from: &'static str,
    pub unknown: usize,
    pub kept: bool,
}

#[derive(Default)]
pub struct Shelf {
    pub builtin: Option<PathBuf>,
    pub user: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub notes: Vec<String>,
    lent: Vec<Lent>,
    past: Vec<(String, Option<Vec<u8>>)>,
}

fn aside(path: &Path) -> io::Result<()> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let free = (0..1000)
        .map(|n| if n == 0 { format!("{stem}.damaged-{seconds}.json") } else { format!("{stem}.damaged-{seconds}-{n}.json") })
        .map(|name| path.with_file_name(name))
        .find(|kept| !kept.exists())
        .ok_or(ErrorKind::AlreadyExists)?;
    std::fs::rename(path, free)
}

pub fn store(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let draft = path.with_file_name(format!(".controller-{}", std::process::id()));
    let written = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            settled(&file, BARRIER)
        })
        .and_then(|()| std::fs::rename(&draft, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    written
}

fn files(folder: Option<&Path>) -> Vec<(String, PathBuf)> {
    let mut list: Vec<_> = folder.and_then(|folder| std::fs::read_dir(folder).ok()).into_iter().flatten().flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|end| end == "json"))
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_string(), path)))
        .filter(|(stem, _)| !stem.starts_with('.') && !stem.contains(".damaged-"))
        .collect();
    list.sort();
    list
}

pub fn stem(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        match c {
            'æ' => out += "ae",
            'ø' => out.push('o'),
            'å' => out.push('a'),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    out.truncate(48);
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "controller".into() } else { out }
}

impl Shelf {
    pub fn open(builtin: Option<PathBuf>, user: Option<PathBuf>) -> Self {
        let mut shelf = Self { builtin, user, ..Self::default() };
        shelf.load();
        shelf
    }

    pub fn load(&mut self) {
        let mut entries: Vec<Entry> = vec![];
        for (id, path) in files(self.builtin.as_deref()) {
            if let Some(plan) = std::fs::read(&path).ok().and_then(|bytes| Plan::read(&bytes).ok()) {
                entries.push(Entry { id, builtin: Some(plan.clone()), plan, own: false, from: "", unknown: 0, kept: false });
            } else {
                self.notes.push(format!("The built-in mapping {id} could not be read."));
            }
        }
        for Lent { from, id, made } in &self.lent {
            let mut plan = made.plan.clone();
            if let Some(ours) = entries.iter().find(|entry| entry.id == "ddj-rev7" && plan.matches.iter().any(|name| entry.plan.suits(name).is_some())) {
                mend(&mut plan, &ours.plan);
            }
            entries.push(Entry { id: id.clone(), builtin: Some(plan.clone()), plan, own: false, from, unknown: made.unknown, kept: false });
        }
        for entry in entries.iter_mut().filter(|entry| entry.from.is_empty()) {
            for lent in &self.lent {
                if lent.made.plan.matches.iter().any(|name| entry.plan.suits(name).is_some()) {
                    for control in entry.plan.controls.iter_mut().filter(|c| c.kind == Kind::Jog && c.turn == UNSAID) {
                        if let Some(wheel) = lent.made.plan.controls.iter().find(|c| c.kind == Kind::Jog && c.on == control.on && c.steps == control.steps) {
                            control.turn = wheel.turn;
                        }
                    }
                    widen(&mut entry.plan, &lent.made.plan);
                }
            }
        }
        for (id, path) in files(self.user.as_deref()) {
            let Ok(bytes) = std::fs::read(&path) else {
                self.notes.push(format!("The mapping {id} could not be read."));
                continue;
            };
            match Plan::read(&bytes) {
                Ok(plan) => match entries.iter_mut().find(|entry| entry.id == id) {
                    Some(_) if plan.kept => {}
                    Some(entry) => (entry.plan, entry.own) = (plan, true),
                    None => {
                        let from = [REKORDBOX, DJAY].into_iter().find(|from| id.strip_prefix(from).is_some_and(|rest| rest.starts_with('-'))).unwrap_or("");
                        let kept = plan.kept;
                        entries.push(Entry { id, plan, builtin: None, own: !kept, from, unknown: 0, kept });
                    }
                },
                Err(Fault::Newer) => self.notes.push(format!("The mapping {id} was made by a newer NU CRATE.")),
                Err(Fault::Damaged) => {
                    let kept = aside(&path).is_ok();
                    self.notes.push(format!("The mapping {id} was damaged{}.", if kept { " and set aside" } else { "" }));
                }
            }
        }
        entries.sort_by_key(|entry| (entry.id != "generic", entry.plan.name.to_lowercase()));
        self.entries = entries;
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn suggest(&self, device: &str, usb: u32) -> Option<&Entry> {
        let best = |rank: &dyn Fn(&Entry) -> bool| {
            self.entries.iter().filter(|entry| rank(entry)).filter_map(|entry| Some((entry.plan.suits(device)?, entry)))
                .reduce(|a, b| if b.0 > a.0 { b } else { a }).map(|(_, entry)| entry)
        };
        let ours = best(&|entry| entry.from.is_empty());
        let length = |entry: Option<&Entry>| entry.and_then(|entry| entry.plan.suits(device));
        best(&|entry| entry.own)
            .or_else(|| best(&|entry| !entry.kept && !entry.from.is_empty()).filter(|lent| ours.is_some() && length(Some(lent)) > length(ours))).or(ours)
            .or_else(|| stores(|stores| stores.meet(device, usb)).into_iter().find_map(|lent| self.find(&lent.id)))
            .or_else(|| best(&|entry| entry.kept))
    }

    pub fn keep(&mut self, id: &str, device: &str) -> io::Result<bool> {
        let Some(entry) = self.find(id).filter(|entry| !entry.own && !entry.kept && !entry.from.is_empty()) else { return Ok(false) };
        let mut plan = Plan { kept: true, ..entry.plan.clone() };
        if device.trim().len() > 2 && plan.suits(device).is_none() {
            plan.matches.push(device.trim().into());
        }
        let (path, text) = (self.path(id)?, plan.write());
        if std::fs::read(&path).is_ok_and(|old| old == text.as_bytes()) {
            return Ok(false);
        }
        store(&path, text.as_bytes()).map(|()| true)
    }

    pub fn lend(&mut self, device: &str, usb: u32) -> bool {
        let count = self.lent.len();
        for lent in stores(|stores| stores.meet(device, usb)) {
            if self.lent.iter().all(|other| other.id != lent.id) {
                self.lent.push(lent);
            }
        }
        if self.lent.len() > count {
            self.load();
        }
        self.lent.len() > count
    }

    fn path(&self, id: &str) -> io::Result<PathBuf> {
        let folder = self.user.as_ref().ok_or(ErrorKind::NotFound)?;
        if id.is_empty() || id.starts_with('.') || id.contains(['/', '\0']) {
            return Err(ErrorKind::InvalidInput.into());
        }
        Ok(folder.join(format!("{id}.json")))
    }

    fn remember(&mut self, id: &str, path: &Path) {
        if self.past.len() == 32 {
            self.past.remove(0);
        }
        self.past.push((id.into(), std::fs::read(path).ok()));
    }

    pub fn save(&mut self, id: &str, mut plan: Plan) -> io::Result<()> {
        plan.kept = false;
        let path = self.path(id)?;
        self.remember(id, &path);
        if let Err(error) = store(&path, plan.write().as_bytes()) {
            self.past.pop();
            return Err(error);
        }
        self.load();
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        let path = self.path(id)?;
        self.remember(id, &path);
        if let Err(error) = std::fs::remove_file(&path) {
            self.past.pop();
            return Err(error);
        }
        self.load();
        Ok(())
    }

    pub fn undo(&mut self) -> io::Result<bool> {
        let Some((id, bytes)) = self.past.last().cloned() else { return Ok(false) };
        let path = self.path(&id)?;
        match bytes {
            Some(bytes) => store(&path, &bytes)?,
            None => match std::fs::remove_file(&path) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            },
        }
        self.past.pop();
        self.load();
        Ok(true)
    }

    pub fn undoable(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn free(&self, name: &str) -> (String, String) {
        let taken = |id: &str| self.find(id).is_some() || self.path(id).is_ok_and(|path| path.exists());
        (1..).map(|n| if n == 1 { name.to_string() } else { format!("{name} {n}") })
            .map(|name| (stem(&name), name))
            .find(|(id, _)| !taken(id))
            .unwrap_or_default()
    }

    pub fn import(&mut self, path: &Path) -> io::Result<(String, usize)> {
        std::fs::metadata(path)?;
        let (mut plan, unknown) = if theirs(path) {
            let made = file(path).ok_or(ErrorKind::InvalidData)?;
            (made.plan, made.unknown)
        } else {
            let plan = Plan::read(&slurp(path).ok_or(ErrorKind::InvalidData)?).map_err(|fault| match fault {
                Fault::Newer => io::Error::from(ErrorKind::Unsupported),
                Fault::Damaged => ErrorKind::InvalidData.into(),
            })?;
            (plan, 0)
        };
        let (id, name) = self.free(&plan.name);
        plan.name = name;
        self.save(&id, plan)?;
        Ok((id, unknown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("nu-midi-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    const SMALL: &str = r#"{"schema":1,"name":"Test","match":["Thing"],"controls":[
        {"on":"note 1 11","do":"play.1"},{"on":"cc 1 0+32","do":"tempo.1","invert":true},
        {"on":"note 1 63","do":"layer.shift"},{"on":"cc 7 64","do":"browse","steps":"offset"},
        {"on":"note 1 11","do":"sing.1"},{"on":"note 1 11","do":"tempo.1"},{"on":"cc 1 5","do":"high.1","as":"encoder","speed":0.5}]}"#;

    #[test]
    fn names_are_unique_and_stable() {
        assert_eq!(known().len(), commands().len());
        for command in commands() {
            let text = if command.deck { format!("{}.3", command.name) } else { command.name.clone() };
            assert_eq!(spell(&goal(&text).unwrap()), text);
        }
        for name in ["play.1", "cue.2", "hotcue.a.1", "hotcue.set.h.2", "hotcue.clear.b.4", "headphone.toggle.1", "headphone.mix", "headphone.level",
            "effect.toggle.1", "effect.kind.2", "effect.amount.1", "effect.beats.1", "record.toggle", "crossfader", "browse", "tag", "tempo.reset.1", "preview", "preview.level", "booth.level", "mic.toggle", "mic.talkover",
            "active.2", "active.next", "loop.beats.1.1", "loop.beats.half.active", "layer.shift", "jump.back.1", "jump.back.beats.4.1", "jump.forward.beats.half.active", "loop.beats.eighth.2"] {
            assert!(goal(name).is_some(), "{name}");
        }
        for name in ["play", "play.5", "play.0", "crossfader.1", "", "layer.", "layer.A B", "loop.beats.3.1"] {
            assert!(goal(name).is_none(), "{name}");
        }
    }

    #[test]
    fn keys_read_and_write() {
        for text in ["note 1 11", "cc 16 127", "cc 1 0+32", "bend 3", "nrpn 2 16383"] {
            assert_eq!(Key::read(text).unwrap().write(), text);
        }
        for text in ["note 0 1", "note 17 1", "note 1 128", "cc 1 5+5", "bend 1 2", "nrpn 1 16384", "note 1", "", "note 1 2 3"] {
            assert!(Key::read(text).is_none(), "{text}");
        }
        let key = |text| Key::read(text).unwrap();
        assert!(key("cc 1 0+32").meets(key("cc 1 32")) && !key("cc 1 0+32").meets(key("cc 2 32")) && !key("note 1 1").meets(key("cc 1 1")));
    }

    #[test]
    fn what_is_not_understood_is_kept() {
        let plan = Plan::read(SMALL.as_bytes()).unwrap();
        assert_eq!((plan.controls.len(), plan.stray.len()), (5, 2));
        let text = plan.write();
        assert_eq!(Plan::read(text.as_bytes()).unwrap(), plan);
        assert!(text.contains("\n    {\"on\": \"cc 1 0+32\", \"do\": \"tempo.1\", \"invert\": true},\n"), "{text}");
        assert!(plan.suits("Some THING 2").is_some() && plan.suits("Other").is_none() && plan.suits("Things").is_none());
    }

    #[test]
    fn damaged_and_newer_files() {
        let user = folder("damaged");
        for (name, text) in [("half", &SMALL[..60]), ("empty", ""), ("list", "[]"), ("none", r#"{"name":"a","controls":[]}"#), ("newer", r#"{"schema":2,"name":"b"}"#), ("good", SMALL)] {
            std::fs::write(user.join(format!("{name}.json")), text).unwrap();
        }
        let shelf = Shelf::open(None, Some(user.clone()));
        assert_eq!(shelf.entries.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["good"]);
        assert_eq!(shelf.notes.len(), 5);
        assert!(user.join("newer.json").exists() && !user.join("half.json").exists());
        let kept = std::fs::read_dir(&user).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".damaged-")).count();
        assert_eq!(kept, 4);
        assert!(Shelf::open(None, Some(user.clone())).notes.len() == 1);
        std::fs::remove_dir_all(user).unwrap();
    }

    #[test]
    fn changes_go_beside_the_built_in_and_back() {
        let (builtin, user) = (folder("built"), folder("own"));
        std::fs::write(builtin.join("thing.json"), SMALL).unwrap();
        let mut shelf = Shelf::open(Some(builtin.clone()), Some(user.join("controllers")));
        let mut plan = shelf.find("thing").unwrap().plan.clone();
        let new = Control::new(Key::read("note 1 11").unwrap(), goal("cue.1").unwrap());
        assert_eq!(plan.clashes(&new), [0]);
        plan.bind(new);
        assert!(!plan.controls.iter().any(|c| spell(&c.goal) == "play.1"));
        shelf.save("thing", plan.clone()).unwrap();
        assert!(shelf.find("thing").unwrap().own && shelf.find("thing").unwrap().plan == plan);
        assert_eq!(std::fs::read_to_string(builtin.join("thing.json")).unwrap(), SMALL);
        shelf.remove("thing").unwrap();
        assert!(!shelf.find("thing").unwrap().own);
        assert!(shelf.undo().unwrap() && shelf.find("thing").unwrap().plan == plan);
        assert!(shelf.undo().unwrap() && !shelf.find("thing").unwrap().own && !shelf.undo().unwrap());
        let (id, _) = shelf.import(&builtin.join("thing.json")).unwrap();
        assert_eq!((id.as_str(), shelf.find("test").unwrap().plan.name.as_str()), ("test", "Test"));
        assert_eq!(shelf.import(&builtin.join("thing.json")).unwrap().0, "test-2");
        assert!(shelf.save("../x", plan).is_err());
        for path in [builtin, user] {
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn the_built_in_mappings_are_whole() {
        let shelf = Shelf::open(Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../Controllers")), None);
        assert!(shelf.notes.is_empty() && shelf.entries.len() == 30 && shelf.entries[0].id == "generic");
        for Entry { id, plan, .. } in &shelf.entries {
            assert!(plan.stray.is_empty() && plan.controls.len() > 40 && !plan.about.is_empty(), "{id} {:?}", plan.stray);
            for control in &plan.controls {
                assert!(plan.clashes(control).is_empty() || spell(&control.goal) == "layer.shift", "{id} {control:?}");
            }
        }
        assert_eq!(shelf.suggest("PRIME GO PLUS", 0).unwrap().id, "prime-go-plus");
        assert!(shelf.suggest("Launchpad Mini", 0).is_none());
    }

    #[test]
    fn rev7_translation_uses_the_listed_relative_wheel() {
        let bytes = b"@file,1,DDJ-REV7\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\n\
Sync,Sync,Button,9058,0,1,,,9058,0,1,,,Fast,Sync\n\
JogScratch,JogRotate,JogRotateAbsPos,B019,0,1,,,,,,,,,Position\n\
JogTime,JogTime,JogTimestamp,B01A,0,1,,,,,,,,,Time\n";
        let made = super::super::borrow::rekordbox(bytes, None).unwrap();
        let id = "rekordbox-ddj-rev7";
        let mut shelf = Shelf {
            builtin: Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../Controllers")),
            lent: vec![Lent { from: REKORDBOX, id: id.into(), made }],
            ..Shelf::default()
        };
        shelf.load();
        assert_eq!(shelf.suggest("DDJ-REV7", 0).unwrap().id, "ddj-rev7");
        for name in ["ddj-rev7", id] {
            let plan = &shelf.find(name).unwrap().plan;
            for (address, action) in [("note 1 11", "play.1"), ("cc 2 4+36", "trim.2"), ("cc 7 23+55", "filter.1"),
                ("cc 1 34", "jog.bend.1"), ("cc 2 41", "jog.search.2")] {
                assert!(plan.controls.iter().any(|c| c.on.write() == address && spell(&c.goal) == action), "{name} {action}");
            }
            assert!(!plan.controls.iter().any(|c| matches!(c.on, Key::Cc(_, 25 | 26))));
        }
    }

    #[test]
    fn a_borrowed_layout_is_kept_and_gives_way() {
        let (user, theirs) = (folder("kept"), folder("theirs"));
        let sheet = "@file,1,Kept Box\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\nPlayPause,PlayPause,Button,900B,0,1,,,900B,0,1,,,Fast,Play\n";
        std::fs::write(theirs.join("Kept Box.midi.csv"), sheet).unwrap();
        let lent = || super::super::borrow::Stores::new(Some(theirs.clone()), None).meet("Kept Box", 0);
        let mut shelf = Shelf { lent: lent(), user: Some(user.clone()), ..Shelf::default() };
        shelf.load();
        let id = "rekordbox-kept-box";
        assert!(shelf.keep(id, "Other name").unwrap() && !shelf.keep(id, "Other name").unwrap());
        shelf.load();
        assert!(!shelf.find(id).unwrap().own && shelf.find(id).unwrap().builtin.is_some());
        let mut alone = Shelf::open(None, Some(user.clone()));
        let entry = alone.find(id).unwrap();
        assert!(entry.kept && !entry.own && entry.from == REKORDBOX && entry.plan.controls.len() == 2);
        assert_eq!(alone.suggest("Other name", 0).unwrap().id, id);
        let plan = entry.plan.clone();
        alone.save(id, plan).unwrap();
        assert!(alone.find(id).unwrap().own && !alone.find(id).unwrap().kept);
        shelf.load();
        assert!(shelf.find(id).unwrap().own);
        for path in [user, theirs] {
            std::fs::remove_dir_all(path).unwrap();
        }
    }

    #[test]
    fn layers_do_not_clash() {
        let mut plan = Plan::read(SMALL.as_bytes()).unwrap();
        let mut new = Control::new(Key::read("note 1 11").unwrap(), goal("cue.1").unwrap());
        new.layer = Some("shift".into());
        assert!(plan.clashes(&new).is_empty());
        let count = plan.controls.len();
        plan.bind(new);
        assert_eq!(plan.controls.len(), count + 1);
    }
}
