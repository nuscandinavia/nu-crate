//! Read-only embedded artwork. Ordinary chunks, including PCM, are skipped by seek.
//! Return original compressed bytes. ImageIO validates the decoded image separately.
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    ptr,
};

const LIMIT: usize = 16 * 1024 * 1024;
const MAX_HEADERS: usize = 4096;

fn bytes<const N: usize>(input: &mut impl Read) -> Option<[u8; N]> {
    let mut buf = [0; N];
    input.read_exact(&mut buf).ok()?;
    Some(buf)
}
fn block(input: &mut impl Read, n: usize, budget: &mut usize) -> Option<Vec<u8>> {
    *budget = budget.checked_sub(n)?;
    let mut buf = vec![0u8; n];
    input.read_exact(&mut buf).ok()?;
    Some(buf)
}
pub(crate) fn be(bytes: &[u8]) -> Option<usize> {
    Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize)
}
pub(crate) fn small(bytes: &[u8]) -> Option<usize> {
    let [a,b,c]=bytes.get(..3)? else{return None};
    Some(u32::from_be_bytes([0, *a, *b, *c]) as usize)
}
pub(crate) fn synchsafe(bytes: &[u8]) -> Option<usize> {
    bytes
        .get(..4)?
        .iter()
        .try_fold(0usize, |n, &b| (b < 128).then_some(n * 128 + b as usize))
}
pub(crate) fn unstuff(buf: &mut Vec<u8>) {
    let mut n = 0;
    for i in 0..buf.len() {
        if i > 0 && buf[i - 1] == 0xff && buf[i] == 0 {
            continue;
        }
        buf[n] = buf[i];
        n += 1;
    }
    buf.truncate(n);
}
pub(crate) fn image(s: &[u8]) -> bool {
    (s.starts_with(&[0xff, 0xd8, 0xff]) && s.len() > 10)
        || (s.starts_with(b"\x89PNG\r\n\x1a\n") && s.get(12..16) == Some(b"IHDR"))
        || s.starts_with(b"GIF89a")
        || s.starts_with(b"GIF87a")
        || (s.starts_with(b"RIFF") && s.get(8..12) == Some(b"WEBP"))
}
#[derive(Default)]
struct Cover {
    rank: u8,
    data: Option<Vec<u8>>,
}
impl Cover {
    fn consider(&mut self, kind: u32, payload: &[u8]) {
        let rank = match kind {
            3 => 3,
            0 => 2,
            1 | 2 => 0,
            _ => 1,
        };
        if rank > self.rank && image(payload) {
            self.rank = rank;
            self.data = Some(payload.to_vec());
        }
    }
    fn front(&self) -> bool {
        self.rank == 3
    }
}

pub(crate) fn describe(b: &[u8], version: u8) -> Option<(u8, usize)> {
    let (&encoding, rest) = b.split_first()?;
    let rest = if version == 2 {
        rest.get(3..)?
    } else {
        let mime = rest.iter().position(|&c| c == 0)?;
        if &rest[..mime] == b"-->" {
            return None;
        }
        rest.get(mime + 1..)?
    };
    let (&kind, desc) = rest.split_first()?;
    let start = match encoding {
        0 | 3 => desc.iter().position(|&c| c == 0)? + 1,
        1 | 2 => 2 * (desc.chunks_exact(2).position(|c| c == [0, 0])? + 1),
        _ => return None,
    };
    Some((kind, b.len() - desc.len() + start))
}
fn picture(b: &[u8], version: u8, art: &mut Cover) -> Option<()> {
    let (kind, start) = describe(b, version)?;
    art.consider(kind as u32, b.get(start..)?);
    Some(())
}

fn frames(mut b: &[u8], v: u8, flags: u8, art: &mut Cover) -> Option<()> {
    if flags & 0x40 != 0 {
        let start = match v {
            3 => be(b)? + 4,
            4 => synchsafe(b)?,
            _ => return None, // v2.2 compressed tag
        };
        if start < 6 {
            return None;
        }
        b = b.get(start..)?;
    }
    for _ in 0..MAX_HEADERS {
        if b.first().copied().unwrap_or_default() == 0 || art.front() {
            break;
        }
        let (size, n, is_cover, options) = if v == 2 {
            (6, small(b.get(3..)?)?, b.starts_with(b"PIC"), 0)
        } else {
            let len = if v == 4 {
                synchsafe(b.get(4..)?)?
            } else {
                be(b.get(4..)?)?
            };
            (10, len, b.starts_with(b"APIC"), *b.get(9)?)
        };
        let field = b.get(size..size + n)?;
        b = b.get(size + n..)?;
        if !is_cover {
            continue;
        }
        if v == 3 && options & 0xc0 != 0 || v == 4 && options & 0x0c != 0 {
            continue;
        }
        let mut fixed;
        let data = if v == 4 && (flags & 0x80 != 0 || options & 2 != 0) {
            fixed = field.to_vec();
            unstuff(&mut fixed);
            &fixed[..]
        } else {
            field
        };
        let group = usize::from(v == 3 && options & 0x20 != 0 || v == 4 && options & 0x40 != 0);
        let offset = group + if v == 4 && options & 1 != 0 { 4 } else { 0 };
        if let Some(body) = data.get(offset..) {
            picture(body, v, art);
        }
    }
    Some(())
}
fn tag(input: &mut impl Read, available: u64, budget: &mut usize, art: &mut Cover) -> Option<()> {
    if available < 10 {
        return None;
    }
    let h = bytes::<10>(input)?;
    let v = h[3];
    if &h[..3] != b"ID3" || !(2..=4).contains(&v) {
        return None;
    }
    let n = synchsafe(&h[6..])?;
    if n as u64 > available - 10 {
        return None;
    }
    let mut body = block(input, n, budget)?;
    if v < 4 && h[5] & 0x80 != 0 {
        unstuff(&mut body);
    }
    frames(&body, v, h[5], art)
}

fn flac_picture(data: &[u8], art: &mut Cover) -> Option<()> {
    let kind = be(data)?;
    let mut rest = data.get(4..)?;
    for _ in 0..2 {
        rest = rest.get(4 + be(rest)?..)?;
    }
    let n = be(rest.get(16..)?)?;
    art.consider(kind as u32, rest.get(20..20 + n)?);
    Some(())
}
fn scan(input: &mut (impl Read + Seek), file_len: u64) -> Option<Vec<u8>> {
    let h = bytes::<12>(input)?;
    let mut art = Cover::default();
    let mut budget = LIMIT;
    if h.starts_with(b"ID3") {
        input.seek(SeekFrom::Start(0)).ok()?;
        tag(input, file_len, &mut budget, &mut art);
    } else if h.starts_with(b"fLaC") {
        let mut pos = 4;
        for _ in 0..MAX_HEADERS {
            if pos + 4 > file_len {
                break;
            }
            input.seek(SeekFrom::Start(pos)).ok()?;
            let header = bytes::<4>(input)?;
            let n = small(&header[1..])?;
            pos += 4 + n as u64;
            if pos > file_len {
                break;
            }
            if header[0] & 0x7f == 6 {
                let body = block(input, n, &mut budget)?;
                flac_picture(&body, &mut art);
            }
            if header[0] & 0x80 != 0 || art.front() {
                break;
            }
        }
    } else {
        let little = match (&h[..4], &h[8..]) {
            (b"FORM", b"AIFF" | b"AIFC") => false,
            (b"RIFF", b"WAVE") => true,
            _ => return None,
        };
        let number = |b: &[u8]| -> Option<u64> {
            let bytes = b.try_into().ok()?;
            Some(
                (if little {
                    u32::from_le_bytes(bytes)
                } else {
                    u32::from_be_bytes(bytes)
                }) as u64,
            )
        };
        let end = (8 + number(&h[4..8])?).min(file_len);
        let mut pos = 12;
        for _ in 0..MAX_HEADERS {
            if pos + 8 > end {
                break;
            }
            input.seek(SeekFrom::Start(pos)).ok()?;
            let header = bytes::<8>(input)?;
            let size = number(&header[4..])?;
            let next = pos + 8 + size;
            if next > end {
                break;
            }
            if header[..4].eq_ignore_ascii_case(b"ID3 ") {
                tag(input, size, &mut budget, &mut art);
                if art.front() {
                    break;
                }
            }
            pos = next + size % 2;
        }
    }
    art.data
}
pub fn embedded(path: &Path) -> Option<Vec<u8>> {
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut input = File::open(path).ok()?;
    let meta = input.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    scan(&mut input, meta.len())
}

/// # Safety
/// Path contains count readable UTF-8 bytes and len points to one writable usize.
/// Return value must be released once through nu_studio_artwork_release.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_artwork(
    path: *const u8,
    count: usize,
    len: *mut usize,
) -> *mut u8 {
    if len.is_null() {
        return ptr::null_mut();
    }
    len.write(0);
    if path.is_null() || !(1..=16384).contains(&count) {
        return ptr::null_mut();
    }
    let payload = std::panic::catch_unwind(|| {
        let file = std::str::from_utf8(std::slice::from_raw_parts(path, count)).ok()?;
        embedded(Path::new(file))
    })
    .ok()
    .flatten();
    match payload {
        Some(data) => {
            len.write(data.len());
            Box::into_raw(data.into_boxed_slice()) as *mut u8
        }
        None => ptr::null_mut(),
    }
}

/// # Safety
/// Pass the unmodified pointer and byte length returned by nu_studio_artwork once.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_artwork_release(data: *mut u8, len: usize) {
    if !data.is_null() {
        drop(Box::from_raw(ptr::slice_from_raw_parts_mut(data, len)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Cursor};

    fn safe(n: usize) -> [u8; 4] {
        [
            ((n >> 21) & 127) as u8,
            ((n >> 14) & 127) as u8,
            ((n >> 7) & 127) as u8,
            (n & 127) as u8,
        ]
    }
    fn jpeg(marker: u8) -> Vec<u8> {
        // Just a marker fixture to check byte preservation. The integration
        // test decodes the actual image data using ImageIO.
        let mut img = vec![255, 216, 255, marker, 0, 10, 8, 0, 1, 0, 1];
        img.extend([13; 175]);
        img.extend([255, 217]);
        img
    }
    fn picture_frame(v: u8, kind: u8, img: &[u8], flags: u8) -> Vec<u8> {
        let mut contents = vec![1];
        if v == 2 {
            contents.extend(b"JPG");
        } else {
            contents.extend(b"image/jpeg\0");
        }
        contents.extend([kind, 255, 254, 65, 0, 0, 0]);
        contents.extend(img);
        if v == 4 && flags & 2 != 0 {
            contents = stuff(&contents);
        }
        let n = contents.len();
        let mut frame = Vec::new();
        if v == 2 {
            frame.extend(b"PIC");
            frame.extend(&(n as u32).to_be_bytes()[1..]);
        } else {
            frame.extend(b"APIC");
            frame.extend(if v == 3 {
                (n as u32).to_be_bytes()
            } else {
                safe(n)
            });
            frame.extend([0, flags]);
        }
        frame.extend(contents);
        frame
    }
    fn stuff(body: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        for &b in body {
            buf.push(b);
            if b == 255 {
                buf.push(0);
            }
        }
        buf
    }
    fn id3(v: u8, flags: u8, body: &[u8]) -> Vec<u8> {
        let mut buf = b"ID3".to_vec();
        buf.extend([v, 0, flags]);
        buf.extend(safe(body.len()));
        buf.extend(body);
        buf
    }
    fn parse(source: &[u8]) -> Option<Vec<u8>> {
        scan(&mut Cursor::new(source), source.len() as u64)
    }
    #[test]
    fn all_id3_versions_prefer_front_and_preserve_both_jpeg_encodings() {
        for v in 2..=4 {
            for marker in [0xc0, 0xc2] {
                let front = jpeg(marker);
                let mut frames = picture_frame(v, 4, &jpeg(0xc1), 0);
                frames.extend(picture_frame(v, 3, &front, 0));
                let mut file = id3(v, 0, &frames);
                file.extend([42; 200]);
                assert_eq!(parse(&file), Some(front));
            }
        }
    }
    #[test]
    fn tag_and_frame_unsynchronization() {
        let img = jpeg(0xc2);
        let a = id3(3, 0x80, &stuff(&picture_frame(3, 3, &img, 0)));
        let b = id3(4, 0, &picture_frame(4, 3, &img, 2));
        assert_eq!(parse(&a), Some(img.clone()));
        assert_eq!(parse(&b), Some(img));
    }
    #[test]
    fn ignores_nonimage_and_truncated_frames() {
        assert!(parse(&id3(
            4,
            0,
            &picture_frame(4, 3, b"https://example.invalid/image", 0)
        ))
        .is_none());
        assert!(parse(&id3(3, 0, &picture_frame(3, 3, &jpeg(0xc0), 0x80))).is_none());
        let mut v = id3(4, 0, &picture_frame(4, 3, &jpeg(0xc2), 0));
        for i in 0..v.len() {
            assert!(parse(&v[..i]).is_none());
        }
        v[6] = 255;
        assert!(parse(&v).is_none());
        assert_eq!(block(&mut Cursor::new([]), LIMIT + 1, &mut 10), None);
    }
    struct SkipCheck(Cursor<Vec<u8>>);
    impl Read for SkipCheck {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            let pos = self.0.position();
            assert!(
                pos + out.len() as u64 <= 20 || pos >= 20 + 65_535,
                "PCM touched"
            );
            self.0.read(out)
        }
    }
    impl Seek for SkipCheck {
        fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
            self.0.seek(from)
        }
    }
    #[test]
    fn aiff_aifc_and_wave_seek_over_sound_and_padding() {
        for form in [b"AIFF", b"AIFC", b"WAVE"] {
            let wave = form == b"WAVE";
            let size = |n: u32| {
                if wave {
                    n.to_le_bytes()
                } else {
                    n.to_be_bytes()
                }
            };
            let mut file = if wave { b"RIFF" } else { b"FORM" }.to_vec();
            file.extend([0; 4]);
            file.extend(form);
            file.extend(if wave { b"data" } else { b"SSND" });
            file.extend(size(65_535));
            file.extend([0; 65_536]);
            let img = jpeg(0xc2);
            let payload = id3(4, 0, &picture_frame(4, 3, &img, 0));
            file.extend(b"id3 ");
            file.extend(size(payload.len() as u32));
            file.extend(payload);
            let n = file.len();
            file[4..8].copy_from_slice(&size((n - 8) as u32));
            assert_eq!(scan(&mut SkipCheck(Cursor::new(file)), n as u64), Some(img));
        }
    }
    #[test]
    fn flac_picture_and_never_follows_url() {
        let img = jpeg(0xc0);
        let mut payload = 3u32.to_be_bytes().to_vec();
        payload.extend(10u32.to_be_bytes());
        payload.extend(b"image/jpeg");
        payload.extend([0; 20]);
        payload.extend((img.len() as u32).to_be_bytes());
        payload.extend(&img);
        let mut file = b"fLaC".to_vec();
        file.push(0x86);
        file.extend(&(payload.len() as u32).to_be_bytes()[1..]);
        file.extend(payload);
        assert_eq!(parse(&file), Some(img.clone()));
        let mut art = Cover::default();
        let mut url = b"\0-->\0\x03\0".to_vec();
        url.extend(&img);
        assert!(picture(&url, 4, &mut art).is_none() && art.data.is_none());
    }
}
