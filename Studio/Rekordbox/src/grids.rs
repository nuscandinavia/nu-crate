use crate::anlz;
use crate::hash;
use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub type Beat = Option<(i64, i64, i64, bool)>;

const HEAD: &[u8; 8] = b"NUGRID1\n";
const ROW: usize = 16 + 24 + 9;
const FRESH: i64 = 3_000_000_000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Seen {
    size: u64,
    times: [i64; 2],
    beat: Beat,
}

pub type Key = [u8; 16];

#[derive(Default)]
pub struct Known(HashMap<Key, Seen>);

fn key(path: &str) -> Key {
    hash::sha256(path.as_bytes())[..16].try_into().unwrap()
}

fn number(row: &[u8], at: usize) -> i64 {
    i64::from_le_bytes(row[at..at + 8].try_into().unwrap())
}

impl Known {
    pub fn read(path: &Path) -> Known {
        let own = fs::read(path).ok().and_then(|data| {
            let (body, sum) = data.split_at_checked(data.len().checked_sub(16)?)?;
            let rows = body.strip_prefix(HEAD)?;
            (hash::sha256(body)[..16] == *sum && rows.len() % ROW == 0).then(|| {
                rows.chunks_exact(ROW)
                    .map(|row| {
                        let part = |at: usize| i64::from(u16::from_le_bytes([row[at], row[at + 1]]));
                        let beat = (row[40] != 0).then(|| (part(41), part(43), i64::from(u32::from_le_bytes(row[45..49].try_into().unwrap())), row[40] == 2));
                        (row[..16].try_into().unwrap(), Seen { size: number(row, 16) as u64, times: [number(row, 24), number(row, 32)], beat })
                    })
                    .collect()
            })
        });
        Known(own.unwrap_or_default())
    }

    pub fn save(rows: &[(Key, Seen)], path: &Path) {
        let mut data = Vec::with_capacity(HEAD.len() + rows.len() * ROW + 16);
        data.extend_from_slice(HEAD);
        for (key, seen) in rows {
            data.extend_from_slice(key);
            data.extend_from_slice(&seen.size.to_le_bytes());
            seen.times.iter().for_each(|time| data.extend_from_slice(&time.to_le_bytes()));
            let (n, bpm, ms, varies) = seen.beat.unwrap_or_default();
            data.push(seen.beat.is_some() as u8 + varies as u8);
            data.extend_from_slice(&(n as u16).to_le_bytes());
            data.extend_from_slice(&(bpm as u16).to_le_bytes());
            data.extend_from_slice(&(ms as u32).to_le_bytes());
        }
        let sum = hash::sha256(&data);
        data.extend_from_slice(&sum[..16]);
        if fs::read(path).is_ok_and(|old| old == data) {
            return;
        }
        let draft = crate::area::beside(path, ".tmp");
        if fs::write(&draft, data).and_then(|()| fs::rename(&draft, path)).is_err() {
            let _ = fs::remove_file(draft);
        }
    }

    pub fn beat(&self, path: &str, now: i64) -> (Beat, Option<(Key, Seen)>, bool) {
        let time = |secs: i64, nanos: i64| secs.saturating_mul(1_000_000_000).saturating_add(nanos);
        let Ok(about) = fs::metadata(path) else { return (None, None, false) };
        let (key, times) = (key(path), [time(about.mtime(), about.mtime_nsec()), time(about.ctime(), about.ctime_nsec())]);
        if let Some(seen) = self.0.get(&key).filter(|seen| seen.size == about.size() && seen.times == times) {
            return (seen.beat, Some((key, *seen)), false);
        }
        let Ok(data) = fs::read(path) else { return (None, None, true) };
        let beat = anlz::first_beat(&data).filter(|beat| beat.1 != 0);
        let settled = about.is_file() && times.iter().all(|at| *at < now - FRESH);
        (beat, settled.then_some((key, Seen { size: about.size(), times, beat })), true)
    }
}
