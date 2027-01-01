use super::{Block, Facts, Stream};
use crate::{
    files::Watch,
    hand::{self, Who},
    model::{Fault, Result},
};
use rubato::{FftFixedIn, Resampler};
use std::{
    fs::File,
    io::{BufWriter, Seek, SeekFrom, Write},
    path::Path,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Aim {
    pub rate: u32,
    pub bits: u32,
}

impl Aim {
    pub fn of(facts: &Facts) -> Self {
        let rate = match facts.rate {
            44_100 => 44_100,
            48_000.. => 48_000,
            _ => 44_100,
        };
        Self { rate, bits: if facts.depth > 16 { 24 } else { 16 } }
    }

    pub fn text(self) -> String {
        format!("pcm{}be-{}-stereo-v1", self.bits, self.rate)
    }

    pub fn extension(self) -> &'static str {
        "aiff"
    }

    pub fn kilobits(self) -> u32 {
        self.bits * self.rate * 2 / 1000
    }

    fn head(self, frames: u32) -> Result<[u8; 54]> {
        let size = u64::from(frames) * u64::from(self.bits / 4);
        let size = u32::try_from(size).ok().filter(|size| *size <= u32::MAX - 46).ok_or_else(|| Fault::Sound("The converted song is too long for an AIFF file".into()))?;
        let power = 31 - self.rate.leading_zeros();
        let mut out = [0; 54];
        let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"FORM");
        put(4, &(size + 46).to_be_bytes());
        put(8, b"AIFFCOMM");
        put(16, &18u32.to_be_bytes());
        put(20, &2u16.to_be_bytes());
        put(22, &frames.to_be_bytes());
        put(26, &(self.bits as u16).to_be_bytes());
        put(28, &(16_383 + power as u16).to_be_bytes());
        put(30, &(self.rate << (31 - power)).to_be_bytes());
        put(38, b"SSND");
        put(42, &(size + 8).to_be_bytes());
        Ok(out)
    }
}

struct Sheet {
    file: BufWriter<File>,
    aim: Aim,
    frames: u64,
    bytes: Vec<u8>,
}

impl Sheet {
    fn put(&mut self, left: &[f32], right: &[f32]) -> Result<()> {
        let top = f64::from(1 << (self.aim.bits - 1));
        let round = |value: f32| (f64::from(value).clamp(-1.0, 1.0) * top).round().min(top - 1.0) as i32;
        self.bytes.clear();
        for (&l, &r) in left.iter().zip(right) {
            for value in [round(l), round(r)] {
                let four = value.to_be_bytes();
                self.bytes.extend_from_slice(if self.aim.bits == 24 { &four[1..] } else { &four[2..] });
            }
        }
        self.frames += left.len().min(right.len()) as u64;
        self.aim.head(u32::try_from(self.frames).unwrap_or(u32::MAX))?;
        Ok(self.file.write_all(&self.bytes)?)
    }
}

const INPUT: usize = 1024;

struct Bridge {
    engine: FftFixedIn<f32>,
    input: [Vec<f32>; 2],
    output: Vec<Vec<f32>>,
    drop: usize,
    taken: u64,
    from: u32,
}

impl Bridge {
    fn new(from: u32, to: u32) -> Result<Self> {
        let engine = FftFixedIn::new(from as usize, to as usize, INPUT, 2, 2).map_err(|error| Fault::Sound(format!("The sampling rate cannot be changed: {error}")))?;
        let output = engine.output_buffer_allocate(true);
        Ok(Self { drop: engine.output_delay(), engine, input: Default::default(), output, taken: 0, from })
    }

    fn round(&mut self, sheet: &mut Sheet, most: u64) -> Result<()> {
        let (_, made) = self.engine.process_into_buffer(&self.input, &mut self.output, None)
            .map_err(|error| Fault::Sound(format!("The sampling rate cannot be changed: {error}")))?;
        self.input.iter_mut().for_each(Vec::clear);
        let from = self.drop.min(made);
        self.drop -= from;
        let to = made.min(from.saturating_add(usize::try_from(most.saturating_sub(sheet.frames)).unwrap_or(usize::MAX)));
        sheet.put(&self.output[0][from..to], &self.output[1][from..to])
    }

    fn put(&mut self, sheet: &mut Sheet, left: &[f32], right: &[f32]) -> Result<()> {
        self.taken += left.len() as u64;
        let mut at = 0;
        while at < left.len() {
            let some = (INPUT - self.input[0].len()).min(left.len() - at);
            self.input[0].extend_from_slice(&left[at..at + some]);
            self.input[1].extend_from_slice(&right[at..at + some]);
            at += some;
            if self.input[0].len() == INPUT {
                self.round(sheet, u64::MAX)?;
            }
        }
        Ok(())
    }

    fn end(&mut self, sheet: &mut Sheet) -> Result<()> {
        let want = self.taken * u64::from(sheet.aim.rate) / u64::from(self.from);
        while sheet.frames < want {
            self.input.iter_mut().for_each(|side| side.resize(INPUT, 0.0));
            self.round(sheet, want)?;
        }
        Ok(())
    }
}

pub fn turn(from: &Path, to: &Path, aim: Aim, most: Option<u64>, watch: &dyn Watch, told: &mut dyn FnMut(u64)) -> Result<u64> {
    let file = hand::create(to)?;
    let made = write(from, file.try_clone()?, aim, most, watch, told);
    if made.is_err() {
        let _ = hand::undo(Who::Sheet, to, &file);
    }
    made
}

fn write(from: &Path, file: File, aim: Aim, most: Option<u64>, watch: &dyn Watch, told: &mut dyn FnMut(u64)) -> Result<u64> {
    let mut stream = Stream::open(from)?;
    let rate = stream.rate();
    if !(1..=2).contains(&stream.channels()) {
        return Err(Fault::Sound("Only songs with one or two channels can be converted".into()));
    }
    let mut sheet = Sheet { file: BufWriter::with_capacity(1 << 20, file), aim, frames: 0, bytes: Vec::new() };
    sheet.file.write_all(&[0; 54])?;
    let mut bridge = (rate != aim.rate).then(|| Bridge::new(rate, aim.rate)).transpose()?;
    let (mut block, mut taken) = (Block::default(), 0);
    while stream.next(&mut block)? {
        watch.check()?;
        let (left, right) = block.sides();
        match &mut bridge {
            Some(bridge) => bridge.put(&mut sheet, left, right)?,
            None => sheet.put(left, right)?,
        }
        if most.is_some_and(|most| 54 + sheet.frames * u64::from(aim.bits / 4) > most) {
            return Err(Fault::Sound("The converted song is too large for this USB".into()));
        }
        taken += block.len() as u64;
        told(taken * 1000 / u64::from(rate));
    }
    if stream.damaged() || taken == 0 {
        return Err(Fault::Sound("The sound file is damaged, so it cannot be converted".into()));
    }
    if let Some(bridge) = &mut bridge {
        bridge.end(&mut sheet)?;
    }
    let head = aim.head(u32::try_from(sheet.frames).unwrap_or(u32::MAX))?;
    let mut file = sheet.file.into_inner().map_err(|error| error.into_error())?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&head)?;
    Ok(54 + sheet.frames * u64::from(aim.bits / 4))
}
