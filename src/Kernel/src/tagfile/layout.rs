use super::edit::{frame_label, item_label, items, listed, retag, rows, seeded, v1, Fields, Patch, Room, Wants};
use super::swap::{same, Fault, Piece};
use super::{atoms, boxes, id3, info, kind, metadata, take, Atom, Id3, Kind, Vorbis, PARTS};
use crate::art::{be, small};
use std::collections::BTreeSet;
use std::fs::File;

fn slice(pieces: &[Piece], from: u64, to: u64, out: &mut Vec<Piece>) {
    let mut at = 0;
    for piece in pieces {
        let end = at + piece.size();
        let (a, b) = (from.max(at), to.min(end));
        if a < b {
            out.push(match piece {
                Piece::Source(start, _) => Piece::Source(start + a - at, b - a),
                Piece::Bytes(bytes) => Piece::Bytes(bytes[(a - at) as usize..(b - at) as usize].to_vec()),
            });
        }
        if end >= to {
            return;
        }
        at = end;
    }
}

pub(crate) fn apply(pieces: &[Piece], patches: &[Patch]) -> Vec<Piece> {
    let (mut out, mut at) = (vec![], 0);
    for patch in patches {
        slice(pieces, at, patch.from, &mut out);
        if !patch.with.is_empty() {
            out.push(Piece::Bytes(patch.with.clone()));
        }
        at = patch.to;
    }
    slice(pieces, at, u64::MAX, &mut out);
    out
}

pub(crate) fn inverse(file: &File, patches: &[Patch]) -> Result<Vec<Patch>, Fault> {
    let mut shift = 0i64;
    patches.iter().map(|patch| {
        let from = (patch.from as i64 + shift) as u64;
        shift += patch.with.len() as i64 - (patch.to - patch.from) as i64;
        Ok(Patch { from, to: from + patch.with.len() as u64, with: take(file, patch.from, (patch.to - patch.from) as usize)? })
    }).collect()
}

struct Chunk {
    id: [u8; 4],
    at: u64,
    size: u64,
}

struct Parts {
    little: bool,
    list: Vec<Chunk>,
    stop: u64,
    end: u64,
}

impl Parts {
    fn read(file: &File, len: u64, little: bool) -> Result<Self, Fault> {
        let head = take(file, 0, 12)?;
        if head.starts_with(b"RF64") {
            return Err(Fault::Kind);
        }
        let number = |b: &[u8]| {
            let b: [u8; 4] = b[..4].try_into().unwrap();
            u64::from(if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
        };
        let end = (8 + number(&head[4..])).min(len);
        let (mut list, mut at) = (vec![], 12);
        while at + 8 <= end {
            let top = take(file, at, 8)?;
            let size = number(&top[4..]);
            if list.len() == PARTS || at + 8 + size > end {
                return Err(Fault::Tag);
            }
            list.push(Chunk { id: top[..4].try_into().unwrap(), at, size });
            at += 8 + size + size % 2;
        }
        let sound: &[u8] = if little { b"data" } else { b"SSND" };
        if !list.iter().any(|chunk| chunk.id == sound) {
            return Err(Fault::Tag);
        }
        Ok(Parts { little, list, stop: at, end })
    }
    fn bytes(&self, n: u64) -> Result<Vec<u8>, Fault> {
        let n = u32::try_from(n).map_err(|_| Fault::Kind)?;
        Ok(if self.little { n.to_le_bytes() } else { n.to_be_bytes() }.to_vec())
    }
    fn tag(&self) -> Option<usize> {
        self.list.iter().position(|chunk| chunk.id.eq_ignore_ascii_case(b"ID3 "))
    }
    fn next(&self, n: usize) -> u64 {
        let chunk = &self.list[n];
        chunk.at + 8 + chunk.size + chunk.size % 2
    }
}

fn chunked(file: &File, len: u64, little: bool, wants: &mut Wants) -> Result<Vec<Patch>, Fault> {
    let parts = Parts::read(file, len, little)?;
    let short = parts.stop > len;
    let (mut patches, mut extra) = (vec![], vec![]);
    let content = |n: usize| take(file, parts.list[n].at + 8, parts.list[n].size as usize);
    let mut settled = false;
    let mut resize = |n: usize, inner: Vec<Patch>, size: u64| -> Result<(), Fault> {
        let chunk = &parts.list[n];
        settled |= n + 1 == parts.list.len();
        let (from, end) = (chunk.at, chunk.at + 8 + chunk.size);
        let held = chunk.size % 2 == 1 && end < len;
        if size == 0 {
            patches.push(Patch { from, to: end + u64::from(held), with: vec![] });
            return Ok(());
        }
        if size != chunk.size {
            patches.push(Patch { from: from + 4, to: from + 8, with: parts.bytes(size)? });
        }
        patches.extend(inner);
        if held != (size % 2 == 1) {
            patches.push(Patch { from: end, to: end + u64::from(held), with: vec![0; usize::from(!held)] });
        }
        Ok(())
    };
    let mut listing = None;
    if little {
        for (n, chunk) in parts.list.iter().enumerate() {
            if &chunk.id == b"LIST" && chunk.size >= 4 && take(file, chunk.at + 8, 4)? == b"INFO" {
                listing = Some((n, content(n)?));
                break;
            }
        }
    }
    let tag = parts.tag();
    if let Some((n, data)) = &listing {
        let base = parts.list[*n].at + 8;
        if let Some(inner) = listed(data, wants).filter(|inner| !inner.is_empty()) {
            let size = (data.len() as i64 + inner.iter().map(|p| p.with.len() as i64 - (p.to - p.from) as i64).sum::<i64>()) as u64;
            resize(*n, inner.into_iter().map(|p| Patch { from: p.from + base, to: p.to + base, with: p.with }).collect(), size)?;
        }
    } else if little && tag.is_none() {
        let mut out = b"INFO".to_vec();
        for patch in listed(&out, wants).unwrap_or_default() {
            out.extend(patch.with);
        }
        if out.len() > 4 {
            extra.extend(b"LIST");
            extra.extend(parts.bytes(out.len() as u64)?);
            extra.extend(out);
        }
    }
    match tag {
        Some(n) => {
            let last = n + 1 == parts.list.len();
            let room = Room { base: parts.list[n].at + 8, fill: !last, grow: if last { 0 } else { 1024 } };
            let (inner, size) = retag(&content(n)?, room, wants)?;
            if !inner.is_empty() {
                resize(n, inner, size)?;
            }
        }
        None => {
            if let Some((_, data)) = &listing {
                seeded(info(data), wants);
            }
            let (made, size) = retag(&[], Room { base: 0, fill: false, grow: 0 }, wants)?;
            if let Some(tag) = made.into_iter().next() {
                extra.extend(if little { b"id3 " } else { b"ID3 " });
                extra.extend(parts.bytes(size)?);
                extra.extend(tag.with);
                extra.extend(vec![0; (size % 2) as usize]);
            }
        }
    }
    patches.sort_by_key(|patch| patch.from);
    if !extra.is_empty() {
        let at = parts.stop.min(len);
        if short && !settled {
            extra.insert(0, 0);
        }
        patches.push(Patch { from: at, to: at, with: extra });
    }
    if patches.is_empty() {
        return Ok(patches);
    }
    let delta: i64 = patches.iter().map(|p| p.with.len() as i64 - (p.to - p.from) as i64).sum();
    let total = (parts.end.max(parts.stop.min(len)) as i64 - 8 + delta) as u64;
    let size = parts.bytes(total)?;
    if take(file, 4, 4)? != size {
        patches.insert(0, Patch { from: 4, to: 8, with: size });
    }
    Ok(patches)
}

struct Block {
    kind: u8,
    at: u64,
    size: usize,
    last: bool,
}

fn blocks(file: &File, len: u64, start: u64) -> Result<(Vec<Block>, u64), Fault> {
    let (mut at, mut out) = (start + 4, vec![]);
    loop {
        let top = take(file, at, 4)?;
        let (kind, size, last) = (top[0] & 0x7f, small(&top[1..]).ok_or(Fault::Tag)?, top[0] & 0x80 != 0);
        if at + 4 + size as u64 > len || out.len() == PARTS || out.is_empty() && kind != 0 {
            return Err(Fault::Tag);
        }
        out.push(Block { kind, at, size, last });
        at += 4 + size as u64;
        if last {
            return Ok((out, at));
        }
    }
}

fn flac(file: &File, len: u64, start: u64, wants: &mut Wants) -> Result<Vec<Patch>, Fault> {
    let (all, _) = blocks(file, len, start)?;
    let old = all.iter().find(|block| block.kind == 4);
    let tag = match old {
        Some(block) => Some(Vorbis::parse(&take(file, block.at + 4, block.size)?).ok_or(Fault::Tag)?),
        None => None,
    };
    let Some(made) = rows(tag.as_ref(), wants) else { return Ok(vec![]) };
    if made.len() >= 1 << 24 {
        return Err(Fault::Tag);
    }
    let three = |n: usize| (n as u32).to_be_bytes()[1..].to_vec();
    let mut patches = vec![];
    let mut delta = made.len() as i64;
    match old {
        Some(block) => {
            delta -= block.size as i64;
            if delta != 0 {
                patches.push(Patch { from: block.at + 1, to: block.at + 4, with: three(made.len()) });
            }
            patches.push(Patch { from: block.at + 4, to: block.at + 4 + block.size as u64, with: made });
        }
        None => {
            let first = &all[0];
            delta += 4;
            if first.last {
                patches.push(Patch { from: first.at, to: first.at + 1, with: vec![0] });
            }
            let mut body = vec![4 | if first.last { 0x80 } else { 0 }];
            body.extend(three(made.len()));
            body.extend(made);
            let at = first.at + 4 + first.size as u64;
            patches.push(Patch { from: at, to: at, with: body });
        }
    }
    if let Some(pad) = all.iter().find(|block| block.kind == 1).filter(|_| delta != 0) {
        let next = pad.size as i64 - delta;
        let next = if next < 0 { 4096 } else { next.min((1 << 24) - 1) } as usize;
        let from = pad.at + 4;
        patches.push(Patch { from: pad.at + 1, to: from, with: three(next) });
        patches.push(Patch { from, to: from + pad.size.saturating_sub(next) as u64, with: vec![0; next.saturating_sub(pad.size)] });
    }
    patches.sort_by_key(|patch| patch.from);
    Ok(patches)
}

struct Inner {
    name: [u8; 4],
    at: usize,
    size: usize,
}

fn kids(b: &[u8], mut at: usize, end: usize) -> Option<Vec<Inner>> {
    let mut out = vec![];
    while at + 8 <= end {
        let size = be(&b[at..])?;
        if size < 8 || at + size > end || out.len() == PARTS {
            return None;
        }
        out.push(Inner { name: b[at + 4..at + 8].try_into().ok()?, at, size });
        at += size;
    }
    Some(out)
}

fn tables(b: &[u8]) -> Option<Vec<(usize, usize, usize)>> {
    fn dig(b: &[u8], from: usize, end: usize, path: &[&[u8; 4]], out: &mut Vec<(usize, usize, usize)>) -> Option<()> {
        for kid in kids(b, from, end)? {
            let (from, end) = (kid.at + 8, kid.at + kid.size);
            match path.split_first() {
                Some((name, rest)) if **name == kid.name => dig(b, from, end, rest, out)?,
                None if &kid.name == b"stco" || &kid.name == b"co64" => {
                    let wide = if &kid.name == b"stco" { 4 } else { 8 };
                    let count = be(b.get(from + 4..end)?)?;
                    if count.checked_mul(wide)? > end - from - 8 {
                        return None;
                    }
                    out.push((from + 8, count, wide));
                }
                None if &kid.name == b"saio" => return None,
                _ => {}
            }
        }
        Some(())
    }
    let mut out = vec![];
    dig(b, 0, b.len(), &[b"trak", b"mdia", b"minf", b"stbl"], &mut out)?;
    Some(out)
}

fn spots(b: &[u8]) -> Option<Vec<(usize, usize, u64)>> {
    let mut out = vec![];
    for (from, count, wide) in tables(b)? {
        for n in 0..count {
            let at = from + n * wide;
            let raw = &b[at..at + wide];
            out.push((at, wide, raw.iter().fold(0u64, |n, c| n << 8 | u64::from(*c))));
        }
    }
    Some(out)
}

fn whole(file: &File, len: u64) -> Result<(Vec<Atom>, usize), Fault> {
    let all = atoms(file, 0, len)?;
    let mut moov = all.iter().enumerate().filter(|(_, a)| &a.name == b"moov");
    let (Some((at, _)), None) = (moov.next(), moov.next()) else { return Err(Fault::Tag) };
    if all.last().is_none_or(|a| a.at + a.size != len) || !all.iter().any(|a| &a.name == b"mdat") {
        return Err(Fault::Tag);
    }
    if all.iter().any(|a| [b"moof", b"sidx", b"mfra"].contains(&&a.name)) {
        return Err(Fault::Kind);
    }
    Ok((all, at))
}

fn m4a(file: &File, len: u64, wants: &mut Wants) -> Result<Vec<Patch>, Fault> {
    let (all, n) = whole(file, len)?;
    let moov = &all[n];
    if moov.head != 8 {
        return Err(Fault::Kind);
    }
    let (base, b) = (moov.at + 8, take(file, moov.at + 8, (moov.size - 8) as usize)?);
    let find = |from: usize, end: usize, name: &[u8; 4]| kids(&b, from, end).map(|all| all.into_iter().find(|kid| &kid.name == name));
    let udta = find(0, b.len(), b"udta").ok_or(Fault::Tag)?;
    let meta = match &udta {
        Some(udta) => find(udta.at + 8, udta.at + udta.size, b"meta").ok_or(Fault::Tag)?,
        None => None,
    };
    let (mut patches, mut chain) = (vec![], vec![]);
    let mut spare = None;
    let number = |n: usize| (n as u32).to_be_bytes().to_vec();
    let fresh = |body: &[u8]| {
        let mut out = number(body.len() + 8);
        out.extend(b"ilst");
        out.extend(body);
        out
    };
    let new = |wants: &mut Wants| items(&[], wants).unwrap_or_default().into_iter().flat_map(|p| p.with).collect::<Vec<u8>>();
    match &meta {
        Some(meta) => {
            let flat = b[meta.at + 12..].get(..4) == Some(b"hdlr");
            let (from, end) = (meta.at + if flat { 8 } else { 12 }, meta.at + meta.size);
            let inner = kids(&b, from, end).ok_or(Fault::Tag)?;
            chain.extend(udta.as_ref().map(|udta| (udta.at, udta.size, false)));
            chain.push((meta.at, meta.size, false));
            match inner.iter().position(|kid| &kid.name == b"ilst") {
                Some(n) => {
                    let ilst = &inner[n];
                    let from = ilst.at + 8;
                    let made = items(&b[from..ilst.at + ilst.size], wants).ok_or(Fault::Tag)?;
                    patches.extend(made.into_iter().map(|p| Patch { from: p.from + from as u64, to: p.to + from as u64, with: p.with }));
                    chain.push((ilst.at, ilst.size, true));
                    spare = inner.get(n + 1).filter(|kid| &kid.name == b"free").map(|kid| (kid.at, kid.size));
                }
                None => {
                    let made = new(wants);
                    if !made.is_empty() {
                        patches.push(Patch { from: end as u64, to: end as u64, with: fresh(&made) });
                        wants.touched.insert("ilst".into());
                    }
                }
            }
        }
        None => {
            let made = new(wants);
            if !made.is_empty() {
                let mut body = vec![0; 4];
                body.extend(number(33));
                body.extend(b"hdlr\0\0\0\0\0\0\0\0mdirappl\0\0\0\0\0\0\0\0\0");
                body.extend(fresh(&made));
                let mut out = number(body.len() + 8);
                out.extend(b"meta");
                out.extend(body);
                let at = match &udta {
                    Some(udta) => {
                        chain.push((udta.at, udta.size, false));
                        udta.at + 8
                    }
                    None => {
                        let mut wrap = number(out.len() + 8);
                        wrap.extend(b"udta");
                        wrap.extend(out);
                        out = wrap;
                        b.len()
                    }
                };
                patches.push(Patch { from: at as u64, to: at as u64, with: out });
                wants.touched.extend(["meta".to_owned(), "meta:hdlr".to_owned()]);
            }
        }
    }
    if patches.is_empty() {
        return Ok(patches);
    }
    let change = |patches: &[Patch]| patches.iter().map(|p| p.with.len() as i64 - (p.to - p.from) as i64).sum::<i64>();
    let inside = change(&patches);
    let before = all[n + 1..].iter().any(|a| &a.name == b"mdat");
    let mut padding = 0;
    if let Some((at, size)) = spare.filter(|_| inside != 0) {
        let size = size as i64;
        let want = match size - inside {
            room if room >= 8 => room,
            _ if before => 1032,
            _ => size,
        };
        padding = want - size;
        if padding != 0 {
            let from = at as u64 + 8;
            patches.push(Patch { from: at as u64, to: at as u64 + 4, with: number(want as usize) });
            patches.push(Patch { from, to: from + (-padding).max(0) as u64, with: vec![0; padding.max(0) as usize] });
        }
    }
    for (at, size, leaf) in chain {
        let next = size as i64 + inside + if leaf { 0 } else { padding };
        if next != size as i64 {
            patches.push(Patch { from: at as u64, to: at as u64 + 4, with: number(next as usize) });
        }
    }
    let delta = inside + padding;
    let mut shift = 0;
    if delta != 0 && before {
        let next = all.get(n + 1).filter(|a| &a.name == b"free" && a.head == 8 && a.size as i64 - delta >= 8);
        match next {
            Some(free) => {
                let (size, from) = (free.size as i64 - delta, free.at + 8);
                patches.push(Patch { from: free.at - base, to: free.at + 4 - base, with: number(size as usize) });
                patches.push(Patch { from: from - base, to: from - base + delta.max(0) as u64, with: vec![0; (-delta).max(0) as usize] });
            }
            None => shift = delta,
        }
    }
    if shift != 0 {
        for (from, count, wide) in tables(&b).ok_or(Fault::Kind)? {
            let mut with = b[from..from + count * wide].to_vec();
            for entry in with.chunks_exact_mut(wide) {
                let old = entry.iter().fold(0u64, |n, c| n << 8 | u64::from(*c));
                if old < moov.at + moov.size {
                    continue;
                }
                let new = (old as i64 + shift) as u64;
                if wide == 4 && new > u64::from(u32::MAX) {
                    return Err(Fault::Kind);
                }
                entry.copy_from_slice(&new.to_be_bytes()[8 - wide..]);
            }
            patches.push(Patch { from: from as u64, to: (from + count * wide) as u64, with });
        }
    }
    for patch in &mut patches {
        patch.from += base;
        patch.to += base;
    }
    if delta != 0 {
        patches.push(Patch { from: moov.at, to: moov.at + 4, with: number((moov.size as i64 + delta) as usize) });
    }
    patches.sort_by_key(|patch| patch.from);
    Ok(patches)
}

fn streamed(file: &File, len: u64, start: u64, wants: &mut Wants) -> Result<Vec<Patch>, Fault> {
    let raw = take(file, 0, start as usize)?;
    let old = if len >= start + 128 { Some(take(file, len - 128, 128)?).filter(|b| b.starts_with(b"TAG")) } else { None };
    if raw.is_empty() {
        if let Some(old) = &old {
            seeded(super::v1(old), wants);
        }
    }
    let (mut patches, _) = retag(&raw, Room { base: 0, fill: true, grow: 2048 }, wants)?;
    if let Some(old) = old {
        let new = v1(&old, wants);
        if new != old {
            wants.touched.insert("v1".into());
            patches.push(Patch { from: len - 128, to: len, with: new });
        }
    }
    Ok(patches)
}

pub(crate) fn patches(file: &File, len: u64, wants: &mut Wants) -> Result<Vec<Patch>, Fault> {
    let (kind, start) = kind(file, len)?.ok_or(Fault::Kind)?;
    match kind {
        Kind::Aiff | Kind::Wav => chunked(file, len, kind == Kind::Wav, wants),
        Kind::Flac => flac(file, len, start, wants),
        Kind::M4a => m4a(file, len, wants),
        Kind::Mp3 | Kind::Aac => streamed(file, len, start, wants),
    }
}

type Labeled = Vec<(String, Piece)>;

fn frames(raw: &[u8], out: &mut Labeled) -> Result<(), Fault> {
    if raw.is_empty() {
        return Ok(());
    }
    let tag = Id3::parse(raw).ok_or(Fault::Tag)?;
    out.push(("id3".into(), Piece::Bytes(vec![tag.version, tag.revision])));
    for frame in &tag.frames {
        let mut body = frame.flags.to_vec();
        body.extend(&frame.body);
        out.push((frame_label(frame, tag.version), Piece::Bytes(body)));
    }
    let rest: Vec<u8> = tag.rest.iter().copied().skip_while(|c| *c == 0).collect();
    if !rest.is_empty() {
        out.push(("id3:rest".into(), Piece::Bytes(rest)));
    }
    Ok(())
}

pub(crate) fn walk(file: &File, len: u64) -> Result<Labeled, Fault> {
    let (kind, start) = kind(file, len)?.ok_or(Fault::Kind)?;
    let mut out = vec![];
    let text = |b: &[u8]| b.iter().map(|&c| c as char).collect::<String>();
    match kind {
        Kind::Aiff | Kind::Wav => {
            let parts = Parts::read(file, len, kind == Kind::Wav)?;
            let head = take(file, 0, 12)?;
            out.push(("form".into(), Piece::Bytes([&head[..4], &head[8..]].concat())));
            for (n, chunk) in parts.list.iter().enumerate() {
                let id = text(&chunk.id);
                if chunk.id.eq_ignore_ascii_case(b"ID3 ") {
                    frames(&take(file, chunk.at + 8, chunk.size as usize)?, &mut out)?;
                } else if parts.little && &chunk.id == b"LIST" && chunk.size >= 4 && take(file, chunk.at + 8, 4)? == b"INFO" {
                    let body = take(file, chunk.at + 8, chunk.size as usize)?;
                    let mut at = 4;
                    while at + 8 <= body.len() {
                        let n = u32::from_le_bytes(body[at + 4..at + 8].try_into().unwrap()) as usize;
                        let part = body.get(at + 8..at + 8 + n).unwrap_or(&body[at + 8..]);
                        out.push((format!("info:{}", text(&body[at..at + 4])), Piece::Bytes(part.to_vec())));
                        at += 8 + n + n % 2;
                    }
                } else {
                    let sound = matches!(&chunk.id, b"SSND" | b"data");
                    out.push((if sound { "sound".into() } else { format!("chunk:{id}") }, Piece::Source(chunk.at, (parts.next(n) - chunk.at).min(8 + chunk.size))));
                }
            }
            let stop = parts.stop.min(len);
            out.push(("tail".into(), Piece::Source(stop, len - stop)));
        }
        Kind::Flac => {
            let (all, sound) = blocks(file, len, start)?;
            out.push(("front".into(), Piece::Source(0, start)));
            for block in &all {
                match block.kind {
                    1 => {}
                    4 => {
                        let tag = Vorbis::parse(&take(file, block.at + 4, block.size)?).ok_or(Fault::Tag)?;
                        out.push(("vorbis".into(), Piece::Bytes([&tag.vendor[..], &tag.tail].concat())));
                        out.extend(tag.rows.into_iter().map(|row| (format!("vorbis:{}", Vorbis::name(&row)), Piece::Bytes(row))));
                    }
                    kind => out.push((format!("block:{kind}"), Piece::Source(block.at + 4, block.size as u64))),
                }
            }
            out.push(("sound".into(), Piece::Source(sound, len - sound)));
        }
        Kind::M4a => {
            let (all, n) = whole(file, len)?;
            for atom in all.iter().filter(|a| ![b"free", b"skip", b"moov"].contains(&&a.name)) {
                let sound = &atom.name == b"mdat";
                out.push((if sound { "sound".into() } else { format!("atom:{}", text(&atom.name)) }, Piece::Source(atom.at + atom.head, atom.size - atom.head)));
            }
            let moov = &all[n];
            let mut b = take(file, moov.at + moov.head, (moov.size - moov.head) as usize)?;
            let sounds: Vec<_> = all.iter().filter(|a| &a.name == b"mdat").collect();
            let mut places = vec![];
            for (at, wide, offset) in spots(&b).unwrap_or_default() {
                let place = sounds.iter().position(|a| (a.at..a.at + a.size).contains(&offset));
                let near = place.map_or(offset, |n| offset - sounds[n].at);
                places.extend((place.map_or(u64::MAX, |n| n as u64)).to_be_bytes());
                places.extend(near.to_be_bytes());
                b[at..at + wide].fill(0);
            }
            out.push(("places".into(), Piece::Bytes(places)));
            for (name, body) in boxes(&b).ok_or(Fault::Tag)? {
                if name != b"udta" {
                    out.push((format!("moov:{}", text(name)), Piece::Bytes(body.to_vec())));
                    continue;
                }
                for (name, part) in boxes(body).ok_or(Fault::Tag)? {
                    if name != b"meta" {
                        out.push((format!("udta:{}", text(name)), Piece::Bytes(part.to_vec())));
                        continue;
                    }
                    let flat = part.get(4..8) == Some(b"hdlr");
                    let (lead, inner) = part.split_at(if flat { 0 } else { 4.min(part.len()) });
                    out.push(("meta".into(), Piece::Bytes(lead.to_vec())));
                    for (name, part) in boxes(inner).ok_or(Fault::Tag)?.into_iter().filter(|(name, _)| *name != b"free" && *name != b"ilst") {
                        out.push((format!("meta:{}", text(name)), Piece::Bytes(part.to_vec())));
                    }
                }
            }
            for (name, item) in metadata(&b).and_then(boxes).unwrap_or_default() {
                out.push((item_label(name, item), Piece::Bytes(item.to_vec())));
            }
        }
        Kind::Mp3 | Kind::Aac => {
            frames(&take(file, 0, start as usize)?, &mut out)?;
            let mut end = len;
            if len >= start + 128 && take(file, len - 128, 3)? == b"TAG" {
                end -= 128;
                out.push(("v1".into(), Piece::Source(end, 128)));
            }
            out.push(("sound".into(), Piece::Source(start, end - start)));
        }
    }
    Ok(out)
}

pub(crate) fn untouched(source: &File, before: u64, target: &File, after: u64, touched: &BTreeSet<String>) -> Result<bool, Fault> {
    alike(source, before, target, after, |label| !touched.contains(label))
}

pub(crate) fn sounds(source: &File, before: u64, target: &File, after: u64) -> Result<bool, Fault> {
    alike(source, before, target, after, |label| label == "sound" || label == "places")
}

fn alike(source: &File, before: u64, target: &File, after: u64, keep: impl Fn(&str) -> bool) -> Result<bool, Fault> {
    let part = |file, len| -> Result<(Vec<String>, Vec<Piece>), Fault> { Ok(walk(file, len)?.into_iter().filter(|(label, _)| keep(label)).unzip()) };
    let ((names, old), (labels, new)) = (part(source, before)?, part(target, after)?);
    let sizes = |all: &[Piece]| all.iter().map(Piece::size).collect::<Vec<_>>();
    Ok(names == labels && sizes(&old) == sizes(&new) && same((source, &old), (target, &new))?)
}

pub(crate) fn values(file: &File, len: u64) -> Result<Fields, Fault> {
    let (kind, start) = kind(file, len)?.ok_or(Fault::Kind)?;
    let mut raw = vec![];
    match kind {
        Kind::Aiff | Kind::Wav => {
            let parts = Parts::read(file, len, kind == Kind::Wav)?;
            if let Some(n) = parts.tag().filter(|&n| parts.list[n].size > 0) {
                raw.extend(id3(&Id3::parse(&take(file, parts.list[n].at + 8, parts.list[n].size as usize)?).ok_or(Fault::Tag)?).0);
            }
            for chunk in parts.list.iter().filter(|chunk| parts.little && &chunk.id == b"LIST" && chunk.size >= 4) {
                let body = take(file, chunk.at + 8, chunk.size as usize)?;
                if body.starts_with(b"INFO") {
                    raw.extend(info(&body));
                }
            }
        }
        Kind::Flac => {
            for block in blocks(file, len, start)?.0.iter().filter(|block| block.kind == 4) {
                raw.extend(super::vorbis(&Vorbis::parse(&take(file, block.at + 4, block.size)?).ok_or(Fault::Tag)?));
            }
        }
        Kind::M4a => {
            let (all, n) = whole(file, len)?;
            let moov = take(file, all[n].at + all[n].head, (all[n].size - all[n].head) as usize)?;
            raw.extend(metadata(&moov).map(|b| super::ilst(b).0).unwrap_or_default());
        }
        Kind::Mp3 | Kind::Aac => {
            if start > 0 {
                raw.extend(id3(&Id3::parse(&take(file, 0, start as usize)?).ok_or(Fault::Tag)?).0);
            }
            if len >= start + 128 {
                let old = take(file, len - 128, 128)?;
                if old.starts_with(b"TAG") {
                    raw.extend(super::v1(&old));
                }
            }
        }
    }
    let mut out = Fields::new();
    for (name, value) in raw {
        let value = value.trim();
        if !value.is_empty() {
            out.entry(name).or_insert_with(|| value.to_owned());
        }
    }
    Ok(out)
}
