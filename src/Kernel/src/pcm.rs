use std::{fs::File, io, os::unix::fs::FileExt};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Big16,
    Little16,
    Big24,
    Little24,
}

pub struct Pcm {
    file: File,
    start: u64,
    kind: Kind,
    channels: usize,
    pub frames: usize,
    pub rate: f64,
}

fn number(bytes: &[u8], big: bool) -> u64 {
    let add = |all: u64, byte: &u8| all << 8 | *byte as u64;
    if big { bytes.iter().fold(0, add) } else { bytes.iter().rev().fold(0, add) }
}

fn extended(bytes: &[u8]) -> f64 {
    let power = number(&bytes[..2], true) as i32;
    if power & 0x8000 != 0 { 0. } else { number(&bytes[2..10], true) as f64 * 2f64.powi(power - 16383 - 63) }
}

impl Pcm {
    pub fn open(path: &std::path::Path) -> Option<Self> {
        let file = File::open(path).ok()?;
        let size = file.metadata().ok()?.len();
        let mut head = [0; 12];
        file.read_exact_at(&mut head, 0).ok()?;
        let big = match (&head[..4], &head[8..]) {
            (b"FORM", b"AIFF" | b"AIFC") => true,
            (b"RIFF", b"WAVE") => false,
            _ => return None,
        };
        let packed = &head[8..] == b"AIFC";
        let (mut at, mut form, mut data) = (12, None, None);
        for _ in 0..256 {
            let mut chunk = [0; 48];
            let have = chunk.len().min(size.saturating_sub(at) as usize);
            if have < 8 {
                break;
            }
            file.read_exact_at(&mut chunk[..have], at).ok()?;
            let length = number(&chunk[4..8], big);
            let body = &chunk[8..have];
            match &chunk[..4] {
                b"COMM" if big => {
                    let need = if packed { 22 } else { 18 };
                    if length < need || body.len() < need as usize || form.is_some() {
                        return None;
                    }
                    let kind = match (number(&body[6..8], true), if packed { &body[18..22] } else { b"NONE" }) {
                        (16, b"NONE" | b"twos") => Kind::Big16,
                        (16, b"sowt") => Kind::Little16,
                        (24, b"NONE" | b"twos") => Kind::Big24,
                        _ => return None,
                    };
                    form = Some((number(&body[..2], true) as usize, extended(&body[8..18]), kind, Some(number(&body[2..6], true) as usize)));
                }
                b"fmt " if !big => {
                    if length < 16 || body.len() < 16 || form.is_some() {
                        return None;
                    }
                    let tag = match number(&body[..2], false) {
                        0xfffe if length >= 40 && body.len() >= 40 && number(&body[18..20], false) == number(&body[14..16], false) => {
                            if body[26..40] != *b"\x00\x00\x00\x00\x10\x00\x80\x00\x00\xaa\x00\x38\x9b\x71" {
                                return None;
                            }
                            number(&body[24..26], false)
                        }
                        tag => tag,
                    };
                    let kind = match (tag, number(&body[14..16], false)) {
                        (1, 16) => Kind::Little16,
                        (1, 24) => Kind::Little24,
                        _ => return None,
                    };
                    let channels = number(&body[2..4], false) as usize;
                    if number(&body[12..14], false) as usize != channels * kind.size() {
                        return None;
                    }
                    form = Some((channels, number(&body[4..8], false) as f64, kind, None));
                }
                b"SSND" if big => {
                    if length < 8 || body.len() < 8 || body[..8] != [0; 8] || data.is_some() {
                        return None;
                    }
                    data = Some((at + 16, length - 8));
                }
                b"data" if !big => {
                    if data.is_some() {
                        return None;
                    }
                    data = Some((at + 8, length));
                }
                _ => {}
            }
            if form.is_some() && data.is_some() {
                break;
            }
            at += 8 + length + length % 2;
        }
        let ((channels, rate, kind, frames), (start, length)) = (form?, data?);
        if !(1..=2).contains(&channels) || !(8000. ..=384000.).contains(&rate) || start + length > size {
            return None;
        }
        let whole = length as usize / (channels * kind.size());
        let frames = frames.unwrap_or(whole);
        (frames > 0 && frames <= whole).then_some(Self { file, start, kind, channels, frames, rate })
    }

    fn raw<'a>(&self, from: usize, count: usize, hold: &'a mut Vec<u8>) -> io::Result<&'a [u8]> {
        let wide = self.channels * self.kind.size();
        if hold.len() < count * wide {
            hold.resize(count * wide, 0);
        }
        let bytes = &mut hold[..count * wide];
        self.file.read_exact_at(bytes, self.start + (from * wide) as u64)?;
        Ok(bytes)
    }

    pub fn mono(&self, from: usize, out: &mut [f32], hold: &mut Vec<u8>) -> io::Result<()> {
        let bytes = self.raw(from, out.len(), hold)?;
        fn fill<const N: usize, const W: usize>(out: &mut [f32], bytes: &[u8], one: impl Fn([u8; N]) -> f32) {
            if W == 2 * N {
                for (x, row) in out.iter_mut().zip(bytes.chunks_exact(W)) {
                    let (left, right) = (row[..N].try_into().unwrap(), row[N..].try_into().unwrap());
                    *x = (one(left) + one(right)) * 0.5;
                }
            } else {
                for (x, row) in out.iter_mut().zip(bytes.chunks_exact(N)) {
                    *x = one(row.try_into().unwrap());
                }
            }
        }
        match (self.kind, self.channels) {
            (Kind::Big16, 1) => fill::<2, 2>(out, bytes, |b| short(i16::from_be_bytes(b))),
            (Kind::Big16, _) => fill::<2, 4>(out, bytes, |b| short(i16::from_be_bytes(b))),
            (Kind::Little16, 1) => fill::<2, 2>(out, bytes, |b| short(i16::from_le_bytes(b))),
            (Kind::Little16, _) => fill::<2, 4>(out, bytes, |b| short(i16::from_le_bytes(b))),
            (Kind::Big24, 1) => fill::<3, 3>(out, bytes, |b| long([0, b[2], b[1], b[0]])),
            (Kind::Big24, _) => fill::<3, 6>(out, bytes, |b| long([0, b[2], b[1], b[0]])),
            (Kind::Little24, 1) => fill::<3, 3>(out, bytes, |b| long([0, b[0], b[1], b[2]])),
            (Kind::Little24, _) => fill::<3, 6>(out, bytes, |b| long([0, b[0], b[1], b[2]])),
        }
        Ok(())
    }

    pub fn sides(&self, from: usize, left: &mut [f32], right: &mut [f32], hold: &mut Vec<u8>) -> io::Result<()> {
        let bytes = self.raw(from, left.len(), hold)?;
        let (size, wide) = (self.kind.size(), self.kind.size() * self.channels);
        for ((l, r), row) in left.iter_mut().zip(right).zip(bytes.chunks_exact(wide)) {
            *l = self.kind.value(&row[..size]);
            *r = self.kind.value(&row[wide - size..]);
        }
        Ok(())
    }
}

#[inline(always)]
fn short(value: i16) -> f32 {
    value as f32 * (1. / 32768.)
}
#[inline(always)]
fn long(little: [u8; 4]) -> f32 {
    (i32::from_le_bytes(little) >> 8) as f32 * (1. / 8388608.)
}

impl Kind {
    fn size(self) -> usize {
        if matches!(self, Self::Big16 | Self::Little16) { 2 } else { 3 }
    }
    #[inline(always)]
    fn value(self, b: &[u8]) -> f32 {
        match self {
            Self::Big16 => short(i16::from_be_bytes([b[0], b[1]])),
            Self::Little16 => short(i16::from_le_bytes([b[0], b[1]])),
            Self::Big24 => long([0, b[2], b[1], b[0]]),
            Self::Little24 => long([0, b[0], b[1], b[2]]),
        }
    }
}
