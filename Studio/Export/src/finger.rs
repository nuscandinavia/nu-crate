use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};

const PIECE: u64 = 64 * 1024;
const PIECES: u64 = 8;
const BLOCK: u64 = 1024 * 1024;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Print {
    pub size: u64,
    pub sound: u64,
    pub hash: String,
}

fn at(file: &mut File, offset: u64, size: usize) -> Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let mut out = Vec::with_capacity(size);
    file.take(size as u64).read_to_end(&mut out)?;
    Ok(out)
}

fn word(bytes: &[u8], big: bool) -> u64 {
    let word = bytes.get(..4).and_then(|b| b.try_into().ok()).unwrap_or_default();
    u64::from(if big { u32::from_be_bytes(word) } else { u32::from_le_bytes(word) })
}

fn chunks(file: &mut File, size: u64, tag: &[u8; 4], big: bool) -> Result<Option<(u64, u64)>> {
    let mut pos = 12;
    for _ in 0..4096 {
        let head = at(file, pos, 8)?;
        if head.len() < 8 {
            break;
        }
        let len = word(&head[4..], big);
        if &head[..4] == tag {
            return Ok(Some((pos + 8, len.min(size - pos - 8))));
        }
        pos += 8 + len + (len & 1);
    }
    Ok(None)
}

fn atoms(file: &mut File, size: u64) -> Result<Option<(u64, u64)>> {
    let mut best: Option<(u64, u64)> = None;
    let mut pos = 0;
    for _ in 0..4096 {
        let head = at(file, pos, 16)?;
        if head.len() < 8 {
            break;
        }
        let (start, len) = match word(&head, true) {
            0 => (8, size - pos),
            1 if head.len() == 16 => (16, u64::from_be_bytes(head[8..16].try_into()?)),
            len => (8, len),
        };
        if len < start || len > size - pos {
            break;
        }
        if &head[4..8] == b"mdat" && best.is_none_or(|(_, most)| len - start > most) {
            best = Some((pos + start, len - start));
        }
        pos += len;
    }
    Ok(best)
}

fn tagged(head: &[u8]) -> u64 {
    if head.len() < 10 || &head[..3] != b"ID3" {
        return 0;
    }
    let size = head[6..10].iter().fold(0_u64, |size, byte| size << 7 | u64::from(byte & 0x7f));
    10 + size + if head[5] & 0x10 == 0 { 0 } else { 10 }
}

fn sound(file: &mut File, size: u64) -> Result<(u64, u64)> {
    let head = at(file, 0, 12)?;
    let found = match (head.get(..4), head.get(8..12)) {
        (Some(b"FORM"), Some(b"AIFF" | b"AIFC")) => chunks(file, size, b"SSND", true)?,
        (Some(b"RIFF"), Some(b"WAVE")) => chunks(file, size, b"data", false)?,
        _ if head.get(4..8) == Some(b"ftyp") => atoms(file, size)?,
        _ => None,
    };
    if let Some(found) = found.filter(|(_, len)| *len > 0) {
        return Ok(found);
    }
    let mut start = tagged(&head).min(size);
    if at(file, start, 4)? == b"fLaC" {
        let mut pos = start + 4;
        loop {
            let block = at(file, pos, 4)?;
            if block.len() < 4 {
                break;
            }
            pos += 4 + (word(&block, true) & 0x00ff_ffff);
            if block[0] & 0x80 != 0 {
                break;
            }
        }
        return Ok((pos.min(size), size.saturating_sub(pos)));
    }
    let mut end = size;
    if end - start > 128 && at(file, end - 128, 3)? == b"TAG" {
        end -= 128;
    }
    if end - start > 32 {
        let foot = at(file, end - 32, 32)?;
        if foot.starts_with(b"APETAGEX") {
            let head = if word(&foot[20..], false) & 0x8000_0000 == 0 { 0 } else { 32 };
            end = end.saturating_sub(word(&foot[12..], false) + head).max(start);
        }
    }
    if start == size {
        start = 0;
    }
    Ok((start, end - start))
}

pub fn print(file: &mut File) -> Result<Print> {
    let size = file.metadata()?.len();
    let (start, len) = sound(file, size)?;
    let mut hash = blake3::Hasher::new();
    if len <= PIECE * PIECES {
        hash.update(&at(file, start, len as usize)?);
    } else {
        for i in 0..PIECES {
            hash.update(&at(file, start + (len - PIECE) / (PIECES - 1) * i, PIECE as usize)?);
        }
    }
    Ok(Print { size, sound: len, hash: hash.finalize().to_hex().to_string() })
}

pub fn same(a: &mut File, b: &mut File) -> Result<bool> {
    if !alike(&print(a)?, &print(b)?) {
        return Ok(false);
    }
    let mut spans = [(0, 0); 2];
    for (span, file) in spans.iter_mut().zip([&mut *a, &mut *b]) {
        let size = file.metadata()?.len();
        *span = sound(file, size)?;
    }
    let [(first, len), (second, _)] = spans;
    for spot in (0..len).step_by(BLOCK as usize) {
        crate::progress::check()?;
        let size = BLOCK.min(len - spot) as usize;
        if at(a, first + spot, size)? != at(b, second + spot, size)? {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn alike(a: &Print, b: &Print) -> bool {
    a.sound == b.sound && a.hash == b.hash
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn made(bytes: &[u8]) -> Print {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a");
        fs::write(&path, bytes).unwrap();
        print(&mut File::open(path).unwrap()).unwrap()
    }
    fn form(head: &[u8], kind: &[u8], parts: &[Vec<u8>], big: bool) -> Vec<u8> {
        let body = [kind, &parts.concat()].concat();
        let len = body.len() as u32;
        [head, &if big { len.to_be_bytes() } else { len.to_le_bytes() }, &body].concat()
    }
    fn piece(tag: &[u8], data: &[u8], big: bool) -> Vec<u8> {
        let len = data.len() as u32;
        [tag, &if big { len.to_be_bytes() } else { len.to_le_bytes() }, data, &vec![0; data.len() % 2]].concat()
    }

    #[test]
    fn a_tag_edit_is_the_same_sound_and_a_new_sound_is_not() {
        let tone = (0..200_000_u32).map(|i| (i * 7 % 251) as u8).collect::<Vec<_>>();
        let mut other = tone.clone();
        other[120_000] ^= 1;
        let aiff = |sound: &[u8], tag: &[u8]| form(b"FORM", b"AIFF", &[piece(b"COMM", &[0; 18], true), piece(b"SSND", sound, true), piece(b"ID3 ", tag, true)], true);
        let wav = |sound: &[u8], tag: &[u8]| form(b"RIFF", b"WAVE", &[piece(b"LIST", tag, false), piece(b"data", sound, false)], false);
        let flac = |sound: &[u8], tag: &[u8]| [b"fLaC".to_vec(), vec![0, 0, 0, 34], vec![0; 34], [&[0x84, 0, 0, tag.len() as u8][..], tag].concat(), sound.to_vec()].concat();
        let mp3 = |sound: &[u8], tag: &[u8]| [b"ID3\x04\0\0\0\0\0".to_vec(), vec![tag.len() as u8], tag.to_vec(), sound.to_vec(), b"TAG".to_vec(), vec![tag[0]; 125]].concat();
        let m4a = |sound: &[u8], tag: &[u8]| {
            let atom = |name: &[u8], data: &[u8]| [&(data.len() as u32 + 8).to_be_bytes(), name, data].concat();
            [atom(b"ftyp", b"M4A \0\0\0\0"), atom(b"moov", tag), atom(b"mdat", sound)].concat()
        };
        for make in [&aiff as &dyn Fn(&[u8], &[u8]) -> Vec<u8>, &wav, &flac, &mp3, &m4a] {
            let (a, b, c) = (made(&make(&tone, b"one")), made(&make(&tone, b"another tag")), made(&make(&other, b"one")));
            assert!(alike(&a, &b) && !alike(&a, &c));
            assert_ne!(a.size, b.size);
        }
    }
}
