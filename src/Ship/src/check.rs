use crate::{
    files, read,
    words::{listed, owner, songs, Word, Words},
    Result,
};
use std::{collections::BTreeSet, path::Path};

fn unsigned(mut bytes: Vec<u8>) -> Vec<u8> {
    let number = |at: usize| bytes.get(at..at + 4).map(|four| u32::from_le_bytes(four.try_into().unwrap()) as usize);
    let mut found = None;
    if number(0) == Some(0xFEED_FACF) {
        let mut at = 32;
        for _ in 0..number(16).unwrap_or(0) {
            let (Some(kind), Some(long)) = (number(at), number(at + 4).filter(|long| *long >= 8)) else { break };
            if kind == 0x1D {
                found = number(at + 8).zip(number(at + 12)).map(|(from, size)| from..from + size);
            }
            at += long;
        }
    }
    if let Some(part) = found.and_then(|part| bytes.get_mut(part)) {
        part.fill(0);
    }
    bytes
}

pub fn run(app: &Path, rest: &[&str]) -> Result<()> {
    let mut all = owner();
    let mut rest = rest;
    if let ["--words", file, more @ ..] = rest {
        all.extend(listed(Path::new(file))?);
        rest = more;
    }
    let own = all.len();
    for file in rest {
        all.extend(songs(Path::new(file))?);
    }
    let mut known = BTreeSet::new();
    all.retain(|word: &Word| known.insert(word.text.clone()));
    println!("{own} words about this Mac, {} from the library", all.len().saturating_sub(own));
    let words = Words::new(all);
    let (mut hits, mut size) = (0, 0u64);
    let mut kinds = BTreeSet::new();
    for file in files(app)? {
        let name = file.strip_prefix(app).unwrap_or(&file).display().to_string();
        let bytes = if file.is_symlink() {
            let to = std::fs::read_link(&file).map_err(|e| e.to_string())?;
            if to.is_absolute() {
                println!("{name}: link out of the app");
                hits += 1;
            }
            to.to_string_lossy().into_owned().into_bytes()
        } else {
            unsigned(read(&file)?)
        };
        size += bytes.len() as u64;
        for (n, at) in words.find(&bytes).into_iter().chain(words.find(name.as_bytes())) {
            let word = &words.all[n];
            hits += 1;
            kinds.insert(word.kind.as_str());
            let line = 1 + bytes[..at.min(bytes.len())].iter().filter(|b| **b == b'\n').count();
            println!("{name}:{line}: private information");
        }
    }
    println!("{:.1} MB read", size as f64 / 1e6);
    if hits > 0 {
        return Err(format!("{hits} private matches in {} categories", kinds.len()));
    }
    println!("Nothing personal found");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_signature_of_a_program_is_left_out() {
        let mut program = vec![0u8; 64];
        program[..4].copy_from_slice(&0xFEED_FACFu32.to_le_bytes());
        program[16..20].copy_from_slice(&2u32.to_le_bytes());
        for (n, value) in [0x19u32, 8, 0x1D, 16, 64, 6].into_iter().enumerate() {
            program[32 + n * 4..36 + n * 4].copy_from_slice(&value.to_le_bytes());
        }
        program.extend(b"signed kept");
        let done = unsigned(program.clone());
        assert_eq!(&done[64..], b"\0\0\0\0\0\0 kept");
        assert_eq!(done[..64], program[..64]);
        assert_eq!(unsigned(b"signed kept".to_vec()), b"signed kept");
        program.truncate(66);
        assert_eq!(unsigned(program.clone()), program);
        assert_eq!(unsigned(program[..40].to_vec()), program[..40]);
    }
}
