use crate::model::{Fault, Result};
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
};

const SPOTS: u64 = 400;
const BLOCK: usize = 256 * 1024;

const fn table8() -> [u8; 256] {
    let mut out = [0; 256];
    let mut at = 0;
    while at < 256 {
        let mut sum = at as u8;
        let mut bit = 0;
        while bit < 8 {
            sum = if sum & 0x80 != 0 { sum << 1 ^ 0x07 } else { sum << 1 };
            bit += 1;
        }
        out[at] = sum;
        at += 1;
    }
    out
}

const fn table16() -> [[u16; 256]; 8] {
    let mut out = [[0; 256]; 8];
    let mut at = 0;
    while at < 256 {
        let mut sum = (at as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            sum = if sum & 0x8000 != 0 { sum << 1 ^ 0x8005 } else { sum << 1 };
            bit += 1;
        }
        out[0][at] = sum;
        at += 1;
    }
    let mut row = 1;
    while row < 8 {
        let mut at = 0;
        while at < 256 {
            let sum = out[row - 1][at];
            out[row][at] = sum << 8 ^ out[0][(sum >> 8) as usize];
            at += 1;
        }
        row += 1;
    }
    out
}

static HEADS: [u8; 256] = table8();
static FEET: [[u16; 256]; 8] = table16();

fn head_sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| HEADS[usize::from(sum ^ byte)])
}

fn foot_sum(bytes: &[u8]) -> u16 {
    let mut parts = bytes.chunks_exact(8);
    let mut sum = 0_u16;
    for part in &mut parts {
        let [high, low] = sum.to_be_bytes();
        sum = FEET[7][usize::from(part[0] ^ high)] ^ FEET[6][usize::from(part[1] ^ low)];
        for (at, byte) in part[2..].iter().enumerate() {
            sum ^= FEET[5 - at][usize::from(*byte)];
        }
    }
    parts.remainder().iter().fold(sum, |sum, byte| sum << 8 ^ FEET[0][usize::from((sum >> 8) as u8 ^ byte)])
}

struct Window<R> {
    from: R,
    held: Vec<u8>,
    done: bool,
}

impl<R: Read> Window<R> {
    fn more(&mut self) -> io::Result<bool> {
        if self.done {
            return Ok(false);
        }
        let before = self.held.len();
        self.held.resize(before + BLOCK, 0);
        let mut filled = before;
        while filled < self.held.len() {
            match self.from.read(&mut self.held[filled..]) {
                Ok(0) => {
                    self.done = true;
                    break;
                }
                Ok(count) => filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        self.held.truncate(filled);
        Ok(filled > before)
    }
}

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    hold: u64,
    left: u32,
}

impl<'a> Bits<'a> {
    fn new(bytes: &'a [u8], at: usize) -> Self {
        Self { bytes, at, hold: 0, left: 0 }
    }

    fn fill(&mut self) {
        if let Some(part) = self.bytes.get(self.at..self.at + 8) {
            let word = u64::from_be_bytes([part[0], part[1], part[2], part[3], part[4], part[5], part[6], part[7]]);
            let count = (63 - self.left) / 8;
            self.hold |= word >> self.left;
            self.at += count as usize;
            self.left += count * 8;
            self.hold &= u64::MAX << (64 - self.left);
            return;
        }
        while self.left <= 56 {
            let Some(byte) = self.bytes.get(self.at) else { return };
            self.hold |= u64::from(*byte) << (56 - self.left);
            self.at += 1;
            self.left += 8;
        }
    }

    fn take(&mut self, count: u32) -> Option<u64> {
        if count == 0 {
            return Some(0);
        }
        if self.left < count {
            self.fill();
            if self.left < count {
                return None;
            }
        }
        let value = self.hold >> (64 - count);
        self.hold <<= count;
        self.left -= count;
        Some(value)
    }

    fn skip(&mut self, count: u64) -> Option<()> {
        if count <= u64::from(self.left) {
            self.hold = if count == 64 { 0 } else { self.hold << count };
            self.left -= count as u32;
            return Some(());
        }
        let count = count - u64::from(self.left);
        (self.hold, self.left) = (0, 0);
        self.at = self.at.checked_add((count / 8).try_into().ok()?)?;
        if self.at > self.bytes.len() {
            return None;
        }
        self.take((count % 8) as u32).map(|_| ())
    }

    fn zeros(&mut self) -> Option<u32> {
        let mut out = 0;
        loop {
            let run = self.hold.leading_zeros();
            if run < self.left {
                self.hold = self.hold << run << 1;
                self.left -= run + 1;
                return Some(out + run);
            }
            out += self.left;
            (self.hold, self.left) = (0, 0);
            self.fill();
            if self.left == 0 {
                return None;
            }
        }
    }

    fn close(&mut self) -> Option<usize> {
        let loose = self.left % 8;
        if self.take(loose)? != 0 {
            return None;
        }
        Some(self.at - self.left as usize / 8)
    }
}

struct Stream {
    largest: u32,
    fixed: bool,
    channels: u32,
    depth: u32,
    total: u64,
}

struct Frame {
    first: u64,
    count: u32,
    size: usize,
}

enum Found {
    Frame(Frame),
    Short,
    Wrong,
}

fn coded(bits: &mut Bits) -> Option<u64> {
    let first = bits.take(8)?;
    let ones = (first as u8).leading_ones();
    if ones == 0 {
        return Some(first);
    }
    if !(2..=7).contains(&ones) {
        return Some(u64::MAX);
    }
    let mut value = first & (0x7f >> ones);
    for _ in 1..ones {
        let next = bits.take(8)?;
        if next >> 6 != 2 {
            return Some(u64::MAX);
        }
        value = value << 6 | next & 63;
    }
    Some(value)
}

fn residual(bits: &mut Bits, order: u32, count: u32) -> Option<bool> {
    let method = bits.take(2)?;
    let parts = bits.take(4)? as u32;
    if method > 1 || count >> parts << parts != count || count >> parts < order {
        return Some(false);
    }
    let width = if method == 0 { 4 } else { 5 };
    for part in 0..1_u32 << parts {
        let samples = (count >> parts) - if part == 0 { order } else { 0 };
        let rice = bits.take(width)? as u32;
        if rice == (1 << width) - 1 {
            let raw = bits.take(5)?;
            bits.skip(raw * u64::from(samples))?;
        } else {
            for _ in 0..samples {
                bits.zeros()?;
                bits.skip(rice.into())?;
            }
        }
    }
    Some(true)
}

fn channel(bits: &mut Bits, depth: u32, count: u32) -> Option<bool> {
    if bits.take(1)? != 0 {
        return Some(false);
    }
    let kind = bits.take(6)? as u32;
    let wasted = if bits.take(1)? == 1 { bits.zeros()? + 1 } else { 0 };
    let Some(depth) = depth.checked_sub(wasted).filter(|depth| *depth > 0) else { return Some(false) };
    match kind {
        0 => bits.skip(depth.into())?,
        1 => bits.skip(u64::from(depth) * u64::from(count))?,
        8..=12 | 32..=63 => {
            let linear = kind >= 32;
            let order = if linear { kind - 31 } else { kind - 8 };
            if order > count {
                return Some(false);
            }
            bits.skip(u64::from(order * depth))?;
            if linear {
                let precision = bits.take(4)? as u32 + 1;
                if precision == 16 {
                    return Some(false);
                }
                bits.skip(5)?;
                bits.skip(u64::from(precision * order))?;
            }
            return residual(bits, order, count);
        }
        _ => return Some(false),
    }
    Some(true)
}

fn frame(bytes: &[u8], stream: &Stream) -> Found {
    if bytes.len() < 2 {
        return Found::Short;
    }
    if bytes[0] != 0xff || bytes[1] & 0xfe != 0xf8 {
        return Found::Wrong;
    }
    match walk(bytes, stream) {
        None => Found::Short,
        Some(None) => Found::Wrong,
        Some(Some(frame)) => Found::Frame(frame),
    }
}

fn walk(bytes: &[u8], stream: &Stream) -> Option<Option<Frame>> {
    let variable = bytes[1] & 1 == 1;
    let mut bits = Bits::new(bytes, 2);
    let (block, rate) = (bits.take(4)? as u32, bits.take(4)? as u32);
    let (layout, sample) = (bits.take(4)? as u32, bits.take(3)? as usize);
    let clear = bits.take(1)? == 0;
    let number = coded(&mut bits)?;
    let count = match block {
        1 => 192,
        2..=5 => 576 << (block - 2),
        6 => bits.take(8)? as u32 + 1,
        7 => bits.take(16)? as u32 + 1,
        8.. => 256 << (block - 8),
        _ => 0,
    };
    match rate {
        12 => bits.skip(8)?,
        13 | 14 => bits.skip(16)?,
        _ => {}
    }
    let end = bits.close()?;
    let sum = *bytes.get(end)?;
    let depth = [stream.depth, 8, 12, 0, 16, 20, 24, 32][sample];
    let channels = if layout < 8 { layout + 1 } else { 2 };
    let good = clear && count != 0 && count <= stream.largest && rate != 15 && layout <= 10 && depth == stream.depth && channels == stream.channels;
    if !good || number == u64::MAX || variable == stream.fixed || head_sum(&bytes[..end]) != sum {
        return Some(None);
    }
    let mut bits = Bits::new(bytes, end + 1);
    for side in 0..channels {
        let extra = matches!((layout, side), (8, 1) | (9, 0) | (10, 1));
        if !channel(&mut bits, depth + u32::from(extra), count)? {
            return Some(None);
        }
    }
    let Some(end) = bits.close() else { return Some(None) };
    let foot = bytes.get(end..end + 2)?;
    if foot_sum(&bytes[..end]).to_be_bytes() != foot {
        return Some(None);
    }
    let first = if variable { number } else { number * u64::from(stream.largest) };
    Some(Some(Frame { first, count, size: end + 2 }))
}

fn begin<R: Read>(from: &mut Window<R>) -> io::Result<Option<(Stream, usize)>> {
    let mut at = 4;
    let mut out = None;
    loop {
        while from.held.len() < at + 38 && from.more()? {}
        if !from.held.starts_with(b"fLaC") || from.held.len() < at + 4 {
            return Ok(None);
        }
        let head = &from.held[at..];
        let (last, kind) = (head[0] & 0x80 != 0, head[0] & 0x7f);
        let size = usize::from(head[1]) << 16 | usize::from(head[2]) << 8 | usize::from(head[3]);
        if (at == 4) != (kind == 0) || kind == 127 || kind == 0 && (size != 34 || head.len() < 38) {
            return Ok(None);
        }
        if kind == 0 {
            let half = |at: usize| u32::from(head[at]) << 8 | u32::from(head[at + 1]);
            let packed = head[14..22].iter().fold(0_u64, |sum, byte| sum << 8 | u64::from(*byte));
            let stream = Stream {
                largest: half(6),
                fixed: false,
                channels: (packed >> 41 & 7) as u32 + 1,
                depth: (packed >> 36 & 31) as u32 + 1,
                total: packed & 0xf_ffff_ffff,
            };
            if stream.largest == 0 || stream.total == 0 {
                return Ok(None);
            }
            out = Some(stream);
        }
        at += 4 + size;
        while from.held.len() < at + 2 && from.more()? {}
        if last {
            return Ok(out.filter(|_| from.held.len() > at + 1).map(|stream| (Stream { fixed: from.held[at + 1] & 1 == 0, ..stream }, at)));
        }
    }
}

fn table<R: Read>(from: R) -> io::Result<Option<Vec<u8>>> {
    let mut from = Window { from, held: vec![], done: false };
    let Some((stream, mut at)) = begin(&mut from)? else { return Ok(None) };
    let step = stream.total / SPOTS;
    let mut out = Vec::with_capacity(20 + 20 * SPOTS as usize);
    out.extend([0; 4]);
    out.extend(stream.total.to_be_bytes());
    out.extend([0, 0, 1, 0x90, 0, 0, 0, 20]);
    let (mut next, mut offset, mut spot) = (0, 0_u64, 0);
    let mut row = [0; 20];
    loop {
        if at > 4 * BLOCK {
            from.held.drain(..at);
            at = 0;
        }
        let found = match frame(&from.held[at..], &stream) {
            Found::Frame(found) => found,
            Found::Short => {
                if from.more()? {
                    continue;
                }
                break;
            }
            Found::Wrong => return Ok(None),
        };
        if found.first != next {
            return Ok(None);
        }
        while spot < SPOTS && spot * step < found.first {
            out.extend(row);
            spot += 1;
        }
        row[..8].copy_from_slice(&found.first.to_be_bytes());
        row[8..16].copy_from_slice(&offset.to_be_bytes());
        row[16..].copy_from_slice(&found.count.to_be_bytes());
        next += u64::from(found.count);
        offset += found.size as u64;
        at += found.size;
    }
    if at != from.held.len() || next != stream.total {
        return Ok(None);
    }
    while spot < SPOTS {
        out.extend(row);
        spot += 1;
    }
    Ok(Some(out))
}

pub fn seek(path: &Path) -> Result<Option<Vec<u8>>> {
    let read = || table(File::open(path)?);
    read().map_err(|error| Fault::Source(path.to_owned(), error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_over_many_bytes_equal_sums_one_by_one() {
        let bytes: Vec<u8> = (0..1000_u32).map(|at| (at * 37 % 251) as u8).collect();
        for length in [0, 1, 7, 8, 9, 500, 1000] {
            let slow = bytes[..length].iter().fold(0_u16, |sum, byte| {
                (0..8).fold(sum ^ u16::from(*byte) << 8, |sum, _| if sum & 0x8000 != 0 { sum << 1 ^ 0x8005 } else { sum << 1 })
            });
            assert_eq!(foot_sum(&bytes[..length]), slow);
        }
        assert_eq!((head_sum(b"123456789"), foot_sum(b"123456789")), (0xf4, 0xfee8));
    }

    #[test]
    fn bits_are_read_across_the_end_of_a_word() {
        let bytes = [0b1010_0000, 0, 0, 0, 0, 0, 0, 0, 0b0000_0001, 0xff, 0x80];
        let mut bits = Bits::new(&bytes, 0);
        assert_eq!((bits.take(3), bits.zeros(), bits.take(9)), (Some(5), Some(68), Some(0x1ff)));
        assert_eq!((bits.close(), bits.take(1)), (Some(11), None));
        let mut bits = Bits::new(&bytes, 0);
        assert_eq!((bits.skip(65), bits.zeros(), bits.skip(17)), (Some(()), Some(6), None));
    }
}
