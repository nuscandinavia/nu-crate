use super::{moment, Moment, Place, Seen, Who};
use std::io;

const MOST: u64 = 1 << 16;
const FINDER: std::ops::Range<usize> = 50..82;
const BLANK: usize = 286;
const SYSTEM: [&[u8]; 4] = [b"com.apple.provenance", b"com.apple.quarantine", b"com.apple.lastuseddate#PS", b"com.apple.macl"];

fn word(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn system(data: &[u8]) -> Option<bool> {
    if !data.starts_with(&[0, 5, 22, 7]) || data.get(FINDER)?.iter().any(|byte| *byte != 0) || data.get(84..88)? != b"ATTR" {
        return Some(false);
    }
    let count = u16::from_be_bytes(data.get(118..120)?.try_into().ok()?);
    let mut at = 120;
    for _ in 0..count {
        let size = usize::from(*data.get(at + 10)?);
        let name = data.get(at + 11..at + 11 + size)?.split(|byte| *byte == 0).next()?;
        if !SYSTEM.contains(&name) {
            return Some(false);
        }
        at = (at + 11 + size).next_multiple_of(4);
    }
    let (fork, long, start) = (word(data, 42)?, word(data, 46)?, word(data, 96)?);
    let mut rest = data.get(at..start)?.iter().chain(data.get(start + word(data, 100)?..fork)?);
    let blank = long == 0 || long == BLANK && data.get(fork + 15..)?.starts_with(b"\x1eThis resource fork intentionally left blank   \0");
    Some(count > 0 && fork + long == data.len() && blank && rest.all(|byte| *byte == 0))
}

pub fn common(seen: &mut Seen) -> io::Result<bool> {
    Ok(seen.text(MOST)?.is_some_and(|data| system(&data) == Some(true)))
}

pub fn clear(at: &Place) -> io::Result<()> {
    if !at.pairs {
        return Ok(());
    }
    let pair = at.pair()?;
    let Some(mut seen) = pair.open()? else { return Ok(()) };
    if common(&mut seen)? {
        moment(Who::Pair, Moment::Seen, &pair)?;
        if pair.look()?.is_some_and(|now| seen.look.still(&now)) {
            pair.unlink()?;
        }
    }
    Ok(())
}
