use super::borrow::*;
use super::desk::*;
use super::plan::*;
use super::wire::Event;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const CORE: [&str; 20] = [
    "play", "cue", "sync", "tempo", "jog", "jog.touch", "fader", "trim", "high", "mid", "low", "filter", "load", "loop", "headphone.toggle", "hotcue", "crossfader", "browse", "shift", "headphone.level",
];

const LACKS: [(&str, &str); 13] = [
    ("ddj-flx2", "trim load browse"), ("ddj-200", "trim load loop browse headphone.level"), ("ddj-sb3", "headphone.level"), ("ddj-rev7", "cue jog.touch headphone.toggle"),
    ("hercules-inpulse-200", "mid headphone.level"), ("hercules-inpulse-200-mk2", "mid headphone.level"), ("hercules-inpulse-300", "headphone.level"), ("hercules-inpulse-300-mk2", "headphone.level"),
    ("numark-party-mix", "jog.touch mid filter shift"), ("reloop-ready", "mid"), ("reloop-buddy", "trim mid"),
    ("denon-lc6000", "fader trim high mid low filter headphone.toggle crossfader headphone.level"), ("traktor-kontrol-s3", "shift"),
];

const DEVICES: [(&str, &str, u8, f64); 30] = [
    ("Two decks", "generic", 2, 128.0),
    ("DDJ-FLX4", "ddj-flx4", 2, 720.0), ("DDJ-FLX2", "ddj-flx2", 2, 420.0), ("DDJ-FLX6", "ddj-flx6", 4, 6400.0), ("DDJ-FLX10", "ddj-flx10", 4, 5760.0), ("DDJ-400", "ddj-400", 2, 720.0),
    ("DDJ-800", "ddj-800", 4, 6400.0), ("DDJ-1000", "ddj-1000", 4, 7000.0), ("DDJ-SB3", "ddj-sb3", 4, 720.0), ("DDJ-REV1", "ddj-rev1", 4, 720.0), ("DDJ-REV7", "ddj-rev7", 2, 2048.0),
    ("DDJ-GRV6", "ddj-grv6", 4, 6400.0), ("DDJ-RB", "ddj-rb", 2, 720.0), ("DDJ-RR", "ddj-rr", 4, 2048.0), ("DDJ-200", "ddj-200", 2, 420.0), ("XDJ-AZ", "xdj-az", 4, 3000.0), ("OPUS-QUAD", "opus-quad", 4, 3200.0),
    ("DJControl Inpulse 200", "hercules-inpulse-200", 2, 500.0), ("DJControl Inpulse 200 Mk2", "hercules-inpulse-200-mk2", 2, 500.0), ("DJControl Inpulse 300", "hercules-inpulse-300", 2, 500.0),
    ("DJControl Inpulse 300 MK2", "hercules-inpulse-300-mk2", 2, 500.0), ("DJControl Inpulse 500", "hercules-inpulse-500", 2, 720.0),
    ("MixTrack Pro FX", "numark-mixtrack-pro-fx", 2, 1024.0), ("MixTrack Platinum FX", "numark-mixtrack-platinum-fx", 4, 1024.0), ("Party Mix MIDI", "numark-party-mix", 2, 340.0),
    ("Denon DJ LC6000 SC6000 Prime Controller", "denon-lc6000", 1, 3000.0), ("Reloop Ready", "reloop-ready", 2, 300.0), ("Reloop Buddy", "reloop-buddy", 2, 300.0),
    ("Traktor Kontrol S3 MIDI", "traktor-kontrol-s3", 2, 512.0), ("PRIME GO PLUS", "prime-go-plus", 2, 2939.0),
];

fn shelf() -> Shelf {
    Shelf::open(Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../Controllers")), None)
}

fn command(name: &str) -> (u16, u8) {
    match goal(name).unwrap_or_else(|| panic!("{name}")) {
        Goal::Do(n, deck) => (n, deck),
        Goal::Layer(_) => unreachable!(),
    }
}

struct Rig {
    unit: Unit,
    values: RefCell<HashMap<(u16, u8), f64>>,
}

impl Rig {
    fn new(plan: Plan) -> Self {
        Self { unit: Unit::new(1, 0, "t".into(), plan, true), values: RefCell::default() }
    }

    fn play(&mut self, bytes: &[u8]) -> Vec<(String, u8, f64)> {
        let mut acts = vec![];
        let value = |command, deck| self.values.borrow().get(&(command, deck)).copied().unwrap_or(f64::NAN);
        let mut desk = Desk::new(&mut acts, &value, 1, 4);
        for (n, part) in bytes.chunks(3).enumerate() {
            desk.feed(&mut self.unit, &Event { time: n as u64 + 1, port: 1, status: part[0], a: part[1], b: part[2] });
        }
        acts.iter().map(|act| (spell(&Goal::Do(act.command, act.deck)), act.gesture, act.value)).collect()
    }

    fn lamps(&mut self) -> Vec<u8> {
        let value = |command, deck| self.values.borrow().get(&(command, deck)).copied().unwrap_or(f64::NAN);
        Desk::new(&mut vec![], &value, 1, 4).lights(&mut self.unit)
    }

    fn one(&mut self, bytes: &[u8]) -> (String, u8, f64) {
        let acts = self.play(bytes);
        assert_eq!(acts.len(), 1, "{bytes:02X?} {acts:?}");
        acts.into_iter().next().unwrap()
    }

    fn press(&mut self, status: u8, number: u8, name: &str) {
        let acts = self.play(&[status, number, 127, status, number, 0]);
        let want = [(name.to_string(), PRESS, 1.0), (name.to_string(), RELEASE, 0.0)];
        assert_eq!(acts, want, "{} {status:02X} {number:02X}", self.unit.plan.name);
    }

    fn slide(&mut self, bytes: &[u8], name: &str, value: f64) {
        let (found, gesture, moved) = self.one(bytes);
        assert_eq!((found.as_str(), gesture), (name, VALUE), "{} {bytes:02X?}", self.unit.plan.name);
        assert!((moved - value).abs() < 1e-9, "{} {name} {moved} {value}", self.unit.plan.name);
    }

    fn wide(&mut self, status: u8, high: u8, low: u8, name: &str) {
        self.slide(&[status, high, 0, status, low, 0], name, 0.0);
        self.slide(&[status, high, 64, status, low, 0], name, 0.5);
        self.slide(&[status, high, 127, status, low, 127], name, 1.0);
        let before = self.play(&[status, high, 100, status, low, 10])[0].2;
        let after = self.play(&[status, high, 100, status, low, 11])[0].2;
        assert!(after > before && after - before < 1.0 / 8000.0, "{} {name}", self.unit.plan.name);
    }

    fn wheel(&mut self, bytes: &[u8], name: &str, gesture: u8, steps: f64, turn: f64) {
        let (found, moved, by) = self.one(bytes);
        assert_eq!((found.as_str(), moved), (name, gesture), "{} {bytes:02X?}", self.unit.plan.name);
        assert!((by * turn - steps).abs() < 1e-6, "{} {name} {} {steps}", self.unit.plan.name, by * turn);
    }
}

fn rig(device: &str) -> Rig {
    let shelf = shelf();
    Rig::new(shelf.suggest(device, 0).unwrap_or_else(|| panic!("{device}")).plan.clone())
}

fn holds(plan: &Plan, word: &str, deck: &str) -> bool {
    let any = |test: &dyn Fn(&str) -> bool| plan.controls.iter().any(|c| test(&spell(&c.goal)));
    match word {
        "shift" => any(&|name| name == "layer.shift" || name.starts_with("hotcue.clear.")),
        "crossfader" | "browse" | "headphone.level" => any(&|name| name == word),
        "loop" => any(&|name| name.starts_with("loop") && name.ends_with(&format!(".{deck}"))),
        "jog" => any(&|name| [format!("jog.{deck}"), format!("jog.bend.{deck}")].contains(&name.to_string())),
        "hotcue" => {
            let pads = if ["Inpulse 200", "Party Mix", "Kontrol S3"].iter().any(|name| plan.name.contains(name)) { "abcd" } else { "abcdefgh" };
            pads.chars().all(|pad| any(&|name| name == format!("hotcue.{pad}.{deck}")))
        }
        _ => any(&|name| name == format!("{word}.{deck}")),
    }
}

#[test]
fn every_layout_has_its_core_controls() {
    let shelf = shelf();
    assert_eq!(shelf.entries.len(), DEVICES.len());
    for (device, id, decks, turn) in DEVICES {
        let entry = if id == "generic" { shelf.find(id) } else { shelf.suggest(device, 0) }.unwrap_or_else(|| panic!("{device}"));
        assert_eq!(entry.id, id, "{device}");
        let plan = &entry.plan;
        assert!(plan.stray.is_empty() && !plan.about.is_empty() && plan.lights, "{id} {:?}", plan.stray);
        let lacks = LACKS.iter().find(|(name, _)| *name == id).map_or("", |(_, words)| words);
        for deck in 1..=decks {
            let deck = if id == "denon-lc6000" { "active".to_string() } else { deck.to_string() };
            for word in CORE {
                assert_eq!(holds(plan, word, &deck), !lacks.split(' ').any(|lack| lack == word), "{id} {word}.{deck}");
            }
        }
        let far = plan.controls.iter().filter_map(|c| if let Goal::Do(_, deck) = c.goal { (deck != ACTIVE).then_some(deck) } else { None }).max().unwrap_or(1);
        assert_eq!(far, decks, "{id}");
        for (n, control) in plan.controls.iter().enumerate() {
            for other in &plan.controls[n + 1..] {
                assert!(!(control.on.meets(other.on) && control.layer == other.layer), "{id} {} is {} and {}", control.on.write(), spell(&control.goal), spell(&other.goal));
            }
            if control.kind == Kind::Jog {
                assert_eq!(control.turn, turn, "{id}");
            }
            let name = spell(&control.goal);
            let tempo = name.starts_with("tempo.") && control.kind == Kind::Knob;
            let falls = id.starts_with("hercules") || ["numark-party-mix", "traktor-kontrol-s3", "prime-go-plus"].contains(&id);
            assert_eq!(control.invert, tempo && falls || id == "xdj-az" && name.starts_with("fader."), "{id} {name}");
            let short = tempo && id.starts_with("reloop");
            assert_eq!(control.range, if short { 1023 } else { WHOLE }, "{id} {name}");
            match control.on {
                Key::Fine(_, high, low) if id != "prime-go-plus" && !short && control.kind != Kind::Jog => assert_eq!(low, high + 32, "{id} {name}"),
                Key::Cc(..) if tempo => assert!(["numark-party-mix", "traktor-kontrol-s3"].contains(&id), "{id} has a coarse tempo"),
                _ => {}
            }
        }
        assert_eq!(Plan::read(plan.write().as_bytes()).unwrap(), *plan, "{id}");
    }
    let names: HashSet<&str> = shelf.entries.iter().map(|entry| entry.plan.name.as_str()).collect();
    assert_eq!(names.len(), shelf.entries.len());
    for device in ["DDJ-1000SRT", "DDJ-SX", "DDJ-FLX", "DJControl Inpulse 200 Mk3", "Party Mix III", "Party Mix 2", "Party Mix Live", "Party Mix Pro", "MixTrack Pro 3", "Traktor Kontrol S2 MK3", "Launchpad Mini", "USB MIDI Device"] {
        assert!(shelf.suggest(device, 0).is_none(), "{device}");
    }
}

#[test]
fn every_built_in_row_reaches_the_right_action() {
    let shelf = shelf();
    let mut count = 0;
    for entry in &shelf.entries {
        let plan = &entry.plan;
        for (n, control) in plan.controls.iter().enumerate() {
            let (bytes, level, _) = super::trial::moves(plan, n);
            let mut rig = Rig::new(plan.clone());
            let name = spell(&control.goal).replace(".active", ".1");
            if level.is_finite() && matches!(control.goal, Goal::Do(..)) {
                rig.values.borrow_mut().insert(command(&name), level);
            }
            let acts = rig.play(&bytes);
            if matches!(control.goal, Goal::Layer(_)) {
                assert!(acts.is_empty(), "{} {name} {acts:?}", entry.id);
            } else {
                assert!(!acts.is_empty() && acts.iter().all(|act| act.0 == name && act.2.is_finite()), "{} {name} {bytes:02X?} {acts:?}", entry.id);
            }
            count += 1;
        }
    }
    println!("{count} rows replayed across {} built-in layouts", shelf.entries.len());
}

#[test]
fn a_ddj_speaks_as_its_list_says() {
    for (device, _, decks, turn) in DEVICES.into_iter().filter(|(name, ..)| name.starts_with("DDJ")) {
        let mut rig = rig(device);
        let has = |rig: &Rig, name: &str| rig.unit.plan.controls.iter().any(|c| spell(&c.goal) == name);
        for deck in 1..=decks {
            let (note, cc, d) = (0x8F + deck, 0xAF + deck, deck);
            rig.press(note, 0x0B, &format!("play.{d}"));
            rig.press(note, 0x58, &format!("sync.{d}"));
            if device == "DDJ-REV7" {
                rig.wheel(&[cc, 0x22, 0x41], &format!("jog.bend.{d}"), BEND, 1.0, turn);
                rig.wheel(&[cc, 0x29, 0x3E], &format!("jog.search.{d}"), SEARCH, -2.0, turn);
            } else {
                rig.press(note, 0x0C, &format!("cue.{d}"));
                rig.press(note, 0x54, &format!("headphone.toggle.{d}"));
                rig.wheel(&[cc, 0x22, 0x43], &format!("jog.{d}"), BEND, 3.0, turn);
                assert_eq!(rig.play(&[note, 0x36, 127])[0], (format!("jog.touch.{d}"), PRESS, 1.0));
                rig.wheel(&[cc, 0x22, 0x41], &format!("jog.{d}"), SCRATCH, 1.0, turn);
                rig.wheel(&[cc, 0x22, 0x3E], &format!("jog.{d}"), SCRATCH, -2.0, turn);
                assert_eq!(rig.play(&[note, 0x36, 0])[0], (format!("jog.touch.{d}"), RELEASE, 0.0));
                rig.wheel(&[cc, 0x21, 0x3F], &format!("jog.bend.{d}"), BEND, -1.0, turn);
                let search = if ["DDJ-SB3", "DDJ-RB", "DDJ-RR", "DDJ-REV1"].contains(&device) { 0x1F } else { 0x29 };
                rig.wheel(&[cc, search, 0x41], &format!("jog.search.{d}"), SEARCH, 1.0, turn);
            }
            rig.wide(cc, 0x00, 0x20, &format!("tempo.{d}"));
            rig.wide(cc, 0x07, 0x27, &format!("high.{d}"));
            rig.wide(cc, 0x0B, 0x2B, &format!("mid.{d}"));
            rig.wide(cc, 0x0F, 0x2F, &format!("low.{d}"));
            rig.wide(cc, 0x13, 0x33, &format!("fader.{d}"));
            rig.wide(0xB6, 0x16 + deck, 0x36 + deck, &format!("filter.{d}"));
            if has(&rig, "trim.1") {
                rig.wide(cc, 0x04, 0x24, &format!("trim.{d}"));
            }
            if has(&rig, "load.1") {
                rig.press(0x96, 0x45 + deck, &format!("load.{d}"));
            }
            let (pads, clear, first) = match device {
                "DDJ-SB3" | "DDJ-RB" | "DDJ-RR" => (0x96 + deck, 0x96 + deck, 8),
                "DDJ-REV7" => (0x95 + 2 * deck, 0x95 + 2 * deck, 8),
                _ => (0x95 + 2 * deck, 0x96 + 2 * deck, 0),
            };
            for (n, letter) in "abcdefgh".chars().enumerate() {
                rig.press(pads, n as u8, &format!("hotcue.{letter}.{d}"));
                rig.press(clear, first + n as u8, &format!("hotcue.clear.{letter}.{d}"));
            }
            for (name, number) in [("play", 0x0B), ("cue", 0x0C), ("sync", 0x58)] {
                if name == "cue" && device == "DDJ-REV7" { continue }
                rig.values.borrow_mut().insert(command(&format!("{name}.{d}")), 1.0);
                assert!(rig.lamps().chunks(3).any(|part| part == [note, number, 127]), "{device} {name}.{d}");
                rig.values.borrow_mut().insert(command(&format!("{name}.{d}")), 0.0);
                assert_eq!(rig.lamps(), [note, number, 0], "{device} {name}.{d}");
            }
            rig.values.borrow_mut().insert(command(&format!("hotcue.c.{d}")), 1.0);
            assert_eq!(rig.lamps(), [pads, 2, 127], "{device}");
        }
        rig.wide(0xB6, 0x1F, 0x3F, "crossfader");
        if has(&rig, "browse") {
            assert_eq!(rig.one(&[0xB6, 0x40, 0x02]), ("browse".into(), STEP, 2.0));
            assert_eq!(rig.one(&[0xB6, 0x40, 0x7F]), ("browse".into(), STEP, -1.0));
        }
    }
}

#[test]
fn single_buttons_of_the_ddj_line() {
    let rows: [(&str, &[(u8, u8, &str)]); 9] = [
        ("DDJ-FLX4", &[(0x91, 0x10, "loop.in.2"), (0x91, 0x11, "loop.out.2"), (0x90, 0x4D, "loop.beats.4.1"), (0x90, 0x51, "memory.previous.1"), (0x96, 0x41, "browse.open")]),
        ("DDJ-400", &[(0x90, 0x4D, "reloop.1"), (0x91, 0x53, "memory.next.2"), (0x90, 0x14, "loop.beats.4.1")]),
        ("DDJ-SB3", &[(0x93, 0x14, "loop.4"), (0x90, 0x12, "loop.half.1"), (0x90, 0x13, "loop.double.1"), (0x92, 0x1A, "keylock.3")]),
        ("DDJ-1000", &[(0x92, 0x14, "loop.beats.4.3"), (0x90, 0x50, "reloop.1"), (0x90, 0x35, "quantize.1"), (0x90, 0x15, "slip.reverse.1"), (0x90, 0x38, "reverse.1"), (0x91, 0x65, "key.sync.2")]),
        ("DDJ-FLX10", &[(0x90, 0x0D, "stem.drums.1"), (0x91, 0x0E, "stem.vocals.2"), (0x90, 0x0F, "stem.music.1"), (0x90, 0x5E, "jump.back.1"), (0x90, 0x5F, "jump.forward.1")]),
        ("DDJ-REV7", &[(0x90, 0x39, "bend.slower.1"), (0x91, 0x3A, "bend.faster.2"), (0x90, 0x15, "slip.reverse.1"), (0x90, 0x14, "loop.1")]),
        ("DDJ-REV1", &[(0x90, 0x14, "loop.1"), (0x90, 0x12, "loop.half.1"), (0x96, 0x49, "load.4")]),
        ("DDJ-GRV6", &[(0x90, 0x40, "slip.1"), (0x90, 0x35, "quantize.1"), (0x90, 0x3D, "memory.set.1")]),
        ("DDJ-RR", &[(0x90, 0x40, "slip.1"), (0x90, 0x14, "loop.1"), (0x93, 0x10, "loop.in.4")]),
    ];
    for (device, list) in rows {
        let mut rig = rig(device);
        for (status, number, name) in list {
            rig.press(*status, *number, name);
        }
    }
}

#[test]
fn the_players_speak_as_their_lists_say() {
    for (device, turn, cue) in [("XDJ-AZ", 3000.0, [(0x95u8, 0x00u8), (0x95, 0x13), (0x95, 0x26), (0x95, 0x39), (0x99, 0x00), (0x99, 0x13), (0x99, 0x26), (0x99, 0x39)]),
        ("OPUS-QUAD", 3200.0, [(0x90, 0x08), (0x90, 0x0B), (0x90, 0x0D), (0x90, 0x0F), (0x90, 0x15), (0x90, 0x17), (0x90, 0x19), (0x90, 0x1B)])] {
        let mut rig = rig(device);
        for deck in 0..4u8 {
            let (note, cc, d, n) = (0x90 + deck, 0xB0 + deck, deck + 1, deck as usize);
            for (number, name) in [(0x00, "play"), (0x01, "cue"), (0x1F, "sync"), (0x1E, "master"), (0x11, "keylock"), (0x06, "loop.in"), (0x07, "loop.out"), (0x51, "load")] {
                rig.press(note, number, &format!("{name}.{d}"));
            }
            rig.play(&[note, 0x20, 127]);
            rig.wheel(&[cc, 0x22, 0x44], &format!("jog.{d}"), SCRATCH, 4.0, turn);
            rig.play(&[note, 0x20, 0]);
            rig.wheel(&[cc, 0x21, 0x3F], &format!("jog.bend.{d}"), BEND, -1.0, turn);
            rig.wide(cc, 0x00, 0x20, &format!("tempo.{d}"));
            for (list, name) in [([0x01, 0x06, 0x0C, 0x50], "trim"), ([0x02, 0x07, 0x0E, 0x51], "high"), ([0x03, 0x08, 0x0F, 0x5C], "mid"), ([0x04, 0x09, 0x15, 0x52], "low"), ([0x05, 0x0A, 0x16, 0x53], "filter"), ([0x11, 0x12, 0x13, 0x14], "fader")] {
                let start = if device == "XDJ-AZ" && name == "fader" { 1.0 } else { 0.0 };
                rig.slide(&[0xB4, list[n], 0], &format!("{name}.{d}"), start);
                rig.slide(&[0xB4, list[n], 127], &format!("{name}.{d}"), 1.0 - start);
            }
            rig.press(0xB4, 0x46 + deck, &format!("headphone.toggle.{d}"));
            for ((status, number), letter) in cue.into_iter().zip("abcdefgh".chars()) {
                rig.press(status + deck, number, &format!("hotcue.{letter}.{d}"));
            }
        }
        rig.slide(&[0xB4, 0x0B, 127], "crossfader", 1.0);
        assert_eq!(rig.one(&[0xB0, 0x4F, 0x7F]), ("browse".into(), STEP, -1.0));
    }
}

#[test]
fn hercules_numark_and_reloop_speak_as_measured() {
    for (device, _, _, turn) in DEVICES.into_iter().filter(|(name, ..)| name.contains("Inpulse")) {
        let mut rig = rig(device);
        for deck in 1..=2u8 {
            let (note, cc, pad) = (0x90 + deck, 0xB0 + deck, 0x95 + deck);
            for (number, name) in [(0x05, "sync"), (0x06, "cue"), (0x07, "play"), (0x0C, "headphone.toggle"), (0x0D, "load")] {
                rig.press(note, number, &format!("{name}.{deck}"));
            }
            rig.press(0x93 + deck, 0x06, &format!("start.{deck}"));
            rig.press(0x93 + deck, 0x08, &format!("jog.touch.{deck}"));
            rig.wheel(&[0xB3 + deck, 0x0A, 0x02], &format!("jog.search.{deck}"), SEARCH, 2.0, turn);
            rig.slide(&[cc, 0x08, 0, cc, 0x28, 0], &format!("tempo.{deck}"), 1.0);
            rig.slide(&[cc, 0x08, 127, cc, 0x28, 127], &format!("tempo.{deck}"), 0.0);
            rig.wheel(&[cc, 0x09, 0x7F], &format!("jog.bend.{deck}"), BEND, -1.0, turn);
            rig.play(&[note, 0x08, 127]);
            rig.wheel(&[cc, 0x0A, 0x01], &format!("jog.{deck}"), SCRATCH, 1.0, turn);
            rig.play(&[note, 0x08, 0]);
            rig.press(pad, 0x03, &format!("hotcue.d.{deck}"));
            rig.press(pad, 0x0B, &format!("hotcue.clear.d.{deck}"));
            if device.contains("500") {
                assert!(rig.unit.plan.controls.iter().any(|c| c.on == Key::Note(deck, 4) && c.goal == Goal::Layer("shift".into())));
                rig.wide(cc, 0x00, 0x20, &format!("fader.{deck}"));
                assert_eq!(rig.one(&[cc, 0x0E, 0x01]), (format!("loop.size.{deck}"), STEP, 1.0));
            } else {
                rig.slide(&[cc, 0x00, 127], &format!("fader.{deck}"), 1.0);
            }
        }
        rig.slide(&[0xB0, 0x00, 0], "crossfader", 0.0);
        assert_eq!(rig.one(&[0xB0, 0x01, 0x01]), ("browse".into(), STEP, 1.0));
    }
    for (device, decks) in [("MixTrack Pro FX", 2u8), ("MixTrack Platinum FX", 4)] {
        let mut rig = rig(device);
        for deck in 0..decks {
            let (note, cc, pad, d) = (0x90 + deck, 0xB0 + deck, 0x94 + deck, deck + 1);
            for (status, number, name) in [(note, 0x00, "play"), (note, 0x01, "cue"), (note, 0x05, "start"), (note, 0x02, "sync"), (note, 0x1B, "headphone.toggle"), (0x9F, 0x02 + deck, "load"), (pad, 0x14, "hotcue.a"), (pad, 0x23, "hotcue.clear.h"), (pad, 0x40, "loop")] {
                rig.press(status, number, &format!("{name}.{d}"));
            }
            rig.wide(cc, 0x09, 0x29, &format!("tempo.{d}"));
            rig.play(&[note, 0x06, 127]);
            rig.wheel(&[cc, 0x06, 0x7E], &format!("jog.{d}"), SCRATCH, -2.0, 1024.0);
            rig.play(&[note, 0x06, 0]);
            for (number, name) in [(0x16, "trim"), (0x17, "high"), (0x18, "mid"), (0x19, "low"), (0x1A, "filter"), (0x1C, "fader")] {
                rig.slide(&[cc, number, 127], &format!("{name}.{d}"), 1.0);
            }
        }
        rig.slide(&[0xBF, 0x08, 127], "crossfader", 1.0);
    }
    let mut party = rig("Party Mix");
    party.press(0x91, 0x00, "play.2");
    party.press(0x95, 0x17, "hotcue.d.2");
    party.play(&[0x95, 0x0B, 127, 0x85, 0x0B, 0]);
    party.press(0x95, 0x14, "loop.beats.4.2");
    party.press(0x94, 0x14, "hotcue.a.1");
    party.play(&[0x95, 0x00, 127, 0x85, 0x00, 0]);
    party.press(0x95, 0x14, "hotcue.a.2");
    party.slide(&[0xB0, 0x09, 0], "tempo.1", 1.0);
    party.slide(&[0xB0, 0x17, 127], "trim.1", 1.0);
    party.slide(&[0xB0, 0x18, 127], "high.1", 1.0);
    party.wheel(&[0xB0, 0x06, 0x01], "jog.bend.1", BEND, 1.0, 340.0);
    for device in ["Reloop Ready", "Reloop Buddy"] {
        let mut rig = rig(device);
        if device == "Reloop Ready" {
            assert!(rig.unit.plan.controls.iter().any(|c| c.on == Key::Note(14, 0) && c.goal == Goal::Layer("shift".into())));
        }
        for deck in 0..2u8 {
            let (note, cc, d) = (0x90 + deck, 0xB0 + deck, deck + 1);
            rig.press(note, 0x00, &format!("play.{d}"));
            rig.press(0x9E, 0x02 + deck, &format!("load.{d}"));
            rig.press(0x94 + deck, 0x1C, &format!("hotcue.clear.a.{d}"));
            for (high, low, part) in [(0, 0, 0.0), (4, 0, 0.5), (7, 127, 1.0)] {
                rig.slide(&[cc, 0x09, high, cc, 0x3F, low], &format!("tempo.{d}"), part);
            }
            rig.play(&[note, 0x06, 127]);
            rig.wheel(&[cc, 0x06, 0x05], &format!("jog.{d}"), SCRATCH, 5.0, 300.0);
            rig.play(&[note, 0x06, 0]);
            assert_eq!(rig.one(&[0xB4 + deck, 0x34, 0x7F]), (format!("loop.size.{d}"), STEP, -1.0));
        }
    }
}

#[test]
fn the_lc6000_and_the_s3_speak_as_listed() {
    let mut deck = rig("LC6000 PRIME");
    deck.press(0x90, 0x01, "play.1");
    deck.press(0x90, 0x02, "cue.1");
    deck.press(0x90, 0x27, "hotcue.h.1");
    let shifted = deck.play(&[0x90, 0x1A, 127, 0x90, 0x20, 127, 0x90, 0x20, 0, 0x90, 0x1A, 0]);
    assert!(shifted.iter().all(|act| act.0 == "hotcue.clear.a.1") && shifted.len() == 2, "{shifted:?}");
    deck.wide(0xB0, 0x08, 0x28, "tempo.1");
    deck.play(&[0x90, 0x28, 127]);
    deck.wheel(&[0xB0, 0x37, 0x00, 0xB0, 0x36, 0x05], "jog.1", SCRATCH, 5.0, 3000.0);
    deck.wheel(&[0xB0, 0x37, 0x01, 0xB0, 0x36, 0x02], "jog.1", SCRATCH, 130.0, 3000.0);
    deck.wheel(&[0xB0, 0x37, 0x7F, 0xB0, 0x36, 0x7B], "jog.1", SCRATCH, -5.0, 3000.0);
    assert!(deck.play(&[0xB0, 0x36, 1, 0xB0, 0x37, 1, 0xB0, 0x37, 2]).is_empty());
    let mut acts = vec![];
    Desk::new(&mut acts, &|_, _| f64::NAN, 1, 4).flush(&mut deck.unit, 10);
    assert!(acts.is_empty() && !Desk::half_read(&deck.unit));
    deck.wheel(&[0xB0, 0x37, 0, 0xB0, 0x36, 1], "jog.1", SCRATCH, 1.0, 3000.0);
    let mut s3 = rig("NI Traktor Kontrol S3");
    s3.press(0x91, 0x01, "play.1");
    s3.press(0x93, 0x01, "play.2");
    s3.play(&[0x93, 0x14, 127]);
    s3.wheel(&[0xB3, 0x1E, 65], "jog.2", SCRATCH, 1.0, 512.0);
    s3.play(&[0x83, 0x14, 0]);
    s3.wheel(&[0xB3, 0x1E, 63], "jog.2", BEND, -1.0, 512.0);
    s3.wheel(&[0xB2, 0x1E, 66], "jog.search.1", SEARCH, 2.0, 512.0);
    assert!(s3.lamps().is_empty());
    s3.press(0x9A, 0x02, "headphone.toggle.2");
    s3.slide(&[0xB3, 0x2A, 0], "tempo.2", 1.0);
    s3.slide(&[0xBD, 0x01, 127], "crossfader", 1.0);
    assert_eq!(s3.one(&[0xB1, 0x19, 0x41]), ("browse".into(), STEP, 1.0));
}

#[test]
fn a_short_range_reaches_both_ends() {
    let text = r#"{"schema":1,"name":"t","controls":[{"on":"cc 1 9+63","do":"tempo.1","range":1023},{"on":"cc 1 1+33","do":"fader.1","range":16352}]}"#;
    let plan = Plan::read(text.as_bytes()).unwrap();
    assert!(plan.stray.is_empty());
    assert_eq!(Plan::read(plan.write().as_bytes()).unwrap(), plan);
    let mut rig = Rig::new(plan.clone());
    rig.slide(&[0xB0, 9, 7, 0xB0, 63, 127], "tempo.1", 1.0);
    rig.slide(&[0xB0, 9, 4, 0xB0, 63, 0], "tempo.1", 0.5);
    let steps: Vec<f64> = (0..1024u16).map(|n| rig.play(&[0xB0, 9, (n >> 7) as u8, 0xB0, 63, (n & 127) as u8])[0].2).collect();
    assert!(steps.windows(2).all(|pair| pair[1] > pair[0]) && steps[0] == 0.0 && steps[1023] == 1.0);
    rig.slide(&[0xB0, 1, 127, 0xB0, 33, 96], "fader.1", 1.0);
    let mut kept = plan;
    kept.bind(Control::new(Key::Fine(0, 9, 63), goal("tempo.2").unwrap()));
    assert_eq!(kept.controls.iter().find(|c| c.on == Key::Fine(0, 9, 63)).unwrap().range, 1023);
    for bad in [r#""range":100"#, r#""range":20000"#, r#""range":"a""#] {
        assert_eq!(Plan::read(format!(r#"{{"schema":1,"name":"t","controls":[{{"on":"cc 1 9+63","do":"tempo.1",{bad}}}]}}"#).as_bytes()).unwrap().stray.len(), 1, "{bad}");
    }
}

const HEAD: &str = "@file,1,Test Desk\r\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\r\n";

fn told(plan: &Plan) -> Vec<String> {
    plan.controls.iter().map(|c| format!("{} = {}{}", c.on.write(), spell(&c.goal), c.layer.as_ref().map_or(String::new(), |name| format!(" {name}")))).collect()
}

fn sheet(rows: &str) -> Vec<String> {
    told(&rekordbox(format!("{HEAD}{rows}").as_bytes(), Some(900.0)).unwrap().plan)
}

#[test]
fn resting_rows_are_read_only_where_they_belong() {
    let rows = "PlayPause,PlayPause,Button,900B,0,1,,,900B,0,1,,,Fast,Play\r\n#Cue,Cue,Button,900C,0,1,,,,,,,,,off\r\n#JogScratch,JogRotate,JogRotate,B022,0,1,,,,,,,,RO,Scratch\r\n\
#JogTouch,JogTouch,Button,9036,0,1,,,,,,,,,Touch\r\n#JogPitchBend,JogRotate,JogRotate,B00B,0,1,,,,,,,,RO,Bend\r\n#ChannelFader,ChannelFader,KnobSliderHiRes,B013,0,1,,,,,,,,,Fader\r\n\
#CrossFader,CrossFader,KnobSliderHiRes,B61F,,,,,,,,,,,Cross\r\nEQHigh,EQHigh,KnobSlider,B00B,0,1,,,,,,,,,High\r\n";
    assert_eq!(sheet(rows), [
        "note 1 11 = play.1", "note 2 11 = play.2", "cc 1 11 = high.1", "cc 2 11 = high.2", "cc 1 34 = jog.1", "cc 2 34 = jog.2", "note 1 54 = jog.touch.1", "note 2 54 = jog.touch.2",
        "cc 1 19+51 = fader.1", "cc 2 19+51 = fader.2", "cc 7 31+63 = crossfader",
    ]);
    let both = "JogScratch,JogRotate,JogRotate,B022,0,1,,,,,,,,RO,Scratch\r\n#JogScratch,JogRotate,JogRotate,B023,0,1,,,,,,,,RO,Old\r\n";
    assert_eq!(sheet(both), ["cc 1 34 = jog.1", "cc 2 34 = jog.2"]);
    let partial = "JogScratch,JogRotate,JogRotate,B022,0,,,,,,,,,RO,Turn\n#JogScratch,JogRotate,JogRotate,B023,0,1,,,,,,,,RO,Turn\n";
    assert_eq!(sheet(partial), ["cc 1 34 = jog.1", "cc 2 35 = jog.2"]);
    let low = "TempoSlider,TempoSlider,KnobSliderHiRes,B000,0,1,,,,,,,,,Tempo\n#JogScratch,JogRotate,JogRotate,B020,0,1,,,,,,,,RO,Turn\n";
    assert_eq!(sheet(low), ["cc 1 0+32 = tempo.1", "cc 2 0+32 = tempo.2"]);
}

#[test]
fn numbered_pad_modes_are_read_by_their_note() {
    let rows = "PAD1_PadMode1,PAD1,Pad,9700,0,2,,,9700,0,2,,,Fast,HOT CUE A\r\nPAD1_PadMode1+Shift,PAD1+Shift,Pad,9800,0,2,,,,,,,,Fast,Delete HOT CUE A\r\nPAD8_PadMode1,PAD8,Pad,9707,0,2,,,,,,,,Fast;Dual,HOT CUE H\r\n\
PAD2_PadMode1,PAD2,Pad,9701,0,2,,,,,,,,Fast,\r\nPAD1_PadMode2,PAD1,Pad,9710,0,2,,,,,,,,Fast,PAD FX\r\n";
    assert_eq!(sheet(rows), [
        "note 8 0 = hotcue.a.1", "note 10 0 = hotcue.a.2", "note 9 0 = hotcue.clear.a.1", "note 11 0 = hotcue.clear.a.2", "note 8 7 = hotcue.h.1", "note 10 7 = hotcue.h.2",
    ]);
}

fn small(info: &str, rows: &[(&str, u8, u8, u8)]) -> Vec<u8> {
    let rows: String = rows.iter().map(|(path, kind, channel, number)| format!(
        "<dict><key>keyPath</key><string>{path}</string><key>midiMessageType</key><integer>{kind}</integer><key>midiChannel</key><integer>{channel}</integer><key>midiData</key><integer>{number}</integer></dict>")).collect();
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>endpointName</key><string>Test Desk</string>{info}<key>controls</key><array>{rows}</array></dict></plist>").into_bytes()
}

#[test]
fn a_ten_bit_fader_keeps_its_low_half() {
    let offset = |most: u16| format!("<key>userInfo</key><dict><key>highResDataOffset</key><integer>54</integer><key>highResMax</key><integer>{most}</integer><key>highResControls</key><array><array><integer>63</integer></array><array><integer>63</integer></array></array></dict>");
    let rows = [("turntable1.speed", 3, 0, 9), ("turntable2.speed", 3, 1, 9)];
    let plan = djay(&small(&offset(1023), &rows), "Test Desk").unwrap().plan;
    for value in ["<real>1023.0</real>", "<string>1023</string>"] {
        let info = offset(1023).replace("<integer>1023</integer>", value);
        assert_eq!(djay(&small(&info, &rows), "Test Desk").unwrap().plan, plan);
    }
    assert_eq!(told(&plan), ["cc 1 9+63 = tempo.1", "cc 2 9+63 = tempo.2"]);
    assert!(plan.controls.iter().all(|c| c.range == 1023));
    let mut rig = Rig::new(plan);
    rig.slide(&[0xB0, 9, 7, 0xB0, 63, 127], "tempo.1", 1.0);
    let seven = djay(&small(&offset(127), &rows), "Test Desk").unwrap().plan;
    assert_eq!(told(&seven), ["cc 1 9 = tempo.1", "cc 2 9 = tempo.2"]);
    let whole = djay(&small(&offset(16383), &rows), "Test Desk").unwrap().plan;
    assert!(whole.controls.iter().all(|c| c.range == WHOLE && matches!(c.on, Key::Fine(..))));
}

#[test]
fn what_one_source_lacks_comes_from_the_other() {
    let read = |rows: &str| rekordbox(format!("{HEAD}{rows}").as_bytes(), None).unwrap().plan;
    let first = read("PlayPause,PlayPause,Button,900B,0,1,,,,,,,,,Play\r\nLoopIn,LoopIn,Button,9010,0,1,,,,,,,,,In\r\nMasterTempo,MasterTempo,Button,900C,0,1,,,,,,,,,Key lock on the cue button\r\n");
    let other = djay(&small("", &[("turntable1.playPause", 1, 0, 60), ("turntable1.gotoZero", 1, 0, 61), ("turntable1.cueOrJumpIfAlreadySet1", 1, 7, 0), ("turntable1.scratchingMode", 1, 0, 54), ("mixer.lineVolume1", 3, 0, 19), ("turntable1.keyLockActive", 1, 0, 62), ("mixer.crossfade", 3, 6, 31), ("mixer.lineVolume2", 1, 0, 11)]), "Test Desk").unwrap().plan;
    let mut one = first.clone();
    mend(&mut one, &other);
    let list = told(&one);
    for row in ["note 1 11 = play.1", "note 2 11 = play.2", "note 1 16 = loop.in.1", "note 8 0 = hotcue.a.1"] {
        assert!(list.iter().any(|have| have == row), "{row} {list:?}");
    }
    assert!(list.iter().any(|row| row.ends_with("= fader.1")) && list.iter().any(|row| row.ends_with("= crossfader")), "{list:?}");
    assert!(!list.iter().any(|row| row.starts_with("note 1 60") || row.starts_with("note 1 61")), "{list:?}");
    let mut back = other.clone();
    mend(&mut back, &first);
    let list = told(&back);
    assert!(list.contains(&"note 1 60 = play.1".into()) && !list.contains(&"note 1 11 = play.1".into()) && list.contains(&"note 2 11 = play.2".into()) && list.contains(&"note 1 16 = loop.in.1".into()), "{list:?}");
    for plan in [&one, &back] {
        for control in &plan.controls {
            assert!(plan.clashes(control).is_empty(), "{control:?}");
        }
    }
    let mut same = one.clone();
    mend(&mut same, &one);
    assert_eq!(same, one);
}

#[test]
fn a_core_control_takes_the_place_of_a_lesser_one() {
    let plan = |rows: &str| Plan::read(format!(r#"{{"schema":1,"name":"t","controls":[{rows}]}}"#).as_bytes()).unwrap();
    let mut one = plan(r#"{"on":"note 1 12","do":"keylock.1"},{"on":"note 1 11","do":"play.1"}"#);
    mend(&mut one, &plan(r#"{"on":"note 1 12","do":"cue.1"},{"on":"note 1 11","do":"sync.1"},{"on":"note 1 13","do":"hotcue.a.1","layer":"shift"}"#));
    assert_eq!(told(&one), ["note 1 11 = play.1", "note 1 12 = cue.1"]);
    mend(&mut one, &plan(r#"{"on":"note 1 63","do":"layer.shift"},{"on":"note 1 13","do":"hotcue.a.1","layer":"shift"}"#));
    assert_eq!(told(&one), ["note 1 11 = play.1", "note 1 12 = cue.1", "note 1 63 = layer.shift", "note 1 13 = hotcue.a.1 shift"]);
}

#[test]
fn extras_from_an_installed_app_never_move_ours() {
    let plan = |rows: &str| Plan::read(format!(r#"{{"schema":1,"name":"t","controls":[{rows}]}}"#).as_bytes()).unwrap();
    let mut ours = plan(r#"{"on":"note 1 11","do":"play.1"},{"on":"cc 1 0+32","do":"tempo.1"}"#);
    widen(&mut ours, &plan(r#"{"on":"note 1 90","do":"play.1"},{"on":"note 1 11","do":"slip.1"},{"on":"cc 1 32","do":"effect.amount.1"},{"on":"note 1 40","do":"slip.1"},{"on":"cc 1 5","do":"effect.amount.1"}"#));
    assert_eq!(told(&ours), ["note 1 11 = play.1", "cc 1 0+32 = tempo.1", "note 1 40 = slip.1", "cc 1 5 = effect.amount.1"]);
}

#[test]
fn a_unit_of_the_next_mark_is_another_device() {
    for (word, device, same) in [("DJControl Inpulse 200", "DJControl Inpulse 200 Mk3", false), ("DJControl Inpulse 200", "DJControl Inpulse 200 MIDI 1", true), ("Party Mix", "Numark Party Mix III", false), ("Party Mix", "Party Mix MIDI", true),
        ("DDJ-400", "PIONEER DDJ-400", true), ("DDJ-1000", "DDJ-1000SRT", false), ("Desk MK2", "Desk MK2 MIDI", true)] {
        assert_eq!(fits(word, device).is_some(), same, "{word} / {device}");
    }
}

#[test]
fn plain_and_prime_layouts_replay_without_a_store() {
    let mut plain = Rig::new(shelf().find("generic").unwrap().plan.clone());
    plain.press(0x90, 1, "play.1");
    plain.wide(0xB1, 1, 33, "tempo.2");
    plain.press(0x91, 43, "hotcue.h.2");
    let mut prime = rig("PRIME GO+");
    for d in 1..=2 {
        let (note, cc) = (0x91 + d, 0xB1 + d);
        prime.press(note, 10, &format!("play.{d}"));
        prime.press(note, 9, &format!("cue.{d}"));
        prime.press(note, 8, &format!("sync.{d}"));
        prime.press(note, 39, &format!("loop.{d}"));
        prime.slide(&[cc, 31, 0, cc, 75, 0], &format!("tempo.{d}"), 1.0);
        prime.slide(&[cc, 31, 127, cc, 75, 127], &format!("tempo.{d}"), 0.0);
        prime.play(&[note, 33, 127]);
        assert!(prime.play(&[cc, 77, 126]).is_empty());
        prime.wheel(&[cc, 77, 2], &format!("jog.{d}"), SCRATCH, 4.0, 2939.0);
        prime.play(&[note, 33, 0]);
        prime.wheel(&[cc, 77, 127], &format!("jog.{d}"), BEND, -3.0, 2939.0);
    }
}

#[test]
fn documented_ddj_layers_loops_and_lights() {
    for (name, decks, key) in [("DDJ-FLX4", 2, 0x4D), ("DDJ-400", 2, 0x14), ("DDJ-1000", 4, 0x14), ("DDJ-FLX10", 4, 0x14)] {
        let mut r = rig(name);
        for d in 1..=decks {
            let note = 0x8F + d;
            for (n, word) in [(0x10, "loop.in"), (0x11, "loop.out"), (key, "loop.beats.4")] {
                r.press(note, n, &format!("{word}.{d}"));
            }
            assert!(r.play(&[note, 0x3F, 127]).is_empty());
            assert!(r.unit.plan.controls.iter().any(|c| c.on == Key::Note(d - 1, 0x3F) && c.goal == Goal::Layer("shift".into())));
            r.press(0x96 + 2 * d, 7, &format!("hotcue.clear.h.{d}"));
            r.play(&[note - 16, 0x3F, 0]);
            r.lamps();
            for (n, letter) in "abcdefgh".chars().enumerate() {
                let cmd = command(&format!("hotcue.{letter}.{d}"));
                r.values.borrow_mut().insert(cmd, 1.0);
                assert_eq!(r.lamps(), [0x95 + 2 * d, n as u8, 127]);
                r.values.borrow_mut().insert(cmd, 0.0);
                assert_eq!(r.lamps(), [0x95 + 2 * d, n as u8, 0]);
            }
            r.values.borrow_mut().insert(command(&format!("loop.beats.4.{d}")), 1.0);
            if decks == 4 {
                assert_eq!(r.lamps(), [note, key, 127]);
            } else {
                assert!(r.lamps().is_empty());
            }
        }
        r.wide(0xB6, 12, 44, "headphone.mix");
        r.wide(0xB6, 13, 45, "headphone.level");
    }
    let mut flx = rig("DDJ-FLX2");
    flx.press(0x97, 0x60, "loop.beats.quarter.1");
    flx.press(0x99, 0x67, "loop.beats.32.2");
}

#[test]
fn fine_tempo_has_no_missing_steps_at_center() {
    let mut deck = rig("DDJ-FLX4");
    let mut last = -1.0;
    for value in 0..=WHOLE {
        let (_, gesture, next) = deck.one(&[0xB0, 0, (value >> 7) as u8, 0xB0, 32, (value & 127) as u8]);
        assert!(gesture == VALUE && next > last && next <= 1.0, "{value} {next}");
        last = next;
    }
    assert_eq!(last, 1.0);
}

#[test]
fn partial_banks_and_loop_pairs_can_be_completed() {
    let mut ours = Plan::read(br#"{"schema":1,"name":"Test","controls":[{"on":"note 8 0","do":"hotcue.a.1"},{"on":"note 1 16","do":"loop.in.1"}]}"#).unwrap();
    let other = Plan::read(br#"{"schema":1,"name":"Test","controls":[{"on":"note 8 3","do":"hotcue.a.1"},{"on":"note 8 1","do":"hotcue.b.1"},{"on":"note 1 17","do":"loop.out.1"}]}"#).unwrap();
    mend(&mut ours, &other);
    assert_eq!(told(&ours), ["note 8 0 = hotcue.a.1", "note 1 16 = loop.in.1", "note 8 1 = hotcue.b.1", "note 1 17 = loop.out.1"]);
    let numbered = sheet("PAD2_PadMode3,PAD2,Pad,9701,0,,,,9701,0,,,,Fast,HOT CUE2\n");
    assert_eq!(numbered, ["note 8 1 = hotcue.b.1"]);
}
