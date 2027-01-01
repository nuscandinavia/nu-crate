use super::borrow::stores;
use super::wire::{Event, Parser, Ring};
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_long, c_ulong, c_void, CStr, CString};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Mutex, OnceLock};

type Text = *const c_void;
type Object = u32;
type Read = extern "C" fn(*const c_void, *mut c_void, *mut c_void);

#[link(name = "CoreMIDI", kind = "framework")]
extern "C" {
    static kMIDIPropertyDisplayName: Text;
    static kMIDIPropertyUniqueID: Text;
    static kMIDIPropertyOffline: Text;
    fn MIDIClientCreateWithBlock(name: Text, client: *mut Object, block: *const c_void) -> c_int;
    fn MIDIInputPortCreate(client: Object, name: Text, read: Read, context: *mut c_void, port: *mut Object) -> c_int;
    fn MIDIOutputPortCreate(client: Object, name: Text, port: *mut Object) -> c_int;
    fn MIDIPortConnectSource(port: Object, source: Object, context: *mut c_void) -> c_int;
    fn MIDIPortDisconnectSource(port: Object, source: Object) -> c_int;
    fn MIDIPortDispose(port: Object) -> c_int;
    fn MIDIGetNumberOfSources() -> c_ulong;
    fn MIDIGetSource(index: c_ulong) -> Object;
    fn MIDIGetNumberOfDestinations() -> c_ulong;
    fn MIDIGetDestination(index: c_ulong) -> Object;
    fn MIDIEndpointGetEntity(endpoint: Object, entity: *mut Object) -> c_int;
    fn MIDIEntityGetNumberOfDestinations(entity: Object) -> c_ulong;
    fn MIDIEntityGetDestination(entity: Object, index: c_ulong) -> Object;
    fn MIDIObjectGetStringProperty(object: Object, name: Text, value: *mut Text) -> c_int;
    fn MIDIObjectGetIntegerProperty(object: Object, name: Text, value: *mut i32) -> c_int;
    fn MIDISend(port: Object, destination: Object, packets: *const c_void) -> c_int;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(allocator: *const c_void, text: *const c_char, encoding: u32) -> Text;
    static kCFRunLoopDefaultMode: Text;
    fn CFStringGetCString(text: *mut c_void, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFRelease(object: *const c_void);
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopRunInMode(mode: Text, seconds: f64, once: u8) -> i32;
    fn CFRunLoopAddSource(line: *mut c_void, source: *mut c_void, mode: Text);
    fn CFRunLoopSourceCreate(allocator: *const c_void, order: c_long, context: *const Bell) -> *mut c_void;
    fn CFRunLoopSourceSignal(source: *mut c_void);
    fn CFRunLoopWakeUp(line: *mut c_void);
}

extern "C" {
    static _NSConcreteStackBlock: c_void;
    fn mach_absolute_time() -> u64;
    fn mach_timebase_info(info: *mut [u32; 2]) -> c_int;
}

const UTF8: u32 = 0x0800_0100;
const SLOTS: usize = 32;

pub fn now() -> u64 {
    unsafe { mach_absolute_time() }
}

pub fn seconds(ticks: u64) -> f64 {
    static SCALE: OnceLock<f64> = OnceLock::new();
    let scale = SCALE.get_or_init(|| {
        let mut info = [0u32; 2];
        unsafe { mach_timebase_info(&mut info) };
        f64::from(info[0]) / f64::from(info[1].max(1)) / 1e9
    });
    ticks as f64 * scale
}

struct Name(Text);

impl Name {
    fn new(text: &str) -> Self {
        let text = CString::new(text).unwrap_or_default();
        Self(unsafe { CFStringCreateWithCString(null(), text.as_ptr(), UTF8) })
    }
}

impl Drop for Name {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

fn title(object: Object) -> String {
    let mut text: Text = null();
    if unsafe { MIDIObjectGetStringProperty(object, kMIDIPropertyDisplayName, &mut text) } != 0 || text.is_null() {
        return String::new();
    }
    let text = Name(text);
    let mut buffer = [0 as c_char; 512];
    if unsafe { CFStringGetCString(text.0.cast_mut(), buffer.as_mut_ptr(), 512, UTF8) } == 0 {
        return String::new();
    }
    unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy().into_owned()
}

fn whole(object: Object, name: Text) -> i32 {
    let mut value = 0;
    unsafe { MIDIObjectGetIntegerProperty(object, name, &mut value) };
    value
}

#[derive(Default)]
struct Slot {
    port: u16,
    parser: Parser,
}

pub struct Inbox {
    slots: [Mutex<Slot>; SLOTS],
    ring: OnceLock<Ring>,
    signaled: AtomicBool,
    changed: AtomicBool,
    wake: AtomicUsize,
    context: AtomicUsize,
}

pub static INBOX: Inbox = Inbox::new();

impl Inbox {
    const fn new() -> Self {
        Self {
            slots: [const { Mutex::new(Slot { port: 0, parser: Parser::new() }) }; SLOTS],
            ring: OnceLock::new(),
            signaled: AtomicBool::new(false),
            changed: AtomicBool::new(false),
            wake: AtomicUsize::new(0),
            context: AtomicUsize::new(0),
        }
    }

    pub fn listen(&self, wake: Option<extern "C" fn(*mut c_void)>, context: *mut c_void) {
        self.wake.store(0, SeqCst);
        self.context.store(context as usize, SeqCst);
        self.wake.store(wake.map_or(0, |wake| wake as usize), SeqCst);
        self.ring.get_or_init(Ring::new);
    }

    fn signal(&self) {
        if self.signaled.swap(true, AcqRel) {
            return;
        }
        let wake = self.wake.load(Acquire);
        if wake != 0 {
            let wake: extern "C" fn(*mut c_void) = unsafe { std::mem::transmute(wake) };
            wake(self.context.load(Acquire) as *mut c_void);
        }
    }

    pub fn settle(&self) {
        self.signaled.store(false, Release);
    }

    pub fn changed(&self) -> bool {
        self.changed.swap(false, AcqRel)
    }

    pub fn pop(&self) -> Option<Event> {
        self.ring.get()?.pop()
    }

    pub fn lost(&self) -> bool {
        self.ring.get().is_some_and(Ring::lost)
    }

    fn news(&self) {
        self.changed.store(true, Release);
        self.signal();
    }

    fn take(&self, slot: usize, time: u64, bytes: &[u8]) {
        let (Some(ring), Some(slot)) = (self.ring.get(), self.slots.get(slot)) else { return };
        let Ok(mut slot) = slot.lock() else { return };
        let time = if time == 0 { now() } else { time };
        let (port, mut any) = (slot.port, false);
        if port == 0 {
            return;
        }
        slot.parser.feed(bytes, |status, a, b| {
            ring.push(Event { time, port, status, a, b });
            any = true;
        });
        drop(slot);
        if any {
            self.signal();
        }
    }

    pub fn inject(&self, time: u64, port: u16, bytes: &[u8]) -> bool {
        let Some(ring) = self.ring.get() else { return false };
        let mut fits = true;
        let time = if time == 0 { now() } else { time };
        Parser::new().feed(bytes, |status, a, b| fits &= ring.push(Event { time, port, status, a, b }));
        self.signal();
        fits
    }
}

extern "C" fn read(packets: *const c_void, _: *mut c_void, context: *mut c_void) {
    if packets.is_null() {
        return;
    }
    unsafe {
        let count = packets.cast::<u32>().read_unaligned();
        let mut at = packets.cast::<u8>().add(4);
        for _ in 0..count {
            let time = at.cast::<u64>().read_unaligned();
            let length = usize::from(at.add(8).cast::<u16>().read_unaligned());
            INBOX.take(context as usize, time, std::slice::from_raw_parts(at.add(10), length));
            at = at.add((10 + length + 3) & !3);
        }
    }
}

fn packet(bytes: &[u8]) -> Vec<u32> {
    let mut list = vec![0u32; (14 + bytes.len()).div_ceil(4) + 1];
    let to = list.as_mut_ptr().cast::<u8>();
    unsafe {
        to.cast::<u32>().write(1);
        to.add(12).cast::<u16>().write(bytes.len() as u16);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to.add(14), bytes.len());
    }
    list
}

#[repr(C)]
struct Shape {
    reserved: c_ulong,
    size: c_ulong,
}

#[repr(C)]
struct Block {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: extern "C" fn(*const Block, *const i32),
    shape: *const Shape,
}

static SHAPE: Shape = Shape { reserved: 0, size: std::mem::size_of::<Block>() as c_ulong };
const SETUP_CHANGED: i32 = 1;

extern "C" fn notice(_: *const Block, message: *const i32) {
    if !message.is_null() && unsafe { *message } == SETUP_CHANGED {
        if let Ok(Some(line)) = LINE.lock().map(|line| line.clone()) {
            line.send(Word::Scan);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub uid: i32,
    pub name: String,
    pub lights: bool,
    pub usb: u32,
}

#[repr(C)]
struct Bell {
    version: c_long,
    rest: [usize; 8],
    ring: extern "C" fn(*mut c_void),
}

extern "C" fn rung(_: *mut c_void) {}

#[derive(Clone)]
struct Post {
    words: Sender<Word>,
    line: usize,
    source: usize,
}

impl Post {
    fn send(&self, word: Word) {
        if self.words.send(word).is_ok() {
            unsafe {
                CFRunLoopSourceSignal(self.source as *mut c_void);
                CFRunLoopWakeUp(self.line as *mut c_void);
            }
        }
    }
}

enum Word {
    Power(bool),
    Scan,
    Wanted(Vec<(i32, u16)>),
    Send(i32, Vec<u8>),
}

static LINE: Mutex<Option<Post>> = Mutex::new(None);
static FOUND: Mutex<Vec<Found>> = Mutex::new(Vec::new());
static TROUBLE: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicUsize = AtomicUsize::new(0);

pub fn found() -> Vec<Found> {
    FOUND.lock().map(|found| found.clone()).unwrap_or_default()
}

pub fn trouble() -> bool {
    TROUBLE.load(Relaxed)
}

pub fn open() -> usize {
    OPEN.load(Relaxed)
}

fn say(word: Word) {
    if let Ok(Some(line)) = LINE.lock().map(|line| line.clone()) {
        line.send(word);
    }
}

static GUESTS: Mutex<Vec<(Object, Object)>> = Mutex::new(Vec::new());

#[no_mangle]
pub extern "C" fn nu_studio_midi_guest(source: Object, target: Object, stays: bool) {
    if let Ok(mut guests) = GUESTS.lock() {
        guests.retain(|guest| guest.0 != source);
        if stays {
            guests.push((source, target));
        }
    }
    say(Word::Scan);
}

pub fn power(on: bool) {
    let Ok(mut line) = LINE.lock() else { return };
    if on && line.is_none() {
        let (sender, words) = channel();
        let (ready, place) = channel();
        let work = move || unsafe {
            let bell = Bell { version: 0, rest: [0; 8], ring: rung };
            let (line, source) = (CFRunLoopGetCurrent(), CFRunLoopSourceCreate(null(), 0, &bell));
            CFRunLoopAddSource(line, source, kCFRunLoopDefaultMode);
            if ready.send((line as usize, source as usize)).is_ok() {
                Hub::default().run(words);
            }
        };
        if std::thread::Builder::new().name("midi".into()).spawn(work).is_ok() {
            *line = place.recv().ok().map(|(line, source)| Post { words: sender, line, source });
        }
    }
    if let Some(line) = &*line {
        line.send(Word::Power(on));
    }
}

pub fn wanted(list: Vec<(i32, u16)>) {
    say(Word::Wanted(list));
}

pub fn send(uid: i32, bytes: Vec<u8>) {
    if !bytes.is_empty() {
        say(Word::Send(uid, bytes));
    }
}

struct Line {
    source: Object,
    target: Object,
    slot: usize,
    port: u16,
}

#[derive(Default)]
struct Hub {
    on: bool,
    client: Object,
    input: Object,
    output: Object,
    ends: HashMap<i32, (Object, Object)>,
    wanted: Vec<(i32, u16)>,
    lines: HashMap<i32, Line>,
}

impl Hub {
    fn run(mut self, words: Receiver<Word>) {
        loop {
            let word = match words.try_recv() {
                Ok(word) => word,
                Err(TryRecvError::Empty) => {
                    unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 1e9, 1) };
                    continue;
                }
                Err(TryRecvError::Disconnected) => return,
            };
            match word {
                Word::Power(true) => {
                    self.on = true;
                    TROUBLE.store(!self.start(), Relaxed);
                    self.scan(true);
                }
                Word::Power(false) => self.stop(),
                Word::Scan => self.scan(false),
                Word::Wanted(list) => {
                    self.wanted = list;
                    self.join();
                }
                Word::Send(uid, bytes) => {
                    if let Some(line) = self.lines.get(&uid).filter(|line| line.target != 0 && self.output != 0) {
                        unsafe { MIDISend(self.output, line.target, packet(&bytes).as_ptr().cast()) };
                    }
                }
            }
        }
    }

    fn start(&mut self) -> bool {
        let name = Name::new("NU CRATE");
        unsafe {
            if self.client == 0 {
                let block = Block { isa: &raw const _NSConcreteStackBlock, flags: 0, reserved: 0, invoke: notice, shape: &SHAPE };
                MIDIClientCreateWithBlock(name.0, &mut self.client, (&raw const block).cast());
            }
            if self.client != 0 && self.input == 0 {
                MIDIInputPortCreate(self.client, name.0, read, null_mut(), &mut self.input);
            }
            if self.client != 0 && self.output == 0 {
                MIDIOutputPortCreate(self.client, name.0, &mut self.output);
            }
        }
        self.input != 0
    }

    fn stop(&mut self) {
        self.on = false;
        self.wanted.clear();
        self.join();
        unsafe {
            for port in [&mut self.input, &mut self.output] {
                if *port != 0 {
                    MIDIPortDispose(*port);
                }
                *port = 0;
            }
        }
        self.ends.clear();
        if let Ok(mut found) = FOUND.lock() {
            found.clear();
        }
        INBOX.news();
    }

    fn scan(&mut self, tell: bool) {
        if !self.on {
            return;
        }
        let mut list = vec![];
        self.ends.clear();
        let product = Name::new("USBVendorProduct");
        let guests = GUESTS.lock().map_or_else(|_| vec![], |guests| guests.clone());
        unsafe {
            let isolated = cfg!(test) || std::env::args_os().any(|arg| arg == "--preview");
            let destinations = if isolated { 0 } else { MIDIGetNumberOfDestinations() };
            let sources = if isolated { 0 } else { MIDIGetNumberOfSources() };
            let targets: Vec<(Object, String)> = (0..destinations).map(|n| MIDIGetDestination(n)).map(|to| (to, title(to))).collect();
            for source in (0..sources).map(|n| MIDIGetSource(n)).chain(guests.iter().map(|guest| guest.0)) {
                if source == 0 || whole(source, kMIDIPropertyOffline) != 0 {
                    continue;
                }
                let (uid, name) = (whole(source, kMIDIPropertyUniqueID), title(source));
                let mut entity = 0;
                MIDIEndpointGetEntity(source, &mut entity);
                let target = if let Some((_, target)) = guests.iter().find(|guest| guest.0 == source) {
                    *target
                } else if entity != 0 && MIDIEntityGetNumberOfDestinations(entity) > 0 {
                    MIDIEntityGetDestination(entity, 0)
                } else {
                    targets.iter().find(|(_, other)| *other == name).map_or(0, |(to, _)| *to)
                };
                if self.ends.insert(uid, (source, target)).is_none() {
                    list.push(Found { uid, name: if name.is_empty() { "MIDI device".into() } else { name }, lights: target != 0, usb: whole(source, product.0) as u32 });
                }
            }
        }
        self.join();
        for device in &list {
            stores(|stores| stores.meet(&device.name, device.usb));
        }
        let Ok(mut found) = FOUND.lock() else { return };
        if tell || *found != list {
            *found = list;
            drop(found);
            INBOX.news();
        }
    }

    fn join(&mut self) {
        for (uid, line) in &mut self.lines {
            if let Some((_, target)) = self.ends.get(uid).filter(|(source, _)| *source == line.source) {
                line.target = *target;
            }
        }
        let stale: Vec<i32> = self.lines.iter()
            .filter(|(uid, line)| !self.wanted.contains(&(**uid, line.port)) || self.ends.get(uid) != Some(&(line.source, line.target)))
            .map(|(uid, _)| *uid)
            .collect();
        for uid in stale {
            if let Some(line) = self.lines.remove(&uid) {
                unsafe { MIDIPortDisconnectSource(self.input, line.source) };
                if let Ok(mut slot) = INBOX.slots[line.slot].lock() {
                    *slot = Slot::default();
                }
            }
        }
        for &(uid, port) in &self.wanted {
            let Some(&(source, target)) = self.ends.get(&uid) else { continue };
            if self.input == 0 || self.lines.contains_key(&uid) {
                continue;
            }
            let Some(slot) = (0..SLOTS).find(|n| self.lines.values().all(|line| line.slot != *n)) else { break };
            if let Ok(mut open) = INBOX.slots[slot].lock() {
                *open = Slot { port, parser: Parser::new() };
            }
            if unsafe { MIDIPortConnectSource(self.input, source, slot as *mut c_void) } == 0 {
                self.lines.insert(uid, Line { source, target, slot, port });
            }
        }
        OPEN.store(self.lines.len(), Relaxed);
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;

    extern "C" {
        fn MIDISourceCreate(client: Object, name: Text, source: *mut Object) -> c_int;
        fn MIDIDestinationCreate(client: Object, name: Text, read: Read, context: *mut c_void, target: *mut Object) -> c_int;
        fn MIDIReceived(source: Object, packets: *const c_void) -> c_int;
        fn MIDIObjectSetIntegerProperty(object: Object, name: Text, value: i32) -> c_int;
        fn MIDIObjectSetStringProperty(object: Object, name: Text, value: Text) -> c_int;
        fn MIDIClientDispose(client: Object) -> c_int;
        fn MIDIEndpointDispose(endpoint: Object) -> c_int;
    }

    pub static HEARD: Mutex<Vec<u8>> = Mutex::new(Vec::new());

    extern "C" fn hear(packets: *const c_void, _: *mut c_void, _: *mut c_void) {
        unsafe {
            let length = usize::from(packets.cast::<u8>().add(12).cast::<u16>().read_unaligned());
            HEARD.lock().unwrap().extend_from_slice(std::slice::from_raw_parts(packets.cast::<u8>().add(14), length));
        }
    }

    pub struct Gear {
        client: Object,
        source: Object,
        target: Object,
    }

    extern "C" fn quiet(_: *const Block, _: *const i32) {}

    unsafe fn hide(end: Object, name: &str) {
        MIDIObjectSetIntegerProperty(end, Name::new("private").0, 1);
        MIDIObjectSetStringProperty(end, Name::new("name").0, Name::new(name).0);
    }

    impl Gear {
        pub fn new(name: &str) -> Option<Self> {
            let mut gear = Self::mute(name)?;
            gear.answer(name);
            Some(gear)
        }

        pub fn mute(name: &str) -> Option<Self> {
            let own = Name::new("NU CRATE test");
            let mut gear = Self { client: 0, source: 0, target: 0 };
            unsafe {
                let block = Block { isa: &raw const _NSConcreteStackBlock, flags: 0, reserved: 0, invoke: quiet, shape: &SHAPE };
                MIDIClientCreateWithBlock(own.0, &mut gear.client, (&raw const block).cast());
                MIDISourceCreate(gear.client, own.0, &mut gear.source);
                hide(gear.source, name);
            }
            nu_studio_midi_guest(gear.source, 0, true);
            (gear.source != 0).then_some(gear)
        }

        pub fn answer(&mut self, name: &str) {
            unsafe {
                MIDIDestinationCreate(self.client, Name::new("NU CRATE test").0, hear, null_mut(), &mut self.target);
                hide(self.target, name);
            }
            nu_studio_midi_guest(self.source, self.target, true);
        }

        pub fn wired(&self, usb: i32) {
            unsafe { MIDIObjectSetIntegerProperty(self.source, Name::new("USBVendorProduct").0, usb) };
        }

        pub fn play(&self, bytes: &[u8]) {
            unsafe { MIDIReceived(self.source, packet(bytes).as_ptr().cast()) };
        }
    }

    impl Drop for Gear {
        fn drop(&mut self) {
            nu_studio_midi_guest(self.source, 0, false);
            unsafe {
                MIDIEndpointDispose(self.source);
                MIDIEndpointDispose(self.target);
                MIDIClientDispose(self.client);
            }
        }
    }
}
