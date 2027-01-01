use super::ortho::Past;
use super::scene::{JUMPS, SHIFT, SPLIT};
use super::song::{BARS, CUES, MEMORY};
use serde_json::Value;

pub const MEMORY_WORD: &str = "Memory cue";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Use {
    pub code: String,
    pub deck: usize,
    pub short: String,
    pub long: String,
    pub badge: String,
    pub icon: String,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
    pub name: String,
    pub side: usize,
    pub row: usize,
    pub wide: bool,
    pub home: bool,
    pub cap: String,
    pub held: usize,
    pub uses: [Use; 2],
}
#[derive(Clone, Copy, Debug)]
pub struct Tap {
    pub at: f64,
    pub key: usize,
    pub shift: bool,
    pub up: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Call {
    Hot(char),
    Memory(usize),
}
#[derive(Clone, Copy, Debug)]
struct Loop {
    from: f64,
    long: f64,
}
#[derive(Clone, Debug, Default)]
pub struct Deck {
    pub at: f64,
    pub playing: bool,
    pub looped: Option<(f64, f64)>,
    pub lit: Vec<(Call, f64)>,
    pub jump: Option<(f64, f64)>,
}
impl Deck {
    pub fn glow(&self, call: Call) -> f64 {
        self.lit.iter().filter(|l| l.0 == call).map(|l| l.1).fold(0., f64::max)
    }
}
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub decks: [Deck; 4],
    pub down: Vec<f64>,
    pub named: Vec<f64>,
    pub shift: f64,
    pub layer: bool,
    pub four: f64,
}
#[derive(Clone, Default)]
pub struct Board {
    pub keys: Vec<Key>,
    pub taps: Vec<Tap>,
    pub shifts: Vec<(f64, bool)>,
    pub cut: Option<f64>,
    pub split: bool,
    pub past: Option<Past>,
    script: Vec<Tap>,
}

#[derive(Clone, Copy, Default)]
struct Run {
    pos: f64,
    at: f64,
    playing: bool,
    looped: Option<Loop>,
    cue: f64,
    jump: Option<(f64, f64)>,
}
impl Run {
    fn now(&self, t: f64) -> f64 {
        let pos = if self.playing { self.pos + (t - self.at).max(0.) / 4. } else { self.pos };
        match self.looped {
            Some(l) if pos >= l.from + l.long => l.from + (pos - l.from) % l.long,
            _ => pos.min(BARS as f64),
        }
    }
    fn go(&mut self, t: f64, to: f64) {
        let was = self.now(t);
        (self.pos, self.at, self.jump) = (to.clamp(0., BARS as f64 - 1.), t, Some((was, t)));
        if self.looped.is_some_and(|l| self.pos < l.from || self.pos >= l.from + l.long) {
            self.looped = None;
        }
    }
    fn act(&mut self, t: f64, code: &str) -> Option<Call> {
        let pos = self.now(t);
        let memory = |from: f64, up: bool| {
            let mut spots = MEMORY.iter().copied();
            if up { spots.find(|m| *m as f64 > from + 0.05) } else { spots.rev().find(|m| (*m as f64) < from - 0.5) }
        };
        let hot = |slot: char| CUES.iter().find(|c| c.0 == slot).map(|c| (slot, c.1 as f64));
        let jump = match code {
            "06" => {
                (self.pos, self.at) = (pos, t);
                self.playing = !self.playing;
                if self.playing {
                    self.cue = pos;
                }
                return None;
            }
            "07" => {
                let to = if self.playing { self.cue } else { pos };
                self.go(t, to);
                self.playing = false;
                return None;
            }
            "1e" => hot('A'),
            "1f" => hot('B'),
            "20" => hot('C'),
            "54" => hot('D'),
            "56" => hot('E'),
            _ => None,
        };
        if let Some((slot, bar)) = jump {
            self.go(t, bar);
            (self.playing, self.cue) = (true, bar);
            return Some(Call::Hot(slot));
        }
        match code {
            "a4" => self.go(t, pos - 8.),
            "9d" => self.go(t, pos + 8.),
            "57" => self.go(t, 0.),
            "39" | "3a" => {
                let found = memory(pos, code == "39");
                self.go(t, found.map_or(if code == "39" { pos } else { 0. }, |bar| bar as f64));
                return found.map(Call::Memory);
            }
            "0c" | "a5" => {
                (self.pos, self.at) = (pos, t);
                self.looped = if self.looped.is_some() { None } else { Some(Loop { from: pos.floor(), long: 4. }) };
            }
            "18" | "19" => {
                (self.pos, self.at) = (pos, t);
                if let Some(l) = &mut self.looped {
                    l.long = (l.long * if code == "18" { 0.5 } else { 2. }).clamp(0.25, 32.);
                }
            }
            _ => {}
        }
        None
    }
}

fn fall(t: f64, tap: &Tap) -> f64 {
    if t < tap.at {
        0.
    } else if t < tap.up {
        1.
    } else {
        (-(t - tap.up) / 0.45).exp()
    }
}

impl Board {
    pub fn turned(self, v: &Value, live: f64) -> Self {
        let mut next = Board { cut: self.cut, split: v["split"].as_bool().unwrap_or(false), ..Board::default() };
        next.read(&v["keys"]);
        next.past = (!self.keys.is_empty()).then(|| Past::of(self, live));
        next
    }
    pub fn read(&mut self, list: &Value) {
        let word = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let number = |v: &Value| v.as_u64().unwrap_or_default() as usize;
        self.keys = list
            .as_array()
            .into_iter()
            .flatten()
            .map(|k| Key {
                name: word(&k["name"]),
                side: number(&k["side"]).min(1),
                row: number(&k["row"]).min(4),
                wide: k["wide"].as_bool().unwrap_or(false),
                home: k["home"].as_bool().unwrap_or(false),
                cap: word(&k["cap"]),
                held: number(&k["held"]),
                uses: [0, 1].map(|n| {
                    let u = &k["uses"][n];
                    let icon = word(&u["icon"]);
                    let short = if ["memory.next", "memory.previous"].contains(&icon.as_str()) { MEMORY_WORD.into() } else { word(&u["short"]) };
                    Use { code: word(&u["code"]), deck: number(&u["deck"]).min(4), short, long: word(&u["long"]), badge: word(&u["badge"]), icon }
                }),
            })
            .collect();
        if self.four() {
            for own in self.keys.iter_mut().flat_map(|k| &mut k.uses).filter(|u| u.deck == 0) {
                *own = Use::default();
            }
        }
        self.script = self.play();
        self.taps.clear();
        self.shifts.clear();
    }
    fn play(&self) -> Vec<Tap> {
        let plan: [(f64, &str, usize); 22] = [
            (SPLIT + 4., "06", 1), (SPLIT + 5., "06", 2),
            (SPLIT + 7., "9d", 1), (SPLIT + 8., "9d", 2), (SPLIT + 9., "39", 1), (SPLIT + 10., "39", 2),
            (JUMPS + 1., "1e", 1), (JUMPS + 1., "1e", 2), (JUMPS + 2., "1f", 1), (JUMPS + 2., "1f", 2),
            (JUMPS + 3., "20", 1), (JUMPS + 3., "20", 2), (JUMPS + 4., "54", 1), (JUMPS + 4., "54", 2),
            (JUMPS + 5., "56", 1), (JUMPS + 5., "56", 2), (JUMPS + 7., "20", 1), (JUMPS + 8., "56", 2),
            (SHIFT + 4., "06", 3), (SHIFT + 5., "06", 4), (SHIFT + 6., "20", 3), (SHIFT + 7., "39", 4),
        ];
        plan.iter()
            .filter_map(|&(at, code, deck)| {
                let layer = (deck > 2) as usize;
                let key = self.keys.iter().position(|k| k.uses[layer].code == code && k.uses[layer].deck == deck)?;
                Some(Tap { at, key, shift: layer == 1, up: at + 0.55 })
            })
            .collect()
    }
    pub fn four(&self) -> bool {
        self.keys.iter().any(|k| k.uses[1].deck > 2)
    }
    fn spread(&self, live: f64) -> f64 {
        if !self.four() {
            return 0.;
        }
        let cut = self.cut.unwrap_or(f64::INFINITY);
        let script = [(SHIFT + 1., true), (SHIFT + 9.4, false)].into_iter().filter(|s| s.0 < cut);
        let own = self.shifts.iter().find(|s| s.1).map(|s| (s.0, true));
        let (mut level, mut on, mut since) = (0f64, false, 0f64);
        let slow = |level: f64, on: bool, time: f64| if on { (level + time).min(1.) } else { (level - time).max(0.) };
        for (at, open) in script.chain(own).filter(|s| s.0 <= live) {
            level = slow(level, on, at - since);
            (on, since) = (open, at);
        }
        slow(level, on, live - since)
    }
    fn held(&self, live: f64) -> (f64, bool) {
        let cut = self.cut.unwrap_or(f64::INFINITY);
        let mut turns: Vec<(f64, bool)> = Vec::new();
        if self.four() {
            turns.extend([(SHIFT + 1., true), (SHIFT + 9., false)].into_iter().filter(|s| s.0 < cut));
            if turns.len() == 1 && cut.is_finite() {
                turns.push((cut, false));
            }
        }
        turns.extend(&self.shifts);
        let (mut level, mut on, mut since) = (0f64, false, 0f64);
        for (at, down) in turns {
            if at > live {
                break;
            }
            level = settle(level, on, at - since);
            (on, since) = (down, at);
        }
        (settle(level, on, live - since), on)
    }
    pub fn scene(&self, live: f64) -> Scene {
        let cut = self.cut.unwrap_or(f64::INFINITY);
        let mut runs = [40., 104., 56., 120.].map(|pos| Run { pos, cue: pos, ..Run::default() });
        let mut scene = Scene { down: vec![0.; self.keys.len()], named: vec![0.; self.keys.len()], ..Scene::default() };
        for tap in self.script.iter().filter(|t| t.at < cut).chain(&self.taps) {
            if tap.at > live {
                continue;
            }
            let Some(key) = self.keys.get(tap.key) else { continue };
            let press = fall(live, tap);
            scene.down[tap.key] = scene.down[tap.key].max(press);
            scene.named[tap.key] = scene.named[tap.key].max((1. - (live - tap.at - 6.) / 2.).clamp(0., 1.));
            let act = &key.uses[tap.shift as usize];
            if act.deck == 0 {
                continue;
            }
            if let Some(call) = runs[act.deck - 1].act(tap.at, &act.code) {
                scene.decks[act.deck - 1].lit.push((call, press));
            }
        }
        for (deck, run) in scene.decks.iter_mut().zip(&runs) {
            deck.at = run.now(live);
            deck.playing = run.playing;
            deck.looped = run.looped.map(|l| (l.from, l.from + l.long));
            deck.jump = run.jump.map(|(from, at)| (from, live - at));
        }
        (scene.shift, scene.layer) = self.held(live);
        scene.four = self.spread(live);
        scene
    }
    pub fn press(&mut self, live: f64, key: usize, shift: bool) -> Option<(String, String)> {
        let found = self.keys.get(key)?;
        if found.held > 0 {
            return None;
        }
        self.taps.push(Tap { at: live, key, shift, up: f64::INFINITY });
        if self.taps.len() > 4_000 {
            self.taps.drain(..2_000);
        }
        let act = &found.uses[shift as usize];
        if act.code.is_empty() {
            return None;
        }
        Some((act.long.clone(), if act.deck > 0 { format!("Deck {}", act.deck) } else { String::new() }))
    }
    pub fn release(&mut self, live: f64, key: usize) {
        for tap in self.taps.iter_mut().rev().filter(|t| t.key == key && t.up.is_infinite()) {
            tap.up = live.max(tap.at + 0.3);
        }
    }
    pub fn lift(&mut self, live: f64) {
        for tap in self.taps.iter_mut().filter(|t| t.up.is_infinite()) {
            tap.up = live.max(tap.at + 0.3);
        }
        self.shift(live, false);
    }
    pub fn shift(&mut self, live: f64, down: bool) {
        if self.shifts.last().map_or(false, |s| s.1) != down {
            self.shifts.push((live, down));
        }
    }
    pub fn clear(&mut self) {
        self.taps.clear();
        self.shifts.clear();
        self.cut = None;
        self.past = None;
    }
}

fn settle(level: f64, on: bool, time: f64) -> f64 {
    let step = time / 0.55;
    if on { (level + step).min(1.) } else { (level - step).max(0.) }
}
