use super::learn::{Finding, Session};
use super::plan::{commands, goal, Control, Goal, Key, Kind, Plan, Shape, Steps, ACTIVE, WHOLE};
use super::wheel::wheel;
use super::wire::Event;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

pub const PRESS: u8 = 0;
pub const RELEASE: u8 = 1;
pub const VALUE: u8 = 2;
pub const STEP: u8 = 3;
pub const SCRATCH: u8 = 4;
pub const BEND: u8 = 5;
pub const SEARCH: u8 = 6;

const NEAR: f64 = 0.016;
const STILL: f64 = 0.012;
const MIDDLE: f64 = 0.003;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Act {
    pub time: u64,
    pub value: f64,
    pub command: u16,
    pub deck: u8,
    pub gesture: u8,
}

struct Marks {
    active: u16,
    next: u16,
    touch: u16,
    jog: u16,
    bend: u16,
}

fn marks() -> &'static Marks {
    static MARKS: OnceLock<Marks> = OnceLock::new();
    MARKS.get_or_init(|| {
        let find = |name: &str| commands().iter().position(|c| c.name == name).unwrap_or(usize::MAX) as u16;
        Marks { active: find("active"), next: find("active.next"), touch: find("jog.touch"), jog: find("jog"), bend: find("jog.bend") }
    })
}

#[derive(Clone, Copy, Default)]
struct Track {
    engaged: bool,
    seen: f64,
    sent: f64,
    rest: f64,
    position: Option<i32>,
}

#[derive(Clone, Copy, Default)]
struct Pair {
    high: u8,
    low: u8,
    waiting: bool,
}

impl Pair {
    fn raw(self) -> i32 {
        i32::from(self.high) << 7 | i32::from(self.low)
    }

    fn fill(&mut self, size: i32) {
        self.low = (i32::from(self.high) * 127 / ((size - 1) >> 7).max(1)).min(127) as u8;
    }
}

#[derive(Clone, Copy)]
struct Reading {
    raw: i32,
    size: i32,
}

impl Reading {
    fn part(self) -> f64 {
        let (raw, half) = (f64::from(self.raw), f64::from(self.size / 2));
        if raw <= half { raw / half * 0.5 } else { (0.5 + (raw - half) / (f64::from(self.size - 1) - half) * 0.5).min(1.0) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Last {
    pub port: u16,
    pub key: Key,
    pub value: i32,
    pub control: Option<usize>,
    pub waiting: bool,
}

pub struct Unit {
    pub port: u16,
    pub uid: i32,
    pub mapping: String,
    pub plan: Plan,
    pub lights: bool,
    pub used: bool,
    pub feel: u8,
    measured: Option<(Key, f64)>,
    scale: f64,
    index: HashMap<Key, Vec<usize>>,
    fine: HashMap<(u8, u8), Vec<Key>>,
    nrpn: HashSet<(u8, u16)>,
    tracks: Vec<Track>,
    places: HashMap<Key, f64>,
    pairs: HashMap<Key, Pair>,
    chosen: [(Option<u8>, Option<u8>); 16],
    held: HashMap<Key, Option<(u16, u8)>>,
    layers: BTreeMap<Key, String>,
    pages: BTreeSet<String>,
    touch: HashSet<u8>,
    sent: HashMap<Key, u8>,
}

impl Unit {
    pub fn new(port: u16, uid: i32, mapping: String, plan: Plan, lights: bool) -> Self {
        let mut unit = Self {
            port, uid, mapping, plan: Plan::default(), lights, used: false, feel: 1, measured: None, scale: 1.0, index: HashMap::new(), fine: HashMap::new(), nrpn: HashSet::new(), tracks: vec![],
            places: HashMap::new(), pairs: HashMap::new(), chosen: [(None, None); 16], held: HashMap::new(), layers: BTreeMap::new(), pages: BTreeSet::new(),
            touch: HashSet::new(), sent: HashMap::new(),
        };
        unit.adopt(plan);
        unit
    }

    fn adopt(&mut self, plan: Plan) {
        self.index.clear();
        self.fine.clear();
        self.nrpn.clear();
        self.pairs.clear();
        for (n, control) in plan.controls.iter().enumerate() {
            let list = self.index.entry(control.on).or_default();
            list.push(n);
            if list.len() > 1 {
                continue;
            }
            match control.on {
                Key::Fine(c, high, low) => {
                    self.fine.entry((c, high)).or_default().push(control.on);
                    self.fine.entry((c, low)).or_default().push(control.on);
                }
                Key::Nrpn(c, n) => drop(self.nrpn.insert((c, n))),
                _ => {}
            }
        }
        self.tracks = vec![Track::default(); plan.controls.len()];
        self.plan = plan;
        self.tune(self.measured, self.feel);
    }

    pub fn tune(&mut self, measured: Option<(Key, f64)>, feel: u8) {
        (self.measured, self.feel) = (measured, feel);
        self.scale = measured.and_then(|(on, turn)| {
            let control = self.plan.controls.iter().find(|c| c.on == on && c.kind == Kind::Jog)?;
            Some(turn / control.turn).filter(|scale| *scale > 0.0 && scale.is_finite())
        }).unwrap_or(1.0);
    }

    pub fn measure(&mut self, event: &Event) -> Option<(Key, f64)> {
        let (channel, number) = (event.status & 15, event.a);
        let (key, reading) = match event.status & 0xf0 {
            0xe0 => (Key::Bend(channel), Reading { raw: i32::from(event.b) << 7 | i32::from(event.a), size: 1 << 14 }),
            0xb0 => match self.fine.get(&(channel, number)).and_then(|list| list.first().copied()) {
                Some(key) => {
                    let relative = self.relative(key);
                    let pair = self.pairs.entry(key).or_default();
                    if matches!(key, Key::Fine(_, high, _) if high == number) {
                        pair.high = event.b;
                        pair.waiting = relative;
                        return None;
                    }
                    if relative && !std::mem::take(&mut pair.waiting) {
                        return None;
                    }
                    pair.low = event.b;
                    let raw = pair.raw();
                    (key, Reading { raw, size: self.size(key) })
                }
                None => (Key::Cc(channel, number), Reading { raw: event.b.into(), size: 128 }),
            },
            _ => return None,
        };
        let n = self.index.get(&key)?.iter().copied().find(|n| self.plan.controls[*n].kind == Kind::Jog)?;
        let control = Control { speed: 1.0, ..self.plan.controls[n].clone() };
        Some((key, Desk::turn(&control, &mut self.tracks[n], reading)))
    }

    fn size(&self, key: Key) -> i32 {
        let range = self.find(key).map_or(WHOLE, |n| self.plan.controls[n].range);
        i32::from(range) + 1
    }

    fn relative(&self, key: Key) -> bool {
        self.find(key).is_some_and(|n| {
            let c = &self.plan.controls[n];
            matches!(c.kind, Kind::Jog | Kind::Encoder) && c.steps != Steps::Position
        })
    }

    fn find(&self, key: Key) -> Option<usize> {
        let list = self.index.get(&key)?;
        let layer = |n: &&usize| self.plan.controls[**n].layer.as_ref();
        list.iter().find(|n| layer(n).is_some_and(|name| self.pages.contains(name)))
            .or_else(|| list.iter().find(|n| layer(n).is_some_and(|name| self.layers.values().any(|on| on == name))))
            .or_else(|| list.iter().find(|n| layer(n).is_none()))
            .copied()
    }
}

pub struct Desk<'a> {
    pub acts: &'a mut Vec<Act>,
    pub value: &'a dyn Fn(u16, u8) -> f64,
    pub active: u8,
    pub decks: u8,
    fresh: HashMap<(u16, u8), f64>,
}

impl<'a> Desk<'a> {
    pub fn new(acts: &'a mut Vec<Act>, value: &'a dyn Fn(u16, u8) -> f64, active: u8, decks: u8) -> Self {
        Self { acts, value, active: active.max(1), decks: decks.max(1), fresh: HashMap::new() }
    }

    fn now(&self, command: u16, deck: u8) -> f64 {
        self.fresh.get(&(command, deck)).copied().unwrap_or_else(|| (self.value)(command, deck))
    }

    fn act(&mut self, time: u64, command: u16, deck: u8, gesture: u8, value: f64) {
        if gesture >= VALUE {
            let same = self.acts.iter_mut().rev().take_while(|act| act.gesture >= VALUE).take(64)
                .find(|act| (act.command, act.deck, act.gesture) == (command, deck, gesture) && (gesture != SCRATCH || act.time == time));
            if let Some(act) = same {
                act.value = if gesture == VALUE { value } else { act.value + value };
                act.time = time;
                return;
            }
        }
        self.acts.push(Act { time, value, command, deck, gesture });
    }

    fn press(&mut self, time: u64, command: u16, deck: u8) {
        self.act(time, command, deck, PRESS, 1.0);
        self.fresh.remove(&(command, deck));
        if command == marks().active {
            self.active = deck;
        } else if command == marks().next {
            self.active = self.active % self.decks + 1;
        }
    }

    fn tap(&mut self, time: u64, command: u16, deck: u8) {
        self.press(time, command, deck);
        self.act(time, command, deck, RELEASE, 0.0);
    }

    fn target(&self, control: &Control) -> Option<(u16, u8)> {
        let Goal::Do(command, deck) = control.goal else { return None };
        Some((command, if commands()[command as usize].deck && deck == ACTIVE { self.active } else { deck }))
    }

    pub fn free(&mut self, unit: &mut Unit, time: u64) {
        let mut held: Vec<_> = unit.held.drain().filter_map(|(_, goal)| goal).collect();
        held.sort_unstable();
        for (command, deck) in held {
            self.act(time, command, deck, RELEASE, 0.0);
        }
        unit.layers.clear();
        unit.pages.clear();
        unit.touch.clear();
    }

    fn open(&self, plan: &Plan, page: &str) -> bool {
        plan.controls.iter().filter(|c| c.layer.as_deref() == Some(page))
            .filter_map(|c| self.target(c)).any(|(command, deck)| commands()[command as usize].group != "stem" || !self.now(command, deck).is_nan())
    }

    fn turn_page(&self, unit: &mut Unit, page: &str, kind: Kind) {
        let shut = kind == Kind::Off || kind == Kind::Toggle && unit.pages.contains(page);
        if shut || !self.open(&unit.plan, page) {
            unit.pages.remove(page);
        } else {
            unit.pages.insert(page.into());
        }
    }

    fn sleep(&self, unit: &mut Unit) {
        let Unit { pages, plan, .. } = unit;
        pages.retain(|page| self.open(plan, page));
    }

    pub fn adopt(&mut self, unit: &mut Unit, plan: Plan, time: u64) {
        self.free(unit, time);
        unit.adopt(plan);
    }

    fn edge(&mut self, unit: &mut Unit, key: Key, down: bool, time: u64) -> Option<usize> {
        if !down {
            let layer = unit.layers.remove(&key);
            let held = unit.held.remove(&key)?;
            let n = unit.find(key);
            if layer.is_some() {
                return n;
            }
            if let Some((command, deck)) = held {
                self.act(time, command, deck, RELEASE, 0.0);
                if command == marks().touch {
                    unit.touch.remove(&deck);
                }
            } else if let Some((control, (command, deck))) = n.map(|n| &unit.plan.controls[n]).and_then(|c| Some((c, self.target(c)?))) {
                match control.kind {
                    Kind::Toggle => self.tap(time, command, deck),
                    Kind::Hold if self.now(command, deck) >= 0.5 => self.tap(time, command, deck),
                    _ => {}
                }
            }
            return n;
        }
        if unit.held.contains_key(&key) {
            self.edge(unit, key, false, time);
        }
        let n = unit.find(key)?;
        let control = unit.plan.controls[n].clone();
        if let Goal::Layer(name) = control.goal {
            match control.kind {
                Kind::Toggle | Kind::On | Kind::Off => self.turn_page(unit, &name, control.kind),
                _ => drop(unit.layers.insert(key, name)),
            }
            unit.held.insert(key, None);
            return Some(n);
        }
        let (command, deck) = self.target(&control)?;
        let mut kept = None;
        match (control.shape(), control.kind) {
            (Shape::Step, _) => self.act(time, command, deck, STEP, if control.invert { -1.0 } else { 1.0 }),
            (_, Kind::Toggle) => self.tap(time, command, deck),
            (_, Kind::Hold | Kind::On) if self.now(command, deck) < 0.5 => self.tap(time, command, deck),
            (_, Kind::Off) if self.now(command, deck) >= 0.5 => self.tap(time, command, deck),
            (_, Kind::Hold | Kind::On | Kind::Off) => {}
            _ => {
                kept = Some((command, deck));
                self.press(time, command, deck);
                if command == marks().touch {
                    unit.touch.insert(deck);
                    wheel(deck, (), |wheel| wheel.feel(unit.feel));
                }
            }
        }
        unit.held.insert(key, kept);
        Some(n)
    }

    fn turn(control: &Control, track: &mut Track, reading: Reading) -> f64 {
        let v = reading.raw;
        let steps = match control.steps {
            Steps::Twos => if v < reading.size / 2 { v } else { v - reading.size },
            Steps::Sign => if v & 64 == 0 { v } else { -(v & 63) },
            Steps::Offset => v - reading.size / 2,
            Steps::Position => {
                let half = reading.size / 2;
                track.position.replace(v).map_or(0, |last| (v - last + half).rem_euclid(reading.size) - half)
            }
        };
        f64::from(if control.invert { -steps } else { steps }) * control.speed
    }

    fn slide(&mut self, unit: &mut Unit, key: Key, reading: Reading, time: u64) -> (Option<usize>, bool) {
        let part = reading.part();
        let before = unit.places.insert(key, part);
        let Some(n) = unit.find(key) else { return (None, false) };
        let control = &unit.plan.controls[n];
        let Some((command, deck)) = self.target(control) else { return (Some(n), false) };
        let scale = unit.scale;
        let track = &mut unit.tracks[n];
        let middle = commands()[command as usize].middle;
        match control.kind {
            Kind::Knob => {
                let turned = |part: f64| if control.invert { 1.0 - part } else { part };
                let mut to = turned(part);
                if middle && commands()[command as usize].name != "tempo" && reading.size > 128 && (to - 0.5).abs() < MIDDLE {
                    to = 0.5;
                }
                let now = self.now(command, deck);
                let steady = track.engaged && before.is_some_and(|p| (p - track.seen).abs() <= NEAR) && (now - track.sent).abs() <= STILL;
                let met = (to - now).abs() <= NEAR || before.is_some_and(|p| (turned(p) - now) * (to - now) <= 0.0);
                if control.takeover && !now.is_nan() && !steady && !met {
                    track.engaged = false;
                    return (Some(n), true);
                }
                (track.engaged, track.seen, track.sent) = (true, part, to);
                self.fresh.insert((command, deck), to);
                self.act(time, command, deck, VALUE, to);
            }
            Kind::Encoder => {
                let steps = Self::turn(control, track, reading);
                if steps == 0.0 {
                    return (Some(n), false);
                }
                if control.shape() == Shape::Step {
                    track.rest += steps;
                    let whole = track.rest.trunc();
                    track.rest -= whole;
                    if whole != 0.0 {
                        self.act(time, command, deck, STEP, whole);
                    }
                } else {
                    let now = Some(self.now(command, deck)).filter(|now| !now.is_nan()).unwrap_or(0.5);
                    let mut to = (now + steps / 128.0).clamp(0.0, 1.0);
                    if middle && (now - 0.5) * (to - 0.5) < 0.0 {
                        to = 0.5;
                    }
                    self.fresh.insert((command, deck), to);
                    self.act(time, command, deck, VALUE, to);
                }
            }
            Kind::Jog => {
                let turns = Self::turn(control, track, reading) / (control.turn * scale);
                let gesture = match command {
                    c if c == marks().jog => if unit.touch.contains(&deck) { SCRATCH } else { BEND },
                    c if c == marks().bend => BEND,
                    _ => SEARCH,
                };
                if turns != 0.0 {
                    self.act(time, command, deck, gesture, turns);
                }
            }
            _ => {}
        }
        (Some(n), false)
    }

    fn wide(&mut self, unit: &mut Unit, key: Key, pair: Pair, time: u64) -> Last {
        let (raw, size) = (pair.raw(), unit.size(key));
        let (control, waiting) = self.slide(unit, key, Reading { raw, size }, time);
        Last { port: unit.port, key, value: raw, control, waiting }
    }

    pub fn feed(&mut self, unit: &mut Unit, event: &Event) -> Option<Last> {
        self.sleep(unit);
        let (channel, port, time) = (event.status & 15, unit.port, event.time);
        let (a, b) = (event.a, event.b);
        match event.status & 0xf0 {
            0x90 | 0x80 => {
                let (key, down) = (Key::Note(channel, a), event.status & 0x10 != 0 && b > 0);
                let control = self.edge(unit, key, down, time);
                Some(Last { port, key, value: if down { b.into() } else { 0 }, control, waiting: false })
            }
            0xe0 => Some(self.wide(unit, Key::Bend(channel), Pair { high: b, low: a, waiting: false }, time)),
            0xb0 => self.change(unit, channel, a, b, time),
            _ => None,
        }
    }

    fn change(&mut self, unit: &mut Unit, channel: u8, number: u8, value: u8, time: u64) -> Option<Last> {
        let port = unit.port;
        if !unit.nrpn.is_empty() {
            let chosen = &mut unit.chosen[channel as usize];
            match number {
                99 => *chosen = (Some(value), None),
                98 => chosen.1 = Some(value),
                100 | 101 => *chosen = (None, None),
                _ => {}
            }
            if let (6 | 38, (Some(high), Some(low))) = (number, *chosen) {
                let parameter = u16::from(high) << 7 | u16::from(low);
                if unit.nrpn.contains(&(channel, parameter)) {
                    return self.half(unit, Key::Nrpn(channel, parameter), number == 6, value, time);
                }
            }
        }
        let mut last = None;
        for key in unit.fine.get(&(channel, number)).cloned().unwrap_or_default() {
            let Key::Fine(_, high, _) = key else { continue };
            last = self.half(unit, key, number == high, value, time).or(last);
        }
        if last.is_some() || unit.fine.contains_key(&(channel, number)) {
            return last;
        }
        let key = Key::Cc(channel, number);
        let press = unit.find(key).map(|n| matches!(unit.plan.controls[n].kind, Kind::Button | Kind::Toggle | Kind::Hold | Kind::On | Kind::Off));
        let (control, waiting) = match press {
            Some(true) => {
                let down = value >= 64;
                let control = if down != unit.held.contains_key(&key) { self.edge(unit, key, down, time) } else { unit.find(key) };
                (control, false)
            }
            _ => self.slide(unit, key, Reading { raw: value.into(), size: 128 }, time),
        };
        Some(Last { port, key, value: value.into(), control, waiting })
    }

    fn half(&mut self, unit: &mut Unit, key: Key, high: bool, value: u8, time: u64) -> Option<Last> {
        let size = unit.size(key);
        let relative = unit.relative(key);
        let pair = unit.pairs.entry(key).or_default();
        if high {
            let missed = std::mem::replace(&mut pair.waiting, true);
            pair.high = value;
            if missed && !relative {
                pair.fill(size);
                let pair = *pair;
                return Some(self.wide(unit, key, pair, time));
            }
            return None;
        }
        if relative && !pair.waiting {
            return None;
        }
        (pair.low, pair.waiting) = (value, false);
        let pair = *pair;
        Some(self.wide(unit, key, pair, time))
    }

    pub fn flush(&mut self, unit: &mut Unit, time: u64) -> Option<Last> {
        let waiting: Vec<Key> = unit.pairs.iter().filter(|(_, pair)| pair.waiting).map(|(key, _)| *key).collect();
        let mut last = None;
        for key in waiting {
            let size = unit.size(key);
            let relative = unit.relative(key);
            let Some(pair) = unit.pairs.get_mut(&key) else { continue };
            pair.waiting = false;
            if relative {
                continue;
            }
            pair.fill(size);
            let pair = *pair;
            last = Some(self.wide(unit, key, pair, time));
        }
        last
    }

    pub fn half_read(unit: &Unit) -> bool {
        unit.pairs.values().any(|pair| pair.waiting)
    }

    pub fn lights(&self, unit: &mut Unit) -> Vec<u8> {
        let mut bytes = vec![];
        if !unit.lights || !unit.plan.lights {
            return bytes;
        }
        self.sleep(unit);
        let mut wanted: BTreeMap<Key, u8> = BTreeMap::new();
        for (&key, list) in &unit.index {
            let now = unit.find(key);
            for &n in list {
                let control = &unit.plan.controls[n];
                if let (Goal::Layer(page), Kind::Toggle | Kind::On, false) = (&control.goal, control.kind, control.dark) {
                    let (to, on, off) = control.light.as_ref().map_or((key, 127, 0), |light| (light.to, light.on, light.off));
                    if unit.pages.contains(page) {
                        wanted.insert(to, on);
                    } else if unit.sent.contains_key(&to) || self.open(&unit.plan, page) {
                        wanted.entry(to).or_insert(off);
                    }
                    continue;
                }
                let Some((command, deck)) = self.target(control) else { continue };
                if control.dark || !commands()[command as usize].lit || control.kind == Kind::Encoder {
                    continue;
                }
                let (to, on, off) = control.light.as_ref().map_or((key, 127, 0), |light| (light.to, light.on, light.off));
                if commands()[command as usize].group == "stem" && !unit.sent.contains_key(&to) && (self.value)(command, deck).is_nan() {
                    continue;
                }
                if now == Some(n) {
                    wanted.insert(to, if (self.value)(command, deck) >= 0.5 { on } else { off });
                } else {
                    wanted.entry(to).or_insert(off);
                }
            }
        }
        for (key, level) in wanted {
            if unit.sent.get(&key) == Some(&level) {
                continue;
            }
            unit.sent.insert(key, level);
            light(&mut bytes, key, level);
        }
        bytes
    }
}

fn light(bytes: &mut Vec<u8>, key: Key, level: u8) {
    match key {
        Key::Note(channel, n) => bytes.extend([0x90 | channel, n, level]),
        Key::Cc(channel, n) => bytes.extend([0xb0 | channel, n, level]),
        _ => {}
    }
}

pub fn dark(unit: &mut Unit) -> Vec<u8> {
    let mut bytes = vec![];
    let off: HashMap<Key, u8> = unit.plan.controls.iter().filter_map(|c| c.light.as_ref()).map(|l| (l.to, l.off)).collect();
    for (key, level) in unit.sent.drain() {
        let none = off.get(&key).copied().unwrap_or(0);
        if level != none {
            light(&mut bytes, key, none);
        }
    }
    bytes
}

pub struct Learning {
    pub port: Option<u16>,
    pub goal: Goal,
    pub layer: Option<String>,
    pub session: Session,
    pub found: Option<(u16, Control)>,
}

impl Learning {
    pub fn new(port: Option<u16>, name: &str, layer: Option<String>) -> Option<Self> {
        let goal = goal(name)?;
        let shape = match goal {
            Goal::Layer(_) => Shape::Button,
            Goal::Do(n, _) => commands()[n as usize].shape,
        };
        Some(Self { port, layer: layer.filter(|_| !matches!(goal, Goal::Layer(_))), goal, session: Session::new(shape), found: None })
    }

    pub fn feed(&mut self, unit: &Unit, event: &Event) -> bool {
        if self.found.is_some() || self.port.is_some_and(|port| port != unit.port) {
            return false;
        }
        let shift = |key: Key| self.layer.is_some() && unit.plan.controls.iter().any(|c| c.on == key && matches!(c.goal, Goal::Layer(_)));
        let Some(Finding { key, kind, steps, invert }) = self.session.feed(event, shift) else { return false };
        let mut control = Control::new(key, self.goal.clone());
        (control.kind, control.steps, control.invert, control.layer) = (kind, steps, invert, self.layer.clone());
        if kind == Kind::Jog && steps == Steps::Position && key.smooth() {
            control.turn = 16384.0;
        }
        self.found = Some((unit.port, control));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct Rig {
        unit: Unit,
        values: RefCell<HashMap<(u16, u8), f64>>,
        active: u8,
    }

    fn id(name: &str) -> (u16, u8) {
        match goal(name).unwrap() {
            Goal::Do(n, deck) => (n, deck),
            Goal::Layer(_) => unreachable!(),
        }
    }

    impl Rig {
        fn new(rows: &str) -> Self {
            let plan = Plan::read(format!(r#"{{"schema":1,"name":"t","controls":[{rows}]}}"#).as_bytes()).unwrap();
            assert!(plan.stray.is_empty(), "{:?}", plan.stray);
            Self { unit: Unit::new(1, 0, "t".into(), plan, true), values: RefCell::default(), active: 1 }
        }

        fn set(&self, name: &str, value: f64) {
            self.values.borrow_mut().insert(id(name), value);
        }

        fn play(&mut self, bytes: &[[u8; 3]]) -> Vec<(String, u8, f64)> {
            let mut acts = vec![];
            let value = |command, deck| self.values.borrow().get(&(command, deck)).copied().unwrap_or(f64::NAN);
            let mut desk = Desk::new(&mut acts, &value, self.active, 2);
            for &[status, a, b] in bytes {
                desk.feed(&mut self.unit, &Event { time: 1, port: 1, status, a, b });
            }
            self.active = desk.active;
            for act in &acts {
                if act.gesture == VALUE {
                    self.values.borrow_mut().insert((act.command, act.deck), act.value);
                }
            }
            acts.iter().map(|act| (super::super::plan::spell(&Goal::Do(act.command, act.deck)), act.gesture, act.value)).collect()
        }

        fn lights(&mut self) -> Vec<u8> {
            let value = |command, deck| self.values.borrow().get(&(command, deck)).copied().unwrap_or(f64::NAN);
            Desk::new(&mut vec![], &value, self.active, 2).lights(&mut self.unit)
        }
    }

    fn row(name: &str, gesture: u8, value: f64) -> (String, u8, f64) {
        (name.into(), gesture, value)
    }

    #[test]
    fn merged_turns_carry_the_time_of_the_last() {
        let mut rig = Rig::new(r#"{"on":"cc 1 34","do":"jog.1","steps":"offset","turn":720}"#);
        let mut acts = vec![];
        let mut desk = Desk::new(&mut acts, &|_, _| f64::NAN, 1, 2);
        for time in [5, 9, 14] {
            desk.feed(&mut rig.unit, &Event { time, port: 1, status: 0xb0, a: 34, b: 70 });
        }
        assert_eq!((acts.len(), acts[0].time), (1, 14));
        assert!((acts[0].value - 18.0 / 720.0).abs() < 1e-12);
    }

    #[test]
    fn a_scratch_keeps_every_step_and_its_time() {
        let mut rig = Rig::new(r#"{"on":"note 1 54","do":"jog.touch.1"},{"on":"cc 1 34","do":"jog.1","steps":"offset","turn":720}"#);
        let mut acts = vec![];
        let mut desk = Desk::new(&mut acts, &|_, _| f64::NAN, 1, 2);
        desk.feed(&mut rig.unit, &Event { time: 1, port: 1, status: 0x90, a: 54, b: 127 });
        for time in [5, 9, 9, 14] {
            desk.feed(&mut rig.unit, &Event { time, port: 1, status: 0xb0, a: 34, b: 70 });
        }
        let steps: Vec<_> = acts[1..].iter().map(|act| (act.time, (act.value * 720.0).round())).collect();
        assert_eq!(steps, [(5, 6.0), (9, 12.0), (14, 6.0)]);
    }

    #[test]
    fn buttons_press_and_release() {
        let mut rig = Rig::new(r#"{"on":"note 1 1","do":"cue.1"},{"on":"cc 1 2","do":"play.2"}"#);
        assert_eq!(rig.play(&[[0x90, 1, 100], [0x90, 1, 0]]), [row("cue.1", PRESS, 1.0), row("cue.1", RELEASE, 0.0)]);
        assert_eq!(rig.play(&[[0x90, 1, 100], [0x80, 1, 64], [0x80, 1, 64]]).len(), 2);
        assert_eq!(rig.play(&[[0x90, 1, 100], [0x90, 1, 100]]).len(), 3);
        rig.play(&[[0x80, 1, 0]]);
        assert_eq!(rig.play(&[[0xb0, 2, 127], [0xb0, 2, 127], [0xb0, 2, 0], [0xb0, 2, 0]]), [row("play.2", PRESS, 1.0), row("play.2", RELEASE, 0.0)]);
        assert!(rig.play(&[[0x91, 1, 1], [0x90, 9, 1], [0xc0, 1, 0]]).is_empty());
    }

    #[test]
    fn toggle_and_hold() {
        let mut rig = Rig::new(r#"{"on":"note 1 1","do":"sync.1","as":"toggle"},{"on":"note 1 2","do":"keylock.1","as":"hold"}"#);
        assert_eq!(rig.play(&[[0x90, 1, 1]]).len(), 2);
        assert_eq!(rig.play(&[[0x80, 1, 1]]).len(), 2);
        rig.set("keylock.1", 0.0);
        assert_eq!(rig.play(&[[0x90, 2, 1]]), [row("keylock.1", PRESS, 1.0), row("keylock.1", RELEASE, 0.0)]);
        rig.set("keylock.1", 1.0);
        assert_eq!(rig.play(&[[0x80, 2, 1]]).len(), 2);
        assert_eq!(rig.play(&[[0x90, 2, 1]]).len(), 0);
        rig.set("keylock.1", 0.0);
        assert_eq!(rig.play(&[[0x80, 2, 1]]).len(), 0);
    }

    #[test]
    fn a_fader_waits_until_it_meets_the_value() {
        let mut rig = Rig::new(r#"{"on":"cc 1 7","do":"fader.1"}"#);
        rig.set("fader.1", 0.5);
        assert!(rig.play(&[[0xb0, 7, 10], [0xb0, 7, 40]]).is_empty());
        assert_eq!(rig.play(&[[0xb0, 7, 70]]).len(), 1);
        assert_eq!(rig.play(&[[0xb0, 7, 120]]).len(), 1);
        rig.set("fader.1", 0.2);
        assert!(rig.play(&[[0xb0, 7, 119], [0xb0, 7, 60]]).is_empty());
        assert_eq!(rig.play(&[[0xb0, 7, 26]]).len(), 1);
        assert_eq!(rig.play(&[[0xb0, 7, 127]]), [row("fader.1", VALUE, 1.0)]);
        assert_eq!(rig.play(&[[0xb0, 7, 64]]), [row("fader.1", VALUE, 0.5)]);
        assert_eq!(rig.play(&[[0xb0, 7, 0]]), [row("fader.1", VALUE, 0.0)]);
    }

    #[test]
    fn takeover_can_be_off_and_values_inverted() {
        let mut rig = Rig::new(r#"{"on":"cc 1 7","do":"fader.1","takeover":false,"invert":true}"#);
        rig.set("fader.1", 0.5);
        assert_eq!(rig.play(&[[0xb0, 7, 0]]), [row("fader.1", VALUE, 1.0)]);
        assert_eq!(rig.play(&[[0xb0, 7, 64]]), [row("fader.1", VALUE, 0.5)]);
    }

    #[test]
    fn fine_values_wait_for_both_halves() {
        let mut rig = Rig::new(r#"{"on":"cc 1 0+32","do":"tempo.1"},{"on":"bend 2","do":"tempo.2"}"#);
        assert!(rig.play(&[[0xb0, 0, 64]]).is_empty());
        assert_eq!(rig.play(&[[0xb0, 32, 0]]), [row("tempo.1", VALUE, 0.5)]);
        let fine = rig.play(&[[0xb0, 0, 64], [0xb0, 32, 100]])[0].2;
        assert!((fine - (0.5 + 100.0 / 8191.0 / 2.0)).abs() < 1e-9);
        assert_eq!(rig.play(&[[0xe1, 0, 64]]), [row("tempo.2", VALUE, 0.5)]);
        assert_eq!(rig.play(&[[0xe1, 127, 127]]).last().unwrap().2, 1.0);
        rig.play(&[[0xb0, 0, 70]]);
        assert!(Desk::half_read(&rig.unit));
        let mut acts = vec![];
        Desk::new(&mut acts, &|_, _| f64::NAN, 1, 2).flush(&mut rig.unit, 1);
        assert!(acts.len() == 1 && !Desk::half_read(&rig.unit));
    }

    #[test]
    fn nrpn_needs_its_number() {
        let mut rig = Rig::new(r#"{"on":"nrpn 1 300","do":"fader.1"},{"on":"cc 1 6","do":"trim.1"}"#);
        assert_eq!(rig.play(&[[0xb0, 6, 64]]), [row("trim.1", VALUE, 0.5)]);
        assert_eq!(rig.play(&[[0xb0, 99, 2], [0xb0, 98, 44], [0xb0, 6, 64], [0xb0, 38, 0]]), [row("fader.1", VALUE, 0.5)]);
        assert_eq!(rig.play(&[[0xb0, 101, 127], [0xb0, 100, 127], [0xb0, 6, 64]]), [row("trim.1", VALUE, 0.5)]);
    }

    #[test]
    fn encoders_in_every_form() {
        for (steps, up, down) in [("twos", 3, 125), ("sign", 3, 67), ("offset", 67, 61)] {
            let mut rig = Rig::new(&format!(r#"{{"on":"cc 1 5","do":"browse","steps":"{steps}"}},{{"on":"cc 1 6","do":"high.1","as":"encoder","steps":"{steps}"}}"#));
            assert_eq!(rig.play(&[[0xb0, 5, up]]), [row("browse", STEP, 3.0)], "{steps}");
            assert_eq!(rig.play(&[[0xb0, 5, down]]), [row("browse", STEP, -3.0)], "{steps}");
            rig.set("high.1", 0.49);
            assert_eq!(rig.play(&[[0xb0, 6, up]]), [row("high.1", VALUE, 0.5)], "{steps}");
        }
        let mut rig = Rig::new(r#"{"on":"cc 1 5","do":"browse","steps":"position","speed":0.5}"#);
        assert!(rig.play(&[[0xb0, 5, 126]]).is_empty());
        assert_eq!(rig.play(&[[0xb0, 5, 2]]), [row("browse", STEP, 2.0)]);
        assert!(rig.play(&[[0xb0, 5, 1]]).is_empty());
        assert_eq!(rig.play(&[[0xb0, 5, 0]]), [row("browse", STEP, -1.0)]);
    }

    #[test]
    fn a_jog_scratches_only_while_touched() {
        let mut rig = Rig::new(r#"{"on":"note 1 54","do":"jog.touch.1"},{"on":"cc 1 34","do":"jog.1","steps":"offset","turn":720},{"on":"cc 1 35","do":"jog.search.1","steps":"offset"}"#);
        assert_eq!(rig.play(&[[0xb0, 34, 136 - 64]]), [row("jog.1", BEND, 8.0 / 720.0)]);
        let acts = rig.play(&[[0x90, 54, 127], [0xb0, 34, 65], [0xb0, 34, 65], [0x90, 54, 0], [0xb0, 34, 63]]);
        assert_eq!(acts.iter().map(|a| a.1).collect::<Vec<_>>(), [PRESS, SCRATCH, RELEASE, BEND]);
        assert!((acts[1].2 - 2.0 / 720.0).abs() < 1e-12);
        assert_eq!(rig.play(&[[0xb0, 35, 65]])[0].1, SEARCH);
    }

    #[test]
    fn a_measured_turn_replaces_the_estimate() {
        let mut rig = Rig::new(r#"{"on":"cc 1 34","do":"jog.1","steps":"offset","turn":720},{"on":"cc 1 35","do":"jog.bend.1","steps":"offset","turn":720},{"on":"cc 2 55+99","do":"jog.2","steps":"position","turn":8000}"#);
        let feed = |rig: &mut Rig, a, b, status| rig.unit.measure(&Event { time: 1, port: 1, status, a, b });
        let sum: f64 = (0..500).filter_map(|_| feed(&mut rig, 34, 66, 0xb0)).map(|(_, by)| by).sum();
        assert_eq!(sum, 1000.0);
        let key = Key::Cc(0, 34);
        rig.unit.tune(Some((key, sum)), 2);
        assert_eq!(rig.play(&[[0xb0, 34, 164 - 64]])[0].2, 36.0 / 1000.0);
        assert_eq!(rig.play(&[[0xb0, 35, 164 - 64]])[0].2, 36.0 / 1000.0);
        rig.unit.tune(Some((Key::Cc(0, 9), 10.0)), 1);
        assert_eq!(rig.play(&[[0xb0, 34, 164 - 64]])[0].2, 36.0 / 720.0);
        let mut turned = 0.0;
        for raw in (0..40_000i32).step_by(700).map(|n| (n % 16384) as u16) {
            assert!(feed(&mut rig, 55, (raw >> 7) as u8, 0xb1).is_none());
            turned += feed(&mut rig, 99, (raw & 127) as u8, 0xb1).unwrap().1;
        }
        assert_eq!(turned, 39_900.0);
    }

    #[test]
    fn layers_change_the_meaning_but_not_the_release() {
        let mut rig = Rig::new(r#"{"on":"note 1 63","do":"layer.shift"},{"on":"note 1 1","do":"cue.1"},{"on":"note 1 1","do":"start.1","layer":"shift"},{"on":"note 1 2","do":"play.1"}"#);
        assert_eq!(rig.play(&[[0x90, 1, 1]])[0].0, "cue.1");
        assert_eq!(rig.play(&[[0x90, 63, 1], [0x90, 1, 0]]), [row("cue.1", RELEASE, 0.0)]);
        assert_eq!(rig.play(&[[0x90, 1, 1], [0x90, 63, 0], [0x90, 1, 0]]), [row("start.1", PRESS, 1.0), row("start.1", RELEASE, 0.0)]);
        assert_eq!(rig.play(&[[0x90, 63, 1], [0x90, 2, 1]])[0].0, "play.1");
        assert_eq!(rig.play(&[[0x90, 2, 0], [0x90, 63, 0], [0x90, 1, 1]])[1].0, "cue.1");
    }

    #[test]
    fn a_fader_moved_in_another_layer_waits_again() {
        let mut rig = Rig::new(r#"{"on":"note 1 63","do":"layer.shift"},{"on":"cc 1 7","do":"fader.1"},{"on":"cc 1 7","do":"filter.1","layer":"shift"}"#);
        rig.set("fader.1", 0.5);
        rig.set("filter.1", 0.5);
        assert_eq!(rig.play(&[[0xb0, 7, 64], [0xb0, 7, 80]]).len(), 1);
        assert!(rig.play(&[[0x90, 63, 1], [0xb0, 7, 85], [0xb0, 7, 110]]).is_empty());
        assert!(rig.play(&[[0x90, 63, 0], [0xb0, 7, 111]]).is_empty());
        assert_eq!(rig.play(&[[0xb0, 7, 80]]).len(), 1);
    }

    #[test]
    fn the_active_deck_is_followed_within_a_batch() {
        let mut rig = Rig::new(r#"{"on":"note 1 1","do":"play.active"},{"on":"note 1 2","do":"active.2"},{"on":"note 1 3","do":"active.next"}"#);
        let names: Vec<_> = rig.play(&[[0x90, 1, 1], [0x90, 2, 1], [0x90, 1, 0], [0x90, 1, 1], [0x90, 3, 1], [0x90, 1, 0]]).into_iter().map(|a| (a.0, a.1)).collect();
        let want = [("play.1", 0), ("active.2", 0), ("play.1", 1), ("play.2", 0), ("active.next", 0), ("play.2", 1)];
        assert_eq!(names, want.map(|(name, gesture)| (name.to_string(), gesture)));
        assert_eq!(rig.active, 1);
    }

    #[test]
    fn a_stream_becomes_one_act() {
        let mut rig = Rig::new(r#"{"on":"cc 1 7","do":"fader.1"},{"on":"cc 1 8","do":"browse"},{"on":"note 1 1","do":"play.1"}"#);
        let mut bytes: Vec<[u8; 3]> = (0..=127).flat_map(|n| [[0xb0, 7, n], [0xb0, 8, 1]]).collect();
        assert_eq!(rig.play(&bytes), [row("fader.1", VALUE, 1.0), row("browse", STEP, 128.0)]);
        bytes.insert(10, [0x90, 1, 1]);
        assert_eq!(rig.play(&bytes).len(), 5);
    }

    #[test]
    fn what_is_held_is_let_go() {
        let mut rig = Rig::new(r#"{"on":"note 1 1","do":"cue.1"},{"on":"note 1 63","do":"layer.shift"}"#);
        rig.play(&[[0x90, 1, 1], [0x90, 63, 1]]);
        let mut acts = vec![];
        Desk::new(&mut acts, &|_, _| 0.0, 1, 2).free(&mut rig.unit, 5);
        assert_eq!((acts.len(), acts[0].gesture), (1, RELEASE));
        assert!(rig.play(&[[0x90, 1, 0]]).is_empty() && rig.unit.layers.is_empty());
    }

    #[test]
    fn a_page_of_stems_stays_until_it_is_left() {
        let mut rig = Rig::new(r#"{"on":"note 1 11","do":"layer.stems-1","as":"toggle"},{"on":"note 1 63","do":"layer.shift"},{"on":"note 1 15","do":"hotcue.a.1"},{"on":"note 1 15","do":"hotcue.clear.a.1","layer":"shift"},{"on":"note 1 15","do":"stem.vocals.1","layer":"stems-1"}"#);
        assert_eq!(rig.lights(), [0x90, 15, 0]);
        assert_eq!(rig.play(&[[0x90, 11, 1], [0x90, 11, 0], [0x90, 15, 1], [0x90, 15, 0]])[0].0, "hotcue.a.1", "stems are off");
        assert!(rig.lights().is_empty());
        rig.set("stem.vocals.1", 1.0);
        assert_eq!(rig.lights(), [0x90, 11, 0]);
        assert!(rig.play(&[[0x90, 11, 1], [0x90, 11, 0]]).is_empty());
        assert_eq!(rig.lights(), [0x90, 11, 127, 0x90, 15, 127]);
        assert_eq!(rig.play(&[[0x90, 15, 1], [0x90, 15, 0]])[0].0, "stem.vocals.1");
        assert_eq!(rig.play(&[[0x90, 63, 1], [0x90, 15, 1], [0x90, 15, 0], [0x90, 63, 0]])[0].0, "stem.vocals.1", "Shift clears no cue on this page");
        let rows = rig.play(&[[0x90, 15, 1], [0x90, 11, 1], [0x90, 11, 0], [0x90, 15, 0]]);
        assert_eq!(rows, [row("stem.vocals.1", PRESS, 1.0), row("stem.vocals.1", RELEASE, 0.0)]);
        assert_eq!(rig.play(&[[0x90, 15, 1], [0x90, 15, 0]])[0].0, "hotcue.a.1");
        rig.play(&[[0x90, 11, 1], [0x90, 11, 0]]);
        rig.set("stem.vocals.1", f64::NAN);
        assert_eq!(rig.play(&[[0x90, 15, 1], [0x90, 15, 0]])[0].0, "hotcue.a.1", "stems were switched off");
        assert_eq!(rig.lights(), [0x90, 11, 0, 0x90, 15, 0]);
        let mut rig = Rig::new(r#"{"on":"note 1 11","do":"layer.stems","as":"on"},{"on":"note 1 12","do":"layer.stems","as":"off"},{"on":"note 1 15","do":"stem.bass.1","layer":"stems"}"#);
        rig.set("stem.bass.1", 0.0);
        rig.play(&[[0x90, 11, 1], [0x90, 11, 0], [0x90, 11, 1], [0x90, 11, 0]]);
        assert_eq!(rig.play(&[[0x90, 15, 1], [0x90, 15, 0]]).len(), 2);
        rig.play(&[[0x90, 12, 1], [0x90, 12, 0]]);
        assert!(rig.play(&[[0x90, 15, 1], [0x90, 15, 0]]).is_empty());
    }

    #[test]
    fn lights_follow_and_repeat_nothing() {
        let mut rig = Rig::new(r#"{"on":"note 1 1","do":"play.1"},{"on":"note 1 2","do":"loop.1","light":{"to":"cc 3 9","on":5,"off":1}},{"on":"note 1 3","do":"sync.1","light":false},{"on":"note 1 63","do":"layer.shift"},{"on":"note 1 1","do":"sync.1","layer":"shift"}"#);
        assert_eq!(rig.lights(), [0x90, 1, 0, 0xb2, 9, 1]);
        rig.set("play.1", 1.0);
        rig.set("loop.1", 1.0);
        assert_eq!(rig.lights(), [0x90, 1, 127, 0xb2, 9, 5]);
        assert!(rig.lights().is_empty());
        rig.play(&[[0x90, 63, 1]]);
        assert_eq!(rig.lights(), [0x90, 1, 0]);
        assert_eq!(dark(&mut rig.unit), [0xb2, 9, 1]);
    }
}
