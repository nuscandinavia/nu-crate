use super::*;
use crate::{files::Unwatched, waves::Waver};
use std::{fs, path::PathBuf};

fn wav(code: u16, bits: u16, channels: u16, rate: u32, body: &[u8], after: &[u8]) -> Vec<u8> {
    let block = channels * bits / 8;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + body.len() as u32 + after.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0");
    out.extend(code.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(block)).to_le_bytes());
    out.extend(block.to_le_bytes());
    out.extend(bits.to_le_bytes());
    out.extend(b"data");
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out.extend(after);
    out
}

fn rate(hertz: u32) -> [u8; 10] {
    let power = 31 - hertz.leading_zeros();
    let mut out = [0; 10];
    out[..2].copy_from_slice(&(16_383 + power as u16).to_be_bytes());
    out[2..6].copy_from_slice(&(hertz << (31 - power)).to_be_bytes());
    out
}

fn aiff(name: Option<&[u8; 4]>, bits: u16, channels: u16, hertz: u32, body: &[u8], after: &[u8]) -> Vec<u8> {
    let frames = (body.len() / usize::from(channels * bits / 8)) as u32;
    let mut common = channels.to_be_bytes().to_vec();
    common.extend(frames.to_be_bytes());
    common.extend(bits.to_be_bytes());
    common.extend(rate(hertz));
    if let Some(name) = name {
        common.extend(name);
        common.extend([0, 0]);
    }
    let mut out = if name.is_some() { b"AIFCCOMM".to_vec() } else { b"AIFFCOMM".to_vec() };
    out.extend((common.len() as u32).to_be_bytes());
    out.extend(common);
    out.extend(b"SSND");
    out.extend((body.len() as u32 + 8).to_be_bytes());
    out.extend([0; 8]);
    out.extend(body);
    out.extend(after);
    let mut whole = b"FORM".to_vec();
    whole.extend((out.len() as u32).to_be_bytes());
    whole.extend(out);
    whole
}

struct Room(tempfile::TempDir);

impl Room {
    fn new() -> Self {
        Self(tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap())
    }

    fn put(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

fn wave(count: usize) -> Vec<i16> {
    (0..count).map(|n| ((n as f64 * 0.07).sin() * 20_000.0) as i16 ^ (n as i16 & 3)).collect()
}

fn heard(path: &Path) -> Vec<[i16; 2]> {
    let mut stream = Stream::open(path).unwrap();
    let (mut block, mut pairs, mut out) = (Block::default(), vec![], vec![]);
    while stream.next(&mut block).unwrap() {
        block.pairs(&mut pairs);
        out.extend_from_slice(&pairs);
    }
    out
}

fn big(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|v| v.to_be_bytes()).collect()
}

fn little(samples: &[i16]) -> Vec<u8> {
    samples.iter().flat_map(|v| v.to_le_bytes()).collect()
}

const TAIL: &[u8] = b"ID3 \0\0\0\x0a\x7f\x7f\x7f\x7f\x7f\x7f\x7f\x7f\x7f\x7f";

#[test]
fn a_4_what_every_player_plays() {
    let room = Room::new();
    let two = little(&wave(2000));
    let plays = |name: &str, bytes: &[u8]| look(&room.put(name, bytes)).unwrap().plays;
    assert!(plays("a.wav", &wav(1, 16, 2, 96_000, &two, &[])));
    assert!(plays("a.WaV", &wav(1, 24, 2, 44_100, &[0; 600], &[])));
    assert!(!plays("a.WAVE", &wav(1, 16, 2, 44_100, &two, &[])));
    assert!(!plays("a.aiff", &wav(1, 16, 2, 44_100, &two, &[])));
    assert!(!plays("b.wav", &wav(3, 32, 2, 44_100, &two, &[])));
    assert!(plays("c.aif", &aiff(None, 16, 1, 48_000, &two, &[])));
    assert!(plays("d.aiff", &aiff(Some(b"NONE"), 24, 2, 44_100, &[0; 600], &[])));
    assert!(!plays("e.aiff", &aiff(None, 16, 2, 96_000, &two, &[])));
    assert!(!plays("f.aiff", &aiff(Some(b"sowt"), 16, 2, 44_100, &two, &[])));
    assert!(!plays("g.aiff", &aiff(Some(b"in24"), 24, 2, 44_100, &[0; 600], &[])));
    assert!(!plays("h.wav", &wav(1, 16, 4, 44_100, &two, &[])));
}

#[test]
fn a_6_other_names_need_their_width() {
    let room = Room::new();
    let one = |name, bits, bytes: &[u8]| look(&room.put("a.aiff", &aiff(Some(name), bits, 1, 44_100, bytes, &[])));
    assert_eq!(one(b"FL32", 32, &[0; 400]).unwrap().bits, Some(32));
    assert!(one(b"FL32", 24, &[0; 300]).is_err());
    assert!(one(b"in24", 16, &[0; 300]).is_err());
}

#[test]
fn a_8_the_sound_ends_at_the_frame_count() {
    let room = Room::new();
    let samples = wave(30_000);
    let wanted: Vec<[i16; 2]> = samples.chunks(2).map(|pair| [pair[0], pair[1]]).collect();
    for tail in [&[][..], TAIL] {
        assert_eq!(heard(&room.put("a.aiff", &aiff(None, 16, 2, 44_100, &big(&samples), tail))), wanted);
        assert_eq!(heard(&room.put("b.aiff", &aiff(Some(b"sowt"), 16, 2, 44_100, &little(&samples), tail))), wanted);
        assert_eq!(heard(&room.put("c.wav", &wav(1, 16, 2, 44_100, &little(&samples), tail))), wanted);
    }
}

#[test]
fn a_32_and_a_33_samples_are_cut_toward_zero() {
    let room = Room::new();
    let deep = [0x7f_ffff_i32, -0x80_0000, 511, -511, 256, -256, 255, -255];
    let body: Vec<u8> = deep.iter().flat_map(|v| v.to_le_bytes()[..3].to_vec()).collect();
    let found: Vec<i16> = heard(&room.put("a.wav", &wav(1, 24, 1, 44_100, &body, &[]))).into_iter().map(|pair| { assert_eq!(pair[0], pair[1]); pair[0] }).collect();
    assert_eq!(found, [32_767, -32_768, 1, -1, 1, -1, 0, 0]);
    let float: Vec<u8> = [2.0_f32, -2.0, 0.5, -0.99999].iter().flat_map(|v| v.to_le_bytes()).collect();
    let found: Vec<i16> = heard(&room.put("b.wav", &wav(3, 32, 1, 44_100, &float, &[]))).into_iter().map(|pair| pair[0]).collect();
    assert_eq!(found, [32_767, -32_768, 16_384, -32_767]);
}

#[test]
fn a_31_mono_is_the_mean_of_all_sides() {
    let room = Room::new();
    let mut stream = Stream::open(&room.put("a.wav", &wav(1, 16, 4, 44_100, &little(&[8192, -8192, 16_384, 0]), &[]))).unwrap();
    let (mut block, mut mono) = (Block::default(), vec![9.0; 5]);
    assert!(stream.next(&mut block).unwrap());
    block.mono(&mut mono);
    assert_eq!(mono, [0.125]);
    assert!(!stream.next(&mut block).unwrap());
}

#[test]
fn a_10_what_a_song_is_turned_into() {
    let facts = |rate, depth| Facts { kind: Kind::Flac, rate, channels: 2, bits: Some(depth), depth, frames: None, plays: false };
    let aim = |rate, depth| Aim::of(&facts(rate, depth)).text();
    assert_eq!(aim(44_100, 16), "pcm16be-44100-stereo-v1");
    assert_eq!(aim(96_000, 24), "pcm24be-48000-stereo-v1");
    assert_eq!(aim(88_200, 32), "pcm24be-48000-stereo-v1");
    assert_eq!(aim(22_050, 8), "pcm16be-44100-stereo-v1");
    assert_eq!(aim(47_999, 16), "pcm16be-44100-stereo-v1");
    assert_eq!(Aim::of(&facts(48_000, 24)).kilobits(), 2304);
}

#[test]
fn a_13_and_a_15_the_bytes_of_an_aiff() {
    let room = Room::new();
    let samples = wave(30_000);
    let from = room.put("a.aiff", &aiff(Some(b"sowt"), 16, 2, 44_100, &little(&samples), TAIL));
    let to = room.0.path().join("out.aiff");
    let mut last = 0;
    let size = turn(&from, &to, Aim::of(&look(&from).unwrap()), None, &Unwatched, &mut |done| last = done).unwrap();
    let made = fs::read(&to).unwrap();
    assert_eq!((size, last), (made.len() as u64, 340));
    assert_eq!(made, aiff(None, 16, 2, 44_100, &big(&samples), &[]));
    assert!(turn(&from, &to, Aim { rate: 44_100, bits: 16 }, None, &Unwatched, &mut |_| {}).is_err());
    assert_eq!(fs::read(&to).unwrap().len(), made.len());
}

#[test]
fn a_14_another_rate_keeps_length_place_and_height() {
    let room = Room::new();
    let tone = |rate: f64, count: usize| (0..count).map(|n| ((n as f64 / rate * 1000.0 * std::f64::consts::TAU).sin() * 16_000.0) as i16).collect::<Vec<_>>();
    let from = room.put("a.wav", &wav(1, 16, 1, 96_000, &little(&tone(96_000.0, 96_001)), &[]));
    let to = room.0.path().join("out.aiff");
    turn(&from, &to, Aim { rate: 48_000, bits: 16 }, None, &Unwatched, &mut |_| {}).unwrap();
    let (found, wanted) = (heard(&to), tone(48_000.0, 48_000));
    assert_eq!(found.len(), 48_000);
    let far = found[2000..46_000].iter().zip(&wanted[2000..46_000]).map(|(a, b)| (i32::from(a[0]) - i32::from(*b)).abs()).max().unwrap();
    assert!(far <= 3, "{far}");
}

#[test]
fn a_17_and_a_18_nothing_stays_after_an_error() {
    let room = Room::new();
    let to = room.0.path().join("out.aiff");
    let aim = Aim { rate: 44_100, bits: 16 };
    let long = room.put("a.wav", &wav(1, 16, 2, 44_100, &little(&wave(100_000)), &[]));
    assert!(turn(&long, &to, aim, Some(100_000), &Unwatched, &mut |_| {}).is_err());
    assert!(!to.exists());
    let mut cut = wav(1, 16, 2, 44_100, &little(&wave(100_000)), &[]);
    cut.truncate(90_000);
    let _ = turn(&room.put("b.wav", &cut), &to, aim, None, &Unwatched, &mut |_| {}).map(|_| fs::remove_file(&to));
    assert!(!to.exists());
    assert!(turn(&room.put("c.wav", &wav(1, 16, 4, 44_100, &[0; 800], &[])), &to, aim, None, &Unwatched, &mut |_| {}).is_err());
    assert!(turn(&room.put("d.wav", &wav(1, 16, 2, 44_100, &[], &[])), &to, aim, None, &Unwatched, &mut |_| {}).is_err());
    assert!(!to.exists());
}

#[test]
fn files_that_are_no_sound_are_refused() {
    let room = Room::new();
    for (name, bytes) in [("a.wav", &b"nothing"[..]), ("b.mp3", b""), ("c.aiff", b"FORM\0\0\0\x04AIFF"), ("d.flac", b"fLaC"), ("e.m4a", b"\0\0\0\x08ftyp")] {
        assert!(look(&room.put(name, bytes)).is_err(), "{name}");
        assert!(Stream::open(&room.put(name, bytes)).is_err(), "{name}");
    }
    assert!(matches!(look(&room.0.path().join("none.wav")), Err(Fault::Source(..))));
}

#[test]
fn w_105_a_column_of_the_smallest_wave() {
    let first = |frames: usize| {
        let mut waver = Waver::new(44_100);
        let pairs: Vec<[i16; 2]> = (0..frames).map(|n| if n < 176_400 { [0; 2] } else { [if n / 40 % 2 == 0 { 20_000 } else { -20_000 }; 2] }).collect();
        waver.push(&pairs);
        let small = waver.finish().pwv2;
        let quiet = small[0];
        small.iter().position(|value| *value != quiet).unwrap()
    };
    assert_eq!((first(352_799), first(352_800), first(352_801)), (60, 60, 50));
}

#[test]
fn w_1_blocks_of_any_size_give_the_same_waves() {
    let samples: Vec<[i16; 2]> = wave(120_000).chunks(2).map(|pair| [pair[0], pair[1]]).collect();
    let made = |size: usize| {
        let mut waver = Waver::new(44_100);
        samples.chunks(size).for_each(|part| waver.push(part));
        waver.finish()
    };
    let whole = made(samples.len());
    for size in [1, 7, 1152, 4096, 16_384] {
        assert!(made(size) == whole, "{size}");
    }
}
