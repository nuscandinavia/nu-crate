use super::plan::{commands, goal, stem, Control, Goal, Key, Kind, Light, Plan, Shape, Steps, ACTIVE, WHOLE};
use serde_json::{Map, Value as V};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const REKORDBOX: &str = "rekordbox";
pub const DJAY: &str = "djay";
const LARGEST: u64 = 8 << 20;
const TICKS: f64 = 720.0;
const TICKS_BY_SENSITIVITY: f64 = 14400.0;
const COARSE: f64 = 12000.0;
const LATE: [&str; 10] = [
    "LoopIn", "LoopOut", "loopIn", "loopInOrMoveInPoint", "loopOut", "loopOutOrMoveOutPoint", "loopOutOrDouble", "loopOutAndReloopOrUnloop", "loopInOut", "reloop",
];
const RESTING: [&str; 8] = ["JogScratch", "JogPitchBend", "JogSearch", "JogTouch", "WheelPitchBend", "WheelSearch", "CrossFader", "ChannelFader"];
const REKORDBOX_PLACES: [&str; 3] = [
    "/Applications/rekordbox 7/rekordbox.app/Contents/Resources/MidiMappings",
    "/Applications/rekordbox 6/rekordbox.app/Contents/Resources/MidiMappings",
    "/Applications/rekordbox.app/Contents/Resources/MidiMappings",
];
const DJAY_PLACES: [&str; 2] = [
    "/Applications/djay Pro.app/Contents/Resources/MIDI Mappings",
    "/Applications/djay.app/Contents/Resources/MIDI Mappings",
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Borrowed {
    pub plan: Plan,
    pub unknown: usize,
    pub elsewhere: usize,
}

#[derive(Clone, Copy)]
enum Form {
    Press(Kind),
    Fader,
    Turn(Steps),
}

#[derive(Default)]
struct Sheet {
    out: Borrowed,
    at: HashMap<(Key, Option<String>), usize>,
    late: Vec<Control>,
}

impl Sheet {
    fn put(&mut self, name: &str, control: Control, form: Form) {
        if matches!(form, Form::Press(_)) && LATE.contains(&name) { self.late.push(control) } else { self.set(control, form) }
    }

    fn set(&mut self, mut control: Control, form: Form) {
        let kind = match (form, control.shape()) {
            (Form::Press(kind), Shape::Button) => Some(kind),
            (Form::Press(Kind::Button), Shape::Step) => Some(Kind::Button),
            (Form::Fader, Shape::Knob) => Some(Kind::Knob),
            (Form::Turn(_), Shape::Knob | Shape::Step) => Some(Kind::Encoder),
            (Form::Turn(_), Shape::Jog) => Some(Kind::Jog),
            _ => None,
        };
        let Some(kind) = kind else { return self.out.unknown += 1 };
        control.kind = kind;
        if let Form::Turn(steps) = form {
            control.steps = steps;
        }
        if !control.fits() {
            return self.out.unknown += 1;
        }
        let place = (control.on, control.layer.clone());
        let Some(&n) = self.at.get(&place) else {
            self.at.insert(place, self.out.plan.controls.len());
            return self.out.plan.controls.push(control);
        };
        let old = &mut self.out.plan.controls[n];
        match (&mut old.goal, &control.goal) {
            (a, b) if a == b => {}
            (Goal::Do(a, deck), Goal::Do(b, _)) if a == b => *deck = ACTIVE,
            (a, b) if word(a) == "jog.bend" && word(b) == "jog" => *old = control,
            (a, b) if word(a) == "jog" && word(b) == "jog.bend" => {}
            _ => self.out.elsewhere += 1,
        }
    }

    fn keep(&mut self, control: Control) {
        self.at.insert((control.on, control.layer.clone()), self.out.plan.controls.len());
        self.out.plan.controls.push(control);
    }

    fn done(mut self, name: String, matches: Vec<String>) -> Option<Borrowed> {
        for control in std::mem::take(&mut self.late) {
            self.set(control, Form::Press(Kind::Button));
        }
        let mut out = self.out;
        let list = &mut out.plan.controls;
        let wide: HashSet<(u8, u8)> = list.iter().filter_map(|c| if let Key::Fine(channel, high, _) = c.on { Some((channel, high)) } else { None }).collect();
        list.retain(|c| c.shape() != Shape::Jog || !matches!(c.on, Key::Cc(channel, number) if wide.contains(&(channel, number))));
        let turns: Vec<(Steps, bool, f64)> = list.iter().filter(|c| word(&c.goal) == "jog").map(|c| (c.steps, c.on.smooth(), c.turn)).collect();
        for control in list.iter_mut().filter(|c| c.shape() == Shape::Jog && word(&c.goal) != "jog") {
            if let Some((.., turn)) = turns.iter().find(|(steps, smooth, _)| (*steps, *smooth) == (control.steps, control.on.smooth())) {
                control.turn = *turn;
            }
        }
        if name.is_empty() {
            return None;
        }
        out.plan = Plan { name, matches, lights: true, ..out.plan };
        Some(out)
    }
}

fn word(goal: &Goal) -> &'static str {
    match goal {
        Goal::Do(n, _) => commands()[*n as usize].name.as_str(),
        Goal::Layer(_) => "",
    }
}

fn message(status: u8, number: u8, form: Form, low: Option<u8>) -> Option<Key> {
    let channel = status & 15;
    match status >> 4 {
        9 => Some(Key::Note(channel, number)),
        11 => Some(low.map_or(Key::Cc(channel, number), |low| Key::Fine(channel, number, low))),
        14 if matches!(form, Form::Fader) => Some(Key::Bend(channel)),
        _ => None,
    }
}

fn beside(channel: u8, number: u8, taken: &HashSet<(u8, u8)>) -> Option<u8> {
    (number < 32 && !taken.contains(&(channel, number + 32))).then_some(number + 32)
}

struct Halves {
    offset: Option<u8>,
    listed: Option<Vec<Vec<u8>>>,
    most: Option<u16>,
    taken: HashSet<(u8, u8)>,
}

impl Halves {
    fn read(info: &V, taken: HashSet<(u8, u8)>) -> Self {
        let whole = |value: &V| value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())
            .filter(|n| n.fract() == 0.0 && (0.0..=f64::from(WHOLE)).contains(n)).map(|n| n as u16);
        let small = |value: &V| whole(value).filter(|n| (1..128).contains(n)).map(|n| n as u8);
        let listed = info["highResControls"].as_array().map(|list| list.iter().map(|row| row.as_array().into_iter().flatten().filter_map(small).collect()).collect());
        Self { offset: small(&info["highResDataOffset"]), listed, most: whole(&info["highResMax"]), taken }
    }

    fn low(&self, channel: u8, number: u8, form: Form, turn: f64) -> Option<u8> {
        let wheel = match form {
            Form::Press(_) | Form::Turn(Steps::Twos | Steps::Sign | Steps::Offset) => return None,
            Form::Turn(Steps::Position) => true,
            Form::Fader => false,
        };
        if self.most.is_some_and(|most| most < 128 || wheel) {
            return None;
        }
        let low = number.checked_add(self.offset.unwrap_or(32)).filter(|n| *n < 128)?;
        let free = !self.taken.contains(&(channel, low));
        if let Some(listed) = &self.listed {
            return (free && listed.get(usize::from(channel)).is_some_and(|row| row.contains(&low))).then_some(low);
        }
        match (self.offset, wheel) {
            (Some(_), _) => free.then_some(low),
            (None, true) => (free && turn > COARSE).then_some(low),
            (None, false) => beside(channel, number, &self.taken),
        }
    }
}

fn size(beats: f64) -> Option<&'static str> {
    [(0.125, "eighth"), (0.25, "quarter"), (0.5, "half"), (1.0, "1"), (2.0, "2"), (4.0, "4"), (8.0, "8"), (16.0, "16"), (32.0, "32"), (64.0, "64")]
        .iter().find(|(n, _)| *n == beats).map(|(_, word)| *word)
}

fn letter(n: &str) -> Option<char> {
    let n = n.parse::<u8>().ok().filter(|n| (1..=8).contains(n))?;
    Some((b'a' + n - 1) as char)
}

fn within<'a>(text: &'a str, before: &str, after: &str) -> Option<&'a str> {
    text.strip_prefix(before)?.strip_suffix(after)
}

fn ours(name: &str, deck: Option<u8>) -> Option<Goal> {
    let whole = match deck {
        Some(ACTIVE) => format!("{name}.active"),
        Some(deck) => format!("{name}.{deck}"),
        None => name.into(),
    };
    goal(&whole)
}

fn rekordbox_word(name: &str, note: &str) -> Option<(String, Option<u8>)> {
    let plain = |word: &str| Some((word.to_string(), None));
    if let Some((pad, bank)) = name.strip_prefix("PAD").and_then(|rest| rest.split_once('_')) {
        let n: u8 = pad.parse().ok()?;
        return match bank {
            "HotCue" => plain(&format!("hotcue.{}", letter(pad)?)),
            "HotCue+Shift" => plain(&format!("hotcue.clear.{}", letter(pad)?)),
            mode if mode.strip_prefix("PadMode").and_then(|suffix| suffix.trim_end_matches("+Shift").parse::<u8>().ok()).is_some_and(|n| n > 0) => {
                let label = note.to_ascii_lowercase();
                if mode.ends_with("+Shift") && label.starts_with("delete hot cue") {
                    plain(&format!("hotcue.clear.{}", letter(pad)?))
                } else if !mode.ends_with("+Shift") && label.starts_with("hot cue") {
                    plain(&format!("hotcue.{}", letter(pad)?))
                } else {
                    None
                }
            }
            "BeatLoop" if (5..=12).contains(&n) => plain(&format!("loop.beats.{}", size(f64::from(1u16 << (n - 5)) / 4.0)?)),
            "BeatJump" if (1..=8).contains(&n) => {
                plain(&format!("jump.{}.beats.{}", if n % 2 == 1 { "back" } else { "forward" }, 1 << ((n - 1) / 2)))
            }
            _ => None,
        };
    }
    if let Some(beats) = name.strip_prefix("BeatLoop").filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit())) {
        let beats = match beats.split_once('_') {
            Some((a, b)) => a.parse::<f64>().ok()? / b.parse::<f64>().ok()?,
            None => beats.parse().ok()?,
        };
        return plain(&format!("loop.beats.{}", size(beats)?));
    }
    if let Some(channel) = name.strip_prefix("CFXParameterCH") {
        return Some(("filter".into(), Some(channel.parse().ok()?)));
    }
    if let Some((unit, what)) = name.strip_prefix("FX").and_then(|rest| Some((rest.get(..1)?.parse().ok()?, rest.get(1..)?))) {
        let word = match what {
            "-1On" => "effect.toggle",
            "-1Select" => "effect.kind",
            "-1" => "effect.amount",
            "BeatUp" | "BeatDown" | "BeatUpDown" => "effect.beats",
            _ => return None,
        };
        return Some((word.into(), Some(unit)));
    }
    if name.starts_with("Parameter1") && name.ends_with("_HotCue") {
        let note = note.to_lowercase();
        let call = note.contains("memory cue") && note.contains("call");
        return call.then(|| if name.contains("Left") { "memory.previous" } else { "memory.next" }).and_then(plain);
    }
    if let Some(word) = rekordbox_part(name) {
        return plain(&word);
    }
    plain(match name {
        "PlayPause" => "play",
        "Cue" => "cue",
        "JumpToTrackStart" => "start",
        "Sync" => "sync",
        "Master" => "master",
        "MasterTempo" => "keylock",
        "Quantize" | "Quantize4" => "quantize",
        "Slip" => "slip",
        "Reverse" | "DirectionFwdRev" => "reverse",
        "SlipReverse" | "DirectionSlipRev" => "slip.reverse",
        "KeySync" => "key.sync",
        "Load" | "ForwardAndLoad" => "load",
        "InstDoubles" => "double",
        "TrackNext" => "load.next",
        "TrackPrev" => "load.previous",
        "SearchFwd" => "seek.forward",
        "SearchRev" => "seek.back",
        "Deck" => "active",
        "TempoSlider" => "tempo",
        "TempoReset" => "tempo.reset",
        "PitchBendDown" => "bend.slower",
        "PitchBendUp" => "bend.faster",
        "SemitoneDown" => "key.down",
        "SemitoneUp" => "key.up",
        "KeyReset" => "key.reset",
        "JogScratch" => "jog",
        "JogPitchBend" | "WheelPitchBend" => "jog.bend",
        "JogSearch" | "WheelSearch" => "jog.search",
        "JogTouch" => "jog.touch",
        "CallPrev" => "memory.previous",
        "CallNext" => "memory.next",
        "Memory" => "memory.set",
        "Delete" => "memory.clear",
        "AutoLoop" | "ActiveLoop" => "loop",
        "ReloopExit" => "reloop",
        "LoopIn" => "loop.in",
        "LoopOut" => "loop.out",
        "4BeatLoop" | "4BeatLoopLongPress" => "loop.beats.4",
        "LoopHalf" => "loop.half",
        "LoopDouble" => "loop.double",
        "LoopHalfDouble" => "loop.size",
        "Gain" => "trim",
        "EQHigh" => "high",
        "EQMid" => "mid",
        "EQLow" => "low",
        "ChannelFader" => "fader",
        "CrossFader" => "crossfader",
        "HeadphoneCue" => "headphone.toggle",
        "HeadphonesMix" => "headphone.mix",
        "HeadphonesVolume" => "headphone.level",
        "Browse" => "browse",
        "BrowseUp" => "browse.up",
        "BrowseDown" => "browse.down",
        "AddToTagList" => "tag",
        "Zoom" => "zoom",
        "Shift" => "layer.shift",
        _ => return None,
    })
}

fn rekordbox_part(name: &str) -> Option<String> {
    let part = |rest: &str| Some(match rest {
        "Vocal" => "vocals",
        "Inst" => "melody",
        "Bass" => "bass",
        "Drums" => "drums",
        _ => return None,
    });
    if name == "PartIsolator" {
        return Some("stem.knobs".into());
    }
    if let Some(rest) = name.strip_prefix("PartIsolator") {
        return Some(format!("stem.knob.{}", part(rest).map(|word| if word == "melody" { "music" } else { word })?));
    }
    if let Some(rest) = name.strip_suffix("PartInstDoubles") {
        return Some(format!("stem.double.{}", part(rest)?));
    }
    if let Some(rest) = name.strip_prefix("FXPartSelect") {
        return Some(format!("stem.fx.{}", part(rest.strip_suffix("On").unwrap_or(rest))?));
    }
    let rest = name.strip_prefix("ActivePart")?;
    Some(format!("stem.{}", part(rest.strip_prefix("Button").unwrap_or(rest))?))
}

type Places = Vec<(Option<u8>, (u8, u8))>;

pub fn rekordbox(bytes: &[u8], turn: Option<f64>) -> Option<Borrowed> {
    let text = String::from_utf8_lossy(bytes);
    let rows: Vec<Vec<&str>> = text.trim_start_matches('\u{feff}').lines().map(|line| line.split(',').map(str::trim).collect()).collect();
    let hex = |cell: &str| {
        let whole = u16::from_str_radix(cell, 16).ok().filter(|n| cell.len() == 4 && n & 0x80 == 0 && n >> 12 >= 8)?;
        Some(((whole >> 8) as u8, whole as u8))
    };
    let mut names: Vec<String> = vec![];
    let mut headed = false;
    let mut taken = HashSet::new();
    let mut found = vec![];
    let mut lamps = vec![];
    let mut rested = vec![];
    for cells in rows {
        if cells[0] == "@file" {
            names.extend(cells.get(2).filter(|name| !name.is_empty()).map(|name| (*name).to_string()));
        }
        headed |= cells[0] == "#name" && cells.get(1) == Some(&"function");
        let name = cells[0].strip_prefix('#').filter(|name| RESTING.contains(name));
        if cells[0].is_empty() || cells[0].starts_with(['@', '#']) && name.is_none() || cells.len() < 8 {
            continue;
        }
        let places = |from: usize| -> Places {
            let base = cells.get(from).copied().and_then(hex);
            let decks: Vec<_> = (0..4).filter_map(|n| {
                let cell = cells.get(from + 1 + n).copied().filter(|cell| !cell.is_empty())?;
                let place = hex(cell).or_else(|| {
                    let (status, number) = base?;
                    let channel = cell.parse::<u8>().ok()?.checked_add(status & 15).filter(|c| *c < 16)?;
                    Some((status & 0xf0 | channel, number))
                })?;
                Some((Some(n as u8 + 1), place))
            }).collect();
            if decks.is_empty() { base.map(|place| (None, place)).into_iter().collect() } else { decks }
        };
        let (input, output) = (places(3), places(8));
        if let Some(name) = name {
            rested.push(([&[name], &cells[1..]].concat(), input, output));
            continue;
        }
        taken.extend(input.iter().filter(|(_, (status, _))| status >> 4 == 11).map(|(_, (status, number))| (status & 15, *number)));
        if !input.is_empty() {
            found.push((cells, input, output));
        } else if cells[0] == "ReverseIndicator" {
            lamps = output;
        }
    }
    if names.is_empty() || !headed {
        return None;
    }
    let mut used = HashSet::new();
    let mut live = HashSet::new();
    for (cells, input, _) in &found {
        for &(deck, (status, number)) in input {
            live.insert((cells[0], deck));
            used.insert((status, number));
            if status >> 4 == 11 && cells[2] == "KnobSliderHiRes" {
                if let Some(low) = beside(status & 15, number, &taken) {
                    used.insert((status, low));
                }
            }
        }
    }
    for (cells, mut input, output) in rested {
        input.retain(|(deck, place)| !live.contains(&(cells[0], *deck)) && !used.contains(place));
        taken.extend(input.iter().filter(|(_, (status, _))| status >> 4 == 11).map(|(_, (status, number))| (status & 15, *number)));
        found.push((cells, input, output));
    }
    let mut sheet = Sheet::default();
    let four = found.iter().any(|(cells, ..)| cells[0] == "ActivePartBass");
    for (cells, input, output) in found {
        let form = match cells[2] {
            "Button" if cells[0] == "DirectionFwdRev" => Some(Form::Press(Kind::Hold)),
            "Button" | "Pad" | "JogTouch" => Some(Form::Press(Kind::Button)),
            "KnobSliderHiRes" | "KnobSlider" | "Slider" => Some(Form::Fader),
            "Rotary" | "RotaryAsKnob" => Some(Form::Turn(Steps::Twos)),
            "JogRotate" | "Difference" => Some(Form::Turn(Steps::Offset)),
            _ => None,
        };
        let word = rekordbox_word(cells[0], cells.get(14).copied().unwrap_or_default())
            .map(|(word, deck)| (if four || !word.starts_with("stem.") { word } else { word.replace("melody", "music") }, deck));
        let output = if cells[0] == "DirectionFwdRev" && output.is_empty() { lamps.clone() } else { output };
        for (deck, (status, number)) in input {
            let made = form.zip(word.as_ref()).and_then(|(form, (name, fixed))| {
                let whole = goal(name).is_some();
                let deck = fixed.or(deck).or((name == "zoom").then_some(ACTIVE));
                let goal = if whole { ours(name, None) } else { ours(name, Some(deck?)) }?;
                let on = message(status, number, form, (cells[2] == "KnobSliderHiRes").then(|| beside(status & 15, number, &taken)).flatten())?;
                Some((Control::new(on, goal), form))
            });
            let Some((mut control, form)) = made else {
                sheet.out.unknown += 1;
                continue;
            };
            control.invert = cells[0].ends_with("BeatDown");
            if control.shape() == Shape::Jog {
                control.turn = turn.unwrap_or(TICKS);
            }
            if lit(&control) {
                let to = output.iter().find(|(other, _)| *other == deck).or(output.first().filter(|(other, _)| other.is_none()))
                    .and_then(|(_, (status, number))| message(*status, *number, form, None));
                shine(&mut control, to.map(|to| (to, 127, 0)));
            }
            sheet.put(cells[0], control, form);
        }
    }
    let name = names[0].clone();
    sheet.done(name, names)
}

fn core(goal: &Goal) -> bool {
    if let Goal::Layer(name) = goal {
        return name == "shift";
    }
    let name = word(goal);
    matches!(name, "play" | "cue" | "sync" | "tempo" | "jog" | "jog.bend" | "jog.search" | "jog.touch" | "fader" | "crossfader" |
        "trim" | "high" | "mid" | "low" | "filter" | "loop" | "reloop" | "load" | "browse" | "browse.up" | "browse.down" |
        "headphone.toggle" | "headphone.mix" | "headphone.level") || name.starts_with("hotcue.") || name.starts_with("loop.")
}

fn merge(plan: &mut Plan, other: &Plan, extras: bool) {
    let had: HashSet<Goal> = plan.controls.iter().map(|c| c.goal.clone()).collect();
    let mut rows: Vec<_> = other.controls.iter().filter(|c| {
        (extras || core(&c.goal)) && !had.contains(&c.goal)
            && !matches!(c.goal, Goal::Do(n, _) if had.contains(&Goal::Do(n, ACTIVE)))
    }).collect();
    rows.sort_by_key(|c| (!matches!(c.goal, Goal::Layer(_)), c.layer.is_some()));
    for control in rows {
        if control.layer.as_ref().is_some_and(|name| !plan.controls.iter().any(|c| matches!(&c.goal, Goal::Layer(layer) if layer == name))) {
            continue;
        }
        let overlaps = |old: &Control| old.on.meets(control.on) && (old.layer == control.layer || old.on != control.on);
        if plan.controls.iter().any(|old| overlaps(old) && (extras || core(&old.goal))) {
            continue;
        }
        if !extras {
            plan.controls.retain(|old| !overlaps(old));
        }
        plan.controls.push(control.clone());
    }
}

pub fn mend(plan: &mut Plan, other: &Plan) {
    merge(plan, other, false);
}

pub fn widen(plan: &mut Plan, other: &Plan) {
    merge(plan, other, true);
}

fn part(control: &Control) -> bool {
    matches!(control.goal, Goal::Do(n, _) if commands()[n as usize].group == "stem")
}

fn lit(control: &Control) -> bool {
    matches!(control.goal, Goal::Do(n, _) if commands()[n as usize].lit)
}

fn shine(control: &mut Control, light: Option<(Key, u8, u8)>) {
    match light {
        None => control.dark = true,
        Some((to, 127, 0)) if to == control.on => {}
        Some((to, on, off)) => control.light = Some(Light { to, on, off }),
    }
}

fn djay_word(path: &str) -> Option<(String, Option<u8>, bool)> {
    let (place, what) = path.split_once('.')?;
    let some = |name: &str, deck| Some((name.to_string(), deck, false));
    let last = |head: &str| what.strip_prefix(head).and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=4).contains(n));
    match place {
        "application" => return match what {
            "modifier" => some("layer.shift", None),
            "recording" => some("record.toggle", None),
            _ => None,
        },
        "mixer" => {
            for (head, name) in [("lineVolume", "fader"), ("monitorActive", "headphone.toggle")] {
                if let Some(deck) = last(head) {
                    return some(name, Some(deck));
                }
            }
            return match what {
                "crossfade" => some("crossfader", None),
                "monitorMix" => some("headphone.mix", None),
                "monitorLevel" => some("headphone.level", None),
                _ => None,
            };
        }
        "musicLibrary" => {
            if let Some(deck) = last("load").or_else(|| within(what, "load", "NoInstantDouble").and_then(|n| n.parse().ok()).filter(|n| (1..=4).contains(n))) {
                return some("load", Some(deck));
            }
            return match what {
                "libraryRotary" => Some(("browse".into(), None, true)),
                "sectionRotary" => Some(("playlist".into(), None, true)),
                "libraryUp" => some("browse.up", None),
                "libraryDown" => some("browse.down", None),
                "markUnmarkSelectedSongs" => some("tag", None),
                _ => None,
            };
        }
        _ => {}
    }
    let deck = match place.strip_prefix("turntable")? {
        "Selected" => ACTIVE,
        n => n.parse().ok().filter(|n| (1..=4).contains(n))?,
    };
    if what == "toggleUnmixerEQMode" {
        return some("stem.knobs", None);
    }
    if let Some(word) = djay_part(what) {
        return some(&word, Some(deck));
    }
    let numbered = |head: &str| what.strip_prefix(head).map(|rest| rest.strip_prefix("CuePoint").unwrap_or(rest)).and_then(letter);
    let beats = |text: &str| {
        let n: f64 = if text.len() > 1 && text.starts_with('0') { format!("0.{}", &text[1..]).parse().ok()? } else { text.parse().ok()? };
        size(n)
    };
    if let Some(letter) = numbered("cueOrJumpIfAlreadySet") {
        return some(&format!("hotcue.{letter}"), Some(deck));
    }
    if let Some(letter) = numbered("clearCuePoint") {
        return some(&format!("hotcue.clear.{letter}"), Some(deck));
    }
    if let Some(size) = within(what, "autoLoop", "BeatInterval").and_then(beats) {
        return some(&format!("loop.beats.{size}"), Some(deck));
    }
    for (head, way) in [("skipBackward", "back"), ("skipForward", "forward")] {
        if let Some(size) = within(what, head, "Beats").or_else(|| within(what, head, "Beat")).and_then(beats) {
            return some(&format!("jump.{way}.beats.{size}"), Some(deck));
        }
    }
    let name = match what {
        "libraryRotary" => return Some(("browse".into(), None, true)),
        "sectionRotary" => return Some(("playlist".into(), None, true)),
        "speed" => "tempo",
        "playPause" => "play",
        "cuePositionOrJumpConsideringPlayState1" => "cue",
        "gotoZero" | "gotoBeginning" => "start",
        "bpmSync" => "sync",
        "turntableIsSyncMaster" => "master",
        "key" => "keylock",
        "toggleQuantize" => "quantize",
        "deckSlipToggle" => "slip",
        "reverse" => "reverse",
        "censor" => "slip.reverse",
        "matchKey" => "key.sync",
        "loadTrack" => "load",
        "loadDouble" => "double",
        "loadNextTrack" => "load.next",
        "loadPreviousTrack" => "load.previous",
        "resetSpeed" => "tempo.reset",
        "speedPlus" => "tempo.up",
        "speedMinus" => "tempo.down",
        "pitchBendMinus" => "bend.slower",
        "pitchBendPlus" => "bend.faster",
        "pitchMinus" => "key.down",
        "pitchPlus" => "key.up",
        "resetPitch" => "key.reset",
        "scratchingMove" => "jog",
        "pitchBendMove" | "scratchingNoTouchMove" => "jog.bend",
        "jogSeekMove" => "jog.search",
        "scratchingMode" => "jog.touch",
        "autoLoopOnOff" | "loopingActive" => "loop",
        "loopingActiveAndReloopWhenOff" | "reloop" => "reloop",
        "loopIn" | "loopInOrMoveInPoint" => "loop.in",
        "loopOut" | "loopOutOrMoveOutPoint" | "loopOutOrDouble" => "loop.out",
        "loopOutAndReloopOrUnloop" => "loop.out.exit",
        "loopInOut" => "loop.in.out",
        "autoLoopDurationHalf" => "loop.half",
        "autoLoopDurationDouble" => "loop.double",
        "autoLoopDurationRotary" => "loop.size",
        "skipBackward" => "jump.small.back",
        "skipForward" => "jump.small.forward",
        "skipRotary" => "jump",
        "gain" => "trim",
        "highEQ" => "high",
        "midEQ" => "mid",
        "lowEQ" => "low",
        "filter" => "filter",
        "downBeat" => "grid.set",
        "fx1Enabled" => "effect.toggle",
        "fx1WetDryValue" => "effect.amount",
        "fx1SelectNext" | "fx1SelectPrev" | "fx1SelectRotary" => "effect.kind",
        _ => return None,
    };
    some(name, Some(deck))
}

fn djay_part(what: &str) -> Option<String> {
    let one = |word: &str| Some(word.to_string());
    match what {
        "unmixerCrossfadeSwitchLeftInstrumental" => return one("stem.instrumental"),
        "unmixerCrossfadeSwitchRightAcapella" => return one("stem.acapella"),
        "unmixerEQAcapella" => return one("stem.knob.vocals"),
        "unmixerEQHarmonic" => return one("stem.knob.music"),
        "unmixerEQDrums" => return one("stem.knob.drums"),
        "resetUnmixer" => return one("stem.reset"),
        _ => {}
    }
    let rest = what.strip_prefix("unmixer")?;
    let (channel, kind) = rest.split_once("Channel")?;
    let n = kind.get(..1)?.parse::<usize>().ok()?.checked_sub(1)?;
    let part = match channel {
        "Generic" => ["vocals", "melody", "bass", "drums"].get(n),
        "FourTrack" => ["drums", "bass", "melody", "vocals"].get(n),
        "ThreeTrack" => ["drums", "music", "vocals"].get(n),
        _ => None,
    }?;
    Some(match &kind[1..] {
        "Active" | "Muted" => format!("stem.{part}"),
        "Solo" | "SoloExclusive" => format!("stem.solo.{part}"),
        "VolumeEQ" => format!("stem.knob.{}", if *part == "melody" { "music" } else { part }),
        "Volume" if *part != "music" => format!("stem.level.{part}"),
        _ => return None,
    })
}

const REPLACED: &str = "GlobalPadModeToReplaceWithNeuralMix";

fn values(condition: &str, wanted: impl Fn(&str) -> bool) -> Vec<(String, i64)> {
    condition.split(['&', '|', '(', ')'])
        .filter_map(|part| part.split_once("=="))
        .filter_map(|(name, value)| Some((name.trim().to_string(), value.trim().parse().ok()?)))
        .filter(|(name, _)| wanted(name))
        .collect()
}

struct Part {
    control: Control,
    form: Form,
    condition: String,
}

impl Part {
    fn stands(&self, page: i64, open: bool) -> bool {
        let own = if open { values(&self.condition, |name| name != REPLACED && name != "shiftHeld" && !name.starts_with("NeuralMixPadModeStemCount")) } else { vec![] };
        let held = |name: &str| match name {
            REPLACED => page,
            _ if name.starts_with("NeuralMixPadModeStemCount") => 4,
            "leftDeck1" | "rightDeck2" | "deck1Active" | "deck2Active" => 1,
            _ => own.iter().find(|(other, _)| other == name).map_or(0, |(_, value)| *value),
        };
        self.condition.is_empty() || holds(&self.condition, &held) == Some(true)
    }

    fn deck(&self) -> u8 {
        if let Goal::Do(_, deck) = self.control.goal { deck } else { ACTIVE }
    }
}

fn stem_pads(sheet: &mut Sheet, parts: Vec<Part>, keys: Vec<Part>) {
    let mut pages: Vec<i64> = vec![];
    for (_, page) in parts.iter().flat_map(|part| values(&part.condition, |name| name == REPLACED)) {
        if !pages.contains(&page) {
            pages.push(page);
        }
    }
    if pages.is_empty() {
        pages.push(0);
    }
    let free = |sheet: &Sheet, control: &Control| !sheet.at.contains_key(&(control.on, control.layer.clone()));
    let direct = |sheet: &Sheet, page: i64| parts.iter().filter(|part| part.stands(page, false) && free(sheet, &part.control)).count();
    let best = pages.iter().copied().rev().max_by_key(|page| direct(sheet, *page)).unwrap_or(0);
    if direct(sheet, best) > 0 {
        for part in &parts {
            if part.stands(best, false) && free(sheet, &part.control) {
                sheet.set(part.control.clone(), part.form);
            } else {
                sheet.out.elsewhere += 1;
            }
        }
        return;
    }
    for page in pages {
        let mut found = false;
        for deck in 0..=4 {
            let name = if deck == ACTIVE { "stems".to_string() } else { format!("stems-{deck}") };
            let Some(key) = keys.iter().find(|key| key.deck() == deck && key.stands(page, true) && free(sheet, &key.control)) else { continue };
            let pads: Vec<&Part> = parts.iter().filter(|part| part.deck() == deck && part.control.layer.is_none() && part.stands(page, true)).collect();
            if pads.is_empty() {
                continue;
            }
            let mut control = Control::new(key.control.on, Goal::Layer(name.clone()));
            control.kind = Kind::Toggle;
            control.light = key.control.light.clone();
            control.dark = key.control.dark;
            sheet.keep(control);
            for pad in pads {
                let mut control = pad.control.clone();
                control.layer = Some(name.clone());
                sheet.set(control, pad.form);
            }
            found = true;
        }
        if found {
            return;
        }
    }
    sheet.out.elsewhere += parts.len();
}

struct Words<'a> {
    left: &'a str,
    held: &'a dyn Fn(&str) -> i64,
}

impl Words<'_> {
    fn take(&mut self, word: &str) -> bool {
        self.left = self.left.trim_start();
        let rest = self.left.strip_prefix(word);
        self.left = rest.unwrap_or(self.left);
        rest.is_some()
    }

    fn either(&mut self, depth: u8) -> Option<bool> {
        let mut out = self.both(depth)?;
        while self.take("||") {
            out |= self.both(depth)?;
        }
        Some(out)
    }

    fn both(&mut self, depth: u8) -> Option<bool> {
        let mut out = self.one(depth)?;
        while self.take("&&") {
            out &= self.one(depth)?;
        }
        Some(out)
    }

    fn value(&mut self) -> Option<&str> {
        self.left = self.left.trim_start();
        let end = self.left.find(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-').unwrap_or(self.left.len());
        let (word, rest) = self.left.split_at(end);
        self.left = rest;
        (!word.is_empty()).then_some(word)
    }

    fn one(&mut self, depth: u8) -> Option<bool> {
        if depth > 32 {
            return None;
        }
        if self.take("(") {
            let out = self.either(depth + 1)?;
            return self.take(")").then_some(out);
        }
        let name = self.value()?.to_string();
        let now = (self.held)(&name);
        let sign = ["==", "!=", "<=", ">=", "<", ">"].into_iter().find(|sign| self.take(sign))?;
        let to: i64 = self.value()?.parse().ok()?;
        Some(match sign {
            "==" => now == to,
            "!=" => now != to,
            "<=" => now <= to,
            ">=" => now >= to,
            "<" => now < to,
            _ => now > to,
        })
    }
}

fn tidy(text: &str) -> String {
    text.replace("==", " == ").split_whitespace().map(|word| match word.to_ascii_lowercase().as_str() {
        "and" => "&&".into(),
        "or" => "||".into(),
        "true" => "1".into(),
        "false" => "0".into(),
        _ => word.to_string(),
    }).collect::<Vec<_>>().join(" ")
}

fn holds(text: &str, held: &dyn Fn(&str) -> i64) -> Option<bool> {
    let mut words = Words { left: text, held };
    let out = words.either(0)?;
    words.left.trim().is_empty().then_some(out)
}

fn page_name(name: &str) -> bool {
    let word = name.trim_end_matches(|c: char| c.is_ascii_digit());
    word.len() < name.len() && word.to_lowercase().ends_with("padmode")
}

fn cue_pages(rows: &[V]) -> HashMap<String, i64> {
    let mut seen: HashMap<(String, i64), usize> = HashMap::new();
    for row in rows {
        let text = |field: &str| row[field].as_str().unwrap_or_default();
        if !text("keyPath").contains("cueOrJumpIfAlreadySet") || !djay_word(text("keyPath")).is_some_and(|(name, ..)| name.starts_with("hotcue.")) {
            continue;
        }
        for part in tidy(text("condition")).split(['&', '|', '(', ')']) {
            if let Some((name, value)) = part.split_once("==").and_then(|(name, value)| Some((name.trim(), value.trim().parse().ok()?))) {
                if page_name(name) {
                    *seen.entry((name.into(), value)).or_default() += 1;
                }
            }
        }
    }
    let mut list: Vec<_> = seen.into_iter().collect();
    list.sort_by(|((a, x), n), ((b, y), m)| (a, n, y).cmp(&(b, m, x)));
    list.into_iter().map(|(place, _)| place).collect()
}

fn texts(value: &V) -> Vec<String> {
    match value {
        V::String(text) => vec![text.trim().to_string()],
        V::Array(list) => list.iter().filter_map(V::as_str).map(|text| text.trim().to_string()).collect(),
        _ => vec![],
    }.into_iter().filter(|text| !text.is_empty()).collect()
}

fn numbers(value: &V) -> Vec<u32> {
    match value {
        V::Array(list) => list.iter().flat_map(numbers).collect(),
        V::Number(n) => n.as_f64().filter(|n| *n >= 1.0 && *n <= f64::from(u32::MAX)).map(|n| n as u32).into_iter().collect(),
        _ => vec![],
    }
}

pub fn djay(bytes: &[u8], name: &str) -> Option<Borrowed> {
    let file = plist(bytes)?;
    let rows = file["controls"].as_array()?;
    let small = |row: &V, field: &str, most: u64| row[field].as_u64().filter(|n| *n <= most).map(|n| n as u8);
    let place = |row: &V| Some((small(row, "midiMessageType", 6)?, small(row, "midiChannel", 15)?, small(row, "midiData", 127)?));
    let taken: HashSet<(u8, u8)> = rows.iter().filter_map(place).filter(|(kind, ..)| *kind == 3).map(|(_, channel, number)| (channel, number)).collect();
    let halves = Halves::read(&file["userInfo"], taken);
    let layered = |row: &V| match row["keyPath"].as_str() {
        Some("application.modifier") => true,
        Some("application.modifierValueToggle") => row["actionParameter"] == "shiftHeld",
        _ => false,
    };
    let shifted = rows.iter().any(|row| layered(row) && place(row).is_some());
    let pages = cue_pages(rows);
    let held = |shift: i64| {
        let pages = &pages;
        move |name: &str| match name {
            "shiftHeld" => shift,
            "leftDeck1" | "rightDeck2" | "deck1Active" | "deck2Active" => 1,
            _ => pages.get(name).copied().unwrap_or(0),
        }
    };
    let mut sheet = Sheet::default();
    let mut live: HashSet<(u8, u8, u8)> = HashSet::new();
    let mut spare: Vec<((u8, u8, u8), Option<(&str, Control, Form)>)> = vec![];
    let (mut parts, mut keys) = (vec![], vec![]);
    for row in rows {
        let (Some(path), Some((kind, channel, number))) = (row["keyPath"].as_str().filter(|path| path.contains('.')), place(row)) else { continue };
        let what = path.split_once('.').map_or("", |(_, what)| what);
        let form = match (row["controlType"].as_str(), row["buttonMode"].as_str(), kind) {
            (Some("rotary"), ..) => Some(Form::Turn(Steps::Twos)),
            (Some("rotary-64"), ..) => Some(Form::Turn(Steps::Offset)),
            (Some("rotary-absolute"), ..) => Some(Form::Turn(Steps::Position)),
            (_, Some("hold"), 1 | 3) => Some(Form::Press(Kind::Hold)),
            (_, Some("on"), 1 | 3) => Some(Form::Press(Kind::On)),
            (_, Some("off"), 1 | 3) => Some(Form::Press(Kind::Off)),
            (Some("button"), None, 3) | (None | Some("button"), None, 1) => Some(Form::Press(Kind::Button)),
            (None, None, 3 | 6) => Some(Form::Fader),
            _ => None,
        };
        let pads = path.strip_suffix("padModeUnmixer");
        let word = if layered(row) { Some(("layer.shift".into(), None, false)) } else { pads.map_or_else(|| djay_word(path), |place| djay_word(&format!("{place}resetUnmixer"))) };
        let made = form.zip(word).and_then(|(form, (name, deck, turned))| {
            let form = if name == "slip.reverse" && matches!(form, Form::Press(_)) { Form::Press(Kind::Button) } else { form };
            let goal = ours(&name, deck)?;
            let turn = row["rotarySensitivity"].as_f64().filter(|n| *n > 0.01).map_or(TICKS, |n| (TICKS_BY_SENSITIVITY / n).round());
            let low = if kind == 3 { halves.low(channel, number, form, turn) } else { None };
            let on = message(8 + kind << 4 | channel, number, form, low)?;
            let mut control = Control::new(on, goal);
            if let (Key::Fine(..), Some(most)) = (on, halves.most) {
                control.range = most;
            }
            control.invert = (row["flipped"] == true) != (turned && !matches!(form, Form::Press(_))) || path.ends_with("SelectPrev");
            Some((control, form))
        });
        let condition = tidy(row["condition"].as_str().unwrap_or_default());
        let when = |shift| condition.is_empty() || holds(&condition, &held(shift)) == Some(true);
        let modifier = row["modifier"] == true;
        let resting = when(0) || when(1);
        let strange = !condition.is_empty() && holds(&condition, &held(0)).is_none();
        if resting || strange {
            live.insert((kind, channel, number));
        }
        let glow = |control: &mut Control, form: Form| {
            let light = row["output"].as_object().filter(|out| !out.get("controlType").and_then(V::as_str).is_some_and(|kind| kind.starts_with("rotary"))).and_then(|out| {
                let whole = |field: &str, usual: u8| out.get(field).and_then(V::as_f64).filter(|n| (0.0..=127.0).contains(n)).map_or(usual, |n| n as u8);
                let to = message(8 + whole("midiMessageType", kind) << 4 | whole("midiChannel", channel) & 15, whole("midiData", number), form, None)?;
                let (on, off) = (whole("midiMaxValue", 127), whole("midiMinValue", 0));
                Some(if out.get("flipped") == Some(&V::Bool(true)) { (to, off, on) } else { (to, on, off) })
            });
            shine(control, light);
        };
        let made = match made {
            Some((mut control, form)) if part(&control) => {
                if !resting {
                    spare.push(((kind, channel, number), None));
                }
                if modifier && !shifted {
                    sheet.out.elsewhere += 1;
                    continue;
                }
                if pads.is_some() || lit(&control) {
                    glow(&mut control, form);
                }
                control.layer = modifier.then(|| "shift".into());
                if pads.is_some() { &mut keys } else { &mut parts }.push(Part { control, form, condition });
                continue;
            }
            other => other,
        };
        let Some((mut control, form)) = made else {
            sheet.out.unknown += 1;
            if !resting {
                spare.push(((kind, channel, number), None));
            }
            continue;
        };
        let layer = match (modifier, when(0), when(1)) {
            (false, true, _) => None,
            (true, a, b) if (a || b) && shifted => Some("shift".into()),
            (false, false, true) if shifted => Some("shift".into()),
            _ => None,
        };
        let away = layer.is_none() && (modifier || !when(0));
        control.layer = layer;
        if matches!(control.goal, Goal::Layer(_)) {
            control.layer = None;
        }
        if control.shape() == Shape::Jog {
            let turn = row["rotarySensitivity"].as_f64().filter(|n| *n > 0.01).map_or(TICKS, |n| (TICKS_BY_SENSITIVITY / n).round());
            control.turn = if control.on.smooth() && turn <= COARSE { turn * 128.0 } else { turn }.clamp(1.0, 1e6);
        }
        if lit(&control) {
            glow(&mut control, form);
        }
        if away && modifier {
            sheet.out.elsewhere += 1;
        } else if away {
            spare.push(((kind, channel, number), Some((what, control, form))));
        } else {
            sheet.put(what, control, form);
        }
    }
    for (n, (place, row)) in spare.iter().enumerate() {
        let Some((what, control, form)) = row else { continue };
        let first = spare[..n].iter().all(|(other, _)| other != place);
        let alone = !live.contains(place) && spare.iter().filter(|(other, _)| other == place).all(|(_, other)| other.as_ref().is_some_and(|(_, other, _)| other.goal == control.goal));
        if alone && first {
            sheet.put(what, control.clone(), *form);
        } else {
            sheet.out.elsewhere += usize::from(!alone);
        }
    }
    stem_pads(&mut sheet, parts, keys);
    let mut names = texts(&file["endpointName"]);
    if names.is_empty() {
        names = texts(&file["displayName"]);
    }
    let name = if name.is_empty() { names.first().cloned().unwrap_or_default() } else { name.into() };
    sheet.done(name, names)
}

struct Reader<'a> {
    left: &'a str,
}

impl<'a> Reader<'a> {
    fn tag(&mut self) -> Option<&'a str> {
        loop {
            let from = self.left.find('<')?;
            let rest = &self.left[from + 1..];
            if let Some(note) = rest.strip_prefix("!--") {
                self.left = &note[note.find("-->")? + 3..];
                continue;
            }
            let to = rest.find('>')?;
            self.left = &rest[to + 1..];
            if !rest.starts_with(['?', '!']) {
                return Some(rest[..to].trim());
            }
        }
    }

    fn text(&mut self, tag: &str) -> Option<String> {
        let to = self.left.find('<')?;
        let raw = &self.left[..to];
        self.left = &self.left[to..];
        (self.tag()?.strip_prefix('/')? == tag).then_some(())?;
        let mut out = String::with_capacity(raw.len());
        let mut parts = raw.split('&');
        out += parts.next()?;
        for part in parts {
            let (code, rest) = part.split_once(';')?;
            out.push(match code {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                _ => {
                    let code = code.strip_prefix('#')?;
                    char::from_u32(code.strip_prefix('x').map_or_else(|| code.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?)?
                }
            });
            out += rest;
        }
        Some(out)
    }

    fn value(&mut self, tag: &str, depth: u8) -> Option<V> {
        if depth > 32 {
            return None;
        }
        let name = tag.split_whitespace().next()?;
        Some(match name {
            "true" | "true/" => V::Bool(true),
            "false" | "false/" => V::Bool(false),
            "dict/" => V::Object(Map::new()),
            "array/" => V::Array(vec![]),
            "string/" | "data/" => V::String(String::new()),
            "dict" => {
                let mut map = Map::new();
                loop {
                    match self.tag()? {
                        "/dict" => break V::Object(map),
                        "key" => {
                            let key = self.text("key")?;
                            let tag = self.tag()?;
                            map.insert(key, self.value(tag, depth + 1)?);
                        }
                        "key/" => {
                            let tag = self.tag()?;
                            self.value(tag, depth + 1)?;
                        }
                        _ => return None,
                    }
                }
            }
            "array" => {
                let mut list = vec![];
                loop {
                    match self.tag()? {
                        "/array" => break V::Array(list),
                        tag => list.push(self.value(tag, depth + 1)?),
                    }
                }
            }
            "integer" => self.text(name)?.trim().parse::<i64>().ok()?.into(),
            "real" => self.text(name)?.trim().parse::<f64>().ok()?.into(),
            "string" | "date" | "data" => self.text(name)?.into(),
            _ => return None,
        })
    }
}

struct Packed<'a> {
    bytes: &'a [u8],
    places: Vec<usize>,
    wide: usize,
    left: usize,
}

impl Packed<'_> {
    fn whole(&self, at: usize, size: usize) -> Option<u64> {
        Some(self.bytes.get(at..at.checked_add(size)?)?.iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte)))
    }

    fn open(bytes: &[u8]) -> Option<Packed<'_>> {
        let end = bytes.len().checked_sub(32)?;
        let mut packed = Packed { bytes, places: vec![], wide: usize::from(bytes[end + 7]), left: 200_000 };
        let size = usize::from(bytes[end + 6]);
        let (count, table) = (packed.whole(end + 8, 8)? as usize, packed.whole(end + 24, 8)? as usize);
        if !(1..=8).contains(&size) || !(1..=8).contains(&packed.wide) || count > bytes.len() {
            return None;
        }
        packed.places = (0..count).map(|n| packed.whole(table.checked_add(n * size)?, size).map(|at| at as usize)).collect::<Option<_>>()?;
        Some(packed)
    }

    fn value(&mut self, n: usize, depth: u8) -> Option<V> {
        self.left = self.left.checked_sub(1).filter(|_| depth < 32)?;
        let at = *self.places.get(n)?;
        let mark = *self.bytes.get(at)?;
        let (mut at, low) = (at + 1, usize::from(mark & 15));
        let mut size = low;
        if low == 15 && matches!(mark >> 4, 4 | 5 | 6 | 10 | 13) {
            let long = 1 << (self.bytes.get(at)? & 15).min(3);
            size = self.whole(at + 1, long)? as usize;
            at += 1 + long;
        }
        let part = |length: usize| self.bytes.get(at..at.checked_add(length)?);
        Some(match mark >> 4 {
            0 => match low {
                8 => V::Bool(false),
                9 => V::Bool(true),
                _ => V::Null,
            },
            1 => (self.whole(at, 1 << low.min(3))? as i64).into(),
            2 if low == 2 => f64::from(f32::from_bits(self.whole(at, 4)? as u32)).into(),
            2 if low == 3 => f64::from_bits(self.whole(at, 8)?).into(),
            5 => String::from_utf8_lossy(part(size)?).into(),
            6 => String::from_utf16_lossy(&part(size.checked_mul(2)?)?.chunks(2).map(|two| u16::from(two[0]) << 8 | u16::from(two[1])).collect::<Vec<_>>()).into(),
            10 => {
                let wide = self.wide;
                (0..size).map(|n| self.whole(at + n * wide, wide).and_then(|n| self.value(n as usize, depth + 1))).collect::<Option<Vec<_>>>()?.into()
            }
            13 => {
                let wide = self.wide;
                let mut map = Map::new();
                for n in 0..size {
                    let (key, value) = (self.whole(at + n * wide, wide)?, self.whole(at + (size + n) * wide, wide)?);
                    if let V::String(key) = self.value(key as usize, depth + 1)? {
                        map.insert(key, self.value(value as usize, depth + 1)?);
                    }
                }
                V::Object(map)
            }
            _ => V::Null,
        })
    }
}

pub fn plist(bytes: &[u8]) -> Option<V> {
    if bytes.starts_with(b"bplist00") {
        let mut packed = Packed::open(bytes)?;
        let top = packed.whole(bytes.len() - 16, 8)? as usize;
        return packed.value(top, 0);
    }
    let text = String::from_utf8_lossy(bytes);
    let mut reader = Reader { left: &text };
    reader.tag()?.starts_with("plist").then_some(())?;
    let tag = reader.tag()?;
    reader.value(tag, 0)
}

pub fn slurp(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = vec![];
    file.take(LARGEST + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= LARGEST).then_some(bytes)
}

fn ending(path: &Path, end: &str) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().to_lowercase().ends_with(end))
}

pub fn theirs(path: &Path) -> bool {
    ending(path, ".csv") || ending(path, ".djaymidimapping")
}

pub fn file(path: &Path) -> Option<Borrowed> {
    let bytes = slurp(path)?;
    let made = if ending(path, ".csv") { rekordbox(&bytes, None) } else { djay(&bytes, &path.file_stem()?.to_string_lossy()) }?;
    made.plan.controls.iter().any(|control| matches!(control.goal, Goal::Do(..))).then_some(made)
}

pub fn fits(word: &str, device: &str) -> Option<usize> {
    let (word, device) = (word.trim().to_lowercase(), device.trim().to_lowercase());
    if word.is_empty() {
        return None;
    }
    let edge = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    let sibling = |rest: &str| {
        let next = rest.split(|c: char| !c.is_alphanumeric()).find(|s| !s.is_empty()).unwrap_or_default();
        matches!(next, "ii" | "iii" | "iv") || next.strip_prefix("mk").is_some_and(|mark| mark.starts_with(|c: char| c.is_ascii_digit() || c == 'i'))
            || word.ends_with("party mix") && matches!(next, "pro" | "live" | "2")
    };
    device.match_indices(&word)
        .any(|(at, _)| edge(device[..at].chars().next_back()) && edge(device[at + word.len()..].chars().next()) && !sibling(&device[at + word.len()..]))
        .then_some(if word == device { usize::MAX } else { word.len() })
}

#[derive(Clone, Debug)]
pub struct Card {
    pub from: &'static str,
    pub id: String,
    path: PathBuf,
    name: String,
    names: Vec<String>,
    usb: Vec<u32>,
}

impl Card {
    fn meets(&self, device: &str, usb: u32) -> Option<(bool, usize)> {
        let named = self.names.iter().filter_map(|name| fits(name, device)).filter(|length| *length >= 6).max();
        let wired = usb != 0 && self.usb.contains(&usb);
        (wired || named.is_some()).then_some((wired, named.unwrap_or(0)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lent {
    pub from: &'static str,
    pub id: String,
    pub made: Borrowed,
}

#[derive(Default)]
pub struct Stores {
    pub rekordbox: Option<PathBuf>,
    pub djay: Option<PathBuf>,
    cards: Option<Vec<Card>>,
    made: HashMap<String, Option<Lent>>,
}

pub static STORES: Mutex<Option<Stores>> = Mutex::new(None);

pub fn stores<T>(work: impl FnOnce(&mut Stores) -> T) -> T {
    let mut stores = STORES.lock().unwrap_or_else(|broken| broken.into_inner());
    work(stores.get_or_insert_with(Stores::usual))
}

fn index(folder: &Path) -> Vec<Card> {
    let Some(V::Array(rows)) = slurp(&folder.join("index.plist")).and_then(|bytes| plist(&bytes)) else { return vec![] };
    rows.iter().filter_map(|row| {
        let name = row["name"].as_str().filter(|name| !name.contains('/'))?;
        Some(Card {
            from: DJAY, id: format!("{DJAY}-{}", stem(name)), path: folder.join(format!("{name}.djayMidiMapping")), name: name.into(),
            names: texts(&row["endpointNames"]), usb: numbers(&row["USBIDs"]),
        })
    }).collect()
}

fn sheets(folder: &Path) -> Vec<Card> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| ending(path, ".midi.csv")).collect();
    paths.sort();
    paths.into_iter().filter_map(|path| {
        let mut head = vec![];
        std::fs::File::open(&path).ok()?.take(4096).read_to_end(&mut head).ok()?;
        let names: Vec<String> = String::from_utf8_lossy(&head).trim_start_matches('\u{feff}').lines()
            .filter(|line| line.starts_with("@file,")).filter_map(|line| line.split(',').nth(2)).map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty()).collect();
        let short = path.file_name()?.to_string_lossy();
        let id = format!("{REKORDBOX}-{}", stem(short.get(..short.len() - 9)?));
        Some(Card { from: REKORDBOX, id, path, name: names.first()?.clone(), names, usb: vec![] })
    }).collect()
}

impl Stores {
    pub fn usual() -> Self {
        #[cfg(test)]
        if let Some(folder) = std::env::var_os("NU_MIDI_TEST_PROFILES").map(PathBuf::from) {
            return Self::new(Some(folder.join("sheets")), Some(folder.join("lists")));
        }
        if std::env::args_os().any(|arg| arg == "--preview") {
            return Self::default();
        }
        let first = |places: &[&str]| places.iter().map(PathBuf::from).find(|place| place.is_dir());
        Self::new(first(&REKORDBOX_PLACES), first(&DJAY_PLACES))
    }

    pub fn new(rekordbox: Option<PathBuf>, djay: Option<PathBuf>) -> Self {
        Self { rekordbox, djay, ..Self::default() }
    }

    pub fn cards(&mut self) -> &[Card] {
        let (rekordbox, djay) = (&self.rekordbox, &self.djay);
        self.cards.get_or_insert_with(|| {
            let mut cards = rekordbox.as_deref().map(sheets).unwrap_or_default();
            cards.extend(djay.as_deref().map(index).unwrap_or_default());
            cards
        })
    }

    pub fn meet(&mut self, device: &str, usb: u32) -> Vec<Lent> {
        let mut out: Vec<Card> = vec![];
        for from in [REKORDBOX, DJAY] {
            let best = self.cards().iter().filter(|card| card.from == from).filter_map(|card| Some((card.meets(device, usb)?, card)))
                .max_by(|(a, x), (b, y)| a.cmp(b).then_with(|| y.id.cmp(&x.id)));
            out.extend(best.map(|(_, card)| card.clone()));
        }
        let djay = out.iter().find(|card| card.from == DJAY).cloned().and_then(|card| self.fetch(&card, None));
        let turn = djay.as_ref().and_then(|lent| lent.made.plan.controls.iter().find(|c| c.kind == Kind::Jog && c.steps == Steps::Offset)).map(|c| c.turn);
        let rekordbox = out.iter().find(|card| card.from == REKORDBOX).cloned().and_then(|card| self.fetch(&card, turn));
        let (mut rekordbox, mut djay) = (rekordbox, djay);
        if let (Some(a), Some(b)) = (&mut rekordbox, &mut djay) {
            let first = a.made.plan.clone();
            mend(&mut a.made.plan, &b.made.plan);
            mend(&mut b.made.plan, &first);
        }
        rekordbox.into_iter().chain(djay).collect()
    }

    pub fn fetch(&mut self, card: &Card, turn: Option<f64>) -> Option<Lent> {
        self.made.entry(card.id.clone()).or_insert_with(|| {
            let bytes = slurp(&card.path)?;
            let mut made = if card.from == REKORDBOX { rekordbox(&bytes, turn) } else { djay(&bytes, &card.name) }?;
            made.plan.name = format!("{} ({})", card.name, card.from);
            if !card.names.is_empty() {
                made.plan.matches = card.names.clone();
            }
            let any = made.plan.controls.iter().any(|control| matches!(control.goal, Goal::Do(..)));
            any.then(|| Lent { from: card.from, id: card.id.clone(), made })
        }).clone()
    }
}
