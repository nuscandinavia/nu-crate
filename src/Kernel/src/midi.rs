mod borrow;
mod desk;
mod learn;
mod plan;
mod port;
#[cfg(test)]
mod trial;
#[cfg(test)]
mod trial_gear;
#[cfg(test)]
mod trial_loops;
mod wheel;
mod wire;

use desk::{dark, Act, Desk, Last, Learning, Unit};
use learn::Stage;
use plan::{commands, goal, label, spell, Control, Key, Plan, Shelf};
use port::INBOX;
use serde_json::{json, Value as V};
use std::collections::HashMap;
use std::ffi::{c_void, OsStr};
use std::io::{self, ErrorKind};
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use wire::Event;

type Wake = extern "C" fn(*mut c_void);
type Read = extern "C" fn(*mut c_void, u16, u8) -> f64;

const AGAIN: u32 = 1;
const DEVICES: u32 = 2;
const LEARNED: u32 = 4;
const HEARD: u32 = 8;
const LOST: u32 = 16;
const USED: u32 = 32;
const BATCH: usize = 4096;
const FEWEST: f64 = 24.0;
const UNKNOWN: &str = "Unknown controller · generic layout · corrections below with Learn";

struct Want {
    uid: i32,
    id: String,
    turn: Option<(Key, f64)>,
    feel: u8,
}

#[derive(Default)]
struct Center {
    shelf: Shelf,
    units: Vec<Unit>,
    ports: u16,
    acts: Vec<Act>,
    owed: Vec<Act>,
    learning: Option<(String, Learning)>,
    measuring: Option<(i32, HashMap<Key, f64>)>,
    last: Option<Last>,
    reply: Vec<u8>,
    value: Option<Read>,
    context: usize,
}

static CENTER: Mutex<Option<Center>> = Mutex::new(None);

pub(crate) fn buttons() -> impl Iterator<Item = &'static plan::Command> {
    commands().iter().filter(|command| command.shape == plan::Shape::Button)
}

fn blank(_: u16, _: u8) -> f64 {
    f64::NAN
}

fn sorry(error: &io::Error) -> &'static str {
    match error.kind() {
        ErrorKind::InvalidData => "That file is not a controller mapping.",
        ErrorKind::Unsupported => "That mapping was made by a newer NU CRATE.",
        ErrorKind::NotFound => "The file was not found.",
        ErrorKind::PermissionDenied => "The file could not be opened.",
        ErrorKind::StorageFull => "The disk is full.",
        _ => "The mapping could not be saved.",
    }
}

impl Center {
    fn drain(&mut self, active: u8, decks: u8) -> u32 {
        INBOX.settle();
        let mut flags = if INBOX.changed() { DEVICES } else { 0 };
        self.acts.clear();
        self.acts.append(&mut self.owed);
        let (read, context) = (self.value, self.context);
        let value = |command: u16, deck: u8| read.map_or(f64::NAN, |read| read(context as *mut c_void, command, deck));
        let mut desk = Desk::new(&mut self.acts, &value, active, decks);
        if INBOX.lost() {
            flags |= LOST;
            for unit in &mut self.units {
                desk.free(unit, port::now());
            }
        }
        let mut count = 0;
        while count < BATCH {
            let Some(event) = INBOX.pop() else { break };
            count += 1;
            let Some(unit) = self.units.iter_mut().find(|unit| unit.port == event.port) else { continue };
            if let Some((_, sums)) = self.measuring.as_mut().filter(|(uid, _)| *uid == unit.uid) {
                if let Some((key, by)) = unit.measure(&event) {
                    *sums.entry(key).or_default() += by;
                }
            } else if let Some((_, learning)) = &mut self.learning {
                let before = learning.session.stage;
                if learning.feed(unit, &event) || learning.session.stage != before {
                    flags |= LEARNED;
                }
                self.last = plainly(unit.port, &event).or(self.last);
                flags |= HEARD;
            } else if let Some(last) = desk.feed(unit, &event) {
                self.last = Some(last);
                flags |= HEARD;
                if last.control.is_some() && !last.waiting && !std::mem::replace(&mut unit.used, true) {
                    flags |= USED;
                }
            }
        }
        if count == BATCH {
            flags |= AGAIN;
        }
        for unit in &mut self.units {
            if Desk::half_read(unit) {
                if count == 0 {
                    self.last = desk.flush(unit, port::now()).or(self.last);
                    flags |= HEARD;
                } else {
                    flags |= AGAIN;
                }
            }
        }
        flags
    }

    fn lights(&mut self, active: u8, decks: u8) {
        let (read, context) = (self.value, self.context);
        let value = |command: u16, deck: u8| read.map_or(f64::NAN, |read| read(context as *mut c_void, command, deck));
        for unit in &mut self.units {
            let bytes = Desk::new(&mut vec![], &value, active, decks).lights(unit);
            give(unit.uid, &bytes);
        }
    }

    fn close(&mut self, uids: impl Fn(i32) -> bool) {
        let owed = &mut self.owed;
        self.units.retain_mut(|unit| {
            if !uids(unit.uid) {
                return true;
            }
            Desk::new(owed, &blank, 1, 1).free(unit, port::now());
            give(unit.uid, &dark(unit));
            false
        });
    }

    fn power(&mut self, on: bool) {
        if !on {
            (self.learning, self.measuring) = (None, None);
            self.close(|_| true);
            self.last = None;
        }
        port::power(on);
    }

    fn connect(&mut self, list: &[Want]) {
        let stay: Vec<i32> = self.units.iter().filter(|unit| list.iter().any(|want| want.uid == unit.uid && want.id == unit.mapping)).map(|unit| unit.uid).collect();
        self.close(|uid| !stay.contains(&uid));
        let found = port::found();
        for Want { uid, id, turn, feel } in list {
            let lights = found.iter().any(|device| device.uid == *uid && device.lights);
            if let Some(unit) = self.units.iter_mut().find(|unit| unit.uid == *uid) {
                unit.tune(*turn, *feel);
                unit.lights = lights;
                continue;
            }
            let Some(entry) = self.shelf.find(id) else { continue };
            self.ports = self.ports.checked_add(1).unwrap_or(1);
            let mut unit = Unit::new(self.ports, *uid, id.clone(), entry.plan.clone(), lights);
            unit.tune(*turn, *feel);
            self.units.push(unit);
        }
        port::wanted(self.units.iter().map(|unit| (unit.uid, unit.port)).collect());
    }

    fn renew(&mut self) {
        let owed = &mut self.owed;
        for unit in &mut self.units {
            if let Some(entry) = self.shelf.find(&unit.mapping).filter(|entry| entry.plan != unit.plan) {
                Desk::new(owed, &blank, 1, 1).adopt(unit, entry.plan.clone(), port::now());
            }
        }
        self.last = None;
    }

    fn change(&mut self, id: &str, edit: impl FnOnce(&mut Plan) -> bool) -> io::Result<()> {
        let mut plan = self.shelf.find(id).ok_or(ErrorKind::NotFound)?.plan.clone();
        if edit(&mut plan) {
            self.shelf.save(id, plan)?;
            self.renew();
        }
        Ok(())
    }

    fn bind(&mut self) -> io::Result<()> {
        let Some((id, Some((_, control)))) = self.learning.as_ref().map(|(id, learning)| (id.clone(), learning.found.clone())) else { return Ok(()) };
        self.learning = None;
        self.change(&id, |plan| {
            plan.bind(control);
            true
        })
    }

    fn learning(&self) -> V {
        let Some((id, learning)) = &self.learning else { return json!({"stage": "off"}) };
        let what = json!({"id": id, "command": spell(&learning.goal), "layer": learning.layer});
        let mut out = match &learning.found {
            None => json!({"stage": match learning.session.stage { Stage::Move => "move", Stage::Right => "right", Stage::Left => "left" }}),
            Some((_, control)) => {
                let plan = self.shelf.find(id).map(|entry| &entry.plan);
                let clash: Vec<V> = plan.into_iter().flat_map(|plan| plan.clashes(control).into_iter().map(|n| label(&plan.controls[n].goal).into())).collect();
                json!({"stage": if clash.is_empty() { "found" } else { "clash" }, "control": control.show(), "clash": clash})
            }
        };
        out["for"] = what;
        out
    }

    fn mapping(&self, id: &str) -> io::Result<V> {
        let entry = self.shelf.find(id).ok_or(ErrorKind::NotFound)?;
        Ok(json!({
            "id": entry.id, "name": entry.plan.name, "about": entry.plan.about, "builtin": entry.builtin.is_some(), "own": entry.own, "from": entry.from, "unknown": entry.unknown,
            "stray": entry.plan.stray.len(), "controls": entry.plan.controls.iter().map(Control::show).collect::<Vec<_>>(),
        }))
    }

    fn ask(&mut self, ask: &V) -> io::Result<V> {
        let text = |field: &str| ask[field].as_str().unwrap_or_default();
        let id = text("id");
        match text("ask") {
            "commands" => return Ok(commands().iter().map(|c| json!({"name": c.name, "label": c.label, "group": c.group, "shape": c.shape.word(), "deck": c.deck})).collect()),
            "devices" => {
                let found = port::found();
                let mut fresh = false;
                for device in &found {
                    fresh |= self.shelf.lend(&device.name, device.usb);
                }
                let devices: Vec<V> = found.iter().map(|device| {
                    let unit = self.units.iter().find(|unit| unit.uid == device.uid);
                    json!({"uid": device.uid, "name": device.name, "mapping": unit.map(|unit| &unit.mapping), "suggest": self.shelf.suggest(&device.name, device.usb).map(|entry| &entry.id)})
                }).collect();
                return Ok(json!({"devices": devices, "fresh": fresh, "open": port::open(), "trouble": port::trouble()}));
            }
            "connect" => {
                let list: Vec<Want> = ask["devices"].as_array().into_iter().flatten().filter_map(|row| Some(Want {
                    uid: row["uid"].as_i64()? as i32,
                    id: row["mapping"].as_str()?.into(),
                    turn: row["on"].as_str().and_then(Key::read).zip(row["turn"].as_f64().filter(|turn| (FEWEST..=1e6).contains(turn))),
                    feel: row["feel"].as_u64().filter(|feel| *feel < 3).unwrap_or(1) as u8,
                })).collect();
                self.connect(&list);
            }
            "used" => {
                return Ok(self.units.iter().filter(|unit| unit.used).map(|unit| json!({"uid": unit.uid, "mapping": unit.mapping})).collect());
            }
            "keep" => {
                self.shelf.keep(id, text("name"))?;
            }
            "measure" => {
                let uid = ask["uid"].as_i64().and_then(|uid| self.units.iter_mut().find(|unit| i64::from(unit.uid) == uid)).ok_or(ErrorKind::NotFound)?;
                Desk::new(&mut self.owed, &blank, 1, 1).free(uid, port::now());
                self.measuring = Some((uid.uid, HashMap::new()));
            }
            "measured" => {
                let best = self.measuring.take().and_then(|(_, sums)| sums.into_iter().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())));
                return Ok(match best.filter(|(_, sum)| sum.abs() >= FEWEST) {
                    Some((on, sum)) => json!({"on": on.write(), "turn": sum.abs()}),
                    None => json!({}),
                });
            }
            "mappings" => {
                let list: Vec<V> = self.shelf.entries.iter()
                    .map(|entry| json!({"id": entry.id, "name": entry.plan.name, "about": entry.plan.about, "builtin": entry.builtin.is_some(), "own": entry.own, "from": entry.from})).collect();
                let notes = std::mem::take(&mut self.shelf.notes);
                return Ok(json!({"mappings": list, "notes": notes, "undo": self.shelf.undoable()}));
            }
            "mapping" => return self.mapping(id),
            "last" => return Ok(self.last_text()),
            "learn" => {
                let port = ask["uid"].as_i64().and_then(|uid| self.units.iter().find(|unit| i64::from(unit.uid) == uid)).map(|unit| unit.port);
                let learning = Learning::new(port, text("command"), ask["layer"].as_str().map(Into::into)).ok_or(ErrorKind::InvalidInput)?;
                let owed = &mut self.owed;
                for unit in &mut self.units {
                    Desk::new(owed, &blank, 1, 1).free(unit, port::now());
                }
                self.learning = Some((id.into(), learning));
                return Ok(self.learning());
            }
            "learning" => return Ok(self.learning()),
            "stop" => self.learning = None,
            "bind" => self.bind()?,
            "unbind" => {
                let (goal, layer) = (goal(text("command")), ask["layer"].as_str());
                self.change(id, |plan| {
                    let count = plan.controls.len();
                    plan.controls.retain(|control| Some(&control.goal) != goal.as_ref() || control.layer.as_deref() != layer);
                    plan.controls.len() != count
                })?;
            }
            "tune" => {
                let (goal, layer) = (goal(text("command")), ask["layer"].as_str());
                self.change(id, |plan| {
                    let mut any = false;
                    for control in plan.controls.iter_mut().filter(|c| Some(&c.goal) == goal.as_ref() && c.layer.as_deref() == layer) {
                        for (field, value) in [("invert", &mut control.invert), ("takeover", &mut control.takeover)] {
                            if let Some(new) = ask[field].as_bool() {
                                any |= *value != new;
                                *value = new;
                            }
                        }
                        if let Some(steps) = ask["steps"].as_str().and_then(plan::steps) {
                            any |= control.steps != steps;
                            control.steps = steps;
                        }
                    }
                    any
                })?;
            }
            "create" => {
                let (id, name) = self.shelf.free(text("name").trim());
                let matches: Vec<String> = ask["match"].as_str().map(Into::into).into_iter().collect();
                let plain = self.shelf.find("generic").filter(|_| !matches.is_empty()).map(|entry| Plan { about: UNKNOWN.into(), ..entry.plan.clone() });
                self.shelf.save(&id, Plan { name, matches, lights: true, ..plain.unwrap_or_default() })?;
                return Ok(json!({"id": id}));
            }
            "reset" => {
                self.shelf.remove(id)?;
                self.renew();
            }
            "undo" => {
                self.shelf.undo()?;
                self.renew();
            }
            "import" => {
                let (id, unknown) = self.shelf.import(Path::new(text("path")))?;
                return Ok(json!({"id": id, "unknown": unknown}));
            }
            "stores" => {
                let place = |field: &str| ask[field].as_str().map(PathBuf::from);
                let next = borrow::Stores::new(place("rekordbox"), place("djay"));
                borrow::stores(|stores| *stores = next);
            }
            "export" => {
                let entry = self.shelf.find(id).ok_or(ErrorKind::NotFound)?;
                plan::store(Path::new(text("path")), entry.plan.write().as_bytes())?;
            }
            _ => return Err(ErrorKind::InvalidInput.into()),
        }
        Ok(json!({}))
    }

    fn last_text(&self) -> V {
        let Some(last) = &self.last else { return json!({}) };
        let control = self.units.iter().find(|unit| unit.port == last.port).and_then(|unit| unit.plan.controls.get(last.control?));
        json!({
            "text": last.key.say(), "value": last.value, "waiting": last.waiting,
            "label": control.map(|control| label(&control.goal)), "command": control.map(|control| spell(&control.goal)),
        })
    }
}

fn plainly(port: u16, event: &Event) -> Option<Last> {
    let channel = event.status & 15;
    let (key, value) = match event.status & 0xf0 {
        0x90 => (Key::Note(channel, event.a), event.b.into()),
        0x80 => (Key::Note(channel, event.a), 0),
        0xb0 => (Key::Cc(channel, event.a), event.b.into()),
        0xe0 => (Key::Bend(channel), i32::from(event.b) << 7 | i32::from(event.a)),
        _ => return None,
    };
    Some(Last { port, key, value, control: None, waiting: false })
}

fn give(uid: i32, bytes: &[u8]) {
    for part in bytes.chunks(240) {
        port::send(uid, part.to_vec());
    }
}

fn within<T>(usual: T, work: impl FnOnce(&mut Center) -> T) -> T {
    let mut center = CENTER.lock().unwrap_or_else(|broken| broken.into_inner());
    let Some(center) = center.as_mut() else { return usual };
    catch_unwind(AssertUnwindSafe(|| work(center))).unwrap_or(usual)
}

unsafe fn path(from: *const u8, length: usize) -> Option<PathBuf> {
    (!from.is_null() && length > 0).then(|| PathBuf::from(OsStr::from_bytes(std::slice::from_raw_parts(from, length))))
}

#[no_mangle]
pub unsafe extern "C" fn nu_midi_open(
    builtin: *const u8, builtin_length: usize, user: *const u8, user_length: usize, wake: Option<Wake>, value: Option<Read>, context: *mut c_void,
) {
    let shelf = Shelf::open(path(builtin, builtin_length), path(user, user_length));
    INBOX.listen(wake, context);
    let mut center = CENTER.lock().unwrap_or_else(|broken| broken.into_inner());
    *center = Some(Center { shelf, value, context: context as usize, ..Center::default() });
}

#[no_mangle]
pub extern "C" fn nu_midi_power(on: bool) {
    within((), |center| center.power(on));
}

#[no_mangle]
pub unsafe extern "C" fn nu_midi_drain(active: u8, decks: u8, acts: *mut *const Act, count: *mut usize) -> u32 {
    if acts.is_null() || count.is_null() {
        return 0;
    }
    (*acts, *count) = (std::ptr::null(), 0);
    let (flags, at, length) = within((0, std::ptr::null(), 0), |center| {
        let flags = center.drain(active, decks);
        (flags, center.acts.as_ptr(), center.acts.len())
    });
    (*acts, *count) = (at, length);
    flags
}

#[no_mangle]
pub extern "C" fn nu_midi_lights(active: u8, decks: u8) {
    within((), |center| center.lights(active, decks));
}

#[no_mangle]
pub unsafe extern "C" fn nu_midi_inject(uid: i32, time: u64, bytes: *const u8, length: usize) -> bool {
    let port = within(None, |center| center.units.iter().find(|unit| unit.uid == uid).map(|unit| unit.port));
    match port {
        Some(port) if !bytes.is_null() => INBOX.inject(time, port, std::slice::from_raw_parts(bytes, length)),
        _ => false,
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_midi_ask(ask: *const u8, length: usize, size: *mut usize) -> *const u8 {
    if ask.is_null() || size.is_null() {
        return std::ptr::null();
    }
    *size = 0;
    let ask: V = serde_json::from_slice(std::slice::from_raw_parts(ask, length)).unwrap_or_default();
    let (at, length) = within((std::ptr::null(), 0), |center| {
        let reply = center.ask(&ask).unwrap_or_else(|error| json!({"error": sorry(&error)}));
        center.reply = reply.to_string().into_bytes();
        (center.reply.as_ptr(), center.reply.len())
    });
    *size = length;
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use port::fake::{Gear, HEARD as LIT};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
    use std::time::{Duration, Instant};

    static WOKEN: AtomicUsize = AtomicUsize::new(0);
    static WAITING: Mutex<Option<std::thread::Thread>> = Mutex::new(None);

    extern "C" fn wake(_: *mut c_void) {
        WOKEN.fetch_add(1, SeqCst);
        if let Some(thread) = &*WAITING.lock().unwrap() {
            thread.unpark();
        }
    }

    extern "C" fn value(_: *mut c_void, command: u16, _: u8) -> f64 {
        if commands()[command as usize].name == "play" { 1.0 } else { f64::NAN }
    }

    fn ask(text: V) -> V {
        let text = text.to_string();
        let mut size = 0;
        unsafe {
            let at = nu_midi_ask(text.as_ptr(), text.len(), &mut size);
            serde_json::from_slice(std::slice::from_raw_parts(at, size)).unwrap()
        }
    }

    fn drain() -> (u32, Vec<Act>) {
        let (mut acts, mut count) = (std::ptr::null(), 0);
        let flags = unsafe { nu_midi_drain(1, 2, &mut acts, &mut count) };
        (flags, if count == 0 { vec![] } else { unsafe { std::slice::from_raw_parts(acts, count) }.to_vec() })
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    static ALONE: Mutex<()> = Mutex::new(());
    static LEVEL: AtomicU64 = AtomicU64::new(0);

    extern "C" fn level(_: *mut c_void, _: u16, _: u8) -> f64 {
        f64::from_bits(LEVEL.load(SeqCst))
    }

    #[test]
    fn every_borrowed_control_does_its_own_thing() {
        let _alone = ALONE.lock().unwrap_or_else(|broken| broken.into_inner());
        let lent = trial::installed();
        if lent.is_empty() {
            return eprintln!("no borrowed profiles here, simulation skipped");
        }
        *WAITING.lock().unwrap() = Some(std::thread::current());
        unsafe { nu_midi_open(std::ptr::null(), 0, std::ptr::null(), 0, Some(wake), Some(level), std::ptr::null_mut()) };
        let name = format!("NU Many {}", std::process::id());
        nu_midi_power(true);
        until("power", || drain().0 & DEVICES != 0);
        if ask(json!({"ask": "devices"}))["trouble"] == true {
            return eprintln!("no MIDI service here, simulation skipped");
        }
        let mut gear = None;
        let mut uid = 0;
        let (mut sent, mut wrong, mut late) = (0, vec![], 0.0f64);
        for (n, one) in lent.iter().enumerate() {
            let plan = one.made.plan.clone();
            let port = n as u16 + 1;
            if n % 30 == 0 {
                let old = std::mem::take(&mut uid);
                drop(gear.take());
                gear = Gear::new(&name);
                until("arrival", || {
                    drain();
                    uid = port::found().iter().find(|device| device.name == name && device.uid != old).map_or(0, |device| device.uid);
                    uid != 0
                });
            }
            let gear = gear.as_ref().expect("virtual ports");
            within((), |center| {
                center.units = vec![Unit::new(port, uid, one.id.clone(), plan.clone(), false)];
                port::wanted(vec![(uid, port)]);
            });
            let start = Instant::now();
            loop {
                gear.play(&[0xbf, 127, 1]);
                std::thread::sleep(Duration::from_millis(1));
                if within(false, |_| {
                    let mut heard = false;
                    while let Some(event) = INBOX.pop() {
                        heard |= event.port == port;
                    }
                    heard
                }) {
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(4), "{}", one.id);
            }
            std::thread::sleep(Duration::from_millis(2));
            within((), |_| while INBOX.pop().is_some() {});
            for (at, control) in plan.controls.iter().enumerate() {
                let plan::Goal::Do(command, deck) = control.goal else { continue };
                let deck = if commands()[command as usize].deck && deck == plan::ACTIVE { 3 } else { deck };
                let (mut bytes, now, _) = trial::moves(&plan, at);
                let last = Key::Cc(15, 127);
                bytes.extend([0xbf, 127, 1]);
                within((), |center| center.last = None);
                LEVEL.store(now.to_bits(), SeqCst);
                gear.play(&bytes);
                sent += 1;
                let start = Instant::now();
                let mut acts = vec![];
                for _ in 0..250 {
                    if within(false, |center| center.last.is_some_and(|heard| heard.key == last)) {
                        break;
                    }
                    let (mut list, mut count) = (std::ptr::null(), 0);
                    unsafe { nu_midi_drain(3, 4, &mut list, &mut count) };
                    if count > 0 {
                        acts.extend_from_slice(unsafe { std::slice::from_raw_parts(list, count) });
                    } else {
                        std::thread::park_timeout(Duration::from_millis(2));
                    }
                }
                late = late.max(start.elapsed().as_secs_f64());
                if acts.is_empty() || acts.iter().any(|act| (act.command, act.deck) != (command, deck)) {
                    wrong.push(format!("{} {:?} {:?}", one.id, control, acts));
                }
            }
        }
        nu_midi_power(false);
        println!("{} profiles, {sent} controls sent through a virtual port, {} did something else, slowest {:.1} ms", lent.len(), wrong.len(), late * 1e3);
        for line in wrong.iter().take(12) {
            println!("  {line}");
        }
        assert!(wrong.is_empty());
    }

    #[test]
    fn an_output_that_comes_late_loses_nothing() {
        let _alone = ALONE.lock().unwrap_or_else(|broken| broken.into_inner());
        let name = format!("NU Late {}", std::process::id());
        let folder = std::env::temp_dir().join(format!("nu-midi-late-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("late.json"), json!({"schema": 1, "name": "Late", "match": [name], "controls": [{"on": "note 1 11", "do": "play.1"}]}).to_string()).unwrap();
        *WAITING.lock().unwrap() = Some(std::thread::current());
        let path = folder.as_os_str().as_bytes();
        unsafe { nu_midi_open(std::ptr::null(), 0, path.as_ptr(), path.len(), Some(wake), Some(value), std::ptr::null_mut()) };
        nu_midi_power(true);
        until("power", || drain().0 & DEVICES != 0);
        if ask(json!({"ask": "devices"}))["trouble"] == true {
            return eprintln!("no MIDI service here, late output skipped");
        }
        let device = || port::found().into_iter().find(|device| device.name == name);
        for _ in 0..5 {
            let mut gear = Gear::mute(&name).expect("virtual ports");
            until("arrival", || { drain(); device().is_some() });
            let uid = device().unwrap().uid;
            assert!(!device().unwrap().lights);
            let connect = || ask(json!({"ask": "connect", "devices": [{"uid": uid, "mapping": "late"}]}));
            connect();
            until("connection", || port::open() == 1);
            let mut heard = 0;
            for n in 0..2000 {
                if n == 200 {
                    gear.answer(&name);
                }
                gear.play(&[0x90, 11, if n % 2 == 0 { 127 } else { 0 }]);
                std::thread::sleep(Duration::from_micros(10));
                heard += drain().1.len();
            }
            until("everything", || { heard += drain().1.len(); heard >= 2000 });
            until("the output", || device().is_some_and(|device| device.lights));
            connect();
            LIT.lock().unwrap().clear();
            nu_midi_lights(1, 2);
            until("light", || LIT.lock().unwrap().windows(3).any(|w| w == [0x90, 11, 127]));
            drop(gear);
            until("removal", || { drain(); device().is_none() });
            ask(json!({"ask": "connect", "devices": []}));
        }
        nu_midi_power(false);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_device_comes_plays_and_goes() {
        let _alone = ALONE.lock().unwrap_or_else(|broken| broken.into_inner());
        let name = format!("NU Test {}", std::process::id());
        let folder = std::env::temp_dir().join(format!("nu-midi-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let text = json!({"schema": 1, "name": "Test", "match": [name], "controls": [
            {"on": "note 1 11", "do": "play.1"}, {"on": "note 1 12", "do": "cue.1"}, {"on": "cc 1 0+32", "do": "tempo.1"}]});
        std::fs::write(folder.join("test.json"), text.to_string()).unwrap();
        *WAITING.lock().unwrap() = Some(std::thread::current());
        let path = folder.as_os_str().as_bytes();
        unsafe { nu_midi_open(std::ptr::null(), 0, path.as_ptr(), path.len(), Some(wake), Some(value), std::ptr::null_mut()) };
        let device = || ask(json!({"ask": "devices"}))["devices"].as_array().unwrap().iter().find(|d| d["name"] == name.as_str()).cloned();
        assert!(device().is_none());
        nu_midi_power(true);
        until("power", || drain().0 & DEVICES != 0);
        if ask(json!({"ask": "devices"}))["trouble"] == true {
            eprintln!("no MIDI service here, live part skipped");
            return;
        }
        let gear = Gear::new(&name).expect("virtual ports");
        until("arrival", || { drain(); port::found().iter().any(|device| device.name == name && device.lights) });
        let found = device().unwrap();
        assert_eq!((found["suggest"].as_str(), found["mapping"].as_str()), (Some("test"), None));
        assert_eq!(port::open(), 0);
        let uid = found["uid"].as_i64().unwrap() as i32;
        ask(json!({"ask": "connect", "devices": [{"uid": uid, "mapping": "test"}]}));
        until("connection", || port::open() == 1);

        let mut ages = vec![];
        for n in 0..2000 {
            gear.play(&[0x90, 11, if n % 2 == 0 { 127 } else { 0 }]);
            let start = Instant::now();
            let act = loop {
                if let Some(act) = drain().1.first() {
                    break *act;
                }
                assert!(start.elapsed() < Duration::from_secs(2), "message {n}");
                std::thread::park_timeout(Duration::from_millis(5));
            };
            ages.push(port::seconds(port::now().saturating_sub(act.time)) * 1e6);
            assert_eq!(act.gesture, if n % 2 == 0 { desk::PRESS } else { desk::RELEASE });
            if n % 50 == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        ages.sort_by(f64::total_cmp);
        println!("virtual port to act, microseconds: middle {:.0}, 99% {:.0}, worst {:.0}", ages[1000], ages[1980], ages[1999]);

        nu_midi_lights(1, 2);
        until("light", || LIT.lock().unwrap().windows(3).any(|w| w == [0x90, 11, 127]));

        let (count, start) = (100_000usize, Instant::now());
        let (mut seen, mut last) = (0, 0.0);
        std::thread::scope(|scope| {
            let gear = &gear;
            let flood = scope.spawn(move || {
                for n in 0..count / 100 {
                    let bytes: Vec<u8> = (0..50).flat_map(|k| { let v = ((n * 50 + k) * 16384 / (count / 2)) as u16; [0xb0, 0, (v >> 7) as u8, 0xb0, 32, (v & 127) as u8] }).collect();
                    gear.play(&bytes);
                    std::thread::sleep(Duration::from_micros(200));
                }
            });
            until("flood", || {
                if flood.is_finished() {
                    gear.play(&[0xb0, 0, 127, 0xb0, 32, 127]);
                }
                for act in drain().1 {
                    assert!(act.value >= last, "{} after {last}", act.value);
                    last = act.value;
                    seen += 1;
                }
                last >= 1.0
            });
        });
        println!("{count} messages in {:.2} s became {seen} acts", start.elapsed().as_secs_f64());

        gear.play(&[0x90, 12, 127]);
        until("press", || drain().1.iter().any(|act| act.gesture == desk::PRESS));
        drop(gear);
        until("removal", || { drain(); device().is_none() });
        ask(json!({"ask": "connect", "devices": []}));
        assert!(drain().1.iter().any(|act| act.gesture == desk::RELEASE));
        let gear = Gear::new(&name).expect("virtual ports");
        until("return", || { drain(); device().is_some() });
        let uid = device().unwrap()["uid"].as_i64().unwrap();
        ask(json!({"ask": "connect", "devices": [{"uid": uid, "mapping": "test"}]}));
        until("second connection", || port::open() == 1);

        ask(json!({"ask": "learn", "id": "test", "command": "sync.1"}));
        gear.play(&[0x90, 11, 127]);
        until("learn", || drain().0 & LEARNED != 0);
        let found = ask(json!({"ask": "learning"}));
        assert_eq!((found["stage"].as_str(), found["clash"][0].as_str()), (Some("clash"), Some("Play / pause, deck 1")));
        ask(json!({"ask": "bind"}));
        let controls = ask(json!({"ask": "mapping", "id": "test"}))["controls"].clone();
        assert!(controls.as_array().unwrap().iter().all(|c| c["do"] != "play.1") && controls.as_array().unwrap().iter().any(|c| c["do"] == "sync.1"));
        ask(json!({"ask": "undo"}));

        nu_midi_power(false);
        until("off", || { drain(); port::open() == 0 && device().is_none() });
        let before = WOKEN.load(SeqCst);
        gear.play(&[0x90, 11, 127]);
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(WOKEN.load(SeqCst), before);
        gear.wired(0x1234_5678);
        nu_midi_power(true);
        until("on again", || { drain(); device().is_some() });
        assert_eq!(port::found().iter().find(|device| device.name == name).unwrap().usb, 0x1234_5678);
        nu_midi_power(false);
        drop(gear);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
