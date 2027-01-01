use crate::{read, Result};
use std::path::Path;

const PLACE: &str = "/var/empty";

pub fn covered(bytes: &mut [u8], word: &[u8]) -> usize {
    let cover: Vec<u8> = PLACE.bytes().chain(std::iter::repeat(b'/')).take(word.len()).collect();
    let (mut at, mut count) = (0, 0);
    while at + word.len() <= bytes.len() {
        if &bytes[at..at + word.len()] == word {
            bytes[at..at + word.len()].copy_from_slice(&cover);
            at += word.len();
            count += 1;
        } else {
            at += 1;
        }
    }
    count
}

pub fn all(word: &str, files: &[&str]) -> Result<()> {
    if !word.starts_with('/') || word.len() < 4 {
        return Err("The path to hide is too short".into());
    }
    for name in files {
        let path = Path::new(name);
        let mut bytes = read(path)?;
        let count = covered(&mut bytes, word.as_bytes());
        if count > 0 {
            std::fs::write(path, bytes).map_err(|e| format!("{name}: {e}"))?;
        }
        println!("{count} build paths covered in {}", path.file_name().unwrap_or_default().to_string_lossy());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_keeps_its_length() {
        let mut bytes = b"x\0/Users/some.one/work/lib/a\0y".to_vec();
        let size = bytes.len();
        assert_eq!(covered(&mut bytes, b"/Users/some.one/work"), 1);
        assert_eq!(bytes.len(), size);
        assert_eq!(&bytes, b"x\0/var/empty///////////lib/a\0y".get(..size).unwrap_or(&[]));
    }
}
