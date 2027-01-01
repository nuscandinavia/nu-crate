use std::{fs::File, io, os::unix::fs::FileExt};

const TAIL: u64 = 1 << 20;
const PAGE: u64 = 1 << 17;
const HEAD: u64 = 1 << 16;
const CHAIN: usize = 3;
const OPEN: [u32; 2] = [0, u32::MAX];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Whole,
    Cut,
    Broken,
}

use State::{Broken, Cut, Whole};

struct Sound<'a> {
    file: &'a File,
    size: u64,
}

impl Sound<'_> {
    fn part(&self, at: u64, size: u64) -> io::Result<Option<Vec<u8>>> {
        if at.checked_add(size).is_none_or(|end| end > self.size) {
            return Ok(None);
        }
        let mut out = vec![0; size as usize];
        self.file.read_exact_at(&mut out, at)?;
        Ok(Some(out))
    }

    fn tail(&self, from: u64, most: u64) -> io::Result<Vec<u8>> {
        let at = self.size.saturating_sub(most).max(from).min(self.size);
        Ok(self.part(at, self.size - at)?.unwrap_or_default())
    }

    fn tagged(&self) -> io::Result<u64> {
        let mut at = 0;
        while let Some(head) = self.part(at, 10)?.filter(|head| head.starts_with(b"ID3")) {
            let size = head[6..].iter().fold(0, |sum, byte| sum << 7 | u64::from(byte & 127));
            at += size + if head[5] & 16 != 0 { 20 } else { 10 };
        }
        Ok(at)
    }
}

fn word(data: &[u8], at: usize, big: bool) -> u32 {
    let four = [data[at], data[at + 1], data[at + 2], data[at + 3]];
    if big { u32::from_be_bytes(four) } else { u32::from_le_bytes(four) }
}

fn long(data: &[u8], at: usize) -> u64 {
    u64::from(word(data, at, false)) | u64::from(word(data, at + 4, false)) << 32
}

fn held(told: u64, open: bool, there: u64, least: u64) -> State {
    let size = if open { there } else { told };
    if size > there { Cut } else if size < least { Broken } else { Whole }
}

fn chunks(sound: &Sound, big: bool) -> io::Result<State> {
    let Some(head) = sound.part(0, 12)? else { return Ok(Broken) };
    let wide = !big && matches!(&head[..4], b"RF64" | b"BW64");
    let form = if big { &head[..4] == b"FORM" && matches!(&head[8..], b"AIFF" | b"AIFC") } else { (wide || &head[..4] == b"RIFF") && &head[8..] == b"WAVE" };
    let told = u64::from(word(&head, 4, big));
    if !form || !wide && told < 36 {
        return Ok(Broken);
    }
    if !wide && told > sound.size - 8 {
        return Ok(if told == u64::from(u32::MAX) { Broken } else { Cut });
    }
    let (mut at, mut frame, mut frames, mut data) = (12, 0, 0, None);
    while let Some(head) = sound.part(at, 8)? {
        let (start, size) = (at + 8, word(&head, 4, big));
        let there = sound.size - start;
        match &head[..4] {
            b"ds64" => data = sound.part(start, 16)?.map(|row| long(&row, 8)),
            b"fmt " | b"COMM" => {
                let Some(row) = sound.part(start, 16)? else { return Ok(Cut) };
                let half = |at: usize| u64::from(u16::from_be_bytes([row[at], row[at + 1]]));
                let plain = big && (size == 18 || sound.part(start + 18, 4)?.is_some_and(|kind| matches!(&kind[..], b"NONE" | b"sowt")));
                frame = if big { half(0) * half(6).div_ceil(8) } else { u64::from(row[12]) | u64::from(row[13]) << 8 };
                frames = if plain { u64::from(word(&row, 2, big)) } else { 0 };
                if frame == 0 || !big && (row[2..4] == [0; 2] || row[4..8] == [0; 4]) {
                    return Ok(Broken);
                }
            }
            b"data" | b"SSND" if frame > 0 => {
                let extra = if big { 8 } else { 0 };
                let far = data.filter(|_| wide && size == u32::MAX);
                let open = far.map_or(OPEN.contains(&size), |size| size == 0);
                let state = held(far.unwrap_or(size.into()), open, there, frame + extra);
                return Ok(if state == Whole && frames * frame > there.saturating_sub(extra) { Cut } else { state });
            }
            b"data" => return Ok(Broken),
            _ => {}
        }
        at = start + u64::from(size) + u64::from(size & 1);
    }
    Ok(if at > sound.size { Cut } else { Broken })
}

fn sum8(data: &[u8]) -> u8 {
    data.iter().fold(0, |sum, byte| (0..8).fold(sum ^ byte, |sum, _| if sum & 0x80 != 0 { sum << 1 ^ 0x07 } else { sum << 1 }))
}

fn sum16(data: &[u8]) -> u16 {
    data.iter().fold(0, |sum, byte| (0..8).fold(sum ^ u16::from(*byte) << 8, |sum, _| if sum & 0x8000 != 0 { sum << 1 ^ 0x8005 } else { sum << 1 }))
}

fn frame(data: &[u8], block: u64) -> Option<u64> {
    let four = data.get(..4)?;
    let (size, rate) = (four[2] >> 4, four[2] & 15);
    if four[0] != 0xff || four[1] & 0xfe != 0xf8 || size == 0 || rate == 15 || four[3] >> 4 > 10 || four[3] & 1 != 0 {
        return None;
    }
    let first = *data.get(4)?;
    let more = match first.leading_ones() { 0 => 0, ones @ 2..=7 => ones as usize - 1, _ => return None };
    let mut number = u64::from(first) & if more == 0 { 127 } else { (1 << (6 - more)) - 1 };
    for byte in data.get(5..5 + more)? {
        number = number << 6 | u64::from(byte & 63);
    }
    let mut at = 5 + more;
    let count = match size {
        1 => 192,
        2..=5 => 576 << (size - 2),
        6 => { at += 1; u64::from(*data.get(at - 1)?) + 1 }
        7 => { at += 2; u64::from(u16::from_be_bytes([*data.get(at - 2)?, *data.get(at - 1)?])) + 1 }
        _ => 256 << (size - 8),
    };
    at += match rate { 12 => 1, 13 | 14 => 2, _ => 0 };
    (sum8(data.get(..at)?) == *data.get(at)?).then_some(if four[1] & 1 == 0 { number * block } else { number } + count)
}

fn flac(sound: &Sound) -> io::Result<State> {
    let mut at = sound.tagged()?;
    if sound.part(at, 4)?.as_deref() != Some(b"fLaC") {
        return Ok(Broken);
    }
    at += 4;
    let Some(info) = sound.part(at, 38)?.filter(|info| info[0] & 127 == 0 && info[1..4] == [0, 0, 34]) else { return Ok(Broken) };
    let block = u64::from(u16::from_be_bytes([info[6], info[7]]));
    let facts = info[14..22].iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte));
    if block < 16 || facts >> 44 == 0 {
        return Ok(Broken);
    }
    loop {
        let Some(head) = sound.part(at, 4)? else { return Ok(Cut) };
        at += 4 + u64::from(word(&[0, head[1], head[2], head[3]], 0, true));
        if head[0] & 128 != 0 {
            break;
        }
    }
    let mut tail = sound.tail(at, TAIL)?;
    if sound.part(at, 2)?.is_none_or(|sync| sync[0] != 0xff || sync[1] & 0xfe != 0xf8) {
        return Ok(if tail.is_empty() { Cut } else { Broken });
    }
    if tail.len() > 128 && tail[tail.len() - 128..].starts_with(b"TAG") {
        tail.truncate(tail.len() - 128);
    }
    let total = facts & ((1 << 36) - 1);
    let last = (0..tail.len()).rev().filter(|at| tail[*at] == 0xff).find_map(|at| {
        let end = frame(&tail[at..], block)?;
        let (body, sum) = tail[at..].split_at_checked(tail.len() - at - 2)?;
        (sum16(body).to_be_bytes() == *sum).then_some(end)
    });
    Ok(if last.is_some_and(|end| end >= total) { Whole } else { Cut })
}

fn ogg(sound: &Sound) -> io::Result<State> {
    if sound.part(0, 5)?.as_deref() != Some(b"OggS\0") {
        return Ok(Broken);
    }
    let tail = sound.tail(0, PAGE)?;
    let ends = |at: usize| -> Option<bool> {
        let count = usize::from(*tail.get(at + 26)?);
        let sizes = tail.get(at + 27..at + 27 + count)?;
        Some(at + 27 + count + sizes.iter().map(|size| usize::from(*size)).sum::<usize>() == tail.len())
    };
    let whole = (0..tail.len()).rev().filter(|at| tail[*at..].starts_with(b"OggS\0")).any(|at| ends(at) == Some(true));
    Ok(if whole { Whole } else { Cut })
}

fn boxes(sound: &Sound) -> io::Result<State> {
    if sound.part(4, 4)?.as_deref() != Some(b"ftyp") {
        return Ok(Broken);
    }
    let (mut at, mut index, mut data) = (0, false, false);
    while at < sound.size {
        let Some(head) = sound.part(at, 8)? else { return Ok(Cut) };
        let size = match word(&head, 0, true) {
            0 => sound.size - at,
            1 => match sound.part(at + 8, 8)? {
                Some(far) => far.iter().fold(0, |sum, byte| sum << 8 | u64::from(*byte)),
                None => return Ok(Cut),
            },
            size => size.into(),
        };
        if size < 8 {
            return Ok(Broken);
        }
        if size > sound.size - at {
            return Ok(Cut);
        }
        index |= &head[4..] == b"moov";
        data |= &head[4..] == b"mdat";
        at += size;
    }
    Ok(if index && data { Whole } else { Cut })
}

fn layer(head: &[u8]) -> Option<usize> {
    const RATES: [[usize; 15]; 5] = [
        [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    let head = head.get(..4)?;
    let (version, layer, bits, rate) = (head[1] >> 3 & 3, head[1] >> 1 & 3, usize::from(head[2] >> 4), usize::from(head[2] >> 2 & 3));
    if head[0] != 255 || head[1] & 224 != 224 || version == 1 || layer == 0 || bits == 15 || rate == 3 {
        return None;
    }
    let first = version == 3;
    let row = match (first, layer) { (true, 3) => 0, (true, 2) => 1, (true, _) => 2, (false, 3) => 3, _ => 4 };
    let hertz = [44_100, 48_000, 32_000][rate] / match version { 3 => 1, 2 => 2, _ => 4 };
    let pad = usize::from(head[2] >> 1 & 1);
    let bits = RATES[row][bits] * 1000;
    if bits == 0 {
        return Some(0);
    }
    Some(match layer { 3 => (12 * bits / hertz + pad) * 4, 1 if !first => 72 * bits / hertz + pad, _ => 144 * bits / hertz + pad })
}

fn adts(head: &[u8]) -> Option<usize> {
    let head = head.get(..7)?;
    let size = usize::from(head[3] & 3) << 11 | usize::from(head[4]) << 3 | usize::from(head[5] >> 5);
    (head[0] == 255 && head[1] & 0xf6 == 0xf0 && head[2] >> 2 & 15 < 13 && size > 7).then_some(size)
}

fn stream(sound: &Sound, size: fn(&[u8]) -> Option<usize>) -> io::Result<State> {
    let start = sound.tagged()?.min(sound.size);
    let head = sound.part(start, HEAD.min(sound.size - start))?.unwrap_or_default();
    let chained = |mut at: usize| {
        let free = at == 0;
        for _ in 0..CHAIN {
            match size(&head[at..]) {
                Some(0) => return free,
                Some(size) => at += size,
                None => return false,
            }
            if at >= head.len() {
                return true;
            }
        }
        true
    };
    Ok(if (0..head.len()).any(chained) { Whole } else { Broken })
}

pub fn look(kind: &str, file: &File, size: u64) -> io::Result<State> {
    let sound = Sound { file, size };
    if size <= 44 {
        return Ok(Broken);
    }
    match kind {
        "wav" => chunks(&sound, false),
        "aif" | "aiff" => chunks(&sound, true),
        "flac" => flac(&sound),
        "ogg" => ogg(&sound),
        "m4a" => boxes(&sound),
        "aac" => stream(&sound, adts),
        _ => stream(&sound, layer),
    }
}
