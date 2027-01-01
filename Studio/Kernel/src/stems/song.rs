use crate::pcm::Pcm;
use std::f64::consts::PI;
use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

pub const LONGEST: usize = 2 * 3600;
const UNKNOWN_BYTES: usize = 1 << 30;

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(super) struct Format {
    pub rate: f64,
    pub id: u32,
    pub flags: u32,
    pub packet: u32,
    pub packed: u32,
    pub frame: u32,
    pub channels: u32,
    pub bits: u32,
    pub reserved: u32,
}

#[repr(C)]
pub(super) struct Buffers {
    pub count: u64,
    pub channels: u32,
    pub size: u32,
    pub data: *mut c_void,
}

pub(super) fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn ExtAudioFileOpenURL(url: *const c_void, file: *mut *mut c_void) -> i32;
    fn ExtAudioFileGetProperty(file: *mut c_void, id: u32, size: *mut u32, data: *mut c_void) -> i32;
    fn ExtAudioFileSetProperty(file: *mut c_void, id: u32, size: u32, data: *const c_void) -> i32;
    fn ExtAudioFileRead(file: *mut c_void, frames: *mut u32, data: *mut Buffers) -> i32;
    fn ExtAudioFileDispose(file: *mut c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, bytes: *const u8, count: isize, folder: u8) -> *const c_void;
    fn CFRelease(item: *const c_void);
}

struct Handle(*mut c_void);

fn opened(path: &Path) -> Option<(Handle, Format)> {
    let bytes = path.as_os_str().as_bytes();
    let mut file = null_mut();
    let state = unsafe {
        let url = CFURLCreateFromFileSystemRepresentation(null(), bytes.as_ptr(), bytes.len() as isize, 0);
        if url.is_null() {
            return None;
        }
        let state = ExtAudioFileOpenURL(url, &mut file);
        CFRelease(url);
        state
    };
    if state != 0 || file.is_null() {
        return None;
    }
    let file = Handle(file);
    let mut own = Format::default();
    let mut size = std::mem::size_of::<Format>() as u32;
    let state = unsafe { ExtAudioFileGetProperty(file.0, code(b"ffmt"), &mut size, (&mut own as *mut Format).cast()) };
    (state == 0).then_some((file, own))
}

pub fn seconds(path: &Path) -> Option<f64> {
    if let Some(pcm) = Pcm::open(path) {
        return Some(pcm.frames as f64 / pcm.rate);
    }
    let (file, own) = opened(path)?;
    let (mut frames, mut size) = (0i64, 8);
    let state = unsafe { ExtAudioFileGetProperty(file.0, code(b"#frm"), &mut size, (&mut frames as *mut i64).cast()) };
    (state == 0 && frames > 0 && own.rate > 0.).then(|| frames as f64 / own.rate)
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { ExtAudioFileDispose(self.0) };
    }
}

pub struct Song {
    pub rate: u32,
    pub sides: [Vec<f32>; 2],
}

impl Song {
    pub fn read(path: &Path) -> Result<Self, &'static str> {
        let length = seconds(path);
        if length.is_some_and(|s| s >= LONGEST as f64) {
            return Err("long");
        }
        if let Some(song) = Self::plain(path) {
            return Ok(song);
        }
        Self::decoded(path, length, UNKNOWN_BYTES)
    }

    pub fn frames(&self) -> usize {
        self.sides[0].len()
    }

    fn plain(path: &Path) -> Option<Self> {
        let pcm = Pcm::open(path).filter(|pcm| pcm.rate.fract() == 0. && pcm.frames < LONGEST * pcm.rate as usize)?;
        let mut sides = [vec![0.; pcm.frames], vec![0.; pcm.frames]];
        let [left, right] = &mut sides;
        let mut hold = vec![];
        for (n, (left, right)) in left.chunks_mut(65536).zip(right.chunks_mut(65536)).enumerate() {
            pcm.sides(n * 65536, left, right, &mut hold).ok()?;
        }
        Some(Song { rate: pcm.rate as u32, sides })
    }

    pub(super) fn decoded(path: &Path, length: Option<f64>, bytes: usize) -> Result<Self, &'static str> {
        let (file, own) = opened(path).ok_or("unreadable")?;
        let size = std::mem::size_of::<Format>() as u32;
        if !(1..=2).contains(&own.channels) || !(8000. ..=192_000.).contains(&own.rate) || own.rate.fract() != 0. {
            return Err("unreadable");
        }
        let declared = (length.unwrap_or_default() * own.rate).ceil() as usize;
        let limit = declared.max(bytes / std::mem::size_of::<[f32; 2]>());
        let wide = own.channels * 4;
        let asked = Format { rate: own.rate, id: code(b"lpcm"), flags: 9, packet: wide, packed: 1, frame: wide, channels: own.channels, bits: 32, reserved: 0 };
        if unsafe { ExtAudioFileSetProperty(file.0, code(b"cfmt"), size, (&asked as *const Format).cast()) } != 0 {
            return Err("unreadable");
        }
        let mut sides = [vec![], vec![]];
        let mut block = vec![0f32; 32768 * own.channels as usize];
        loop {
            let mut frames = 32768;
            let mut data = Buffers { count: 1, channels: own.channels, size: (block.len() * 4) as u32, data: block.as_mut_ptr().cast() };
            if unsafe { ExtAudioFileRead(file.0, &mut frames, &mut data) } != 0 {
                return Err("unreadable");
            }
            if frames == 0 {
                break;
            }
            let next = sides[0].len() + frames as usize;
            if next >= LONGEST * own.rate as usize {
                return Err("long");
            }
            if next > limit {
                return Err("large");
            }
            for row in block.chunks_exact(own.channels as usize).take(frames as usize) {
                sides[0].push(row[0]);
                sides[1].push(row[row.len() - 1]);
            }
        }
        if sides[0].is_empty() {
            return Err("unreadable");
        }
        Ok(Song { rate: own.rate as u32, sides })
    }

    pub fn key(&self) -> String {
        const TURN: [u64; 4] = [0x9e37_79b9_7f4a_7c15, 0xbf58_476d_1ce4_e5b9, 0x94d0_49bb_1331_11eb, 0xd6e8_feb8_6659_fd93];
        let mut lanes = [self.frames() as u64, self.rate as u64, 3, 5];
        let mut mix = |words: [u64; 4]| {
            for ((lane, word), turn) in lanes.iter_mut().zip(words).zip(TURN) {
                *lane = (*lane ^ word).wrapping_mul(turn).rotate_left(29);
                *lane ^= *lane >> 32;
            }
        };
        for side in &self.sides {
            let whole = side.chunks_exact(8);
            let mut rest = [0f32; 8];
            rest[..whole.remainder().len()].copy_from_slice(whole.remainder());
            for part in whole.chain([&rest[..]]) {
                let pair = |i: usize| (part[i].to_bits() as u64) << 32 | part[i + 1].to_bits() as u64;
                mix([pair(0), pair(2), pair(4), pair(6)]);
            }
        }
        let end = |a: u64, b: u64| {
            let x = (a ^ b.rotate_left(17)).wrapping_mul(TURN[1]);
            (x ^ x >> 31).wrapping_mul(TURN[2])
        };
        format!("{:016x}{:016x}", end(lanes[0], lanes[1]), end(lanes[2] ^ lanes[0], lanes[3]))
    }
}

pub struct Sinc {
    up: usize,
    down: usize,
    half: usize,
    rows: Vec<f32>,
}

impl Sinc {
    const CROSSINGS: f64 = 32.;

    pub fn new(from: u32, to: u32) -> Self {
        let mut pair = (from, to);
        while pair.1 != 0 {
            pair = (pair.1, pair.0 % pair.1);
        }
        let (up, down) = ((to / pair.0) as usize, (from / pair.0) as usize);
        let cut = if from == to { 1. } else { (to as f64 / from as f64).min(1.) * 0.975 };
        let half = (Self::CROSSINGS / cut).ceil() as usize;
        let bessel = |x: f64| {
            let (mut sum, mut term) = (1., 1.);
            for k in 1..40 {
                term *= (x / 2. / k as f64).powi(2);
                sum += term;
            }
            sum
        };
        let mut rows = vec![0.; up * 2 * half];
        for (phase, row) in rows.chunks_exact_mut(2 * half).enumerate() {
            let mut sum = 0.;
            let taps: Vec<f64> = (0..2 * half)
                .map(|i| {
                    let x = i as f64 - (half - 1) as f64 - phase as f64 / up as f64;
                    let edge = 1. - (x / half as f64).powi(2);
                    let sinc = if x == 0. { 1. } else { (PI * x * cut).sin() / (PI * x * cut) };
                    let tap = if edge > 0. { sinc * bessel(9. * edge.sqrt()) } else { 0. };
                    sum += tap;
                    tap
                })
                .collect();
            row.iter_mut().zip(taps).for_each(|(row, tap)| *row = (tap / sum) as f32);
        }
        Sinc { up, down, half, rows }
    }

    pub fn same(&self) -> bool {
        self.up == self.down
    }

    pub fn size(&self, frames: usize) -> usize {
        (frames * self.up).div_ceil(self.down)
    }

    pub fn reach(&self, from: usize, to: usize) -> (usize, usize) {
        if self.same() {
            return (from, to);
        }
        ((from * self.down / self.up).saturating_sub(self.half), to * self.down / self.up + self.half + 1)
    }

    pub fn run(&self, input: &[f32], from: usize, out: &mut [f32]) {
        if self.same() {
            out.fill(0.);
            let count = input.len().saturating_sub(from).min(out.len());
            out[..count].copy_from_slice(&input[from..from + count]);
            return;
        }
        let wide = 2 * self.half;
        let mut edge = vec![0f32; wide];
        for (i, out) in out.iter_mut().enumerate() {
            let at = (from + i) * self.down;
            let (whole, phase) = (at / self.up, at % self.up);
            let row = &self.rows[phase * wide..][..wide];
            let first = whole as isize + 1 - self.half as isize;
            let part = if first >= 0 && first as usize + wide <= input.len() {
                &input[first as usize..][..wide]
            } else {
                for (k, x) in edge.iter_mut().enumerate() {
                    *x = usize::try_from(first + k as isize).ok().and_then(|k| input.get(k)).copied().unwrap_or(0.);
                }
                &edge
            };
            let mut sums = [0f32; 8];
            for (a, b) in part.as_chunks::<8>().0.iter().zip(row.as_chunks::<8>().0) {
                for k in 0..8 {
                    sums[k] += a[k] * b[k];
                }
            }
            let tail = wide / 8 * 8;
            *out = sums.iter().sum::<f32>() + part[tail..].iter().zip(&row[tail..]).map(|(a, b)| a * b).sum::<f32>();
        }
    }

    pub fn all(&self, input: &[f32]) -> Vec<f32> {
        let mut out = vec![0.; self.size(input.len())];
        let step = out.len().div_ceil(4).max(1 << 14);
        std::thread::scope(|scope| {
            for (n, out) in out.chunks_mut(step).enumerate() {
                scope.spawn(move || self.run(input, n * step, out));
            }
        });
        out
    }
}
