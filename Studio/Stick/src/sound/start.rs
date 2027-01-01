use std::{fs::File, io, os::unix::fs::FileExt};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trim {
    pub lead: u64,
    pub skip: u64,
    pub length: Option<u64>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn long(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

fn piece(file: &File, at: u64, most: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; most];
    let mut have = 0;
    while have < most {
        match file.read_at(&mut bytes[have..], at + have as u64)? {
            0 => break,
            more => have += more,
        }
    }
    bytes.truncate(have);
    Ok(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    version: u8,
    layer: u8,
    rate: u32,
    mode: u8,
}

#[derive(Clone, Copy)]
struct Frame {
    look: Look,
    size: usize,
    samples: i64,
}

fn frame(bytes: &[u8], at: usize) -> Option<Frame> {
    const FIRST: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const OTHER: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let b = bytes.get(at..at + 4)?;
    let (version, layer) = (b[1] >> 3 & 3, b[1] >> 1 & 3);
    if b[0] != 0xff || b[1] & 0xe0 != 0xe0 || version == 1 || layer != 1 {
        return None;
    }
    let speed = usize::from(b[2] >> 4).checked_sub(1)?;
    let speed = *if version == 3 { FIRST.get(speed)? } else { OTHER.get(speed)? };
    let full = [44_100, 48_000, 32_000].get(usize::from(b[2] >> 2 & 3)).copied()?;
    let (rate, samples) = match version {
        3 => (full, 1152),
        2 => (full / 2, 576),
        _ => (full / 4, 576),
    };
    let size = (samples as u32 / 8 * speed * 1000 / rate) as usize + usize::from(b[2] >> 1 & 1);
    Some(Frame { look: Look { version, layer, rate, mode: b[3] >> 6 }, size, samples })
}

fn informs(bytes: &[u8], at: usize, look: Look) -> bool {
    let side = match (look.version == 3, look.mode == 3) {
        (true, false) => 32,
        (true, true) | (false, false) => 17,
        (false, true) => 9,
    };
    let holds = |from: usize, name: &[u8]| bytes.get(at + from..at + from + 4) == Some(name);
    let quiet = bytes.get(at + 4..at + 4 + side).is_some_and(|zeros| zeros.iter().all(|&z| z == 0));
    quiet && (holds(4 + side, b"Xing") || holds(4 + side, b"Info")) || holds(36, b"VBRI")
}

pub fn mp3(file: &File) -> io::Result<i64> {
    let mut at = 0;
    loop {
        let head = piece(file, at, 10)?;
        if head.len() < 10 || &head[..3] != b"ID3" || head[6..].iter().any(|&b| b > 127) {
            break;
        }
        let size = head[6..].iter().fold(0, |all, &b| all << 7 | u64::from(b));
        at += size + 10 + if head[5] & 0x10 != 0 { 10 } else { 0 };
    }
    const REACH: usize = 65_536;
    let bytes = piece(file, at, REACH + 16_384)?;
    let begins = |&at: &usize| {
        let Some(this) = frame(&bytes, at) else { return false };
        frame(&bytes, at + this.size).is_some_and(|next| (next.look.version, next.look.rate) == (this.look.version, this.look.rate))
    };
    let Some(first) = (0..REACH.min(bytes.len())).find(begins) else { return Ok(0) };
    let Some(head) = frame(&bytes, first) else { return Ok(0) };
    let informed = i64::from(informs(&bytes, first, head.look));
    let (mut at, mut last, mut restart) = (first, head.look, 0);
    for n in 0..6 {
        let Some(this) = frame(&bytes, at) else { break };
        if this.look != last && n - restart < 4 {
            restart = n;
        }
        last = this.look;
        at += this.size;
    }
    Ok((informed - restart) * head.samples)
}

struct Boxes<'a> {
    bytes: &'a [u8],
}

impl<'a> Iterator for Boxes<'a> {
    type Item = (&'a [u8], &'a [u8]);
    fn next(&mut self) -> Option<Self::Item> {
        let (head, size) = match word(self.bytes, 0)? {
            0 => (8, self.bytes.len()),
            1 => (16, usize::try_from(long(self.bytes, 8)?).ok()?),
            size => (8, size as usize),
        };
        let name = self.bytes.get(4..8)?;
        let body = self.bytes.get(head..size)?;
        self.bytes = &self.bytes[size..];
        Some((name, body))
    }
}

fn find<'a>(bytes: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    let Some((first, rest)) = path.split_first() else { return Some(bytes) };
    Boxes { bytes }.filter(|(name, _)| name == first).find_map(|(_, body)| find(body, rest))
}

fn clock(bytes: &[u8]) -> Option<(u32, u64)> {
    if *bytes.first()? == 1 {
        Some((word(bytes, 20)?, long(bytes, 24)?))
    } else {
        Some((word(bytes, 12)?, word(bytes, 16)?.into()))
    }
}

fn film(file: &File) -> io::Result<Option<Vec<u8>>> {
    let size = file.metadata()?.len();
    let mut at = 0;
    for n in 0..4096 {
        let head = piece(file, at, 16)?;
        let (Some(short), Some(name)) = (word(&head, 0), head.get(4..8)) else { return Ok(None) };
        if n == 0 && name != b"ftyp" {
            return Ok(None);
        }
        let (skip, whole) = match short {
            0 => (8, size - at),
            1 => (16, long(&head, 8).unwrap_or(0)),
            short => (8, short.into()),
        };
        if whole < skip || at.checked_add(whole).is_none_or(|end| end > size) {
            return Ok(None);
        }
        if name == b"moov" {
            return if whole > 64 << 20 { Ok(None) } else { piece(file, at + skip, (whole - skip) as usize).map(Some) };
        }
        at += whole;
    }
    Ok(None)
}

struct Media {
    trim: Trim,
    depth: Option<u32>,
}

fn media(film: &[u8], rate: u32) -> Option<Media> {
    let track = Boxes { bytes: film }.filter(|(name, _)| *name == b"trak")
        .map(|(_, body)| body)
        .find(|track| find(track, &[b"mdia", b"hdlr"]).and_then(|hdlr| hdlr.get(8..12)) == Some(b"soun"))?;
    let (scale, media) = clock(find(track, &[b"mdia", b"mdhd"])?).filter(|(scale, _)| *scale > 0)?;
    let turn = |time: u64, scale: u32| ((u128::from(time) * u128::from(rate) + u128::from(scale / 2)) / u128::from(scale)) as u64;
    let whole = turn(media, scale);
    let depth = find(track, &[b"mdia", b"minf", b"stbl", b"stsd"]).and_then(depth);
    let general = find(film, &[b"mvhd"]).and_then(clock).map(|(scale, _)| scale).filter(|scale| *scale > 0);
    let edited = find(track, &[b"edts", b"elst"]).and_then(|list| edit(list, general?, scale, whole, turn));
    let trim = match edited {
        Some(trim) => trim,
        None => tagged(film).unwrap_or_default(),
    };
    Some(Media { trim: if trim.skip > whole { Trim::default() } else { trim }, depth })
}

fn edit(list: &[u8], general: u32, scale: u32, whole: u64, turn: impl Fn(u64, u32) -> u64) -> Option<Trim> {
    let wide = *list.first()? == 1;
    let count = word(list, 4)? as usize;
    let mut out = Trim::default();
    let row = |n: usize| -> Option<(u64, i64, u32)> {
        if wide {
            let at = 8 + n * 20;
            Some((long(list, at)?, long(list, at + 8)? as i64, word(list, at + 16)?))
        } else {
            let at = 8 + n * 12;
            Some((word(list, at)?.into(), i64::from(word(list, at + 4)? as i32), word(list, at + 8)?))
        }
    };
    let first = match (count, row(0)?) {
        (2, (length, -1, _)) => {
            out.lead = turn(length, general);
            1
        }
        (1, _) => 0,
        _ => return Some(Trim::default()),
    };
    let (length, from, speed) = row(first)?;
    if from < 0 || speed != 0x10000 {
        return Some(Trim::default());
    }
    if out.lead > whole {
        out.lead = 0;
    }
    out.skip = turn(from as u64, scale);
    out.length = (length > 0).then(|| turn(length, general));
    Some(out)
}

fn tagged(film: &[u8]) -> Option<Trim> {
    let meta = find(film, &[b"udta", b"meta"])?;
    let list = find(meta.get(4..)?, &[b"ilst"]).or_else(|| find(meta, &[b"ilst"]))?;
    let note = Boxes { bytes: list }.filter(|(name, _)| *name == b"----")
        .find(|(_, body)| find(body, &[b"name"]).and_then(|name| name.get(4..)) == Some(b"iTunSMPB"))?.1;
    let text = std::str::from_utf8(find(note, &[b"data"])?.get(8..)?).ok()?;
    let mut numbers = text.split_whitespace().skip(1).map(|word| u64::from_str_radix(word, 16).ok());
    let (skip, _, length) = (numbers.next()??, numbers.next()??, numbers.next()??);
    (length > 0).then_some(Trim { lead: 0, skip, length: Some(length) })
}

fn depth(table: &[u8]) -> Option<u32> {
    let (name, entry) = Boxes { bytes: table.get(8..)? }.next()?;
    if name != b"alac" {
        return None;
    }
    let cookie = find(entry.get(28..)?, &[b"alac"])?;
    Some((*cookie.get(9)?).into())
}

#[derive(Default)]
pub struct Mp4 {
    pub trim: Trim,
    pub depth: Option<u32>,
}

pub fn mp4(file: &File, rate: u32) -> io::Result<Mp4> {
    let found = film(file)?.and_then(|film| media(&film, rate));
    Ok(found.map_or_else(Mp4::default, |media| Mp4 { trim: media.trim, depth: media.depth }))
}
