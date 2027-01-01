use crate::{audio::{author, grid}, ledger, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicUsize, Ordering}, mpsc::sync_channel, Mutex},
};
use stick::{
    hand::{self, Who},
    model::{Beat, Waves},
    sound::{Block, Stream},
    tempo::{Found, Tempo},
    waves::Waver,
};

#[allow(dead_code)]
#[path = "../../Kernel/src/span.rs"]
mod span;
use span::Span;

const MOST: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
pub struct Order {
    folder: PathBuf,
    songs: Vec<Song>,
    #[serde(default)]
    hands: usize,
}

#[derive(Deserialize)]
struct Song {
    id: String,
    uuid: String,
    path: PathBuf,
    #[serde(default)]
    bpm: f64,
    #[serde(default)]
    range: Option<Span>,
}

fn downbeat(beats: &[Beat]) -> Option<(f64, f64)> {
    let first = beats.first()?;
    let tempo = f64::from(first.tempo);
    let on = f64::from((5 - first.count) % 4);
    Some((tempo / 100.0, (f64::from(first.at) + on * 6e6 / tempo) / 1000.0))
}

fn listen(song: &Song) -> Result<(u32, Waves, Option<Found>)> {
    let mut stream = Stream::open(&song.path)?;
    let rate = stream.rate();
    let (more, heard) = sync_channel::<Vec<f32>>(16);
    let (back, empty) = sync_channel::<Vec<f32>>(16);
    std::thread::scope(|scope| {
        let ear = scope.spawn(move || {
            let mut tempo = Tempo::new(rate);
            while let Ok(samples) = heard.recv() {
                tempo.push(&samples);
                let _ = back.try_send(samples);
            }
            tempo.finish(song.bpm)
        });
        let (mut waver, mut block, mut pairs, mut count) = (Waver::new(rate), Block::default(), vec![], 0_u64);
        while stream.next(&mut block)? {
            count += block.len() as u64;
            let mut mono = empty.try_recv().unwrap_or_default();
            block.mono(&mut mono);
            let _ = more.send(mono);
            block.pairs(&mut pairs);
            waver.push(&pairs);
        }
        drop(more);
        let millis = u32::try_from(count * 1000 / u64::from(rate.max(1)))?;
        if millis < 1000 {
            return Err("Too short".into());
        }
        let waves = waver.finish();
        Ok((millis, waves, ear.join().map_err(|_| "Unreadable")?))
    })
}

fn counted(found: Found, span: Span, seconds: f64) -> Found {
    let turn = span.turn(found.bpm, &[]).unwrap_or(1.0);
    if turn == 1.0 {
        return found;
    }
    let (long, step) = (240.0 / found.bpm, (1.0 / turn).max(1.0));
    let middle = found.first + ((seconds / 2.0 - found.first) / long / step).round() * step * long;
    let bpm = (found.bpm * turn * 100.0).round() / 100.0;
    let bar = 240.0 / bpm;
    let first = middle.rem_euclid(bar);
    Found { bpm, first: if bar - first < 0.002 { 0.0 } else { first }, ..found }
}

fn scan(song: &Song, folder: &Path) -> Result<Value> {
    let (millis, waves, found) = listen(song)?;
    let found = found.map(|found| song.range.map_or(found, |span| counted(found, span, f64::from(millis) / 1000.0)));
    let known = (20.0..=400.0).contains(&song.bpm);
    let sure = found.is_some_and(|found| found.sure);
    let plan = match found {
        Some(found) => (found.bpm, found.first),
        None => (if known { song.bpm } else { 120.0 }, 0.0),
    };
    let beats = grid(plan.1, 1, (plan.0 * 100.0).round() as u16, millis)?;
    let files = author(&song.path, &beats, &waves)?;
    let room = ledger::direct(folder)?.join(&song.uuid);
    for (kind, bytes) in [("2EX", &files.two), ("EXT", &files.ext), ("DAT", &files.dat)] {
        let to = room.join(format!("ANLZ0000.{kind}"));
        hand::store(Who::Sheet, &to, bytes, false, &mut |seen, _| -> Result<bool> { Ok(seen.text(MOST)?.is_some_and(|data| data.starts_with(b"PMAI"))) })?;
    }
    let (bpm, first) = downbeat(&beats).ok_or("No beats in this track")?;
    let mut out = json!({"id": song.id, "anlz": folder.join(&song.uuid).join("ANLZ0000.DAT"), "seconds": f64::from(millis) / 1000.0, "sure": sure});
    if found.is_some() || song.bpm > 0.0 {
        (out["bpm"], out["first"]) = (json!(bpm), json!(first));
    }
    Ok(out)
}

pub fn run(order: &Order) -> Result<Value> {
    if !order.folder.is_absolute() {
        return Err("Expected an absolute folder".into());
    }
    let next = AtomicUsize::new(0);
    let out = Mutex::new(std::io::stdout());
    let hands = order.hands.clamp(1, 8).min(order.songs.len().max(1));
    std::thread::scope(|all| {
        for _ in 0..hands {
            all.spawn(|| {
                while let Some(song) = order.songs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let answer = std::panic::catch_unwind(|| scan(song, &order.folder).unwrap_or_else(|why| json!({"id": song.id, "failed": true, "why": why.to_string()})))
                        .unwrap_or_else(|_| json!({"id": song.id, "failed": true, "why": "Unreadable"}));
                    if let Ok(mut out) = out.lock() {
                        let _ = writeln!(out, "{answer}");
                        let _ = out.flush();
                    }
                }
            });
        }
    });
    Ok(json!({"end": order.songs.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use stick::anlz::File as Anlz;

    fn clicks(path: &Path, bpm: f64, lead: f64, seconds: u32) {
        let count = seconds * 44_100;
        let mut data = Vec::with_capacity(count as usize * 2);
        for n in 0..count {
            let at = f64::from(n) / 44_100.0 - lead;
            let beat = at * bpm / 60.0;
            let since = beat.rem_euclid(1.0) * 60.0 / bpm;
            let loud = if beat.rem_euclid(4.0) < 1.0 { 0.9 } else { 0.6 };
            let value = if at < 0.0 { 0.0 } else { (since * 55.0 * std::f64::consts::TAU).sin() * (-since * 18.0).exp() * loud };
            data.extend(((value * 32_000.0) as i16).to_le_bytes());
        }
        let mut out = b"RIFF".to_vec();
        out.extend((36 + data.len() as u32).to_le_bytes());
        out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        out.extend(44_100u32.to_le_bytes());
        out.extend(88_200u32.to_le_bytes());
        out.extend([2, 0, 16, 0]);
        out.extend(b"data");
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        fs::write(path, out).unwrap();
    }

    #[test]
    fn a_new_file_gets_its_tempo_grid_and_waveforms() {
        let room = tempfile::tempdir().unwrap();
        let path = room.path().join("Clicks é.wav");
        clicks(&path, 128.0, 0.3, 90);
        let song = Song { id: "1".into(), uuid: "u-1".into(), path: path.clone(), bpm: 0.0, range: None };
        let found = scan(&song, room.path()).unwrap();
        assert_eq!(found["bpm"], json!(128.0));
        let (first, beat) = (found["first"].as_f64().unwrap(), 60.0 / 128.0);
        let off = (first - 0.3).rem_euclid(beat);
        assert!(off.min(beat - off) < 0.02, "{first}");
        let read = |kind: &str| fs::read(room.path().join(format!("u-1/ANLZ0000.{kind}"))).unwrap();
        let (dat, ext, two) = (read("DAT"), read("EXT"), read("2EX"));
        let dat = Anlz::read(&dat).unwrap();
        let beats = dat.beats().unwrap();
        assert_eq!(downbeat(&beats).unwrap().1, first);
        assert!(dat.path().unwrap().ends_with("Clicks é.wav"));
        assert!(Anlz::read(&ext).unwrap().part(b"PWV5").is_some());
        assert!(Anlz::read(&two).unwrap().part(b"PWV7").is_some());
    }

    #[test]
    fn a_new_file_is_counted_in_the_range() {
        let room = tempfile::tempdir().unwrap();
        let path = room.path().join("a.wav");
        clicks(&path, 128.0, 0.3, 90);
        let ask = |bpm: f64, range: Option<Span>| {
            let song = Song { id: "1".into(), uuid: "u-1".into(), path: path.clone(), bpm, range };
            let found = scan(&song, room.path()).unwrap();
            (found["bpm"].as_f64().unwrap(), found["first"].as_f64().unwrap())
        };
        let free = ask(0.0, None);
        for (range, bpm) in [([98.0, 195.0], 128.0), ([48.0, 95.0], 64.0), ([200.0, 240.0], 128.0), ([130.0, 150.0], 128.0)] {
            let (found, first) = ask(0.0, Some(Span::from(range)));
            assert_eq!(found, bpm);
            let off = (first - free.1).rem_euclid(240.0 / free.0.max(found));
            assert!(off.min(240.0 / free.0.max(found) - off) < 0.002, "{first}");
        }
        assert_eq!(ask(64.0, Some(Span::from([98.0, 195.0]))).0, 128.0);
    }

    #[test]
    fn turning_the_count_keeps_the_places_of_the_beats() {
        let found = |bpm: f64, first: f64| Found { bpm, first, sure: true };
        for (bpm, range) in [(85.03, [98.0, 195.0]), (174.0, [70.0, 100.0]), (43.5, [128.0, 255.0]), (240.0, [48.0, 95.0])] {
            let old = found(bpm, 0.71);
            let new = counted(old, Span::from(range), 300.0);
            assert!(Span::from(range).holds(new.bpm) && (0.0..240.0 / new.bpm).contains(&new.first) && new.sure);
            let short = 240.0 / bpm.max(new.bpm);
            for bar in 0..60 {
                let at = if new.bpm > bpm { old.first + 240.0 / bpm * f64::from(bar) - new.first } else { new.first + 240.0 / new.bpm * f64::from(bar) - old.first };
                let off = at.rem_euclid(short);
                assert!(off.min(short - off) < 0.002, "{bpm} {bar} {off}");
            }
        }
        assert_eq!(counted(found(140.0, 0.2), Span::from([120.0, 130.0]), 300.0), found(140.0, 0.2));
    }

    #[test]
    fn silence_and_broken_files_do_not_stop_the_rest() {
        let room = tempfile::tempdir().unwrap();
        clicks(&room.path().join("a.wav"), 1.0, 60.0, 8);
        fs::write(room.path().join("b.wav"), b"nothing").unwrap();
        let song = |name: &str, bpm: f64| Song { id: name.into(), uuid: format!("u-{name}"), path: room.path().join(name), bpm, range: None };
        let quiet = scan(&song("a.wav", 0.0), room.path()).unwrap();
        assert!(quiet["bpm"].is_null() || quiet["sure"] == true);
        assert!(scan(&song("b.wav", 0.0), room.path()).is_err());
        let order = Order { folder: room.path().into(), songs: vec![song("b.wav", 0.0), song("a.wav", 140.0)], hands: 2 };
        assert_eq!(run(&order).unwrap()["end"], 2);
    }

    #[test]
    fn a_folder_behind_a_link_takes_the_files() {
        let room = tempfile::tempdir().unwrap();
        clicks(&room.path().join("a.wav"), 128.0, 0.0, 20);
        fs::create_dir(room.path().join("there")).unwrap();
        std::os::unix::fs::symlink(room.path().join("there"), room.path().join("link")).unwrap();
        let folder = room.path().join("link/new");
        let song = Song { id: "1".into(), uuid: "u-1".into(), path: room.path().join("a.wav"), bpm: 0.0, range: None };
        let found = scan(&song, &folder).unwrap();
        assert_eq!(found["anlz"], json!(folder.join("u-1/ANLZ0000.DAT")));
        assert_eq!(run(&Order { folder: folder.clone(), songs: vec![song], hands: 1 }).unwrap()["end"], 1);
        assert!(room.path().join("there/new/u-1/ANLZ0000.2EX").is_file() && folder.join("u-1/ANLZ0000.DAT").is_file());
    }
}
