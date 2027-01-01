use std::ffi::{c_char, c_void};
use std::ptr::null;

type Ref = *const c_void;
const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithBytes(a: Ref, bytes: *const u8, count: isize, encoding: u32, external: u8) -> Ref;
    fn CFStringCreateMutableCopy(a: Ref, limit: isize, text: Ref) -> *mut c_void;
    fn CFStringNormalize(text: *mut c_void, form: isize);
    fn CFStringGetCString(text: *mut c_void, bytes: *mut c_char, count: isize, encoding: u32) -> u8;
    fn CFRelease(item: Ref);
}

const LATIN: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];
const RUSSIAN: [char; 64] = [
    'Ђ', 'Ѓ', '‚', 'ѓ', '„', '…', '†', '‡', '€', '‰', 'Љ', '‹', 'Њ', 'Ќ', 'Ћ', 'Џ', 'ђ', '‘', '’', '“', '”', '•', '–', '—', '\u{98}', '™', 'љ', '›', 'њ', 'ќ', 'ћ', 'џ', '\u{a0}', 'Ў', 'ў', 'Ј', '¤', 'Ґ', '¦', '§', 'Ё',
    '©', 'Є', '«', '¬', '\u{ad}', '®', 'Ї', '°', '±', 'І', 'і', 'ґ', 'µ', '¶', '·', 'ё', '№', 'є', '»', 'ј', 'Ѕ', 'ѕ', 'ї',
];

pub fn composed(text: &str) -> String {
    if text.is_ascii() {
        return text.to_owned();
    }
    unsafe {
        let given = CFStringCreateWithBytes(null(), text.as_ptr(), text.len() as isize, UTF8, 0);
        if given.is_null() {
            return text.to_owned();
        }
        let copy = CFStringCreateMutableCopy(null(), 0, given);
        CFRelease(given);
        if copy.is_null() {
            return text.to_owned();
        }
        CFStringNormalize(copy, 2);
        let mut bytes = vec![0u8; text.len() * 3 + 16];
        let done = CFStringGetCString(copy, bytes.as_mut_ptr().cast(), bytes.len() as isize, UTF8) != 0;
        CFRelease(copy);
        bytes.truncate(bytes.iter().position(|b| *b == 0).unwrap_or(0));
        String::from_utf8(bytes).ok().filter(|_| done).unwrap_or_else(|| text.to_owned())
    }
}

fn narrow(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|c| match c as u32 {
            n @ (0..=0x7f | 0xa0..=0xff) => Some(n as u8),
            _ => LATIN.iter().position(|l| *l == c).map(|n| 0x80 + n as u8),
        })
        .collect()
}

fn russian(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&b| match b {
            0..=0x7f => char::from(b),
            0x80..=0xbf => RUSSIAN[usize::from(b) - 0x80],
            _ => char::from_u32(0x410 + u32::from(b) - 0xc0).unwrap_or('?'),
        })
        .collect()
}

fn entities(text: &str) -> String {
    const KNOWN: [(&str, &str); 8] = [("&quot;", "\""), ("&#39;", "'"), ("&#039;", "'"), ("&apos;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " "), ("&amp;", "&")];
    if !text.contains('&') {
        return text.to_owned();
    }
    KNOWN.iter().fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
}

pub fn mend(text: &str) -> String {
    let mut text = entities(&composed(text));
    for _ in 0..2 {
        if text.is_ascii() {
            break;
        }
        let Some(bytes) = narrow(&text) else { break };
        let Ok(found) = String::from_utf8(bytes) else { break };
        text = found;
    }
    if let Some(bytes) = narrow(&text).filter(|_| !text.is_ascii()) {
        let high = bytes.iter().filter(|b| **b >= 0xc0).count();
        let letters = bytes.iter().filter(|b| **b >= 0xc0 || b.is_ascii_alphabetic()).count();
        let runs = bytes.split(|b| *b < 0xc0).map(<[u8]>::len).max().unwrap_or(0);
        if high >= 4 && runs >= 3 && high * 10 >= letters * 8 {
            text = russian(&bytes);
        }
    }
    let text: String = text.chars().map(|c| if c.is_control() || matches!(c, '\u{a0}' | '\u{200b}' | '\u{feff}') { ' ' } else { c }).collect();
    let text = if !text.contains(' ') && text.contains('_') { text.replace('_', " ") } else { text.replace("_-_", " - ") };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
