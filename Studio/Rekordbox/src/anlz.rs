use crate::trouble::{failed, need, Res};

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub tag: [u8; 4],
    pub data: Vec<u8>,
    pub head: usize,
}

fn number(data: &[u8], at: usize) -> Option<usize> {
    data.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize)
}

fn big(v: usize) -> [u8; 4] {
    (v as u32).to_be_bytes()
}

pub fn parts(data: &[u8]) -> Res<Vec<Part>> {
    if data.get(..4) != Some(b"PMAI") {
        return failed("The analysis file is not from Rekordbox.");
    }
    let (Some(mut at), mut out) = (number(data, 4), vec![]) else { return failed("The analysis file is too short.") };
    while at < data.len() {
        let (Some(head), Some(size)) = (number(data, at + 4), number(data, at + 8)) else { return failed("The analysis file has a damaged part.") };
        if size < 12 || head > size || at + size > data.len() {
            return failed("The analysis file has a damaged part.");
        }
        out.push(Part { tag: data[at..at + 4].try_into().unwrap(), data: data[at..at + size].to_vec(), head });
        at += size;
    }
    Ok(out)
}

pub fn join(data: &[u8], parts: &[Part]) -> Res<Vec<u8>> {
    let head = number(data, 4).unwrap_or(0);
    need(head >= 12 && head <= data.len(), "The analysis file has a damaged start.")?;
    let mut out = data[..head].to_vec();
    parts.iter().for_each(|p| out.extend_from_slice(&p.data));
    let size = out.len();
    out[8..12].copy_from_slice(&big(size));
    Ok(out)
}

pub fn with_grid(data: &[u8], beats: &[(u16, u16, u32)]) -> Res<Vec<u8>> {
    let (mut out, mut done) = (vec![], false);
    for mut part in parts(data)? {
        if &part.tag == b"PQTZ" {
            if done {
                continue;
            }
            need(part.head >= 24, "The analysis file has a damaged grid.")?;
            part.data.truncate(part.head);
            part.data[8..12].copy_from_slice(&big(part.head + 8 * beats.len()));
            part.data[20..24].copy_from_slice(&big(beats.len()));
            for (n, bpm, ms) in beats {
                part.data.extend_from_slice(&n.to_be_bytes());
                part.data.extend_from_slice(&bpm.to_be_bytes());
                part.data.extend_from_slice(&ms.to_be_bytes());
            }
            done = true;
        }
        out.push(part);
    }
    need(done, "The analysis file has no beat grid.")?;
    join(data, &out)
}

pub fn without(data: &[u8], tag: &[u8; 4]) -> Res<Vec<u8>> {
    let left: Vec<_> = parts(data)?.into_iter().filter(|p| &p.tag != tag).collect();
    join(data, &left)
}

pub fn has(data: &[u8], tag: &[u8; 4]) -> Res<bool> {
    Ok(parts(data)?.iter().any(|p| &p.tag == tag))
}

fn later(part: &Part) -> Vec<&[u8]> {
    let (mut at, mut out) = (part.head, vec![]);
    while let (Some(size), Some(slot)) = (number(&part.data, at + 8), number(&part.data, at + 12)) {
        let Some(item) = part.data.get(at..at + size).filter(|_| size >= 16) else { break };
        if slot > 8 {
            out.push(item);
        }
        at += size;
    }
    out
}

pub fn emptied(data: &[u8]) -> Res<Vec<u8>> {
    let mut all = parts(data)?;
    for part in &mut all {
        let (left, p) = (later(part).concat(), &part.data);
        let count = (later(part).len() as u16).to_be_bytes();
        if &part.tag == b"PCOB" && p.get(18..20).is_some_and(|n| n != [0, 0]) {
            part.data = [&p[..8], &big(24 + left.len()), &p[12..16], &[0, 0], &count, &[255; 4], &left].concat();
        } else if &part.tag == b"PCO2" && p.get(16..18).is_some_and(|n| n != [0, 0]) {
            part.data = [&p[..8], &big(20 + left.len()), &p[12..16], &count, &[0, 0], &left].concat();
        }
    }
    join(data, &all)
}

pub fn varies(entries: &[u8]) -> bool {
    let word = |b: &[u8]| (u16::from_be_bytes([b[2], b[3]]) as f64, u32::from_be_bytes([b[4], b[5], b[6], b[7]]) as f64);
    let (mut places, mut beat, mut last) = (vec![], 0., None);
    for (bpm, ms) in entries.chunks_exact(8).map(word) {
        if !(2000. ..=40000.).contains(&bpm) {
            return true;
        }
        if let Some((before, at)) = last {
            let (gap, period): (f64, f64) = (ms - at, 6e6 / before);
            let count = (gap / period).round().max(1.);
            if gap <= 0. {
                return true;
            }
            if count > 4. || (gap / (count * period) - 1.).abs() > 0.2 {
                return true;
            }
            beat += count;
        }
        places.push((beat, ms));
        last = Some((bpm, ms));
    }
    let (Some(&(_, first)), Some(&(beats, end))) = (places.first(), places.last()) else { return false };
    beats > 0. && places.iter().any(|(beat, ms)| (ms - first - beat * (end - first) / beats).abs() > 10.)
}

pub fn first_beat(data: &[u8]) -> Option<(i64, i64, i64, bool)> {
    if data.get(..4)? != b"PMAI" {
        return None;
    }
    let (mut at, mut found) = (number(data, 4)?, None);
    while at < data.len() {
        let (head, size) = (number(data, at + 4)?, number(data, at + 8)?);
        if size < 12 || head > size || at + size > data.len() {
            return None;
        }
        if &data[at..at + 4] == b"PQTZ" && found.is_none() {
            found = Some((at, head, size));
        }
        at += size;
    }
    let (at, head, size) = found?;
    let part = &data[at..at + size];
    let count = number(part, 20)?;
    if count == 0 || head + 8 * count > size {
        return None;
    }
    let beat = part.get(head..head + 8)?;
    Some((u16::from_be_bytes([beat[0], beat[1]]) as i64, u16::from_be_bytes([beat[2], beat[3]]) as i64, u32::from_be_bytes(beat[4..].try_into().unwrap()) as i64, varies(&part[head..head + 8 * count])))
}

pub fn beats(data: &[u8]) -> Res<Vec<(u16, u16, u32)>> {
    let all = parts(data)?;
    let grids: Vec<_> = all.iter().filter(|p| &p.tag == b"PQTZ").collect();
    let [grid] = grids.as_slice() else { return failed("The analysis file has no single beat grid.") };
    let body = &grid.data[grid.head..];
    need(number(&grid.data, 20) == Some(body.len() / 8) && body.len() % 8 == 0, "The beat grid has a wrong length.")?;
    Ok(body.chunks(8).map(|b| (u16::from_be_bytes([b[0], b[1]]), u16::from_be_bytes([b[2], b[3]]), u32::from_be_bytes(b[4..].try_into().unwrap()))).collect())
}

pub fn others(data: &[u8], grid: bool) -> Res<(Vec<Part>, Vec<u8>, Vec<u8>)> {
    need(number(data, 8) == Some(data.len()), "The analysis file has a wrong length.")?;
    let hidden: &[&[u8; 4]] = if grid { &[b"PCOB", b"PCO2", b"PQTZ", b"PQT2"] } else { &[b"PCOB", b"PCO2"] };
    let left = parts(data)?.into_iter().filter(|p| !hidden.contains(&&p.tag)).collect();
    Ok((left, data[..8].to_vec(), data[12..28.min(data.len())].to_vec()))
}

pub fn bare(data: &[u8]) -> Res<bool> {
    Ok(!parts(data)?.iter().any(|p| (&p.tag == b"PCOB" || &p.tag == b"PCO2") && p.data.len() > p.head + later(p).iter().map(|item| item.len()).sum::<usize>()))
}

pub fn gridded(data: &[u8]) -> bool {
    parts(data).is_ok_and(|all| all.iter().any(|p| &p.tag == b"PQTZ" && p.head >= 24))
}

pub struct Named {
    pub old: Option<String>,
    pub new: Option<String>,
    pub data: Vec<u8>,
}

pub fn last(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

pub fn named(data: &[u8], name: &str) -> Res<Named> {
    let mut all = parts(data)?;
    for part in &mut all {
        if &part.tag != b"PPTH" {
            continue;
        }
        need(part.head >= 16, "The analysis file has a damaged part.")?;
        let units: Vec<u16> = part.data[part.head..].chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]])).collect();
        let old = String::from_utf16_lossy(&units).trim_end_matches('\0').to_string();
        let new = if old.starts_with("?/") || old.is_empty() { format!("?/{}", last(name)) } else { name.to_string() };
        if new == old {
            return Ok(Named { old: Some(old), new: Some(new), data: data.to_vec() });
        }
        let body: Vec<u8> = new.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect();
        let head = part.head;
        part.data = [&part.data[..8], &big(head + body.len()), &big(body.len()), &part.data[16..head], &body].concat();
        let data = join(data, &all)?;
        return Ok(Named { old: Some(old), new: Some(new), data });
    }
    Ok(Named { old: None, new: None, data: data.to_vec() })
}
