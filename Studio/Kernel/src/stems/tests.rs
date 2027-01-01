use super::codec::{decode, encode};
use super::lay::{Lay, SEGMENT, STRIDE};
use super::shape::{shares, Shade, CELL, HOP};
use super::song::{Sinc, Song};
use super::*;
use book::{Head, CHUNK};
use std::f64::consts::TAU;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nu-stems-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn a_two_hour_song_is_refused_before_decoding() {
    let dir = folder("long");
    let path = dir.join("long.wav");
    crate::arrive::tests::wav(&path, &[]);
    let mut head = std::fs::read(&path).unwrap();
    let size = 4 * 44_100 * song::LONGEST as u32;
    head[4..8].copy_from_slice(&(size + 36).to_le_bytes());
    head[40..44].copy_from_slice(&size.to_le_bytes());
    std::fs::write(&path, head).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_len(size as u64 + 44).unwrap();
    assert_eq!(song::seconds(&path), Some(song::LONGEST as f64));
    assert_eq!(Song::read(&path).err(), Some("long"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn decoded_blocks_cannot_grow_past_the_stereo_byte_limit() {
    let dir = folder("budget");
    let path = dir.join("short.wav");
    let frames = 32769;
    crate::arrive::tests::wav(&path, &vec![[0.25, -0.25]; frames]);
    assert_eq!(Song::decoded(&path, None, frames * 8).unwrap().frames(), frames);
    assert_eq!(Song::decoded(&path, None, frames * 8 - 1).err(), Some("large"));
    assert_eq!(Song::decoded(&path, Some(0.01), frames * 8 - 1).err(), Some("large"));
    std::fs::remove_dir_all(dir).unwrap();
}

fn noise(seed: &mut u64) -> f32 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    (*seed >> 40) as f32 / (1 << 23) as f32 - 1.
}

fn sines(frames: usize, rate: f64, hertz: &[f64]) -> Vec<f32> {
    (0..frames).map(|i| hertz.iter().map(|hz| (TAU * hz * i as f64 / rate).sin()).sum::<f64>() as f32 * 0.2).collect()
}

fn loss(a: &[f32], b: &[f32]) -> f64 {
    let sum = |x: f64, y: f64| x + y * y;
    let signal = a.iter().map(|x| *x as f64).fold(0., sum);
    let rest = a.iter().zip(b).map(|(a, b)| (*a - *b) as f64).fold(0., sum);
    10. * (rest / signal).log10()
}

#[test]
fn a_chunk_comes_back_as_it_was() {
    let mut seed = 5;
    for rate in [22050, 44100, 48000] {
        for frames in [CHUNK, CHUNK / 2 + 128] {
            let sound: Vec<i16> = (0..frames * 2)
                .map(|i| (((i / 2) as f64 * 0.05).sin() * 9000.) as i16 + (noise(&mut seed) * 300.) as i16)
                .collect();
            let bytes = encode(&sound, rate).unwrap();
            assert!(bytes.len() < sound.len() * 2);
            assert!(decode(&bytes, frames, rate).unwrap() == sound);
            assert!(decode(&bytes[..bytes.len() - 9], frames, rate).is_none());
        }
    }
}

#[test]
fn rates_change_without_moving_the_sound() {
    for (from, to) in [(48000, 44100), (44100, 48000), (96000, 44100), (44100, 96000), (22050, 44100), (88200, 44100), (32000, 44100)] {
        let tones = [60., 997., 7000.];
        let input = sines(from as usize, from as f64, &tones);
        let sinc = Sinc::new(from, to);
        let out = sinc.all(&input);
        let want = sines(to as usize, to as f64, &tones);
        assert_eq!(out.len(), want.len());
        let edge = 2000;
        let far = loss(&want[edge..to as usize - edge], &out[edge..to as usize - edge]);
        assert!(far < -90., "{from} {to} {far}");
        let (low, high) = sinc.reach(5000, 6000);
        let mut part = vec![0.; 1000];
        let mut only = vec![0.; input.len()];
        only[low..high].copy_from_slice(&input[low..high]);
        sinc.run(&only, 5000, &mut part);
        assert_eq!(part, out[5000..6000]);
    }
}

#[test]
fn pieces_join_without_a_seam_in_any_order() {
    let mut seed = 11;
    for frames in [2000, SEGMENT - 5, SEGMENT + 9, STRIDE * 3 + 17, STRIDE * 4 + 40_000] {
        let mix = [(); 2].map(|_| (0..frames).map(|_| noise(&mut seed) * 0.4 + 0.01).collect::<Vec<f32>>());
        let mut lay = Lay::new(&mix);
        let steps = lay.done.len();
        let mut order: Vec<usize> = (0..steps).collect();
        order.sort_by_key(|step| (*step * 7 + 3) % 5);
        let mut input = vec![0.; 2 * SEGMENT];
        for step in order {
            assert!(!lay.covers(step * STRIDE, step * STRIDE + 1));
            lay.input(step, &mix, &mut input);
            let parts: Vec<f32> = [1., 0.5, 0.25].iter().flat_map(|level| input.iter().map(move |x| x * level)).collect();
            lay.add(step, Some(&parts));
        }
        assert!(lay.covers(0, frames));
        let mean = mix[0].iter().chain(&mix[1]).map(|x| *x as f64).sum::<f64>() / (2 * frames) as f64;
        for (at, level) in [(0, 1.), (1, 1.), (2, 0.5), (5, 0.25)] {
            let far = lay.sums[at].iter().zip(&mix[at % 2]).map(|(a, b)| (a - (b - mean as f32) * level).abs()).fold(0., f32::max);
            assert!(far < 2e-5, "{frames} {at} {far}");
        }
        assert_eq!(lay.needed(0, frames), 0..=steps - 1);
    }
}

fn song(rate: u32, frames: usize) -> (Song, [Vec<f32>; 3]) {
    let mut seed = 3;
    let parts = [
        sines(frames, rate as f64, &[700., 1900.]),
        sines(frames, rate as f64, &[60.]),
        (0..frames).map(|i| if i / 4000 % 3 == 0 { noise(&mut seed) * 0.3 } else { 0. }).collect(),
    ];
    let rest = sines(frames, rate as f64, &[300., 5000.]);
    let whole: Vec<f32> = (0..frames).map(|i| parts[0][i] + parts[1][i] + parts[2][i] + rest[i]).collect();
    (Song { rate, sides: [whole.clone(), whole] }, parts)
}

fn write(book: &Book, song: &Song, parts: &[Vec<f32>; 3], chunk: usize) {
    let head = book.head;
    let (start, count) = head.stored(chunk);
    let sinc = Sinc::new(head.rate, head.kept());
    let kept = parts.each_ref().map(|part| {
        let whole = sinc.all(part);
        (0..count as isize)
            .flat_map(|i| {
                let x = usize::try_from(start + i).ok().and_then(|i| whole.get(i)).copied().unwrap_or(0.);
                [(x * 32768.).round() as i16; 2]
            })
            .collect()
    });
    let span = head.span(chunk);
    book.put(chunk, &kept, [&song.sides[0][span.clone()], &song.sides[1][span]]).unwrap();
}

#[test]
fn a_book_grows_and_mends_itself() {
    let place = folder("book");
    for rate in [44100, 48000, 96000] {
        let (song, parts) = song(rate, CHUNK * 3 + 777);
        let path = place.join(format!("{}.stems", song.key()));
        let head = Head { rate, frames: song.frames() as u64 };
        let book = Book::create(&path, head).unwrap();
        let reader = Book::open(&path, false).unwrap();
        assert_eq!((reader.count(), head.chunks()), (0, 4));
        for (n, chunk) in [2, 0, 3, 1].into_iter().enumerate() {
            write(&book, &song, &parts, chunk);
            assert!(!reader.has(chunk));
            assert_eq!(reader.refresh(), Some(n + 1));
            let back = reader.load(chunk).unwrap();
            let span = head.span(chunk);
            assert_eq!(back[0].len(), span.len() * 2);
            for (part, back) in parts.iter().zip(&back).take(2) {
                let want: Vec<f32> = part[span.clone()].to_vec();
                let have: Vec<f32> = back.iter().step_by(2).map(|x| *x as f32 / 32768.).collect();
                let skip = if chunk == 3 { 40 } else { 0 };
                let inner = skip.max(if chunk == 0 { 200 } else { 0 })..want.len() - if chunk == 3 { 200 } else { 0 };
                let far = loss(&want[inner.clone()], &have[inner]);
                assert!(far < -70., "{rate} {chunk} {far}");
            }
        }
        reader.shapes(|shapes| assert_eq!(shapes.len(), song.frames().div_ceil(HOP) * CELL));
        let size = std::fs::metadata(&path).unwrap().len();
        println!("{rate}: {} bytes a second", size * rate as u64 / song.frames() as u64);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[(size - 9000) as usize] ^= 4;
        std::fs::write(&path, &bytes).unwrap();
        let fresh = Book::open(&path, true).unwrap();
        assert_eq!(fresh.count(), 4);
        assert_eq!((0..4).filter(|chunk| fresh.load(*chunk).is_none()).count(), 1);
        assert_eq!(fresh.mend().unwrap(), 1);
        assert_eq!(fresh.count(), 3);
        assert_eq!(reader.refresh(), Some(3));
        write(&fresh, &song, &parts, 1);
        assert_eq!(reader.refresh(), Some(4));
        assert!(reader.load(1).is_some());
        std::fs::write(&path, &bytes[..size as usize / 2]).unwrap();
        assert!((1..4).contains(&Book::open(&path, true).unwrap().count()));
        std::fs::write(&path, &bytes[..30]).unwrap();
        assert!(Book::open(&path, true).is_none());
        bytes[17] ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        assert!(Book::open(&path, true).is_none());
    }
    std::fs::remove_dir_all(place).unwrap();
}

#[test]
fn a_key_follows_the_sound_only() {
    let (one, _) = song(44100, 70_001);
    let key = one.key();
    assert_eq!(key.len(), 32);
    for (side, at) in [(0, 0), (1, 70_000), (0, 35_111)] {
        let mut other = Song { rate: 44100, sides: one.sides.clone() };
        other.sides[side][at] += 1e-6;
        assert_ne!(other.key(), key);
    }
    assert_ne!(Song { rate: 48000, sides: one.sides.clone() }.key(), key);
    assert_eq!(song(44100, 70_001).0.key(), key);
}

#[test]
fn shapes_follow_the_parts() {
    let rate = 44100;
    let (song, parts) = song(rate, 44100);
    let short = parts.each_ref().map(|part| part.iter().flat_map(|x| [(x * 32768.) as i16; 2]).collect::<Vec<_>>());
    let shapes = shares(rate, [&song.sides[0], &song.sides[1]], [&short[0], &short[1], &short[2]]);
    let bins = [200u8, 100, 50].repeat(4410);
    let paint = |levels: [f32; 4], soft: bool| {
        let mut out = vec![0; bins.len()];
        Shade { shapes: &shapes, levels, soft }.paint(&bins, 10., 0, &mut out);
        out[3 * 2000..3 * 2001].to_vec()
    };
    assert_eq!(paint([1.; 4], false), [200, 100, 50]);
    assert_eq!(paint([1.; 4], true), [200, 100, 50]);
    assert_eq!(paint([0.; 4], false), [0; 3]);
    let bassless = paint([1., 1., 0., 1.], false);
    assert!(bassless[0] < 80 && bassless[1] > 90, "{bassless:?}");
    let bass = paint([0., 0., 1., 0.], false);
    assert!(bass[0] > 180 && bass[1] < 30 && bass[2] < 30, "{bass:?}");
    let half = paint([0.5; 4], false);
    assert!(half.iter().zip([115, 57, 29]).all(|(a, b)| a.abs_diff(b) < 3), "{half:?}");
    let mut out = vec![0; 9];
    Shade { shapes: &vec![0; CELL * 9], levels: [0.; 4], soft: false }.paint(&[9; 9], 10., 0, &mut out);
    assert_eq!(out, [9; 9]);
    let wide = {
        let mut out = vec![0; 30];
        Shade { shapes: &shapes, levels: [0., 0., 0., 1.], soft: false }.paint(&[80; 30], 4410., 0, &mut out);
        out
    };
    assert!(wide[..3].iter().any(|x| *x > 0));
}

#[test]
fn an_outline_shows_one_part_only() {
    let (hop, wide) = (shape::HOP as f64, 32.);
    let cells = 100;
    let mut shapes = vec![0; CELL * cells];
    for (n, cell) in shapes.chunks_exact_mut(CELL).enumerate() {
        cell[shape::PARTS * 2] = 255;
        cell[if n < 50 { 2 } else { 3 }] = 255;
    }
    let count = (cells as f64 * hop / wide) as usize;
    let bins = [255u8, 0, 51].repeat(count);
    let look = |part: usize, from: f64, step: f64| {
        let mut out = [9.; 5];
        shape::outline(&shapes, &bins, wide, part, from, step, &mut out);
        out
    };
    let near = |a: [f32; 5], b: [f32; 5]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001);
    let fifth = count as f64 / 5.;
    assert!(near(look(1, 0., fifth), [0.; 5]));
    assert!(near(look(0, 0., fifth), [0.2; 5]));
    let bass = look(2, 0., fifth);
    assert!(bass[0] == 1. && bass[1] == 1. && bass[2] > 0.7 && bass[2] < 0.8 && bass[3] == 0. && bass[4] == 0., "{bass:?}");
    assert!(near(look(2, -2., 1.), [0., 0., 1., 1., 1.]));
    assert!(near(look(3, count as f64 - 2., 1.), [1., 1., 0., 0., 0.]));
    assert!(near(look(2, 10.2, 0.1), [1.; 5]));
}
