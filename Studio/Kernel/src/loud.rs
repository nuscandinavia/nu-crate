use std::{
    collections::HashMap,
    f64::consts::PI,
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Mutex,
};

const TARGET: f64 = -6.0;
const BOOST: f64 = 9.0;
const CUT: f64 = 12.0;
const MARGIN: f64 = 1.0;
const HEAD: &[u8; 16] = b"NULOUD01\0\0\0\0\0\0\0\0";

#[derive(Clone, Copy)]
struct Stage {
    b: [f64; 3],
    a: [f64; 2],
    s: [[f64; 2]; 2],
}

impl Stage {
    fn shelf(rate: f64) -> Self {
        let k = (PI * 1681.974450955533 / rate).tan();
        let q = 0.7071752369554196;
        let top = 10f64.powf(3.999843853973347 / 20.);
        let mid = top.powf(0.4996667741545416);
        let norm = 1. + k / q + k * k;
        Stage {
            b: [(top + mid * k / q + k * k) / norm, 2. * (k * k - top) / norm, (top - mid * k / q + k * k) / norm],
            a: [2. * (k * k - 1.) / norm, (1. - k / q + k * k) / norm],
            s: [[0.; 2]; 2],
        }
    }

    fn pass(rate: f64) -> Self {
        let k = (PI * 38.13547087602444 / rate).tan();
        let q = 0.5003270373238773;
        let norm = 1. + k / q + k * k;
        Stage { b: [1., -2., 1.], a: [2. * (k * k - 1.) / norm, (1. - k / q + k * k) / norm], s: [[0.; 2]; 2] }
    }

    #[inline(always)]
    fn step(&mut self, x: [f64; 2]) -> [f64; 2] {
        let mut y = [0.; 2];
        for i in 0..2 {
            y[i] = self.b[0] * x[i] + self.s[0][i];
            self.s[0][i] = self.b[1] * x[i] - self.a[0] * y[i] + self.s[1][i];
            self.s[1][i] = self.b[2] * x[i] - self.a[1] * y[i];
        }
        y
    }
}

pub struct Meter {
    stages: [Stage; 2],
    hop: usize,
    filled: usize,
    energy: f64,
    parts: Vec<f64>,
    peak: f32,
}

fn level(energy: f64) -> f64 {
    -0.691 + 10. * energy.max(1e-30).log10()
}

fn windows(parts: &[f64], size: usize) -> impl Iterator<Item = f64> + '_ {
    let mut sums = vec![0.; parts.len() + 1];
    for (i, x) in parts.iter().enumerate() {
        sums[i + 1] = sums[i] + x;
    }
    (size..sums.len()).map(move |i| (sums[i] - sums[i - size]) / size as f64)
}

fn above(all: &[f64], gate: f64) -> Vec<f64> {
    all.iter().copied().filter(|e| level(*e) > gate).collect()
}

fn mean(all: &[f64]) -> f64 {
    all.iter().sum::<f64>() / all.len() as f64
}

impl Meter {
    fn new(rate: f64) -> Self {
        Meter {
            stages: [Stage::shelf(rate), Stage::pass(rate)],
            hop: (rate / 10.).round() as usize,
            filled: 0,
            energy: 0.,
            parts: Vec::with_capacity(4096),
            peak: 0.,
        }
    }

    fn feed(&mut self, left: &[f32], right: &[f32]) {
        let mut stages = self.stages;
        for (&l, &r) in left.iter().zip(right) {
            self.peak = self.peak.max(l.abs()).max(r.abs());
            let y = stages[0].step([l as f64, r as f64]);
            let [a, b] = stages[1].step(y);
            self.energy += a * a + b * b;
            self.filled += 1;
            if self.filled == self.hop {
                self.parts.push(self.energy / self.hop as f64);
                (self.filled, self.energy) = (0, 0.);
            }
        }
        for stage in &mut stages {
            for s in stage.s.iter_mut().flatten() {
                if s.abs() < 1e-30 {
                    *s = 0.;
                }
            }
        }
        self.stages = stages;
    }

    fn whole(&self) -> Option<f64> {
        let blocks: Vec<f64> = windows(&self.parts, 4).collect();
        let heard = above(&blocks, -70.);
        if heard.is_empty() {
            return None;
        }
        Some(level(mean(&above(&heard, level(mean(&heard)) - 10.))))
    }

    fn drops(&self) -> Option<f64> {
        let whole = self.whole()?;
        let size = 30.min(self.parts.len());
        let mut long = above(&windows(&self.parts, size).collect::<Vec<_>>(), (whole - 20.).max(-70.));
        if long.is_empty() {
            return Some(whole);
        }
        long.sort_unstable_by(f64::total_cmp);
        Some(level(long[(long.len() - 1) * 95 / 100]))
    }
}

pub fn gain(loud: f64, peak: f64, headroom: f64) -> f64 {
    if !loud.is_finite() || !peak.is_finite() || loud < -60. {
        return 0.;
    }
    let want = (TARGET - loud).clamp(-CUT, BOOST);
    let room = (headroom - MARGIN - peak).max(0.);
    (want.min(room) * 10.).round() / 10.
}

#[derive(Default)]
struct Store {
    path: Option<PathBuf>,
    known: Option<HashMap<u64, [f32; 2]>>,
}

static STORE: Mutex<Store> = Mutex::new(Store { path: None, known: None });

impl Store {
    fn open(path: Option<&Path>) -> Self {
        let mut known = HashMap::new();
        let mut path = path.map(Path::to_path_buf);
        let mut bytes = vec![];
        if let Some(file) = &path {
            if File::open(file).and_then(|mut f| f.read_to_end(&mut bytes)).is_ok() && !bytes.is_empty() {
                if bytes.len() >= 16 && bytes[..16] == HEAD[..] {
                    for row in bytes[16..].chunks_exact(16) {
                        let part = |i: usize| f32::from_le_bytes(row[i..i + 4].try_into().unwrap());
                        known.insert(u64::from_le_bytes(row[..8].try_into().unwrap()), [part(8), part(12)]);
                    }
                } else {
                    path = None;
                }
            }
        }
        Store { path, known: Some(known) }
    }

    fn keep(&mut self, key: u64, value: [f32; 2]) {
        self.known.get_or_insert_default().insert(key, value);
        let Some(path) = &self.path else { return };
        let Ok(mut file) = OpenOptions::new().create(true).append(true).mode(0o600).open(path) else { return };
        let size = file.metadata().map_or(0, |m| m.len());
        let mut row = vec![];
        if size == 0 {
            row.extend(HEAD);
        } else if size % 16 != 0 && file.set_len(size - size % 16).is_err() {
            return;
        }
        row.extend(key.to_le_bytes());
        row.extend(value[0].to_le_bytes());
        row.extend(value[1].to_le_bytes());
        let _ = file.write_all(&row);
    }
}

fn mark(path: &[u8], size: u64, changed: f64) -> u64 {
    path.iter()
        .copied()
        .chain(size.to_le_bytes())
        .chain(changed.to_bits().to_le_bytes())
        .fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

#[no_mangle]
extern "C" fn nu_loud_new(rate: f64) -> *mut Meter {
    if !(8000.0..=384000.0).contains(&rate) {
        return std::ptr::null_mut();
    }
    Box::into_raw(Box::new(Meter::new(rate)))
}

/// # Safety
/// meter comes from nu_loud_new. left and right hold count floats each.
#[no_mangle]
unsafe extern "C" fn nu_loud_feed(meter: *mut Meter, left: *const f32, right: *const f32, count: usize) {
    if let Some(meter) = meter.as_mut() {
        meter.feed(std::slice::from_raw_parts(left, count), std::slice::from_raw_parts(right, count));
    }
}

/// # Safety
/// meter comes from nu_loud_new and is released here. out holds two doubles.
#[no_mangle]
unsafe extern "C" fn nu_loud_done(meter: *mut Meter, out: *mut f64) -> bool {
    if meter.is_null() {
        return false;
    }
    let meter = Box::from_raw(meter);
    let Some(loud) = meter.drops() else { return false };
    out.write(loud);
    out.add(1).write(20. * (meter.peak.max(1e-6) as f64).log10());
    true
}

/// # Safety
/// path holds length bytes, or is null for a store that is never written.
#[no_mangle]
unsafe extern "C" fn nu_loud_open(path: *const u8, length: usize) {
    let bytes = (!path.is_null()).then(|| std::slice::from_raw_parts(path, length));
    let next = Store::open(bytes.map(|b| Path::new(std::ffi::OsStr::from_bytes(b))));
    if let Ok(mut store) = STORE.lock() {
        *store = next;
    }
}

/// # Safety
/// path holds length bytes.
#[no_mangle]
unsafe extern "C" fn nu_loud_key(path: *const u8, length: usize, size: u64, changed: f64) -> u64 {
    mark(std::slice::from_raw_parts(path, length), size, changed)
}

/// # Safety
/// out holds two doubles.
#[no_mangle]
unsafe extern "C" fn nu_loud_find(key: u64, out: *mut f64) -> bool {
    let found = STORE.lock().ok().and_then(|s| s.known.as_ref()?.get(&key).copied());
    let Some([loud, peak]) = found else { return false };
    out.write(loud as f64);
    out.add(1).write(peak as f64);
    true
}

#[no_mangle]
extern "C" fn nu_loud_keep(key: u64, loud: f64, peak: f64) {
    if let Ok(mut store) = STORE.lock() {
        store.keep(key, [loud as f32, peak as f32]);
    }
}

#[no_mangle]
extern "C" fn nu_loud_gain(loud: f64, peak: f64, headroom: f64) -> f64 {
    gain(loud, peak, headroom)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: f64, hertz: f64, level: f64, seconds: f64) -> Vec<f32> {
        let top = 10f64.powf(level / 20.);
        (0..(rate * seconds) as usize).map(|i| (top * (2. * PI * hertz * i as f64 / rate).sin()) as f32).collect()
    }

    fn measure(rate: f64, left: &[f32], right: &[f32]) -> Meter {
        let mut meter = Meter::new(rate);
        for (l, r) in left.chunks(4096).zip(right.chunks(4096)) {
            meter.feed(l, r);
        }
        meter
    }

    #[test]
    fn matches_the_broadcast_standard() {
        for rate in [44100., 48000., 88200., 96000.] {
            let one = tone(rate, 997., 0., 20.);
            let still = vec![0.; one.len()];
            assert!((measure(rate, &one, &still).whole().unwrap() + 3.01).abs() < 0.02);
            for level in [-23., -33., -8.] {
                let both = tone(rate, 1000., level, 20.);
                let meter = measure(rate, &both, &both);
                assert!((meter.whole().unwrap() - level).abs() < 0.05, "{rate} {level} {:?}", meter.whole());
                assert!((meter.drops().unwrap() - level).abs() < 0.05);
            }
        }
    }

    #[test]
    fn gates_like_the_standard() {
        let rate = 48000.;
        let mut all = vec![];
        for (level, seconds) in [(-36., 10.), (-23., 60.), (-36., 10.)] {
            all.extend(tone(rate, 1000., level, seconds));
        }
        assert!((measure(rate, &all, &all).whole().unwrap() + 23.).abs() < 0.1);
        let mut all = vec![];
        for (level, seconds) in [(-72., 10.), (-36., 10.), (-23., 60.), (-36., 10.), (-72., 10.)] {
            all.extend(tone(rate, 1000., level, seconds));
        }
        assert!((measure(rate, &all, &all).whole().unwrap() + 23.).abs() < 0.1);
    }

    #[test]
    fn the_drop_decides_not_the_breakdown() {
        let rate = 44100.;
        let song = |quiet: f64| {
            let mut all = tone(rate, 200., -20., quiet);
            all.extend(tone(rate, 200., -8., 40.));
            all.extend(tone(rate, 200., -20., quiet));
            measure(rate, &all, &all)
        };
        let (short, long) = (song(10.), song(90.));
        assert!((short.drops().unwrap() - long.drops().unwrap()).abs() < 0.05);
        assert!((short.whole().unwrap() - long.whole().unwrap()).abs() > 0.05);
    }

    #[test]
    fn silence_and_short_files() {
        assert!(measure(44100., &[0.; 441000], &[0.; 441000]).drops().is_none());
        assert!(measure(44100., &[], &[]).drops().is_none());
        assert!(measure(44100., &[0.5; 4000], &[0.5; 4000]).drops().is_none());
        assert!(measure(44100., &tone(44100., 500., -10., 1.), &tone(44100., 500., -10., 1.)).drops().is_some());
    }

    #[test]
    fn gain_levels_and_never_clips() {
        assert_eq!(gain(-6., 0., 6.), 0.);
        assert_eq!(gain(-3.5, 0.3, 6.), -2.5);
        assert_eq!(gain(-9., 0., 6.), 3.);
        assert_eq!(gain(-16., 0., 6.), 5.);
        assert_eq!(gain(-16., 0., 0.), 0.);
        assert_eq!(gain(-16., -12., 0.), 9.);
        assert_eq!(gain(f64::NAN, 0., 6.), 0.);
        for loud in -400..20 {
            for peak in [-20., -6., -1., 0., 1.2] {
                for headroom in [0., 6.] {
                    let g = gain(loud as f64 / 10., peak, headroom);
                    assert!((-CUT..=BOOST).contains(&g) && (g <= 0. || peak + g <= headroom - MARGIN + 0.051));
                }
            }
        }
    }

    #[test]
    fn the_store_survives_a_cut_write_and_leaves_strangers_alone() {
        let folder = std::env::temp_dir().join(format!("nu-loud-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("loudness.bin");
        let mut store = Store::open(Some(&path));
        store.keep(1, [-7.5, 0.]);
        store.keep(2, [-9., -1.]);
        store.keep(1, [-7.25, 0.]);
        let mut bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 64);
        bytes.extend([1, 2, 3]);
        std::fs::write(&path, &bytes).unwrap();
        let mut store = Store::open(Some(&path));
        assert_eq!(store.known.as_ref().unwrap()[&1], [-7.25, 0.]);
        store.keep(3, [-6., 0.]);
        let store = Store::open(Some(&path));
        assert_eq!(store.known.as_ref().unwrap().len(), 3);
        assert_eq!(store.known.as_ref().unwrap()[&3], [-6., 0.]);
        std::fs::write(&path, b"something else entirely").unwrap();
        let mut store = Store::open(Some(&path));
        store.keep(4, [-6., 0.]);
        assert_eq!(std::fs::read(&path).unwrap(), b"something else entirely");
        std::fs::remove_dir_all(&folder).unwrap();
        assert_ne!(mark(b"/a", 1, 2.), mark(b"/a", 2, 2.));
        assert_ne!(mark(b"/a", 1, 2.), mark(b"/a", 1, 2.5));
    }

    #[test]
    fn five_minutes_take_little_time() {
        let song = tone(44100., 90., -8., 300.);
        let start = std::time::Instant::now();
        assert!(measure(44100., &song, &song).drops().is_some());
        println!("five minutes measured in {:.0?}", start.elapsed());
    }
}
