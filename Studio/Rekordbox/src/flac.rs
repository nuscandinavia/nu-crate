use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const NONE: &str = "0,0,0";
const PART: usize = 1 << 20;
const HEAD: usize = 16;

struct Stream {
    rate: u64,
    block: u64,
    total: u64,
    audio: u64,
}

struct Frame {
    first: u64,
    size: u64,
    block: u64,
}

fn check(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| (0..8).fold(sum ^ byte, |s, _| if s & 128 != 0 { s << 1 ^ 7 } else { s << 1 }))
}

fn stream(file: &mut File) -> Option<Stream> {
    let mut mark = [0; 4];
    file.read_exact(&mut mark).ok()?;
    if mark != *b"fLaC" {
        return None;
    }
    let mut found: Option<Stream> = None;
    loop {
        let mut head = [0; 4];
        file.read_exact(&mut head).ok()?;
        let size = u32::from_be_bytes([0, head[1], head[2], head[3]]);
        if head[0] & 127 == 0 && found.is_none() && size >= 34 {
            let mut info = [0; 34];
            file.read_exact(&mut info).ok()?;
            let word = u64::from_be_bytes(info[10..18].try_into().ok()?);
            found = Some(Stream { rate: word >> 44, block: u16::from_be_bytes([info[2], info[3]]).into(), total: word & 0xf_ffff_ffff, audio: 0 });
            file.seek(SeekFrom::Current(i64::from(size) - 34)).ok()?;
        } else {
            file.seek(SeekFrom::Current(size.into())).ok()?;
        }
        if head[0] & 128 != 0 {
            break;
        }
    }
    let audio = file.stream_position().ok()?;
    found.map(|s| Stream { audio, ..s }).filter(|s| s.rate > 0 && s.block > 0)
}

fn frame(at: &[u8], block: u64) -> Option<Frame> {
    if at.len() < HEAD || at[0] != 0xff || at[1] & 0xfe != 0xf8 || at[3] & 1 != 0 {
        return None;
    }
    let (size, rate) = (at[2] >> 4, at[2] & 15);
    let more = at[4].leading_ones() as usize;
    if size == 0 || rate == 15 || more == 1 || more > 7 {
        return None;
    }
    let mut number = u64::from(if more == 0 { at[4] } else { at[4] & (0x7f >> more) });
    let mut end = 5;
    for _ in 1..more {
        if at[end] & 0xc0 != 0x80 {
            return None;
        }
        number = number << 6 | u64::from(at[end] & 0x3f);
        end += 1;
    }
    let count = match size {
        1 => 192,
        2..=5 => 576 << (size - 2),
        6 => u64::from(at[end]) + 1,
        7 => u64::from(u16::from_be_bytes([at[end], at[end + 1]])) + 1,
        _ => 256 << (size - 8),
    };
    end += match size { 6 => 1, 7 => 2, _ => 0 };
    end += match rate { 12 => 1, 13 | 14 => 2, _ => 0 };
    if check(&at[..end]) != at[end] {
        return None;
    }
    Some(if at[1] & 1 == 0 { Frame { first: number * block, size: count, block } } else { Frame { first: number, size: count, block: count } })
}

pub fn seeks(path: &Path, times: &[i64]) -> Option<Vec<String>> {
    let mut file = File::open(path).ok()?;
    let stream = stream(&mut file)?;
    let last = if stream.total > 0 { stream.total - 1 } else { u64::MAX };
    let wanted: Vec<u64> = times.iter().map(|ms| (*ms.max(&0) as u64 * stream.rate / 1000).min(last)).collect();
    let far = wanted.iter().copied().max()?;
    let mut out: Vec<Option<String>> = vec![None; wanted.len()];
    let (mut held, mut start, mut next, mut done) = (vec![], stream.audio, 0, false);
    while !done && next <= far {
        let old = held.len();
        held.resize(old + PART, 0);
        let mut got = old;
        while got < held.len() {
            match file.read(&mut held[got..]).ok()? {
                0 => break,
                n => got += n,
            }
        }
        done = got < held.len();
        held.truncate(got);
        if done {
            held.resize(got + HEAD, 0);
        }
        let mut at = 0;
        while at + HEAD <= held.len() && next <= far {
            let Some(skip) = held[at..=held.len() - HEAD].iter().position(|byte| *byte == 0xff) else {
                at = held.len() - HEAD + 1;
                break;
            };
            at += skip;
            let Some(found) = frame(&held[at..], stream.block).filter(|f| f.first == next) else {
                at += 1;
                continue;
            };
            next = found.first + found.size;
            let place = if found.first == 0 { 0 } else { start + at as u64 };
            for (_, own) in wanted.iter().zip(&mut out).filter(|(sample, _)| (found.first..next).contains(*sample)) {
                *own = Some(format!("{},{},{}", found.first, place.wrapping_sub(stream.audio), found.block));
            }
            at += 1;
        }
        start += at as u64;
        held.drain(..at);
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(variable: bool, number: u64, size: u64) -> Vec<u8> {
        let mut out = vec![0xff, 0xf8 | variable as u8, 7 << 4 | 9, 1 << 4 | 4 << 1];
        if number < 0x80 {
            out.push(number as u8);
        } else {
            let more = (2..=7).find(|n| number < 1 << (5 * n + 1)).unwrap();
            out.push((0xff00u16 >> more) as u8 | (number >> (6 * (more - 1))) as u8);
            out.extend((0..more - 1).rev().map(|n| 0x80 | (number >> (6 * n)) as u8 & 0x3f));
        }
        out.extend(((size - 1) as u16).to_be_bytes());
        out.push(check(&out));
        out
    }

    fn made(variable: bool, padding: usize, blocks: &[u64], rate: u64) -> (Vec<u8>, Vec<u64>) {
        let total: u64 = blocks.iter().sum();
        let mut out = b"fLaC".to_vec();
        let mut info = vec![0; 34];
        info[2..4].copy_from_slice(&(*blocks.iter().max().unwrap() as u16).to_be_bytes());
        info[10..18].copy_from_slice(&(rate << 44 | 1 << 41 | 15 << 36 | total).to_be_bytes());
        out.extend([0, 0, 0, 34]);
        out.extend(info);
        out.push(129);
        out.extend(&(padding as u32).to_be_bytes()[1..]);
        out.extend(vec![0; padding]);
        let (mut places, mut first, mut dice) = (vec![], 0, 7u32);
        for (n, size) in blocks.iter().enumerate() {
            places.push(out.len() as u64);
            out.extend(header(variable, if variable { first } else { n as u64 }, *size));
            for k in 0..1500 + n % 37 {
                dice = dice.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                out.push(if k % 5 == 0 { 0xff } else if k % 5 == 1 { 0xf8 | (dice >> 31) as u8 } else { (dice >> 24) as u8 });
            }
            first += size;
        }
        (out, places)
    }

    fn asked(name: &str, data: &[u8], times: &[i64]) -> Option<Vec<String>> {
        let path = std::env::temp_dir().join(format!("nu-flac-{}-{name}", std::process::id()));
        std::fs::write(&path, data).unwrap();
        let out = seeks(&path, times);
        std::fs::remove_file(path).unwrap();
        out
    }

    #[test]
    fn a_cue_is_named_like_rekordbox_does() {
        let mut blocks = vec![1152; 2600];
        blocks.push(700);
        let (data, at) = made(false, 4203 - 46, &blocks, 44_100);
        assert_eq!(at[0], 4203);
        let out = asked("plain", &data, &[24, 22_350, 44_675, 0, -5, 67_919, 900_000]).unwrap();
        assert_eq!(out[0], "0,18446744073709547413,1152");
        assert_eq!(out[1], format!("984960,{},1152", at[855] - 4203));
        assert_eq!(out[2], format!("1969920,{},1152", at[1710] - 4203));
        assert!(out[3] == out[0] && out[4] == out[0]);
        assert_eq!(out[5], format!("2995200,{},1152", at[2600] - 4203));
        assert_eq!(out[6], out[5]);
    }

    #[test]
    fn frames_of_any_length() {
        let blocks: Vec<u64> = (0..900).map(|n| 1000 + n * 13 % 4000).collect();
        let (data, at) = made(true, 100, &blocks, 48_000);
        let first = |n: usize| blocks[..n].iter().sum::<u64>();
        for n in [1, 5, 450, 899] {
            let ms = (first(n) * 1000).div_ceil(48_000) as i64;
            assert_eq!(asked("mixed", &data, &[ms]).unwrap(), [format!("{},{},{}", first(n), at[n] - at[0], blocks[n])]);
        }
    }

    #[test]
    fn a_damaged_file_gives_nothing() {
        let (data, at) = made(false, 10, &[4096; 40], 44_100);
        assert!(asked("cut", &data[..at[20] as usize], &[1000]).is_some());
        assert!(asked("cut", &data[..at[20] as usize], &[3000]).is_none());
        assert!(asked("other", &[b"ID3".to_vec(), data].concat(), &[0]).is_none());
        assert!(asked("empty", b"", &[0]).is_none() && asked("short", b"fLaC", &[0]).is_none());
        assert!(seeks(Path::new("/nothing.flac"), &[0]).is_none());
    }
}
