use super::codec;
use super::shape::{shares, CELL, HOP};
use super::song::Sinc;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

pub const CHUNK: usize = 1 << 16;
pub const VERSION: u32 = 1;
const MAGIC: &[u8; 8] = b"NUSTEMS\n";
const HEAD: usize = 64;
const ROW: usize = 32;
const PAD: usize = 64;
const FULL: u32 = 50_000;
const LONGEST: u64 = 1 << 31;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Row {
    offset: u64,
    sizes: [u32; 4],
    check: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Head {
    pub rate: u32,
    pub frames: u64,
}

pub struct Book {
    file: File,
    pub path: PathBuf,
    pub head: Head,
    rows: RwLock<Vec<Row>>,
    shapes: RwLock<Vec<u8>>,
    sinc: OnceLock<Sinc>,
    end: Mutex<()>,
}

pub fn digest(bytes: &[u8]) -> u64 {
    let turn = |x: u64| {
        let x = x.wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(31);
        x ^ x >> 27
    };
    let (words, rest) = bytes.as_chunks::<8>();
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    let whole = words.iter().fold(bytes.len() as u64 | 1 << 63, |all, word| turn(all ^ u64::from_le_bytes(*word)));
    turn(whole ^ u64::from_le_bytes(last))
}

impl Head {
    pub fn chunks(&self) -> usize {
        (self.frames as usize).div_ceil(CHUNK)
    }

    pub fn kept(&self) -> u32 {
        if self.rate > FULL { self.rate / 2 } else { self.rate }
    }

    fn halved(&self) -> bool {
        self.rate > FULL
    }

    pub fn span(&self, chunk: usize) -> std::ops::Range<usize> {
        let end = self.frames as usize;
        (chunk * CHUNK).min(end)..((chunk + 1) * CHUNK).min(end)
    }

    fn hops(&self) -> usize {
        (self.frames as usize).div_ceil(HOP)
    }

    pub fn stored(&self, chunk: usize) -> (isize, usize) {
        let span = self.span(chunk);
        if self.halved() {
            ((span.start / 2) as isize - PAD as isize, CHUNK / 2 + 2 * PAD)
        } else {
            (span.start as isize, CHUNK)
        }
    }

    fn bytes(&self) -> [u8; HEAD] {
        let mut out = [0; HEAD];
        out[..8].copy_from_slice(MAGIC);
        out[8..12].copy_from_slice(&VERSION.to_le_bytes());
        out[12..16].copy_from_slice(&self.rate.to_le_bytes());
        out[16..24].copy_from_slice(&self.frames.to_le_bytes());
        let check = digest(&out[..24]);
        out[24..32].copy_from_slice(&check.to_le_bytes());
        out
    }

    fn read(bytes: &[u8; HEAD]) -> Option<Self> {
        let four = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        let eight = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        let head = Head { rate: four(12), frames: eight(16) };
        let good = bytes[..8] == *MAGIC && four(8) == VERSION && eight(24) == digest(&bytes[..24]);
        (good && (8000..=192_000).contains(&head.rate) && (1..LONGEST).contains(&head.frames)).then_some(head)
    }
}

impl Row {
    fn bytes(&self) -> [u8; ROW] {
        let mut out = [0; ROW];
        out[..8].copy_from_slice(&self.offset.to_le_bytes());
        for (size, out) in self.sizes.iter().zip(out[8..24].chunks_exact_mut(4)) {
            out.copy_from_slice(&size.to_le_bytes());
        }
        out[24..].copy_from_slice(&self.check.to_le_bytes());
        out
    }

    fn read(bytes: &[u8]) -> Self {
        let eight = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
        Row {
            offset: eight(0),
            sizes: std::array::from_fn(|i| u32::from_le_bytes(bytes[8 + i * 4..][..4].try_into().unwrap())),
            check: eight(24),
        }
    }

    fn size(&self) -> usize {
        self.sizes.iter().map(|size| *size as usize).sum()
    }

    fn here(&self) -> bool {
        self.offset > 0
    }
}

impl Book {
    fn with(file: File, path: &Path, head: Head, rows: Vec<Row>) -> Self {
        let shapes = RwLock::new(vec![0; head.hops() * CELL]);
        Book { file, path: path.into(), head, rows: RwLock::new(rows), shapes, sinc: OnceLock::new(), end: Mutex::new(()) }
    }

    pub fn open(path: &Path, write: bool) -> Option<Self> {
        let file = OpenOptions::new().read(true).write(write).open(path).ok()?;
        let mut head = [0; HEAD];
        file.read_exact_at(&mut head, 0).ok()?;
        let head = Head::read(&head)?;
        let book = Self::with(file, path, head, vec![Row::default(); head.chunks()]);
        book.refresh()?;
        Some(book)
    }

    pub fn create(path: &Path, head: Head) -> io::Result<Self> {
        let part = path.with_extension(format!("{}.part", std::process::id()));
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&part)?;
        file.write_all_at(&head.bytes(), 0)?;
        file.set_len((HEAD + head.chunks() * ROW) as u64)?;
        fs::rename(&part, path)?;
        Ok(Self::with(file, path, head, vec![Row::default(); head.chunks()]))
    }

    fn table(&self) -> Option<Vec<Row>> {
        let mut bytes = vec![0; self.head.chunks() * ROW];
        self.file.read_exact_at(&mut bytes, HEAD as u64).ok()?;
        let length = self.file.metadata().ok()?.len();
        let row = |bytes: &[u8]| Some(Row::read(bytes)).filter(|row| row.here() && row.offset + row.size() as u64 <= length);
        Some(bytes.chunks_exact(ROW).map(|bytes| row(bytes).unwrap_or_default()).collect())
    }

    pub fn refresh(&self) -> Option<usize> {
        let mut next = self.table()?;
        let old = self.rows.read().unwrap().clone();
        for (chunk, (row, old)) in next.iter_mut().zip(&old).enumerate() {
            if row.here() && *row != *old && !self.shape(chunk, row) {
                *row = Row::default();
            }
        }
        let count = next.iter().filter(|row| row.here()).count();
        *self.rows.write().unwrap() = next;
        Some(count)
    }

    fn shape(&self, chunk: usize, row: &Row) -> bool {
        let mut bytes = vec![0; row.sizes[3] as usize];
        let at = row.offset + (row.size() - bytes.len()) as u64;
        if bytes.len() < 8 || self.file.read_exact_at(&mut bytes, at).is_err() {
            return false;
        }
        let (check, cells) = bytes.split_at(8);
        if check != digest(cells).to_le_bytes() {
            return false;
        }
        let mut shapes = self.shapes.write().unwrap();
        let from = chunk * (CHUNK / HOP) * CELL;
        let Some(out) = shapes.get_mut(from..from + cells.len()) else { return false };
        out.copy_from_slice(cells);
        true
    }

    pub fn has(&self, chunk: usize) -> bool {
        self.rows.read().unwrap().get(chunk).is_some_and(Row::here)
    }

    pub fn count(&self) -> usize {
        self.rows.read().unwrap().iter().filter(|row| row.here()).count()
    }

    pub fn shapes<T>(&self, body: impl FnOnce(&[u8]) -> T) -> T {
        body(&self.shapes.read().unwrap())
    }

    fn payload(&self, row: &Row) -> Option<Vec<u8>> {
        let mut bytes = vec![0; row.size()];
        self.file.read_exact_at(&mut bytes, row.offset).ok()?;
        (digest(&bytes) == row.check).then_some(bytes)
    }

    pub fn load(&self, chunk: usize) -> Option<[Vec<i16>; 3]> {
        let row = *self.rows.read().unwrap().get(chunk).filter(|row| row.here())?;
        let bytes = self.payload(&row)?;
        let (_, count) = self.head.stored(chunk);
        let long = self.head.span(chunk).len() * 2;
        let mut rest = &bytes[..];
        let mut out = [(); 3].map(|_| vec![]);
        for (out, size) in out.iter_mut().zip(row.sizes) {
            let part;
            (part, rest) = rest.split_at(size as usize);
            *out = codec::decode(part, count, self.head.kept())?;
            if self.head.halved() {
                *out = self.doubled(out);
            }
            out.truncate(long);
        }
        Some(out)
    }

    fn doubled(&self, kept: &[i16]) -> Vec<i16> {
        let sinc = self.sinc.get_or_init(|| Sinc::new(1, 2));
        let mut out = vec![0; CHUNK * 2];
        let mut line = vec![0.; CHUNK];
        for side in 0..2 {
            let input: Vec<f32> = kept.iter().skip(side).step_by(2).map(|x| *x as f32).collect();
            sinc.run(&input, PAD * 2, &mut line);
            out.iter_mut().skip(side).step_by(2).zip(&line).for_each(|(out, x)| *out = x.round().clamp(-32768., 32767.) as i16);
        }
        out
    }

    pub fn put(&self, chunk: usize, parts: &[Vec<i16>; 3], song: [&[f32]; 2]) -> io::Result<()> {
        let packed: Option<Vec<Vec<u8>>> = parts.iter().map(|part| codec::encode(part, self.head.kept())).collect();
        let mut packed = packed.ok_or(io::ErrorKind::InvalidData)?;
        let whole;
        let shaped = if self.head.halved() {
            whole = [0, 1, 2].map(|k| self.doubled(&parts[k]));
            &whole
        } else {
            parts
        };
        let cells = shares(self.head.rate, song, [0, 1, 2].map(|k| &shaped[k][..]));
        packed.push([&digest(&cells).to_le_bytes()[..], &cells].concat());
        let sizes = std::array::from_fn(|i| packed[i].len() as u32);
        let bytes = packed.concat();
        let _end = self.end.lock().unwrap();
        let row = Row { offset: self.file.metadata()?.len(), sizes, check: digest(&bytes) };
        self.file.write_all_at(&bytes, row.offset)?;
        self.set(chunk, row)
    }

    fn set(&self, chunk: usize, row: Row) -> io::Result<()> {
        self.file.write_all_at(&row.bytes(), (HEAD + chunk * ROW) as u64)?;
        self.rows.write().unwrap()[chunk] = row;
        Ok(())
    }

    pub fn mend(&self) -> io::Result<usize> {
        let rows = self.rows.read().unwrap().clone();
        let mut bad = 0;
        for (chunk, row) in rows.iter().enumerate() {
            if row.here() && self.payload(row).is_none() {
                self.set(chunk, Row::default())?;
                bad += 1;
            }
        }
        Ok(bad)
    }
}
