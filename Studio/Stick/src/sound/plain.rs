use std::{fs::File, io, os::unix::fs::FileExt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Unsigned8,
    Signed8,
    Whole16,
    Whole24,
    Whole32,
    Float32,
    Float64,
}

impl Cell {
    fn bytes(self) -> usize {
        match self {
            Self::Unsigned8 | Self::Signed8 => 1,
            Self::Whole16 => 2,
            Self::Whole24 => 3,
            Self::Whole32 | Self::Float32 => 4,
            Self::Float64 => 8,
        }
    }

    pub fn bits(self) -> u32 {
        self.bytes() as u32 * 8
    }

    fn whole(bits: u16) -> Option<Self> {
        Some(match bits {
            16 => Self::Whole16,
            24 => Self::Whole24,
            32 => Self::Whole32,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub cell: Cell,
    pub big: bool,
    pub named: bool,
    pub channels: usize,
    pub rate: u32,
    pub start: u64,
    pub frames: u64,
}

pub enum Head {
    Known(Plan, super::Kind),
    Other,
    Wrong(&'static str),
}

struct Chunks<'a> {
    file: &'a File,
    at: u64,
    size: u64,
    big: bool,
    left: usize,
}

impl Iterator for Chunks<'_> {
    type Item = ([u8; 4], u64, u32, Vec<u8>);
    fn next(&mut self) -> Option<Self::Item> {
        self.left = self.left.checked_sub(1)?;
        let have = 48.min(self.size.saturating_sub(self.at)) as usize;
        if have < 8 {
            return None;
        }
        let mut bytes = vec![0; have];
        self.file.read_exact_at(&mut bytes, self.at).ok()?;
        let length = bytes[4..8].try_into().map(if self.big { u32::from_be_bytes } else { u32::from_le_bytes }).ok()?;
        let body = self.at + 8;
        self.at = body + u64::from(length) + u64::from(length % 2);
        let name = bytes[..4].try_into().ok()?;
        bytes.drain(..8);
        Some((name, body, length, bytes))
    }
}

fn rate(bytes: &[u8]) -> Option<u32> {
    let power = i32::from(u16::from_be_bytes(bytes.get(..2)?.try_into().ok()?));
    let digits = u64::from_be_bytes(bytes.get(2..10)?.try_into().ok()?);
    let value = digits as f64 * 2f64.powi(power - 16383 - 63);
    (power < 0x8000 && (1.0..4e9).contains(&value)).then_some(value as u32)
}

fn little(bytes: &[u8], at: usize) -> u16 {
    bytes.get(at..at + 2).map_or(0, |two| u16::from_le_bytes([two[0], two[1]]))
}

fn wave(bytes: &[u8]) -> Option<Option<(Cell, usize, u32)>> {
    let (channels, bits) = (little(bytes, 2), little(bytes, 14));
    let rate = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?);
    const TAIL: [u8; 14] = [0, 0, 0, 0, 16, 0, 128, 0, 0, 170, 0, 56, 155, 113];
    let form = match little(bytes, 0) {
        0xfffe if bytes.get(26..40).is_some_and(|tail| tail == TAIL) => little(bytes, 24),
        form => form,
    };
    let cell = match (form, bits) {
        (1, 8) => Cell::Unsigned8,
        (1, bits) => match Cell::whole(bits) {
            Some(cell) => cell,
            None => return Some(None),
        },
        (3, 32) => Cell::Float32,
        (3, 64) => Cell::Float64,
        _ => return Some(None),
    };
    (channels > 0 && rate > 0 && usize::from(little(bytes, 12)) == usize::from(channels) * cell.bytes()).then_some(Some((cell, channels.into(), rate)))
}

struct Common {
    cell: Cell,
    big: bool,
    named: bool,
    channels: usize,
    rate: u32,
    frames: u64,
}

fn common(bytes: &[u8], packed: bool) -> Result<Option<Common>, &'static str> {
    if bytes.len() < if packed { 22 } else { 18 } {
        return Err("The sound description of this AIFF file is cut off");
    }
    let bits = u16::from_be_bytes([bytes[6], bytes[7]]);
    let (cell, big, named) = match if packed { &bytes[18..22] } else { b"NONE" } {
        b"NONE" | b"none" if bits == 8 => (Some(Cell::Signed8), true, false),
        b"NONE" | b"none" => (Cell::whole(bits), true, false),
        b"twos" | b"TWOS" => (Some(Cell::Whole16).filter(|_| bits == 16), true, false),
        b"sowt" | b"SOWT" => (Some(Cell::Whole16).filter(|_| bits == 16), false, false),
        b"fl32" | b"FL32" => (Some(Cell::Float32).filter(|_| bits == 32), true, true),
        b"fl64" | b"FL64" => (Some(Cell::Float64).filter(|_| bits == 64), true, true),
        b"in24" => (Some(Cell::Whole24).filter(|_| bits == 24), true, true),
        b"in32" => (Some(Cell::Whole32).filter(|_| bits == 32), true, true),
        _ => return Ok(None),
    };
    let cell = cell.ok_or("The sample width of this AIFF file does not fit its kind")?;
    let channels = u16::from_be_bytes([bytes[0], bytes[1]]).into();
    let frames = u32::from_be_bytes([bytes[2], bytes[3], bytes[4], bytes[5]]).into();
    let rate = rate(&bytes[8..18]).filter(|_| channels > 0).ok_or("The sound description of this AIFF file is damaged")?;
    Ok(Some(Common { cell, big, named, channels, rate, frames }))
}

pub fn head(file: &File) -> io::Result<Head> {
    let size = file.metadata()?.len();
    let mut first = [0; 12];
    if size < 12 {
        return Ok(Head::Other);
    }
    file.read_exact_at(&mut first, 0)?;
    match (&first[..4], &first[8..]) {
        (b"RIFF", b"WAVE") => Ok(riff(file, size)),
        (b"FORM", b"AIFF") => Ok(form(file, size, false)),
        (b"FORM", b"AIFC") => Ok(form(file, size, true)),
        _ => Ok(Head::Other),
    }
}

fn riff(file: &File, size: u64) -> Head {
    let mut found = None;
    for (name, body, length, bytes) in (Chunks { file, at: 12, size, big: false, left: 256 }) {
        match &name {
            b"fmt " => match wave(&bytes) {
                Some(Some(form)) => found = Some(form),
                Some(None) => return Head::Other,
                None => return Head::Wrong("The sound description of this WAV file is damaged"),
            },
            b"data" => {
                let Some((cell, channels, rate)) = found else { break };
                let have = size - body.min(size);
                let length = if length == 0 || length >= u32::MAX - 1024 { have } else { length.into() };
                let frames = length / (channels * cell.bytes()) as u64;
                return Head::Known(Plan { cell, big: false, named: false, channels, rate, start: body, frames }, super::Kind::Wav);
            }
            _ => {}
        }
    }
    Head::Wrong("This WAV file holds no sound")
}

fn form(file: &File, size: u64, packed: bool) -> Head {
    let (mut about, mut sound) = (None, None);
    for (name, body, length, bytes) in (Chunks { file, at: 12, size, big: true, left: 64 }) {
        match &name {
            b"COMM" if about.is_none() => match common(&bytes, packed) {
                Ok(Some(found)) => about = Some(found),
                Ok(None) => return Head::Other,
                Err(why) => return Head::Wrong(why),
            },
            b"SSND" if sound.is_none() => {
                if bytes.len() < 8 || bytes[4..8] != [0; 4] {
                    return Head::Wrong("This AIFF file stores its sound in blocks");
                }
                let skip = u64::from(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
                sound = Some((body + 8 + skip, u64::from(length).saturating_sub(8 + skip)));
            }
            _ => {}
        }
        if let (Some(c), Some((start, length))) = (&about, sound) {
            let whole = length / (c.channels * c.cell.bytes()) as u64;
            let frames = if c.frames == 0 { whole } else { c.frames.min(whole) };
            let plan = Plan { cell: c.cell, big: c.big, named: c.named, channels: c.channels, rate: c.rate, start, frames };
            return Head::Known(plan, super::Kind::Aiff);
        }
    }
    Head::Wrong("This AIFF file holds no sound")
}

const STEP: usize = 16_384;

fn sane(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

pub struct Plain {
    file: File,
    plan: Plan,
    at: u64,
    bytes: Vec<u8>,
}

fn spread<const N: usize>(bytes: &[u8], sides: &mut [Vec<f32>], frames: usize, one: impl Fn([u8; N]) -> f32 + Copy) {
    let read = |cell: &[u8]| one(cell.try_into().unwrap_or([0; N]));
    match sides {
        [only] => only.extend(bytes.chunks_exact(N).take(frames).map(read)),
        [left, right] => {
            for (side, from) in [(left, 0), (right, N)] {
                side.extend(bytes.chunks_exact(2 * N).take(frames).map(|row| read(&row[from..from + N])));
            }
        }
        many => {
            let wide = N * many.len();
            for (n, side) in many.iter_mut().enumerate() {
                side.extend(bytes.chunks_exact(wide).take(frames).map(|row| read(&row[n * N..(n + 1) * N])));
            }
        }
    }
}

impl Plain {
    pub fn new(file: File, plan: Plan) -> Self {
        Self { file, plan, at: 0, bytes: Vec::new() }
    }

    pub fn next(&mut self, sides: &mut [Vec<f32>]) -> io::Result<usize> {
        let wide = self.plan.channels * self.plan.cell.bytes();
        let count = (self.plan.frames - self.at).min(STEP as u64) as usize;
        self.bytes.resize(count * wide, 0);
        let from = self.plan.start + self.at * wide as u64;
        let mut have = 0;
        while have < self.bytes.len() {
            match self.file.read_at(&mut self.bytes[have..], from + have as u64) {
                Ok(0) => break,
                Ok(more) => have += more,
                Err(stop) if stop.kind() == io::ErrorKind::Interrupted => {}
                Err(stop) => return Err(stop),
            }
        }
        let frames = have / wide;
        let bytes = &self.bytes[..frames * wide];
        let big = self.plan.big;
        const WHOLE: f32 = 1.0 / 2_147_483_648.0;
        match self.plan.cell {
            Cell::Unsigned8 => spread::<1>(bytes, sides, frames, |b| f32::from(i16::from(b[0]) - 128) / 128.0),
            Cell::Signed8 => spread::<1>(bytes, sides, frames, |b| f32::from(b[0] as i8) / 128.0),
            Cell::Whole16 if big => spread::<2>(bytes, sides, frames, |b| f32::from(i16::from_be_bytes(b)) / 32768.0),
            Cell::Whole16 => spread::<2>(bytes, sides, frames, |b| f32::from(i16::from_le_bytes(b)) / 32768.0),
            Cell::Whole24 if big => spread::<3>(bytes, sides, frames, |b| i32::from_be_bytes([b[0], b[1], b[2], 0]) as f32 * WHOLE),
            Cell::Whole24 => spread::<3>(bytes, sides, frames, |b| i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 * WHOLE),
            Cell::Whole32 if big => spread::<4>(bytes, sides, frames, |b| i32::from_be_bytes(b) as f32 * WHOLE),
            Cell::Whole32 => spread::<4>(bytes, sides, frames, |b| i32::from_le_bytes(b) as f32 * WHOLE),
            Cell::Float32 if big => spread::<4>(bytes, sides, frames, |b| sane(f32::from_be_bytes(b))),
            Cell::Float32 => spread::<4>(bytes, sides, frames, |b| sane(f32::from_le_bytes(b))),
            Cell::Float64 if big => spread::<8>(bytes, sides, frames, |b| sane(f64::from_be_bytes(b) as f32)),
            Cell::Float64 => spread::<8>(bytes, sides, frames, |b| sane(f64::from_le_bytes(b) as f32)),
        }
        self.at += frames as u64;
        if frames < count {
            self.at = self.plan.frames;
        }
        Ok(frames)
    }
}
