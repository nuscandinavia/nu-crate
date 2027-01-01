use cue_kernel::stems::{
    book::Book,
    lay::{Lay, RATE, SEGMENT, STRIDE},
    song::{Sinc, Song},
};
use serde::Deserialize;
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

const BACK: f64 = 3.;
const LANES: usize = 3;
const MARGIN: usize = 256;
const SOON: f64 = 12.;
const CUED: f64 = 2.;

pub struct Open {
    song: Song,
    mix: Option<[Vec<f32>; 2]>,
    lay: Lay,
    pub book: Book,
    out: Sinc,
    given: HashSet<usize>,
    saved: usize,
}

pub struct Job {
    pub path: PathBuf,
    pub rank: u8,
    pub at: Option<f64>,
    pub cues: Vec<f64>,
    pub serial: u64,
    pub kept: Option<PathBuf>,
    pub open: Option<Open>,
}

#[derive(Deserialize)]
struct Kept {
    path: PathBuf,
    frames: usize,
    steps: usize,
    middle: Vec<[f32; 2]>,
}

fn wide(x: u16) -> f32 {
    let sign = ((x & 0x8000) as u32) << 16;
    let (power, rest) = ((x >> 10 & 31) as u32, (x & 1023) as u32);
    if power == 0 {
        return f32::from_bits(sign | (rest as f32 / (1 << 24) as f32).to_bits());
    }
    f32::from_bits(sign | if power == 31 { 0 } else { (power + 112) << 23 | rest << 13 })
}

pub fn kept(folder: &Path) -> Vec<(PathBuf, PathBuf)> {
    let folders = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    folders
        .filter_map(|folder| {
            let kept = serde_json::from_slice::<Kept>(&fs::read(folder.join("song.json")).ok()?).ok()?;
            Some((kept.path, folder))
        })
        .collect()
}

impl Open {
    fn new(song: Song, book: Book) -> Self {
        let into = Sinc::new(song.rate, RATE);
        let mix = (!into.same()).then(|| [into.all(&song.sides[0]), into.all(&song.sides[1])]);
        let lay = Lay::new(mix.as_ref().unwrap_or(&song.sides));
        let out = Sinc::new(RATE, book.head.kept());
        let mut open = Open { song, mix, lay, book, out, given: HashSet::new(), saved: 0 };
        let mut steps = vec![false; open.lay.done.len()];
        for chunk in 0..open.book.head.chunks() {
            if !open.book.has(chunk) {
                let (from, to) = open.range(chunk);
                open.lay.needed(from, to).for_each(|step| steps[step] = true);
            }
        }
        open.lay.done.iter_mut().zip(steps).for_each(|(done, needed)| *done = !needed);
        open
    }

    fn mix(&self) -> &[Vec<f32>; 2] {
        self.mix.as_ref().unwrap_or(&self.song.sides)
    }

    fn range(&self, chunk: usize) -> (usize, usize) {
        let (start, count) = self.book.head.stored(chunk);
        self.out.reach(start.max(0) as usize, (start + count as isize) as usize)
    }

    fn part(&self, chunk: usize, part: usize) -> Vec<i16> {
        let (start, count) = self.book.head.stored(chunk);
        let skip = (-start).max(0) as usize;
        let mut out = vec![0i16; count * 2];
        let mut line = vec![0f32; count - skip];
        for side in 0..2 {
            self.out.run(&self.lay.sums[part * 2 + side], start.max(0) as usize, &mut line);
            for (out, x) in out.iter_mut().skip(skip * 2 + side).step_by(2).zip(&line) {
                *out = (x * 32768.).round().clamp(-32768., 32767.) as i16;
            }
        }
        out
    }

    fn write(&self, chunk: usize) -> io::Result<()> {
        let span = self.book.head.span(chunk);
        let song = [0, 1].map(|side| &self.song.sides[side][span.clone()]);
        self.book.put(chunk, &[0, 1, 2].map(|part| self.part(chunk, part)), song)
    }

    fn add(&mut self, step: usize, parts: Option<&[f32]>) -> io::Result<usize> {
        self.lay.add(step, parts);
        let fits = |chunk: &usize| {
            let (from, to) = self.range(*chunk);
            !self.book.has(*chunk) && self.lay.needed(from, to).contains(&step) && self.lay.covers(from, to)
        };
        let ready: Vec<usize> = (0..self.book.head.chunks()).filter(fits).collect();
        let open = &*self;
        std::thread::scope(|scope| {
            let lanes: Vec<_> = ready
                .chunks(ready.len().div_ceil(LANES).max(1))
                .map(|chunks| scope.spawn(move || chunks.iter().try_for_each(|chunk| open.write(*chunk))))
                .collect();
            lanes.into_iter().try_for_each(|lane| lane.join().map_err(|_| io::ErrorKind::Other)?)
        })?;
        for chunk in &ready {
            let (from, to) = self.range(*chunk);
            self.lay.forget(from + MARGIN, to.saturating_sub(MARGIN));
        }
        Ok(ready.len())
    }

    fn middle(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        let mix = self.mix();
        (mix[0].len() / 2..mix[0].len()).map(|i| [mix[0][i], mix[1][i]])
    }
}

impl Job {
    pub fn new(path: PathBuf, rank: u8, at: Option<f64>, serial: u64) -> Self {
        Job { path, rank, at, cues: vec![], serial, kept: None, open: None }
    }

    pub fn begin(&mut self, song: Song, book: Book) {
        let mut open = Open::new(song, book);
        if let Some(folder) = &self.kept {
            let kept = fs::read(folder.join("song.json")).ok().and_then(|text| serde_json::from_slice::<Kept>(&text).ok());
            let same = |kept: &Kept| {
                kept.frames == open.lay.frames
                    && !kept.middle.is_empty()
                    && kept.middle.iter().zip(open.middle()).all(|(a, b)| (a[0] - b[0]).abs() < 2e-3 && (a[1] - b[1]).abs() < 2e-3)
            };
            match kept.filter(same).filter(|kept| kept.steps >= open.lay.done.len()) {
                Some(kept) => open.saved = kept.steps,
                None => {
                    self.clean();
                    self.kept = None;
                }
            }
        }
        self.open = Some(open);
    }

    pub fn clean(&self) {
        if let Some(folder) = &self.kept {
            let _ = fs::remove_dir_all(folder);
        }
    }

    pub fn left(&self) -> bool {
        self.open.as_ref().is_none_or(|open| (0..open.lay.done.len()).any(|step| !open.lay.done[step] && !open.given.contains(&step)))
    }

    pub fn again(&mut self) {
        if let Some(open) = &mut self.open {
            open.given.clear();
        }
    }

    pub fn easy(&mut self) -> Option<(usize, Option<Vec<f32>>)> {
        let step = self.first()?;
        let open = self.open.as_ref()?;
        if open.lay.silent(step, open.mix()) {
            return Some((step, None));
        }
        let folder = self.kept.as_ref().filter(|_| step < open.saved)?;
        Some((step, Some(segment(&folder.join(format!("{step}.f16")))?)))
    }

    fn first(&self) -> Option<usize> {
        let open = self.open.as_ref()?;
        let at = self.at.unwrap_or(0.);
        let far = |step: usize| {
            let (from, to) = ((step * STRIDE) as f64 / RATE as f64, ((step + 1) * STRIDE) as f64 / RATE as f64);
            let off = if at < from { from - at } else { (at - to).max(0.) * BACK };
            let cued = self.cues.iter().any(|cue| *cue < to && cue + CUED >= from);
            (off > SOON && !cued, (off * 1000.) as u64)
        };
        (0..open.lay.done.len()).filter(|step| !open.lay.done[*step] && !open.given.contains(step)).min_by_key(|step| far(*step))
    }

    pub fn next(&mut self) -> Option<usize> {
        let step = self.first()?;
        self.open.as_mut()?.given.insert(step);
        Some(step)
    }

    pub fn input(&self, step: usize, out: &mut [f32]) {
        if let Some(open) = &self.open {
            open.lay.input(step, open.mix(), out);
        }
    }

    pub fn add(&mut self, step: usize, parts: Option<&[f32]>) -> io::Result<usize> {
        self.open.as_mut().map_or(Ok(0), |open| open.add(step, parts))
    }
}

fn segment(path: &Path) -> Option<Vec<f32>> {
    let bytes = fs::read(path).ok().filter(|bytes| bytes.len() == 6 * SEGMENT * 2)?;
    Some(bytes.as_chunks::<2>().0.iter().map(|x| wide(u16::from_le_bytes(*x))).collect())
}
