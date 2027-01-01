use super::phones::{unit, Call, Ear, Format, Link, Pair, Stamp, Stats, Unit, BUFFER, DEVICE, FORMAT, LARGEST};
use super::{mach_absolute_time, Rack, Smooth};
use std::cell::UnsafeCell;
use std::f64::consts::TAU;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::*};

const TALK: f32 = 0.016;
const UNDER: f32 = 0.25;
const STAY: f64 = 0.6;

pub(super) struct Voice {
    ear: Ear,
    stats: Stats,
    pairs: Vec<Pair>,
    level: Smooth,
    over: bool,
    pub booth: bool,
    low: [f64; 5],
    past: [f64; 4],
    loud: f32,
    wait: usize,
    duck: f32,
    rate: f64,
}

impl Voice {
    pub(super) fn new(rate: f64, ticks: f64) -> Self {
        let turn = TAU * 90. / rate;
        let (sin, cos) = turn.sin_cos();
        let slope = sin / 2f64.sqrt();
        let whole = 1. + slope;
        Voice {
            ear: Ear::new(rate, ticks),
            stats: Stats::default(),
            pairs: vec![[0.; 2]; super::bus::WIDE],
            level: Smooth { now: 0., target: 0. },
            over: false,
            booth: false,
            low: [(1. + cos) / 2. / whole, -(1. + cos) / whole, (1. + cos) / 2. / whole, -2. * cos / whole, (1. - slope) / whole],
            past: [0.; 4],
            loud: 0.,
            wait: 0,
            duck: 1.,
            rate,
        }
    }

    pub(super) fn again(&self, rate: f64, ticks: f64) -> Self {
        Voice { level: Smooth { now: 0., target: self.level.target }, over: self.over, booth: self.booth, ..Voice::new(rate, ticks) }
    }

    pub(super) fn aim(&mut self, [level, over, booth]: [f64; 3]) {
        self.level.aim(level.clamp(0., 8.), true);
        (self.over, self.booth) = (over != 0., booth != 0.);
    }

    pub(super) fn active(&self) -> bool {
        self.level.now != 0. || self.level.target != 0. || self.duck != 1.
    }

    pub(super) fn hear(&mut self, link: &Link, host: u64, count: usize, pace: f32, shown: &AtomicU32) {
        let pairs = &mut self.pairs[..count];
        self.ear.render(link, &self.stats, host, pairs);
        let [a, b, c, d, e] = self.low;
        let mut top = 0f32;
        for pair in pairs.iter_mut() {
            let x = pair[0] as f64;
            let [x1, x2, y1, y2] = self.past;
            let y = a * x + b * x1 + c * x2 - d * y1 - e * y2;
            self.past = [x, x1, if y.abs() < 1e-18 { 0. } else { y }, y1];
            let y = y as f32 * self.level.next(pace);
            *pair = [y; 2];
            top = top.max(y.abs());
        }
        self.loud = top;
        let old = f32::from_bits(shown.load(Relaxed));
        shown.store(top.max(old * (-(count as f64) / (0.15 * self.rate)).exp() as f32).to_bits(), Relaxed);
    }

    pub(super) fn part(&mut self, left: &mut [f32], right: &mut [f32]) {
        let count = left.len();
        self.wait = if self.loud > TALK { (STAY * self.rate) as usize } else { self.wait.saturating_sub(count) };
        let goal = if self.over && self.wait > 0 && self.level.target != 0. { UNDER } else { 1. };
        if goal == 1. && self.duck == 1. {
            return;
        }
        let seconds = if goal < self.duck { 0.02 } else { 0.25 };
        let pace = 1. - (-1. / (seconds * self.rate) as f32).exp();
        for (l, r) in left.iter_mut().zip(right) {
            self.duck += (goal - self.duck) * pace;
            *l *= self.duck;
            *r *= self.duck;
        }
        if (self.duck - goal).abs() < 1e-4 {
            self.duck = goal;
        }
    }

    pub(super) fn add(&self, left: &mut [f32], right: &mut [f32]) {
        for ((l, r), pair) in left.iter_mut().zip(right).zip(&self.pairs) {
            *l += pair[0];
            *r += pair[1];
        }
    }
}

#[repr(C)]
struct Buffer {
    channels: u32,
    size: u32,
    data: *mut f32,
}

const MOST: usize = 64;

#[repr(C)]
struct Buffers {
    count: u32,
    list: [Buffer; MOST],
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioUnitRender(unit: *mut c_void, flags: *mut u32, time: *const Stamp, element: u32, frames: u32, data: *mut Buffers) -> i32;
}

pub struct Mic {
    unit: Unit,
    link: *const Link,
    channel: usize,
    channels: usize,
    rate: f64,
    taken: UnsafeCell<Vec<f32>>,
    list: UnsafeCell<Box<Buffers>>,
}

const ROOM: usize = 4096;
const SWITCH: u32 = 2003;
const HEARD: u32 = 2005;

unsafe extern "C" fn take(
    context: *mut c_void, flags: *mut u32, time: *const Stamp, element: u32, frames: u32, _: *mut super::phones::Buffers,
) -> i32 {
    let mic = &*(context as *const Mic);
    let count = frames as usize;
    if count > ROOM {
        return 0;
    }
    let taken = (*mic.taken.get()).as_mut_ptr();
    let list = &mut **mic.list.get();
    list.count = mic.channels as u32;
    for (n, buffer) in list.list[..mic.channels].iter_mut().enumerate() {
        *buffer = Buffer { channels: 1, size: frames * 4, data: taken.add(n * ROOM) };
    }
    let status = AudioUnitRender(mic.unit.0, flags, time, element, frames, list);
    if status == 0 {
        let host = if (*time).flags & 2 != 0 { (*time).host } else { mach_absolute_time() };
        let data = std::slice::from_raw_parts(taken.add(mic.channel * ROOM), count);
        (*mic.link).push(host, mic.rate, data, data);
    }
    status
}

impl Mic {
    unsafe fn open(link: *const Link, device: u32, channel: usize, buffer: u32) -> Option<Box<Self>> {
        let unit = unit()?;
        let (on, off) = (1u32, 0u32);
        if !unit.set(SWITCH, 1, 1, &on) || !unit.set(SWITCH, 2, 0, &off) || !unit.set(DEVICE, 0, 0, &device) {
            return None;
        }
        if buffer > 0 {
            unit.set(BUFFER, 0, 0, &buffer);
        }
        let hardware: Format = unit.get(FORMAT, 1, 1)?;
        let channels = hardware.channels as usize;
        if hardware.rate <= 0. || channel >= channels || channels > MOST {
            return None;
        }
        let mut mic = Box::new(Mic {
            unit,
            link,
            channel,
            channels,
            rate: hardware.rate,
            taken: UnsafeCell::new(vec![0.; ROOM * channels]),
            list: UnsafeCell::new(Box::new(Buffers {
                count: 0,
                list: std::array::from_fn(|_| Buffer { channels: 1, size: 0, data: null_mut() }),
            })),
        });
        let call = Call { run: take, context: (&raw mut *mic).cast() };
        let good = mic.unit.set(FORMAT, 2, 1, &Format::plain(hardware.rate, hardware.channels))
            && mic.unit.set(LARGEST, 0, 0, &(ROOM as u32))
            && mic.unit.set(HEARD, 0, 0, &call)
            && mic.unit.start();
        good.then_some(mic)
    }
}

/// # Safety
/// The rack outlives the microphone.
#[no_mangle]
unsafe extern "C" fn nu_mic_open(rack: *const Rack, device: u32, channel: u32, buffer: u32) -> *mut Mic {
    Mic::open(&raw const (*rack).side.mic, device, channel as usize, buffer).map_or(null_mut(), Box::into_raw)
}

/// # Safety
/// The microphone came from `nu_mic_open` and is closed once.
#[no_mangle]
unsafe extern "C" fn nu_mic_close(mic: *mut Mic) {
    if !mic.is_null() {
        drop(Box::from_raw(mic));
    }
}

/// # Safety
/// The rack is alive.
#[no_mangle]
unsafe extern "C" fn nu_rack_voice(rack: *const Rack) -> f32 {
    f32::from_bits((*rack).side.voice.load(Relaxed))
}

/// # Safety
/// The rack is alive and both sides hold `size` samples.
#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_say(rack: *const Rack, host: u64, rate: f64, data: *const f32, size: usize) {
    let data = std::slice::from_raw_parts(data, size);
    (*rack).side.mic.push(host, rate, data, data);
}
