use super::fields::Kind;

const TEXT: usize = 96;
pub const BODY: usize = TEXT + 8;
pub const LIMIT: u64 = 1024;

pub fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 { crc << 1 } else { (crc << 1) ^ 0x1021 };
        }
        crc
    })
}

fn sum(bytes: &[u8], kind: Kind, whole: bool) -> [u8; 2] {
    crc(&bytes[if whole { 0 } else { BODY }..BODY + kind.body]).to_le_bytes()
}

pub fn sealed(bytes: &[u8], kind: Kind) -> Option<bool> {
    let end = BODY + kind.body;
    if bytes.len() != end + 4 || bytes[..4] != (TEXT as u32).to_le_bytes() || bytes[TEXT + 4..BODY] != (kind.body as u32).to_le_bytes() {
        return None;
    }
    [kind.whole, !kind.whole].into_iter().find(|&whole| bytes[end..end + 2] == sum(bytes, kind, whole))
}

pub fn usual(kind: Kind) -> Vec<u8> {
    let mut out = (TEXT as u32).to_le_bytes().to_vec();
    for text in [kind.brand, "rekordbox", kind.version] {
        let mut field = [0_u8; 32];
        field[..text.len()].copy_from_slice(text.as_bytes());
        out.extend_from_slice(&field);
    }
    out.extend_from_slice(&(kind.body as u32).to_le_bytes());
    out.extend_from_slice(kind.usual);
    out.resize(BODY + kind.body + 4, 0);
    seal(&mut out, kind, kind.whole);
    out
}

pub fn seal(bytes: &mut [u8], kind: Kind, whole: bool) {
    let sum = sum(bytes, kind, whole);
    bytes[BODY + kind.body..BODY + kind.body + 2].copy_from_slice(&sum);
}

pub fn text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn bytes(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || text.len() % 2 != 0 || text.len() as u64 > 2 * LIMIT {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok()).collect()
}
