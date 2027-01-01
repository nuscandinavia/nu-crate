use crate::trouble::Res;
use std::ffi::{c_char, c_int, c_void};
use std::io::Read;
use std::path::Path;

#[repr(C)]
struct Sha256 {
    count: [u32; 2],
    hash: [u32; 8],
    wbuf: [u32; 16],
}

extern "C" {
    fn CC_MD5(data: *const c_void, size: u32, out: *mut u8) -> *mut u8;
    fn CC_SHA1(data: *const c_void, size: u32, out: *mut u8) -> *mut u8;
    fn CC_SHA256_Init(state: *mut Sha256) -> c_int;
    fn CC_SHA256_Update(state: *mut Sha256, data: *const c_void, size: u32) -> c_int;
    fn CC_SHA256_Final(out: *mut u8, state: *mut Sha256) -> c_int;
    fn CCKeyDerivationPBKDF(kind: u32, pass: *const c_char, pass_size: usize, salt: *const u8, salt_size: usize, prf: u32, rounds: u32, out: *mut u8, out_size: usize) -> c_int;
}

pub fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes.iter().flat_map(|b| [DIGITS[(b >> 4) as usize] as char, DIGITS[(b & 15) as usize] as char]).collect()
}

pub fn md5(data: &[u8]) -> String {
    let mut out = [0u8; 16];
    unsafe { CC_MD5(data.as_ptr().cast(), data.len() as u32, out.as_mut_ptr()) };
    hex(&out)
}

pub struct Digest(Sha256);

impl Digest {
    pub fn new() -> Self {
        let mut state = Sha256 { count: [0; 2], hash: [0; 8], wbuf: [0; 16] };
        unsafe { CC_SHA256_Init(&mut state) };
        Digest(state)
    }
    pub fn add(&mut self, data: &[u8]) {
        for part in data.chunks(1 << 30) {
            unsafe { CC_SHA256_Update(&mut self.0, part.as_ptr().cast(), part.len() as u32) };
        }
    }
    pub fn done(mut self) -> [u8; 32] {
        let mut out = [0u8; 32];
        unsafe { CC_SHA256_Final(out.as_mut_ptr(), &mut self.0) };
        out
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state = Digest::new();
    state.add(data);
    state.done()
}

pub fn sha256_file(path: &Path) -> Res<String> {
    let mut file = std::fs::File::open(path)?;
    let (mut state, mut part) = (Digest::new(), vec![0u8; 1 << 20]);
    loop {
        let n = file.read(&mut part)?;
        if n == 0 {
            return Ok(hex(&state.done()));
        }
        state.add(&part[..n]);
    }
}

pub fn derived(pass: &str, salt: &[u8], rounds: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    unsafe { CCKeyDerivationPBKDF(2, pass.as_ptr().cast(), pass.len(), salt.as_ptr(), salt.len(), 5, rounds, out.as_mut_ptr(), out.len()) };
    out
}

pub fn chance(out: &mut [u8]) {
    unsafe { libc::arc4random_buf(out.as_mut_ptr().cast(), out.len()) };
}

fn shown(mut raw: [u8; 16], version: u8) -> String {
    raw[6] = raw[6] & 15 | version << 4;
    raw[8] = raw[8] & 63 | 128;
    let text = hex(&raw);
    format!("{}-{}-{}-{}-{}", &text[..8], &text[8..12], &text[12..16], &text[16..20], &text[20..])
}

pub fn uuid4_of(raw: [u8; 16]) -> String {
    shown(raw, 4)
}

pub const URL: [u8; 16] = [0x6b, 0xa7, 0xb8, 0x11, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30, 0xc8];

pub fn uuid5(space: &[u8; 16], name: &str) -> String {
    let text = [space.as_slice(), name.as_bytes()].concat();
    let mut out = [0u8; 20];
    unsafe { CC_SHA1(text.as_ptr().cast(), text.len() as u32, out.as_mut_ptr()) };
    shown(out[..16].try_into().unwrap(), 5)
}

pub fn uuid_bytes(text: &str) -> Option<[u8; 16]> {
    let digits: String = text.trim_start_matches("urn:").trim_start_matches("uuid:").chars().filter(|c| !matches!(c, '-' | '{' | '}')).collect();
    if digits.len() != 32 || !digits.is_ascii() {
        return None;
    }
    let mut out = [0u8; 16];
    for (n, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[2 * n..2 * n + 2], 16).ok()?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_values() {
        assert_eq!(md5(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(uuid5(&uuid_bytes("6ba7b810-9dad-11d1-80b4-00c04fd430c8").unwrap(), "python.org"), "886313e1-3b8a-5372-9b90-0c9aee199e5d");
        assert_eq!(&uuid4_of([0xff; 16])[14..15], "4");
    }
}
