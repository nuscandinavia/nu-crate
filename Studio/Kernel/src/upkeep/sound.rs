use crate::pcm::Pcm;
use std::ffi::c_void;
use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
use std::path::Path;
use std::ptr::{null, null_mut};

pub const RATE: usize = 44_100;
const LONGEST: f64 = 4. * 3600.;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    packet: u32,
    packed: u32,
    frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

#[repr(C)]
struct Buffers {
    count: u64,
    channels: u32,
    size: u32,
    data: *mut c_void,
}

type Handle = *mut c_void;

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn ExtAudioFileOpenURL(url: *const c_void, file: *mut Handle) -> i32;
    fn ExtAudioFileSetProperty(file: Handle, id: u32, size: u32, data: *const c_void) -> i32;
    fn ExtAudioFileRead(file: Handle, frames: *mut u32, data: *mut Buffers) -> i32;
    fn ExtAudioFileDispose(file: Handle) -> i32;
    fn AudioFileOpenURL(url: *const c_void, access: i8, hint: u32, file: *mut Handle) -> i32;
    fn AudioFileGetProperty(file: Handle, id: u32, size: *mut u32, data: *mut c_void) -> i32;
    fn AudioFileClose(file: Handle) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, bytes: *const u8, count: isize, folder: u8) -> *const c_void;
    fn CFRelease(item: *const c_void);
}

fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

struct Url(*const c_void);
impl Url {
    fn new(path: &Path) -> Option<Self> {
        let bytes = path.as_os_str().as_bytes();
        if bytes.is_empty() || bytes.contains(&0) {
            return None;
        }
        let url = unsafe { CFURLCreateFromFileSystemRepresentation(null(), bytes.as_ptr(), bytes.len() as isize, 0) };
        (!url.is_null()).then_some(Self(url))
    }
}
impl Drop for Url {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

struct Reader(Handle);
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { ExtAudioFileDispose(self.0) };
    }
}

struct Header(Handle);
impl Header {
    fn read<T: Default>(&self, name: &[u8; 4]) -> Option<T> {
        let mut value = T::default();
        let mut size = std::mem::size_of::<T>() as u32;
        let state = unsafe { AudioFileGetProperty(self.0, code(name), &mut size, (&mut value as *mut T).cast()) };
        (state == 0 && size as usize == std::mem::size_of::<T>()).then_some(value)
    }
}
impl Drop for Header {
    fn drop(&mut self) {
        unsafe { AudioFileClose(self.0) };
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Facts {
    pub seconds: f64,
    pub rate: u32,
    pub bits: u32,
    pub kbps: u32,
    pub kind: u32,
    pub size: u64,
}

pub fn facts(path: &Path) -> Option<Facts> {
    let info = std::fs::metadata(path).ok().filter(|i| i.is_file() && i.size() > 0)?;
    let url = Url::new(path)?;
    let mut file = null_mut();
    if unsafe { AudioFileOpenURL(url.0, 1, 0, &mut file) } != 0 || file.is_null() {
        return None;
    }
    let file = Header(file);
    let form: Format = file.read(b"dfmt")?;
    let seconds: f64 = file.read(b"edur")?;
    let kind = match &file.read::<u32>(b"ffmt")?.to_be_bytes() {
        b"MPG3" => 1,
        b"m4af" | b"mp4f" | b"m4bf" | b"adts" => 4,
        b"flac" => 5,
        b"WAVE" | b"RF64" | b"BW64" => 11,
        b"AIFF" | b"AIFC" => 12,
        _ => return None,
    };
    let bits = if form.bits > 0 { form.bits } else { file.read::<i32>(b"sbtd").map_or(16, |b| b.unsigned_abs().max(16)) };
    let plain = matches!(kind, 11 | 12) && form.bits > 0;
    let kbps = if plain { form.rate * f64::from(form.bits * form.channels) } else { file.read::<u32>(b"brat").map_or(0., f64::from) } / 1000.;
    (seconds > 0. && seconds < LONGEST && form.rate > 0.).then_some(Facts {
        seconds,
        rate: form.rate as u32,
        bits,
        kbps: kbps.round() as u32,
        kind,
        size: info.size(),
    })
}

pub struct Sound {
    pub mid: Vec<f32>,
    pub side: Vec<f32>,
}

impl Sound {
    pub fn read(path: &Path) -> Option<Self> {
        Self::plain(path).or_else(|| Self::decoded(path))
    }

    fn plain(path: &Path) -> Option<Self> {
        let pcm = Pcm::open(path).filter(|p| p.rate == RATE as f64 && p.frames < RATE * LONGEST as usize)?;
        let (mut mid, mut side) = (vec![0.; pcm.frames], vec![0.; pcm.frames]);
        let mut hold = Vec::new();
        for (n, (left, right)) in mid.chunks_mut(65536).zip(side.chunks_mut(65536)).enumerate() {
            pcm.sides(n * 65536, left, right, &mut hold).ok()?;
        }
        Some(Self::split(mid, side))
    }

    fn split(mut left: Vec<f32>, mut right: Vec<f32>) -> Self {
        for (l, r) in left.iter_mut().zip(&mut right) {
            (*l, *r) = ((*l + *r) * 0.5, (*l - *r) * 0.5);
        }
        Self { mid: left, side: right }
    }

    fn decoded(path: &Path) -> Option<Self> {
        let (mut left, mut right) = (Vec::new(), Vec::new());
        decode(path, &mut |l, r| {
            left.extend_from_slice(l);
            right.extend_from_slice(r);
            true
        })?;
        (!left.is_empty()).then(|| Self::split(left, right))
    }
}

type Take<'a> = &'a mut dyn FnMut(&[f32], &[f32]) -> bool;

pub fn blocks(path: &Path, take: Take) -> Option<()> {
    let Some(pcm) = Pcm::open(path).filter(|p| p.rate == RATE as f64) else { return decode(path, take) };
    let (mut left, mut right, mut hold) = (vec![0.; 65536], vec![0.; 65536], Vec::new());
    for from in (0..pcm.frames).step_by(65536) {
        let count = 65536.min(pcm.frames - from);
        pcm.sides(from, &mut left[..count], &mut right[..count], &mut hold).ok()?;
        if !take(&left[..count], &right[..count]) {
            break;
        }
    }
    Some(())
}

fn decode(path: &Path, take: Take) -> Option<()> {
    let url = Url::new(path)?;
    let mut file = null_mut();
    if unsafe { ExtAudioFileOpenURL(url.0, &mut file) } != 0 || file.is_null() {
        return None;
    }
    let file = Reader(file);
    let wanted = Format { rate: RATE as f64, id: code(b"lpcm"), flags: 9, packet: 8, packed: 1, frame: 8, channels: 2, bits: 32, reserved: 0 };
    let size = std::mem::size_of::<Format>() as u32;
    if unsafe { ExtAudioFileSetProperty(file.0, code(b"cfmt"), size, (&wanted as *const Format).cast()) } != 0 {
        return None;
    }
    let mut block = vec![[0f32; 2]; 32768];
    let (mut left, mut right) = (vec![0f32; 32768], vec![0f32; 32768]);
    let mut seen = 0;
    loop {
        let mut frames = block.len() as u32;
        let mut data = Buffers { count: 1, channels: 2, size: frames * 8, data: block.as_mut_ptr().cast() };
        if unsafe { ExtAudioFileRead(file.0, &mut frames, &mut data) } != 0 || seen > RATE * LONGEST as usize {
            return None;
        }
        if frames == 0 {
            return Some(());
        }
        let count = frames as usize;
        for ((pair, l), r) in block[..count].iter().zip(&mut left).zip(&mut right) {
            [*l, *r] = *pair;
        }
        seen += count;
        if !take(&left[..count], &right[..count]) {
            return Some(());
        }
    }
}
