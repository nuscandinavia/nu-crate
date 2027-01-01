use super::{start::{self, Trim}, Kind};
use crate::model::{Fault, Result};
use std::{fs::File, io, path::Path};
use symphonia::core::{
    audio::{AudioBufferRef, Signal},
    codecs::{self, Decoder, DecoderOptions},
    conv::FromSample,
    errors::Error,
    formats::{FormatOptions, FormatReader},
    io::MediaSourceStream,
    meta::MetadataOptions,
    probe::Hint,
    sample::Sample,
};

pub struct Coded {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    extra: File,
    track: u32,
    held: Vec<Vec<f32>>,
    ready: usize,
    pub kind: Kind,
    pub rate: u32,
    pub bits: Option<u32>,
    pub depth: u32,
    pub frames: Option<u64>,
    pub exact: Option<u64>,
    pub approximate: Option<u64>,
    pub channels: usize,
    pub damaged: u64,
}

fn copy<S: Sample>(from: &symphonia::core::audio::AudioBuffer<S>, sides: &mut [Vec<f32>]) -> usize
where
    f32: FromSample<S>,
{
    let have = from.spec().channels.count();
    for (n, side) in sides.iter_mut().enumerate() {
        side.extend(from.chan(n.min(have - 1)).iter().map(|&value| f32::from_sample(value)));
    }
    from.frames()
}

fn take(from: &AudioBufferRef<'_>, sides: &mut [Vec<f32>]) -> usize {
    match from {
        AudioBufferRef::U8(b) => copy(b, sides),
        AudioBufferRef::U16(b) => copy(b, sides),
        AudioBufferRef::U24(b) => copy(b, sides),
        AudioBufferRef::U32(b) => copy(b, sides),
        AudioBufferRef::S8(b) => copy(b, sides),
        AudioBufferRef::S16(b) => copy(b, sides),
        AudioBufferRef::S24(b) => copy(b, sides),
        AudioBufferRef::S32(b) => copy(b, sides),
        AudioBufferRef::F32(b) => copy(b, sides),
        AudioBufferRef::F64(b) => copy(b, sides),
    }
}

fn bad(text: impl Into<String>) -> Fault {
    Fault::Sound(text.into())
}

fn why(error: Error) -> Fault {
    match error {
        Error::IoError(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => bad("The sound file ends too early"),
        Error::IoError(error) => bad(format!("The sound file cannot be read. {error}")),
        Error::Unsupported(_) => bad("This kind of file cannot be read as sound"),
        _ => bad("The sound file is damaged"),
    }
}

impl Coded {
    pub fn open(file: File, path: &Path, whole: bool) -> Result<Self> {
        let extra = file.try_clone().map_err(|error| Fault::Source(path.into(), error))?;
        let source = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(end) = path.extension().and_then(|end| end.to_str()) {
            hint.with_extension(end);
        }
        let options = FormatOptions { enable_gapless: !whole, ..Default::default() };
        let found = symphonia::default::get_probe().format(&hint, source, &options, &MetadataOptions::default()).map_err(why)?;
        let reader = found.format;
        let track = reader.tracks().iter().find(|track| track.codec_params.codec != codecs::CODEC_TYPE_NULL)
            .ok_or_else(|| bad("The file holds no sound that can be read"))?;
        let about = track.codec_params.clone();
        let id = track.id;
        let kind = match about.codec {
            codecs::CODEC_TYPE_MP3 => Kind::Mp3,
            codecs::CODEC_TYPE_AAC => Kind::Aac,
            codecs::CODEC_TYPE_ALAC => Kind::Alac,
            codecs::CODEC_TYPE_FLAC => Kind::Flac,
            _ => Kind::Other,
        };
        let decoder = symphonia::default::get_codecs().make(&about, &DecoderOptions::default()).map_err(why)?;
        let mut out = Self {
            reader,
            decoder,
            extra,
            track: id,
            held: Vec::new(),
            ready: 0,
            kind,
            rate: about.sample_rate.filter(|rate| *rate > 0).unwrap_or(44_100),
            bits: about.bits_per_sample,
            depth: about.bits_per_sample.unwrap_or(16),
            frames: about.n_frames,
            exact: None,
            approximate: None,
            channels: about.channels.map_or(0, |channels| channels.count()),
            damaged: 0,
        };
        match kind {
            Kind::Aac => out.approximate = about.n_frames.filter(|_| about.time_base.is_some_and(|base| base.denom == out.rate)),
            Kind::Alac => {
                out.exact = about.n_frames.filter(|_| about.time_base.is_some_and(|base| base.denom == out.rate));
                out.depth = start::mp4(&out.extra, out.rate).map_err(|error| Fault::Source(path.into(), error))?.depth.unwrap_or(16);
            }
            Kind::Flac => out.exact = about.n_frames.filter(|frames| *frames > 0),
            _ => {}
        }
        Ok(out)
    }

    pub fn begin(&mut self) -> Result<Trim> {
        let mut first = vec![Vec::new(); self.channels.max(2)];
        let mut form = None;
        self.ready = self.pull(&mut first, &mut form)?;
        if let Some((rate, channels)) = form {
            (self.rate, self.channels) = (rate, channels);
            first.resize(channels, Vec::new());
        }
        self.held = first;
        let trim = match self.kind {
            Kind::Mp3 => start::mp3(&self.extra).map(|shift| Trim { lead: shift.max(0) as u64, skip: shift.min(0).unsigned_abs(), length: None }),
            Kind::Aac => start::mp4(&self.extra, self.rate).map(|found| found.trim),
            _ => Ok(Trim::default()),
        };
        Ok(trim.unwrap_or_default())
    }

    fn pull(&mut self, sides: &mut [Vec<f32>], form: &mut Option<(u32, usize)>) -> Result<usize> {
        loop {
            let packet = match self.reader.next_packet() {
                Ok(packet) if packet.track_id() == self.track => packet,
                Ok(_) => continue,
                Err(Error::ResetRequired) => return Err(bad("The sound changes its form in the middle of the file")),
                Err(Error::IoError(stop)) if stop.kind() == io::ErrorKind::UnexpectedEof => return Ok(0),
                Err(_) => {
                    self.damaged += 1;
                    return Ok(0);
                }
            };
            let length = packet.dur();
            match self.decoder.decode(&packet) {
                Ok(sound) => {
                    let now = (sound.spec().rate, sound.spec().channels.count());
                    if *form.get_or_insert(now) != now {
                        return Err(bad("The sound changes its form in the middle of the file"));
                    }
                    if sound.frames() > 0 {
                        return Ok(take(&sound, sides));
                    }
                }
                Err(Error::DecodeError(_) | Error::IoError(_)) => {
                    self.damaged += 1;
                    if length > 0 && length < 1 << 20 {
                        for side in sides.iter_mut() {
                            side.resize(side.len() + length as usize, 0.0);
                        }
                        return Ok(length as usize);
                    }
                }
                Err(_) => {
                    self.damaged += 1;
                    return Ok(0);
                }
            }
        }
    }

    pub fn next(&mut self, sides: &mut [Vec<f32>]) -> Result<usize> {
        if self.ready > 0 {
            for (side, held) in sides.iter_mut().zip(&mut self.held) {
                side.append(held);
            }
            return Ok(std::mem::take(&mut self.ready));
        }
        let mut form = Some((self.rate, self.channels));
        self.pull(sides, &mut form)
    }
}
