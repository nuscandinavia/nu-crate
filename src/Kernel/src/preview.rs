//! Read-only browser strips. Skip ANLZ detail payloads, even on long recordings.
//! Keep the source timeline fixed when nearby hot labels have to move.
use crate::tones::{self, Tone};
use std::{
    ffi::{c_char, CStr},
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
};

mod span;

const BINS: usize = 1200;
const HEIGHT: usize = 64; // 32 pt @2x
const RADIUS: usize = 10; // reserve the first and last half-badge
const SLOTS: usize = 8;

pub struct Wave {
    pub bars: Vec<[u8; 3]>,
    pub duration: f64,
}

fn word(header: &[u8], at: usize) -> usize {
    u32::from_be_bytes(header[at..at + 4].try_into().unwrap()) as usize
}

fn overview(
    length: usize,
    duration: f64,
    mut read: impl FnMut(usize, &mut [u8]) -> Option<()>,
) -> Option<Wave> {
    let mut head = [0; 24];
    read(0, &mut head[..12])?;
    if &head[..4] != b"PMAI" || word(&head, 8) != length {
        return None;
    }
    let mut pos = word(&head, 4);
    let mut span = duration;
    // A .2EX typically has PPTH, PWV7, PWV6 and PWVC. Seek over PWV7.
    for _ in 0..32 {
        if pos < 12 || pos + 24 > length {
            return None;
        }
        read(pos, &mut head)?;
        let header = word(&head, 4);
        let size = word(&head, 8);
        if header < 12 || header > size || pos + size > length {
            return None;
        }
        let stride = word(&head, 12);
        let count = word(&head, 16);
        let (bins, bytes) = match &head[..4] {
            b"PWV6" if header == 20 && stride == 3 => (count, 3),
            b"PWV4" if header == 24 && stride == 6 => (count, 6),
            b"PWAV" if header == 20 => (stride, 1),
            _ => {
                // Catalog durations are whole seconds. Use the 150 Hz detail
                // clock for subsecond alignment only if the length agrees.
                if matches!(&head[..4], b"PWV7" | b"PWV5")
                    && header == 24
                    && (2..=3).contains(&stride)
                    && size == header + stride * count
                    && word(&head, 20) >> 16 == 150
                    && count > 0
                {
                    let precise = count as f64 / 150.;
                    if duration > 0. && (precise - duration).abs() > 1.0 {
                        return None;
                    }
                    span = precise;
                }
                pos += size;
                continue;
            }
        };
        if !(1..=BINS).contains(&bins) || size != header + bins * bytes {
            return None;
        }
        let mut payload = [0; BINS * 6];
        let payload = &mut payload[..size - header];
        let extra = (24 - header).min(payload.len());
        payload[..extra].copy_from_slice(&head[header..header + extra]);
        read(pos + 24, &mut payload[extra..])?;
        // PWV6 is low, mid, high. PWV4 stores those values in bytes 3–5.
        // Legacy PWAV only has a single real amplitude. Keep it monochrome.
        let bars = payload
            .chunks_exact(bytes)
            .map(|p| match bytes {
                3 => [p[0], p[1], p[2]],
                6 => [p[3], p[4], p[5]],
                _ => [0, 0, p[0] & 31],
            })
            .collect();
        return Some(Wave {
            bars,
            duration: span,
        });
    }
    None
}

fn read(dat: &Path, kind: &str, duration: f64) -> Option<Wave> {
    if !dat.extension()?.eq_ignore_ascii_case("DAT") {
        return None;
    }
    let file = File::open(dat.with_extension(kind)).ok()?;
    let len = file.metadata().ok()?.len() as usize;
    overview(len, duration, |at, out| {
        file.read_exact_at(out, at as u64).ok()
    })
}

pub fn bands(dat: &Path, duration: f64) -> Option<Wave> {
    read(dat, "2EX", duration)
}

pub fn load(dat: &Path, duration: f64) -> Option<Wave> {
    ["2EX", "EXT", "DAT"].into_iter().find_map(|kind| read(dat, kind, duration))
}

fn paint_bands(out: &mut [u32], width: usize, wave: &Wave) {
    let columns = width - RADIUS * 2;
    // At 20 pt the brightest tops otherwise obscure the bass pattern.
    let weighted = |v: &[u8; 3]| [v[0] as usize * 3, v[1] as usize * 2, v[2] as usize];
    let sum = |v: &[u8; 3]| weighted(v).into_iter().sum::<usize>();
    let peak = wave.bars.iter().map(sum).max().unwrap_or(0).max(1);
    let mut left = 0;
    for x in 0..columns {
        let right = (x + 1) * wave.bars.len() / columns;
        // Retain a single real peak per pixel, as in the detailed deck.
        let range = &wave.bars[left..right.max(left + 1)];
        let bar = range.iter().max_by_key(|v| sum(v)).unwrap();
        let mut total = 0;
        let mut y = HEIGHT;
        for (value, color) in weighted(bar)
            .into_iter()
            .zip([0x146bf5ffu32, 0xff8a21ff, 0xd9e1ecff])
        {
            total += value;
            let top = HEIGHT - (total * 40 + peak / 2) / peak;
            while y > top {
                y -= 1;
                out[y * width + x + RADIUS] = color.to_be();
            }
        }
        left = right;
    }
}

const PINK: u32 = 0xff2ea8;
const WHEEL: [(usize, u32); 16] = [
    (1, 0x305aff), (5, 0x50b0ff), (9, 0x00dcff), (14, 0x18a490), (18, 0x14ac7a), (22, 0x28e214), (27, 0xa4e010), (32, 0xc0ae00),
    (38, 0xff7800), (42, 0xe82828), (45, PINK), (49, 0xe040c8), (53, 0xe400ff), (57, 0xb83cff), (60, 0xa070ff), (62, 0x6072ff),
];
const fn wheel() -> [u32; 63] {
    let (mut out, mut n) = ([WHEEL[5].1; 63], 0);
    while n + 1 < WHEEL.len() {
        let ((from, a), (to, b)) = (WHEEL[n], WHEEL[n + 1]);
        let (wide, mut at) = ((to - from) as u32, from);
        while at <= to {
            let (part, mut shift, mut rgb) = ((at - from) as u32, 0, 0);
            while shift < 24 {
                let (a, b) = ((a >> shift) & 255, (b >> shift) & 255);
                rgb |= ((a * (wide - part) + b * part + wide / 2) / wide) << shift;
                shift += 8;
            }
            out[at] = rgb;
            at += 1;
        }
        n += 1;
    }
    out
}
pub(crate) const HOT: [u32; 63] = wheel();
pub(crate) const MEMORY: [u32; 9] = [
    0xff0000, PINK, 0xf80000, 0xf8a030, 0xf8e330, 0x00e000, 0x00c0f8, 0x0050f8, 0x9808f8,
];

fn sections(width: usize, duration: f64, times: &[f64], colors: &[u8]) -> Vec<Tone> {
    let mut cues: Vec<_> = (0..times.len())
        .filter(|&slot| (0.0..=duration).contains(&times[slot]) && (slot < SLOTS || colors[slot] != 0))
        .collect();
    cues.sort_by(|a, b| times[*a].total_cmp(&times[*b]).then(a.cmp(b)));
    cues.dedup_by(|next, kept| times[*next] - times[*kept] < 0.002);
    let place = |slot: usize| RADIUS + ((times[slot] / duration) * (width - 2 * RADIUS) as f64).round() as usize;
    let shade = |slot: usize| match (slot < SLOTS, colors[slot]) {
        (true, code) => nu_studio_cue_color(false, code),
        (false, 7) => HOT[1],
        (false, code) => nu_studio_cue_color(true, code),
    };
    cues.into_iter().map(|slot| Tone { from: place(slot) as u32, rgb: shade(slot) }).collect()
}

#[no_mangle]
extern "C" fn nu_studio_cue_color(memory: bool, index: u8) -> u32 {
    let palette: &[u32] = if memory { &MEMORY } else { &HOT };
    palette.get(index as usize).copied().unwrap_or(0xbfbfbf)
}

fn ink(palette: &[u32], index: u8) -> u32 {
    ((palette.get(index as usize).copied().unwrap_or(0xbfbfbf) << 8) | 255).to_be()
}

fn markers(
    out: &mut [u32],
    width: usize,
    duration: f64,
    times: &[f64],
    colors: &[u8],
) -> [i16; SLOTS] {
    let mut centers = [-1; SLOTS];
    let mut badges = [(0, 0); SLOTS];
    let mut memories = [(0, 0); 10];
    let mut n = 0;
    let mut m = 0;
    for (slot, &time) in times.iter().enumerate() {
        if !(0.0..=duration).contains(&time) {
            continue;
        }
        let x = RADIUS + ((time / duration) * (width - 2 * RADIUS) as f64).round() as usize;
        if slot < SLOTS {
            badges[n] = (x, slot);
            n += 1;
        } else {
            memories[m] = (x, ink(&MEMORY, colors[slot]));
            m += 1;
        }
    }
    // Independent memory lane. Narrow close neighbors without moving their tips.
    let memories = &mut memories[..m];
    memories.sort_unstable();
    for (i, &(x, color)) in memories.iter().enumerate() {
        let left = if i == 0 { width } else { x - memories[i - 1].0 };
        let right = memories.get(i + 1).map_or(width, |q| q.0 - x);
        let radius = (left.min(right) / 2).min(8);
        for row in 0..8 {
            let j = (31 - row) * width + x;
            let half = radius * row / 8;
            out[j - half..=j + half].fill(255u32.to_be());
            let inner = half.saturating_sub(1);
            out[j - inner..=j + inner].fill(color);
        }
    }
    let badges = &mut badges[..n];
    badges.sort_unstable();
    let mut next = RADIUS as i32;
    let step = (RADIUS * 2 + 2) as i32;
    for (j, &(at, slot)) in badges.iter().enumerate() {
        // Center a tight run on its timestamps, accounting for either edge.
        // After removing the required spacing, use the least forward mean.
        let mut target = at as i32;
        let mut sum = target;
        for (k, &(x, _)) in badges[j + 1..].iter().enumerate() {
            let offset = k as i32 + 1;
            sum += x as i32 - offset * step;
            target = target.min((sum + (offset + 1) / 2) / (offset + 1));
        }
        let last = (width - RADIUS) as i32 - (n - j - 1) as i32 * step;
        let center = target.clamp(next, last) as usize;
        next = center as i32 + step;
        centers[slot] = center as i16;
        let color = ink(&HOT, colors[slot]);
        for y in 0..RADIUS * 2 {
            let i = y * width + center;
            out[i - RADIUS..i + RADIUS].fill(color);
        }
        // The bottom point remains on the actual timestamp for displaced labels.
        let mut from = center;
        for y in 0..4 {
            let x = ((3 - y) * center + y * at) / 3;
            let i = (RADIUS * 2 + y) * width;
            out[i + from.min(x) - (3 - y)..=i + from.max(x) + (3 - y)].fill(color);
            from = x;
        }
    }
    centers
}

/// # Safety
/// Path must be a valid NUL-terminated string. Times and colors contain count
/// elements (A–H, then memories). Pixels holds width * 64 RGBA words, and
/// centers holds eight i16s. Writable regions must not alias any other buffer.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_preview(
    path: *const c_char,
    duration: f64,
    times: *const f64,
    colors: *const u8,
    count: usize,
    pixels: *mut u32,
    width: usize,
    centers: *mut i16,
    loops: *const span::Span,
    looped: usize,
    colored: bool,
) -> i32 {
    if path.is_null()
        || times.is_null()
        || colors.is_null()
        || pixels.is_null()
        || centers.is_null()
        || (loops.is_null() && looped > 0)
        || looped > SLOTS + 11
        || !(SLOTS..=SLOTS + 10).contains(&count)
        || !(192..=1024).contains(&width)
        || !(0.01..=86400.).contains(&duration)
    {
        return 0;
    }
    std::panic::catch_unwind(|| {
        let Ok(dat) = CStr::from_ptr(path).to_str() else {return 0};
        let out = std::slice::from_raw_parts_mut(pixels, width * HEIGHT);
        out.fill(0);
        let wave = load(Path::new(dat), duration);
        if let Some(wave) = &wave {
            paint_bands(out, width, wave);
        }
        let length = wave.as_ref().map_or(duration, |w| w.duration);
        if colored {
            tones::paint(out, width, width, &sections(width, length, std::slice::from_raw_parts(times, count), std::slice::from_raw_parts(colors, count)));
        }
        if looped > 0 {
            span::paint(out, width, length, std::slice::from_raw_parts(loops, looped));
        }
        let labels = markers(
            out,
            width,
            length,
            std::slice::from_raw_parts(times, count),
            std::slice::from_raw_parts(colors, count),
        );
        std::ptr::copy_nonoverlapping(labels.as_ptr(), centers, SLOTS);
        if wave.is_some() {
            2
        } else {
            1
        }
    })
    .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(tag: &[u8; 4], stride: u32, cols: u32, data: &[u8]) -> Vec<u8> {
        let header = if tag == b"PWV4" { 24 } else { 20 };
        let mut bytes = b"PMAI".to_vec();
        bytes.extend(28u32.to_be_bytes());
        bytes.resize(28, 0);
        bytes.extend(tag);
        for word in [header, header + data.len() as u32, stride, cols] {
            bytes.extend(word.to_be_bytes());
        }
        bytes.resize(28 + header as usize, 0);
        bytes.extend(data);
        let len = bytes.len() as u32;
        bytes[8..12].copy_from_slice(&len.to_be_bytes());
        bytes
    }

    fn decode(data: &[u8], seconds: f64, reads: &mut usize) -> Option<Wave> {
        overview(data.len(), seconds, |offset, dst| {
            *reads += dst.len();
            dst.copy_from_slice(data.get(offset..offset + dst.len())?);
            Some(())
        })
    }

    #[test]
    fn skips_detail_and_uses_its_fractional_clock() {
        let detail = 45_075u32;
        let mut bytes = file(b"PWV6", 3, 1200, &[1; 3600]);
        let mut chunk = b"PWV7".to_vec();
        for v in [24, 24 + detail * 3, 3, detail, 150 << 16] {
            chunk.extend(v.to_be_bytes());
        }
        chunk.resize(24 + detail as usize * 3, 255);
        bytes.splice(28..28, chunk);
        let len = bytes.len() as u32;
        bytes[8..12].copy_from_slice(&len.to_be_bytes());
        let mut reads = 0;
        let w = decode(&bytes, 300., &mut reads).unwrap();
        assert_eq!(reads, 12 + 24 + 20 + 3600);
        assert_eq!(w.duration, 300.5);
        assert_eq!(w.bars, vec![[1; 3]; 1200]);
        assert!(decode(&bytes, 302., &mut 0).is_none());
        assert_eq!(decode(&bytes, 0., &mut 0).unwrap().duration, 300.5);
    }

    #[test]
    fn overview_formats_and_invalid_headers() {
        let rgb = [0, 0, 0, 1, 2, 3, 0, 0, 0, 4, 5, 6];
        let expected = [[1, 2, 3], [4, 5, 6]];
        for bytes in [
            file(b"PWV6", 3, 2, &[1, 2, 3, 4, 5, 6]),
            file(b"PWV4", 6, 2, &rgb),
        ] {
            assert_eq!(decode(&bytes, 4., &mut 0).unwrap().bars, expected);
            for end in 0..bytes.len() {
                assert!(decode(&bytes[..end], 4., &mut 0).is_none());
            }
        }
        let mono = file(b"PWAV", 4, 0, &[0x60, 0xff, 0x41, 0x20]);
        assert_eq!(
            decode(&mono, 4., &mut 0).unwrap().bars,
            [[0, 0, 0], [0, 0, 31], [0, 0, 1], [0, 0, 0]]
        );
        for (stride, count) in [(2, 3), (3, 0), (3, 3), (3, u32::MAX)] {
            assert!(decode(&file(b"PWV6", stride, count, &[0; 6]), 4., &mut 0).is_none());
        }
    }

    #[test]
    fn keeps_real_peaks_including_the_tail() {
        let mut wave = Wave {
            bars: vec![[0; 3]; BINS],
            duration: 4.,
        };
        wave.bars[0] = [0, 0, 3];
        wave.bars[1] = [0, 4, 0];
        wave.bars[1199] = [1, 1, 1];
        let mut pixels = [0; 220 * HEIGHT];
        paint_bands(&mut pixels, 220, &wave);
        let bottom = &pixels[(HEIGHT - 1) * 220..];
        assert_eq!(bottom[10], 0xff8a21ffu32.to_be());
        assert_eq!(bottom[209], 0x146bf5ffu32.to_be());
        assert_eq!(bottom.iter().filter(|&&p| p != 0).count(), 2);
    }

    #[test]
    fn crowded_cues_keep_anchors_letters_and_independent_colors() {
        let times = [0., 0.01, 50., 50.1, 99., f64::NAN, -1., 100., 0., 50., 100.];
        let colors = [1, 1, 45, 45, 1, 1, 1, 1, 1, 7, 1];
        for width in [192, 272, 352, 416, 496, 1024] {
            let mut pixels = vec![0; width * HEIGHT];
            let centers = markers(&mut pixels, width, 100., &times, &colors);
            assert_eq!(centers[5..7], [-1, -1]);
            let seen: Vec<_> = centers.into_iter().filter(|v| *v >= 0).collect();
            assert_eq!(seen.len(), 6);
            assert!(seen.windows(2).all(|ab| ab[1] - ab[0] >= 22));
            assert_eq!(seen[0], 10);
            assert_eq!(seen[5], width as i16 - 10);
            assert_eq!(pixels[23 * width + width / 2], 0xff2ea8ffu32.to_be());
            assert_eq!(pixels[31 * width + width / 2], 0x0050f8ffu32.to_be());
            for x in [10, width - 10] {
                assert_eq!(pixels[31 * width + x], 0xff2ea8ffu32.to_be());
            }
        }
    }

    #[test]
    fn a_section_takes_the_color_of_the_cue_before_it() {
        let times = [25., -1., 50., -1., -1., -1., -1., -1., 0., 50., 75., 90., 101.];
        let colors = [1, 1, 45, 1, 1, 1, 1, 1, 1, 7, 0, 7, 1];
        let found: Vec<_> = sections(220, 100., &times, &colors).into_iter().map(|t| (t.from, t.rgb)).collect();
        assert_eq!(found, [(10, PINK), (60, 0x305aff), (110, PINK), (190, 0x305aff)]);
        assert!(sections(220, 100., &[f64::NAN; 8], &[1; 8]).is_empty());
    }

    #[test]
    fn default_colors_follow_rekordbox() {
        assert_eq!([HOT[0], HOT[1], HOT[22], HOT[45]], [0x28e214, 0x305aff, 0x28e214, PINK]);
        assert_eq!(
            MEMORY,
            [0xff0000, PINK, 0xf80000, 0xf8a030, 0xf8e330, 0x00e000, 0x00c0f8, 0x0050f8, 0x9808f8]
        );
    }
}
