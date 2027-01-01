mod spectrum;
mod store;

use crate::art::{be, describe, image, small, synchsafe};
use crate::tagfile::swap::{replace, same, size, Fault, Job, Piece, Stamp};
use crate::tagfile::{take, Frame, Id3, PARTS, TAG};
use std::fs::File;
use std::path::Path;

const COVER: usize = 12 * 1024 * 1024;

pub(crate) fn baseline(jpeg: &[u8]) -> Option<(u16, u16, u8)> {
    if !jpeg.starts_with(&[0xff, 0xd8]) || jpeg.len() > COVER {
        return None;
    }
    let mut at = 2;
    loop {
        while *jpeg.get(at)? == 0xff && *jpeg.get(at + 1)? == 0xff {
            at += 1;
        }
        if jpeg[at] != 0xff {
            return None;
        }
        let kind = *jpeg.get(at + 1)?;
        let size = u16::from_be_bytes(jpeg.get(at + 2..at + 4)?.try_into().ok()?) as usize;
        let body = jpeg.get(at + 4..at + 2 + size)?;
        match kind {
            0xc0 => {
                let [8, a, b, c, d, parts, ..] = body else { return None };
                return Some((u16::from_be_bytes([*c, *d]), u16::from_be_bytes([*a, *b]), *parts));
            }
            0xc1..=0xcf if ![0xc4, 0xc8, 0xcc].contains(&kind) => return None,
            0xd9 | 0xda => return None,
            _ => at += 2 + size,
        }
    }
}

fn sides(data: &[u8]) -> (u32, u32) {
    if let Some((w, h, _)) = baseline(data) {
        return (w as u32, h as u32);
    }
    if data.starts_with(b"\x89PNG") && data.len() > 24 {
        return (be(&data[16..]).unwrap_or(0) as u32, be(&data[20..]).unwrap_or(0) as u32);
    }
    (0, 0)
}

fn mime(data: &[u8]) -> (&'static [u8], &'static [u8]) {
    match data {
        [0x89, ..] => (b"image/png", b"PNG"),
        [b'G', ..] => (b"image/gif", b"GIF"),
        [b'R', ..] => (b"image/webp", b"WEB"),
        _ => (b"image/jpeg", b"JPG"),
    }
}

#[derive(Default)]
struct Plan {
    pieces: Vec<Piece>,
    front: Option<(u8, Vec<u8>)>,
    goes: Option<(u8, Vec<u8>)>,
}

impl Plan {
    fn new(goes: Option<(u8, Vec<u8>)>) -> Self {
        Self { goes, ..Self::default() }
    }
    fn takes(&mut self, kind: u8, data: &[u8]) -> bool {
        let better = self.front.as_ref().is_none_or(|(old, _)| *old != 3 && kind == 3);
        if better && image(data) {
            self.front = Some((kind, data.to_vec()));
        }
        self.goes.take_if(|(own, old)| *own == kind && old.as_slice() == data).is_some()
    }
}

pub(crate) fn safe(n: usize) -> [u8; 4] {
    [(n >> 21 & 127) as u8, (n >> 14 & 127) as u8, (n >> 7 & 127) as u8, (n & 127) as u8]
}

fn retag(raw: &[u8], cover: Option<&[u8]>, plan: &mut Plan) -> Result<Vec<u8>, Fault> {
    let (v, mut frames) = if raw.is_empty() {
        (3, vec![])
    } else {
        let tag = Id3::parse(raw).ok_or(Fault::Tag)?;
        (tag.version, tag.frames)
    };
    let mut place = None;
    let mut n = 0;
    while n < frames.len() {
        let frame = &frames[n];
        let picture = &frame.id == b"APIC" || &frame.id == b"PIC\0";
        if !picture || frame.sealed(v) {
            n += 1;
            continue;
        }
        place.get_or_insert(n);
        let body = frame.plain(v).unwrap_or_default();
        match describe(&body, v).map(|(kind, start)| (kind, &body[start.min(body.len())..])) {
            Some((kind @ (0 | 3), data)) if plan.takes(kind, data) => {
                frames.remove(n);
            }
            _ => n += 1,
        }
    }
    if let Some(data) = cover {
        let (long, short) = mime(data);
        let mut body = vec![0];
        body.extend(if v == 2 { short } else { long });
        body.extend(if v == 2 { &[3, 0][..] } else { &[0, 3, 0][..] });
        body.extend(data);
        let id = if v == 2 { *b"PIC\0" } else { *b"APIC" };
        frames.insert(place.unwrap_or(frames.len()).min(frames.len()), Frame { id, flags: [0; 2], body });
    }
    if frames.is_empty() {
        return Ok(vec![]);
    }
    let mut out = vec![b'I', b'D', b'3', v, raw.get(4).copied().unwrap_or(0), 0, 0, 0, 0, 0];
    for frame in &frames {
        let n = frame.body.len();
        if v == 2 {
            if n >= 1 << 24 {
                return Err(Fault::Image);
            }
            out.extend(&frame.id[..3]);
            out.extend(&(n as u32).to_be_bytes()[1..]);
        } else {
            out.extend(frame.id);
            out.extend(if v == 4 { safe(n) } else { (n as u32).to_be_bytes() });
            out.extend(frame.flags);
        }
        out.extend(&frame.body);
    }
    let n = out.len() - 10;
    if n >= TAG {
        return Err(Fault::Tag);
    }
    out[6..10].copy_from_slice(&safe(n));
    Ok(out)
}

fn chunks(file: &File, len: u64, little: bool, head: &[u8], cover: Option<&[u8]>, mut plan: Plan) -> Result<Plan, Fault> {
    let number = |b: &[u8]| {
        let b: [u8; 4] = b[..4].try_into().unwrap();
        u64::from(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    };
    let bytes = |n: u64| if little { (n as u32).to_le_bytes() } else { (n as u32).to_be_bytes() };
    let end = (8 + number(&head[4..])).min(len);
    let (mut at, mut left) = (12, cover);
    let mut parts = vec![];
    let chunk = |id: &[u8], tag: Vec<u8>| {
        let mut out = id.to_vec();
        out.extend(bytes(tag.len() as u64));
        out.extend(&tag);
        if tag.len() % 2 == 1 {
            out.push(0);
        }
        out
    };
    while at + 8 <= end {
        if parts.len() == PARTS {
            return Err(Fault::Tag);
        }
        let top = take(file, at, 8)?;
        let size = number(&top[4..]);
        let next = at + 8 + size;
        if next > end {
            return Err(Fault::Tag);
        }
        if top[..4].eq_ignore_ascii_case(b"ID3 ") {
            let tag = retag(&take(file, at + 8, size as usize)?, left.take(), &mut plan)?;
            if !tag.is_empty() {
                parts.push(Piece::Bytes(chunk(&top[..4], tag)));
            }
        } else {
            parts.push(Piece::Source(at, 8 + size));
            if size % 2 == 1 {
                parts.push(Piece::Bytes(vec![0]));
            }
        }
        at = next + size % 2;
    }
    if let Some(cover) = left {
        parts.push(Piece::Bytes(chunk(if little { b"id3 " } else { b"ID3 " }, retag(&[], Some(cover), &mut plan)?)));
    }
    plan.pieces = parts;
    let total = size(&plan.pieces) + 4;
    if total > u32::MAX as u64 {
        return Err(Fault::Disk);
    }
    let mut top = head[..4].to_vec();
    top.extend(bytes(total));
    top.extend(&head[8..12]);
    plan.pieces.insert(0, Piece::Bytes(top));
    if at < len {
        plan.pieces.push(Piece::Source(at, len - at));
    }
    Ok(plan)
}

fn flac(file: &File, len: u64, cover: Option<&[u8]>, mut plan: Plan) -> Result<Plan, Fault> {
    let (mut at, mut last) = (4, false);
    let mut blocks: Vec<(u8, Piece)> = vec![];
    let mut place = None;
    while !last {
        if blocks.len() == PARTS {
            return Err(Fault::Tag);
        }
        let top = take(file, at, 4)?;
        let (kind, n) = (top[0] & 0x7f, small(&top[1..]).ok_or(Fault::Tag)?);
        last = top[0] & 0x80 != 0;
        if at + 4 + n as u64 > len {
            return Err(Fault::Tag);
        }
        let mut gone = false;
        if kind == 6 {
            place.get_or_insert(blocks.len());
            let body = take(file, at + 4, n)?;
            let role = be(&body).ok_or(Fault::Tag)?;
            let data = (|| {
                let mut rest = body.get(4..)?;
                for _ in 0..2 {
                    rest = rest.get(4 + be(rest)?..)?;
                }
                rest.get(20..20 + be(rest.get(16..)?)?)
            })().ok_or(Fault::Tag)?;
            gone = (role == 3 || role == 0) && plan.takes(role as u8, data);
        }
        if !gone {
            blocks.push((kind, Piece::Source(at + 4, n as u64)));
        }
        at += 4 + n as u64;
    }
    if let Some(data) = cover {
        let (w, h) = sides(data);
        let mut body = 3u32.to_be_bytes().to_vec();
        let name = mime(data).0;
        body.extend((name.len() as u32).to_be_bytes());
        body.extend(name);
        for n in [0, w, h, 24, 0, data.len() as u32] {
            body.extend(n.to_be_bytes());
        }
        body.extend(data);
        if body.len() >= 1 << 24 {
            return Err(Fault::Image);
        }
        let spot = place.or_else(|| blocks.iter().position(|(kind, _)| *kind == 1)).unwrap_or(blocks.len());
        blocks.insert(spot, (6, Piece::Bytes(body)));
    }
    let count = blocks.len();
    plan.pieces.push(Piece::Bytes(b"fLaC".to_vec()));
    for (n, (kind, piece)) in blocks.into_iter().enumerate() {
        let mut top = (piece.size() as u32).to_be_bytes();
        top[0] = kind | if n + 1 == count { 0x80 } else { 0 };
        plan.pieces.extend([Piece::Bytes(top.to_vec()), piece]);
    }
    plan.pieces.push(Piece::Source(at, len - at));
    Ok(plan)
}

fn plan(file: &File, len: u64, cover: Option<&[u8]>, keep: bool) -> Result<Plan, Fault> {
    let front = lay(file, len, None, false, None)?.front;
    lay(file, len, cover, keep, front)
}

fn lay(file: &File, len: u64, cover: Option<&[u8]>, keep: bool, goes: Option<(u8, Vec<u8>)>) -> Result<Plan, Fault> {
    let head = take(file, 0, 12)?;
    let mut out = Plan::new(goes);
    match (&head[..4], &head[8..]) {
        (b"FORM", b"AIFF" | b"AIFC") => chunks(file, len, false, &head, cover, out),
        (b"RIFF", b"WAVE") => chunks(file, len, true, &head, cover, out),
        (b"fLaC", _) => flac(file, len, cover, out),
        _ => {
            let (mut start, mut raw) = (0, vec![]);
            if head.starts_with(b"ID3") {
                let n = synchsafe(&head[6..]).ok_or(Fault::Tag)?;
                raw = take(file, 0, 10 + n)?;
                start = 10 + n as u64 + if head[3] == 4 && head[5] & 0x10 != 0 { 10 } else { 0 };
            }
            let next = take(file, start, 4)?;
            if next[0] != 0xff && (raw.is_empty() || next.starts_with(b"fLaC") || next.starts_with(b"ID3")) || raw.is_empty() && next[1] & 0xe0 != 0xe0 {
                return Err(Fault::Kind);
            }
            let mut tag = retag(&raw, cover, &mut out)?;
            if keep && !tag.is_empty() && (tag.len() as u64) < start {
                tag.resize(start as usize, 0);
                tag[6..10].copy_from_slice(&safe(start as usize - 10));
            }
            out.pieces = vec![Piece::Bytes(tag), Piece::Source(start, len - start)];
            Ok(out)
        }
    }
}

pub(crate) fn give(folder: &Path, uuid: &str, path: &str, data: Option<&[u8]>) -> bool {
    store::arrived(folder, uuid, path, data).unwrap_or(false)
}

fn front(path: &Path) -> Result<Option<Vec<u8>>, Fault> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    Ok(lay(&file, len, None, false, None)?.front.map(|(_, data)| data))
}

fn write(path: &Path, cover: Option<&[u8]>) -> Result<(Stamp, Stamp), Fault> {
    write_checked(path, cover, None)
}

fn write_checked(path: &Path, cover: Option<&[u8]>, expected: Option<&Option<Vec<u8>>>) -> Result<(Stamp, Stamp), Fault> {
    if cover.is_some_and(|data| !image(data) || data.len() > COVER) {
        return Err(Fault::Image);
    }
    let bare = |file: &File, len| plan(file, len, None, false);
    replace(
        path,
        Job { mark: "cover", date: None },
        |source, len| {
            let old = bare(source, len)?;
            if expected.is_some_and(|image| image.as_ref() != old.front.as_ref().map(|(_, data)| data)) {
                return Err(Fault::Conflict);
            }
            Ok((plan(source, len, cover, true)?.pieces, old.pieces))
        },
        |source, target, len, old| {
            let new = if cover.is_some() { bare(target, len)? } else { lay(target, len, None, false, None)? };
            let shown = cover.is_none() || new.front.as_ref().map(|(_, data)| data.as_slice()) == cover;
            let right = shown && same((source, old), (target, &new.pieces))?;
            if right { Ok(()) } else { Err(Fault::Tag) }
        },
        |_, _, _| Ok(()),
    )
}
