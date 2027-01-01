const WIDE: u8 = 0x90;
const PLAIN: u8 = 0x40;

pub fn short(text: &str) -> bool {
    text.is_ascii() && text.len() < 126
}

pub fn put(out: &mut Vec<u8>, text: &str) {
    if short(text) {
        out.push((text.len() as u8 + 1) * 2 + 1);
        out.extend_from_slice(text.as_bytes());
    } else if text.is_ascii() {
        head(out, PLAIN, text.len());
        out.extend_from_slice(text.as_bytes());
    } else {
        wide(out, text);
    }
}

pub fn wide(out: &mut Vec<u8>, text: &str) {
    head(out, WIDE, 2 * text.encode_utf16().count());
    out.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
}

fn head(out: &mut Vec<u8>, form: u8, length: usize) {
    out.push(form);
    out.extend(((length + 4).min(65_535) as u16).to_le_bytes());
    out.push(0);
}

pub fn units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
}

pub fn take(bytes: &[u8]) -> Option<(String, usize)> {
    let first = *bytes.first()?;
    if first & 1 == 1 {
        let length = usize::from(first / 2);
        let body = bytes.get(1..length.max(1))?;
        return Some((String::from_utf8_lossy(body).into_owned(), length.max(1)));
    }
    if first != PLAIN && first != WIDE {
        return Some((String::new(), 1));
    }
    let length = usize::from(u16::from_le_bytes([*bytes.get(1)?, *bytes.get(2)?]));
    let body = bytes.get(4..length)?;
    let text = if first == PLAIN {
        String::from_utf8_lossy(body).into_owned()
    } else {
        let units: Vec<u16> = units(body).take_while(|unit| *unit != 0).collect();
        String::from_utf16_lossy(&units)
    };
    Some((text, length))
}

pub fn read(bytes: Option<&[u8]>) -> String {
    bytes.and_then(take).map(|(text, _)| text).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dl_20_three_forms() {
        let form = |text: &str| {
            let mut out = vec![];
            put(&mut out, text);
            assert_eq!(take(&out), Some((text.to_owned(), out.len())));
            out
        };
        assert_eq!(form(""), [3]);
        assert_eq!(form("ab"), [7, b'a', b'b']);
        assert_eq!(form(&"x".repeat(125))[0], 253);
        assert_eq!(form(&"x".repeat(126))[..4], [0x40, 130, 0, 0]);
        assert_eq!(form("æ🔥"), [0x90, 10, 0, 0, 0xe6, 0, 0x3d, 0xd8, 0x25, 0xdd]);
    }

    #[test]
    fn dl_23_odd_and_broken_texts() {
        assert_eq!(read(Some(&[0x90, 8, 0, 0, b'a', 0, 0, 0])), "a");
        assert_eq!(read(Some(&[0x90, 90, 0, 0, b'a', 0])), "");
        assert_eq!(read(Some(&[0x22, 1, 2])), "");
        assert_eq!(read(Some(&[0xff, 1, 2])), "");
        assert_eq!(read(None), "");
        assert_eq!(read(Some(&[1])), "");
    }
}
