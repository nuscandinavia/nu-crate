use super::{mach_absolute_time, mach_timebase_info, Kernel, Rack, KERNEL};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::slice::from_raw_parts_mut;
use std::sync::atomic::{fence, AtomicBool, AtomicU32, AtomicU64, Ordering::*};

const SIZE: usize = 1 << 15;
const EDGE: usize = 24;

pub(super) type Pair = [f32; 2];

#[derive(Default)]
struct Mark {
    version: AtomicU64,
    host: AtomicU64,
    index: AtomicU64,
    rate: AtomicU64,
}

pub(super) struct Link {
    data: Vec<UnsafeCell<Pair>>,
    written: AtomicU64,
    mark: Mark,
    open: AtomicBool,
}

unsafe impl Sync for Link {}

impl Default for Link {
    fn default() -> Self {
        Link {
            data: (0..SIZE).map(|_| UnsafeCell::new([0.; 2])).collect(),
            written: AtomicU64::new(0),
            mark: Mark::default(),
            open: AtomicBool::new(false),
        }
    }
}

impl Link {
    pub(super) fn wanted(&self) -> bool {
        self.open.load(Relaxed)
    }

    pub(super) fn push(&self, host: u64, rate: f64, left: &[f32], right: &[f32]) {
        let at = self.written.load(Relaxed);
        for (i, (l, r)) in left.iter().zip(right).enumerate() {
            unsafe { *self.data[(at as usize + i) % SIZE].get() = [*l, *r] };
        }
        let version = self.mark.version.load(Relaxed);
        self.mark.version.store(version + 1, Relaxed);
        fence(Release);
        self.mark.host.store(host, Relaxed);
        self.mark.index.store(at, Relaxed);
        self.mark.rate.store(rate.to_bits(), Relaxed);
        self.mark.version.store(version + 2, Release);
        self.written.store(at + left.len() as u64, Release);
    }

    fn mark(&self) -> Option<(u64, u64, f64)> {
        for _ in 0..4 {
            let version = self.mark.version.load(Acquire);
            let mark = (
                self.mark.host.load(Relaxed),
                self.mark.index.load(Relaxed),
                f64::from_bits(self.mark.rate.load(Relaxed)),
            );
            fence(Acquire);
            if version > 0 && version % 2 == 0 && self.mark.version.load(Relaxed) == version {
                return Some(mark);
            }
        }
        None
    }
}

#[derive(Default)]
pub(super) struct Stats {
    cycles: AtomicU64,
    faults: AtomicU32,
    late: AtomicU32,
    pace: AtomicU32,
}

pub(super) struct Ear {
    rate: f64,
    ticks: f64,
    at: f64,
    drift: f64,
    age: f64,
    reach: f64,
    extra: f64,
    room: f64,
    waited: f64,
    gone: f64,
    going: bool,
    rise: f32,
    window: [Vec<f32>; 2],
}

impl Ear {
    pub(super) fn new(rate: f64, ticks: f64) -> Self {
        Ear {
            rate,
            ticks,
            at: 0.,
            drift: 0.,
            age: 0.,
            reach: 0.,
            extra: 0.,
            room: f64::INFINITY,
            waited: 0.,
            gone: 0.,
            going: false,
            rise: 0.,
            window: [vec![0.; SIZE], vec![0.; SIZE]],
        }
    }

    fn rest(&mut self) {
        self.going = false;
        self.waited = 0.;
        self.room = f64::INFINITY;
        self.rise = 0.;
    }

    pub(super) fn render(&mut self, link: &Link, stats: &Stats, host: u64, out: &mut [Pair]) {
        out.fill([0.; 2]);
        stats.cycles.fetch_add(1, Relaxed);
        let span = out.len() as f64 / self.rate;
        let written = link.written.load(Acquire);
        let Some((from, index, source)) = link.mark() else { return self.rest() };
        let since = (host as i64 - from as i64) as f64 * self.ticks;
        if since.abs() > 0.25 || source <= 0. {
            self.gone += span;
            return self.rest();
        }
        if self.gone > 2. {
            self.extra = 0.;
        }
        self.gone = 0.;
        let head = index as f64 + since * source;
        let ratio = source / self.rate;
        let cutoff = ratio.recip().min(1.);
        let edge = (Kernel::HALF / cutoff).ceil() + 6.;
        let need = out.len() as f64 * ratio * 1.005 + edge;
        self.room = self.room.min(written as f64 - head);
        if !self.going {
            self.waited += span;
            if self.waited < 0.25 {
                return;
            }
            self.reach = (need - self.room + (0.003 + self.extra) * source).clamp(edge, SIZE as f64 / 2.);
            self.at = head - self.reach;
            self.age = 0.;
            self.rise = 0.;
            self.going = true;
        }
        let away = head - self.reach - self.at;
        let mut count = out.len();
        let far = away.abs() > 0.03 * source;
        let ready = written as f64 - self.at - edge;
        if far || ready < out.len() as f64 * ratio * 1.005 {
            count = count.min((ready / (ratio * 1.005)).max(0.) as usize);
            if !far {
                stats.faults.fetch_add(1, Relaxed);
                self.extra = (self.extra + 0.002).min(0.04);
            }
        }
        let speed = if self.age < 8. { 1.6 } else { 0.35 };
        self.age += span;
        self.drift = (self.drift + speed * speed * away * span / source).clamp(-0.004, 0.004);
        let adjust = (self.drift + 2. * speed * away / source).clamp(-0.005, 0.005);
        let step = ratio * (1. + adjust);
        stats.pace.store(((adjust * 1e6) as f32).to_bits(), Relaxed);
        stats.late.store(((self.reach / source * 1e3) as f32).to_bits(), Relaxed);
        let first = self.at.floor() as i64 - edge as i64;
        if first < 0 || written as i64 - first > (SIZE * 3 / 4) as i64 {
            return self.rest();
        }
        let size = ((count as f64 * step + 2. * edge) as usize + EDGE).min(self.window[0].len());
        let [left, right] = &mut self.window;
        for i in 0..size {
            let place = first as usize + i;
            let [l, r] = if (place as u64) < written { unsafe { link.data[place % SIZE].get().read_volatile() } } else { [0.; 2] };
            (left[i], right[i]) = (l, r);
        }
        let kernel = KERNEL.get_or_init(Kernel::new);
        let climb = (1. / (0.01 * self.rate)) as f32;
        let ends = count < out.len() || far;
        for (i, out) in out[..count].iter_mut().enumerate() {
            let at = self.at + i as f64 * step - first as f64;
            self.rise = (self.rise + climb).min(1.);
            let fall = if ends { (count - i) as f32 / (count + 1) as f32 } else { 1. };
            *out = kernel.sample(left, right, at, cutoff).map(|x| x * self.rise * fall);
        }
        self.at += count as f64 * step;
        if ends {
            self.rest();
        }
    }
}

#[repr(C)]
struct Description {
    kind: u32,
    part: u32,
    maker: u32,
    flags: u32,
    mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Format {
    pub rate: f64,
    id: u32,
    flags: u32,
    packet: u32,
    frames: u32,
    frame: u32,
    pub channels: u32,
    bits: u32,
    spare: u32,
}

impl Format {
    pub(super) fn plain(rate: f64, channels: u32) -> Self {
        Format { rate, id: code(b"lpcm"), flags: 1 | 8 | 32, packet: 4, frames: 1, frame: 4, channels, bits: 32, spare: 0 }
    }
}

fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

#[repr(C)]
pub(super) struct Stamp {
    sample: f64,
    pub host: u64,
    scalar: f64,
    word: u64,
    smpte: [u32; 6],
    pub flags: u32,
    spare: u32,
}

#[repr(C)]
struct Buffer {
    channels: u32,
    size: u32,
    data: *mut f32,
}

#[repr(C)]
pub(super) struct Buffers {
    count: u32,
    first: [Buffer; 1],
}

type Render = unsafe extern "C" fn(*mut c_void, *mut u32, *const Stamp, u32, u32, *mut Buffers) -> i32;

#[repr(C)]
pub(super) struct Call {
    pub run: Render,
    pub context: *mut c_void,
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioComponentFindNext(after: *mut c_void, wanted: *const Description) -> *mut c_void;
    fn AudioComponentInstanceNew(component: *mut c_void, made: *mut *mut c_void) -> i32;
    fn AudioComponentInstanceDispose(unit: *mut c_void) -> i32;
    fn AudioUnitSetProperty(unit: *mut c_void, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> i32;
    fn AudioUnitGetProperty(unit: *mut c_void, id: u32, scope: u32, element: u32, data: *mut c_void, size: *mut u32) -> i32;
    fn AudioUnitInitialize(unit: *mut c_void) -> i32;
    fn AudioUnitUninitialize(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStart(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStop(unit: *mut c_void) -> i32;
}

pub(super) struct Unit(pub *mut c_void);

pub(super) unsafe fn unit() -> Option<Unit> {
    let wanted = Description { kind: code(b"auou"), part: code(b"ahal"), maker: code(b"appl"), flags: 0, mask: 0 };
    let found = AudioComponentFindNext(null_mut(), &wanted);
    let mut unit = null_mut();
    (!found.is_null() && AudioComponentInstanceNew(found, &mut unit) == 0).then_some(Unit(unit))
}

impl Unit {
    pub(super) unsafe fn set<T>(&self, id: u32, scope: u32, element: u32, data: &T) -> bool {
        AudioUnitSetProperty(self.0, id, scope, element, (data as *const T).cast(), std::mem::size_of::<T>() as u32) == 0
    }

    pub(super) unsafe fn get<T: Default>(&self, id: u32, scope: u32, element: u32) -> Option<T> {
        let mut data = T::default();
        let mut size = std::mem::size_of::<T>() as u32;
        (AudioUnitGetProperty(self.0, id, scope, element, (&raw mut data).cast(), &mut size) == 0).then_some(data)
    }

    pub(super) unsafe fn start(&self) -> bool {
        AudioUnitInitialize(self.0) == 0 && AudioOutputUnitStart(self.0) == 0
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        unsafe {
            AudioOutputUnitStop(self.0);
            AudioUnitUninitialize(self.0);
            AudioComponentInstanceDispose(self.0);
        }
    }
}

pub struct Phones {
    unit: Unit,
    link: *const Link,
    ear: UnsafeCell<Ear>,
    stats: Stats,
    pair: usize,
    pairs: UnsafeCell<Vec<Pair>>,
}

pub(super) const DEVICE: u32 = 2000;
pub(super) const FORMAT: u32 = 8;
const RENDER: u32 = 23;
pub(super) const LARGEST: u32 = 14;
pub(super) const BUFFER: u32 = u32::from_be_bytes(*b"fsiz");

pub(super) fn ticks() -> f64 {
    let mut base = [1u32; 2];
    unsafe { mach_timebase_info(&mut base) };
    base[0] as f64 / base[1] as f64 / 1e9
}

unsafe extern "C" fn fill(
    context: *mut c_void, _: *mut u32, time: *const Stamp, _: u32, frames: u32, data: *mut Buffers,
) -> i32 {
    let phones = &*(context as *const Phones);
    let count = frames as usize;
    let buffers = std::slice::from_raw_parts((*data).first.as_ptr(), (*data).count as usize);
    let pairs = &mut *phones.pairs.get();
    let taken = count.min(pairs.len());
    let host = if (*time).flags & 2 != 0 { (*time).host } else { mach_absolute_time() };
    (*phones.ear.get()).render(&*phones.link, &phones.stats, host, &mut pairs[..taken]);
    for (channel, buffer) in buffers.iter().enumerate() {
        if buffer.data.is_null() {
            continue;
        }
        let out = from_raw_parts_mut(buffer.data, count);
        out.fill(0.);
        if let Some(side) = channel.checked_sub(phones.pair).filter(|side| *side < 2) {
            for (out, pair) in out.iter_mut().zip(&pairs[..taken]) {
                *out = pair[side];
            }
        }
    }
    0
}

impl Phones {
    unsafe fn open(link: *const Link, device: u32, pair: usize, buffer: u32) -> Option<Box<Self>> {
        let unit = unit()?;
        KERNEL.get_or_init(Kernel::new);
        if !unit.set(DEVICE, 0, 0, &device) {
            return None;
        }
        if buffer > 0 {
            unit.set(BUFFER, 0, 0, &buffer);
        }
        let hardware: Format = unit.get(FORMAT, 2, 0)?;
        if hardware.rate <= 0. || hardware.channels < pair as u32 + 1 {
            return None;
        }
        let mut phones = Box::new(Phones {
            unit,
            link,
            ear: UnsafeCell::new(Ear::new(hardware.rate, ticks())),
            stats: Stats::default(),
            pair,
            pairs: UnsafeCell::new(vec![[0.; 2]; 4096]),
        });
        let call = Call { run: fill, context: (&raw mut *phones).cast() };
        let good = phones.unit.set(FORMAT, 1, 0, &Format::plain(hardware.rate, hardware.channels))
            && phones.unit.set(LARGEST, 0, 0, &4096u32)
            && phones.unit.set(RENDER, 1, 0, &call)
            && phones.unit.start();
        good.then_some(phones)
    }
}

unsafe fn link(rack: *const Rack, booth: bool) -> *const Link {
    if booth { &raw const (*rack).side.booth } else { &raw const (*rack).side.link }
}

#[no_mangle]
unsafe extern "C" fn nu_phones_open(rack: *const Rack, booth: bool, device: u32, pair: u32, buffer: u32) -> *mut Phones {
    let link = link(rack, booth);
    (*link).open.store(true, Relaxed);
    match Phones::open(link, device, pair as usize, buffer) {
        Some(phones) => Box::into_raw(phones),
        None => {
            (*link).open.store(false, Relaxed);
            null::<Phones>() as *mut _
        }
    }
}

#[no_mangle]
unsafe extern "C" fn nu_phones_close(rack: *const Rack, booth: bool, phones: *mut Phones) {
    (*link(rack, booth)).open.store(false, Relaxed);
    if !phones.is_null() {
        drop(Box::from_raw(phones));
    }
}

#[no_mangle]
unsafe extern "C" fn nu_phones_state(phones: *const Phones, out: *mut f64) {
    let stats = &(*phones).stats;
    let values = [
        stats.cycles.load(Relaxed) as f64,
        stats.faults.load(Relaxed) as f64,
        f32::from_bits(stats.late.load(Relaxed)) as f64,
        f32::from_bits(stats.pace.load(Relaxed)) as f64,
    ];
    std::ptr::copy_nonoverlapping(values.as_ptr(), out, values.len());
}

#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_listen(rack: *const Rack, booth: bool, on: bool) {
    (*link(rack, booth)).open.store(on, Relaxed);
}

#[no_mangle]
pub(super) unsafe extern "C" fn nu_rack_heard(rack: *const Rack, booth: bool, left: *mut f32, right: *mut f32, size: usize) -> usize {
    let link = &*link(rack, booth);
    let written = link.written.load(Acquire);
    let count = size.min(SIZE / 2).min(written as usize);
    for i in 0..count {
        let [l, r] = *link.data[(written as usize - count + i) % SIZE].get();
        left.add(i).write(l);
        right.add(i).write(r);
    }
    count
}

#[cfg(test)]
mod tests {
    use super::super::trials::residue;
    use super::*;
    use std::f64::consts::TAU;

    struct Bed {
        link: Link,
        ear: Ear,
        stats: Stats,
        made: u64,
        heard: u64,
        shake: u64,
    }

    impl Bed {
        const TICK: f64 = 1e-9;

        fn new(rate: f64) -> Self {
            Bed { link: Link::default(), ear: Ear::new(rate, Self::TICK), stats: Stats::default(), made: 0, heard: 0, shake: 1 }
        }

        fn jitter(&mut self, most: f64) -> f64 {
            self.shake ^= self.shake << 13;
            self.shake ^= self.shake >> 7;
            self.shake ^= self.shake << 17;
            (self.shake % 1000) as f64 / 1000. * most
        }

        #[allow(clippy::too_many_arguments)]
        fn run(
            &mut self, seconds: f64, engine: (f64, f64, usize), ears: (f64, f64, usize), cut: Option<(f64, f64)>,
            keep: &mut dyn FnMut(f64, &[Pair]),
        ) {
            let start = 1.;
            let (from, to) = (engine.0 * engine.1, ears.0 * ears.1);
            let end = self.heard as f64 / to + seconds;
            let mut out = vec![[0.; 2]; ears.2];
            while (self.heard as f64) / to < end {
                let now = self.heard as f64 / to;
                loop {
                    let due = self.made as f64 / from;
                    let late = self.jitter(0.0004);
                    if due - 0.004 + late > now {
                        break;
                    }
                    let wave: Vec<f32> =
                        (0..engine.2).map(|i| (0.5 * ((self.made + i as u64) as f64 / engine.0 * TAU * 997.).sin()) as f32).collect();
                    let host = ((start + due) / Self::TICK) as u64 + (self.jitter(4e-6) / Self::TICK) as u64;
                    if !cut.is_some_and(|(a, b)| (a..b).contains(&due)) {
                        self.link.push(host, engine.0, &wave, &wave);
                    }
                    self.made += engine.2 as u64;
                }
                let host = ((start + now + 0.002) / Self::TICK) as u64 + (self.jitter(4e-6) / Self::TICK) as u64;
                self.ear.render(&self.link, &self.stats, host, &mut out);
                keep(now, &out);
                self.heard += ears.2 as u64;
            }
        }
    }

    fn bend(x: &[f32]) -> f32 {
        x.windows(3).map(|w| (w[2] - 2. * w[1] + w[0]).abs()).fold(0., f32::max)
    }

    fn trial(seconds: f64, engine: (f64, f64, usize), ears: (f64, f64, usize)) {
        let mut bed = Bed::new(ears.0);
        let mut early = vec![];
        let mut late = vec![];
        let mut worst = 0f64;
        let (mut last, mut spare) = (0f32, [0f32; 2]);
        let mut click = 0f32;
        for lap in 0..(seconds / 10.).ceil() as usize {
            let last_lap = lap + 1 == (seconds / 10.).ceil() as usize;
            bed.run(10., engine, ears, None, &mut |now, out| {
                for x in out {
                    let bent = x[0] - 2. * spare[1] + spare[0];
                    click = click.max(bent.abs());
                    spare = [spare[1], x[0]];
                    last = x[0];
                }
                if (20.0..22.).contains(&now) {
                    early.extend(out.iter().map(|x| x[0]));
                }
                if last_lap {
                    late.extend(out.iter().map(|x| x[0]));
                }
            });
            if lap > 2 {
                let link = bed.link.mark().unwrap();
                let head = link.1 as f64;
                let lag = (head - bed.ear.at - bed.ear.reach) / engine.0;
                worst = worst.max(lag.abs());
            }
        }
        let true_pitch = 997. * engine.1 / ears.1;
        let (level, rest) = residue(&late[late.len() - ears.0 as usize..], ears.0, true_pitch);
        let ppm = f32::from_bits(bed.stats.pace.load(Relaxed));
        println!(
            "{seconds} s, {} to {} Hz, clocks {:+.0} ppm apart: rate found {ppm:+.1} ppm, faults {}, {:.1} ms behind, level {level:.4}, THD+N {rest:.1} dB, bend {click:.4}",
            engine.0, ears.0, (engine.1 / ears.1 - 1.) * 1e6,
            bed.stats.faults.load(Relaxed), f32::from_bits(bed.stats.late.load(Relaxed)),
        );
        assert_eq!(bed.stats.faults.load(Relaxed), 0);
        assert!((ppm as f64 - (engine.1 / ears.1 - 1.) * 1e6).abs() < 12.);
        assert!((level - 0.5).abs() < 0.001 && rest < -65.);
        assert!(click < 0.5 * (TAU * 997. / ears.0).powi(2) as f32 * 1.05 + 1e-3);
    }

    #[test]
    fn two_clocks_stay_together() {
        trial(60., (48000., 1.0001, 512), (48000., 0.9999, 256));
        trial(60., (44100., 0.9999, 512), (48000., 1.0001, 480));
        trial(60., (48000., 1.0001, 471), (44100., 0.9999, 128));
        trial(60., (48000., 1., 1024), (96000., 1.0002, 512));
    }

    #[test]
    #[ignore]
    fn one_hour_apart() {
        trial(3600., (48000., 1.0001, 512), (48000., 0.9999, 256));
        trial(3600., (44100., 0.9999, 512), (48000., 1.0001, 512));
    }

    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyDataSize(id: u32, address: *const Address, size: u32, extra: *const c_void, out: *mut u32) -> i32;
        fn AudioObjectGetPropertyData(id: u32, address: *const Address, size: u32, extra: *const c_void, taken: *mut u32, out: *mut c_void) -> i32;
    }

    unsafe fn property(id: u32, selector: &[u8; 4], scope: &[u8; 4]) -> Vec<u32> {
        let address = Address { selector: u32::from_be_bytes(*selector), scope: u32::from_be_bytes(*scope), element: 0 };
        let mut size = 0;
        AudioObjectGetPropertyDataSize(id, &address, 0, null(), &mut size);
        let mut out = vec![0u32; size.div_ceil(4) as usize];
        AudioObjectGetPropertyData(id, &address, 0, null(), &mut size, out.as_mut_ptr().cast());
        out
    }

    #[test]
    #[ignore]
    fn silence_through_a_virtual_device() {
        let device = unsafe {
            property(1, b"dev#", b"glob").into_iter().find(|id| {
                property(*id, b"tran", b"glob") == [u32::from_be_bytes(*b"virt")] && !property(*id, b"stm#", b"outp").is_empty()
            })
        };
        let Some(device) = device else { return println!("no virtual output here") };
        let link = Link::default();
        let tick = ticks();
        let phones = unsafe { Phones::open(&link, device, 0, 256) }.expect("the device opens");
        let quiet = [0f32; 512];
        let start = unsafe { mach_absolute_time() };
        let mut made = 0u64;
        while made < 48000 * 30 {
            let due = start + (made as f64 / 48000. / tick) as u64;
            while unsafe { mach_absolute_time() } < due {
                std::thread::sleep(std::time::Duration::from_micros(500));
            }
            link.push(due, 48000., &quiet, &quiet);
            made += 512;
        }
        let read = |value: &AtomicU32| f32::from_bits(value.load(Relaxed));
        println!(
            "rate {} Hz, cycles {}, faults {}, {:.1} ms behind, clock {:+.1} ppm",
            unsafe { (*phones.ear.get()).rate }, phones.stats.cycles.load(Relaxed), phones.stats.faults.load(Relaxed),
            read(&phones.stats.late), read(&phones.stats.pace),
        );
        assert!(phones.stats.cycles.load(Relaxed) > 1000);
        assert!(phones.stats.faults.load(Relaxed) < 3);
        drop(phones);
        assert!(unsafe { Phones::open(&link, 0xffff_fff0, 0, 256) }.is_none());
        assert!(unsafe { Phones::open(&link, device, 2, 256) }.is_none());
    }

    #[test]
    fn a_pause_fades_and_comes_back() {
        let mut bed = Bed::new(48000.);
        let mut all = vec![];
        bed.run(8., (48000., 1., 512), (48000., 1.0001, 256), Some((3., 5.)), &mut |_, out| all.extend(out.iter().map(|x| x[0])));
        assert!(bend(&all) < 0.5 * (TAU * 997. / 48000.).powi(2) as f32 + 0.02, "{}", bend(&all));
        assert!(all[48000 * 7 / 2..48000 * 9 / 2].iter().all(|x| *x == 0.));
        assert!(all[48000 * 6..].iter().any(|x| x.abs() > 0.49));
        println!("bend {}", bend(&all));
    }
}
