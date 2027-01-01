use crate::model::{broken, Beat, Cue, Result};
use std::borrow::Cow;

const TAIL: [u8; 16] = [0, 0, 0, 1, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0];

pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |part| u32::from_be_bytes([part[0], part[1], part[2], part[3]]))
}

pub fn u16_at(bytes: &[u8], at: usize) -> u16 {
    bytes.get(at..at + 2).map_or(0, |part| u16::from_be_bytes([part[0], part[1]]))
}

pub fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_be_bytes()).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part<'a> {
    pub tag: [u8; 4],
    raw: Cow<'a, [u8]>,
    head: usize,
}

impl<'a> Part<'a> {
    pub fn new(tag: &[u8; 4], head: &[u8], body: &[u8]) -> Self {
        let mut raw = Vec::with_capacity(12 + head.len() + body.len());
        raw.extend(tag);
        raw.extend(words(&[12 + head.len() as u32, (12 + head.len() + body.len()) as u32]));
        raw.extend(head);
        raw.extend(body);
        Self { tag: *tag, raw: Cow::Owned(raw), head: 12 + head.len() }
    }

    pub fn is(&self, tag: &[u8; 4]) -> bool {
        self.tag == *tag
    }

    pub fn head(&self) -> &[u8] {
        &self.raw[12..self.head]
    }

    pub fn body(&self) -> &[u8] {
        &self.raw[self.head..]
    }

    pub fn body_mut(&mut self) -> &mut [u8] {
        &mut self.raw.to_mut()[self.head..]
    }

    pub fn rest(&self) -> &[u8] {
        &self.raw[12..]
    }

    pub fn rest_mut(&mut self) -> &mut [u8] {
        &mut self.raw.to_mut()[12..]
    }

    pub fn raw(&self) -> &[u8] {
        &self.raw
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File<'a> {
    head: Cow<'a, [u8]>,
    pub parts: Vec<Part<'a>>,
}

impl<'a> File<'a> {
    pub fn new(parts: Vec<Part<'a>>) -> Self {
        Self { head: Cow::Borrowed(&TAIL), parts }
    }

    pub fn read(bytes: &'a [u8]) -> Result<Self> {
        const BAD: &str = "The analysis file cannot be read";
        let start = u32_at(bytes, 4) as usize;
        if !bytes.starts_with(b"PMAI") || start < 12 || start > bytes.len() || u32_at(bytes, 8) as usize != bytes.len() {
            return broken(BAD);
        }
        let mut parts = vec![];
        let mut at = start;
        while at < bytes.len() {
            let (head, length) = (u32_at(bytes, at + 4) as usize, u32_at(bytes, at + 8) as usize);
            let raw = at.checked_add(length).and_then(|end| bytes.get(at..end)).filter(|_| head >= 12 && head <= length);
            let Some(raw) = raw else { return broken(BAD) };
            parts.push(Part { tag: [raw[0], raw[1], raw[2], raw[3]], raw: Cow::Borrowed(raw), head });
            at += length;
        }
        Ok(Self { head: Cow::Borrowed(&bytes[12..start]), parts })
    }

    pub fn bytes(&self) -> Vec<u8> {
        let start = 12 + self.head.len();
        let length = start + self.parts.iter().map(|part| part.raw.len()).sum::<usize>();
        let mut out = Vec::with_capacity(length);
        out.extend(b"PMAI");
        out.extend(words(&[start as u32, length as u32]));
        out.extend(&*self.head);
        self.parts.iter().for_each(|part| out.extend(&*part.raw));
        out
    }

    pub fn find(&self, tag: &[u8; 4]) -> Option<&Part<'a>> {
        self.parts.iter().find(|part| part.is(tag))
    }

    pub fn part(&self, tag: &[u8; 4]) -> Option<&[u8]> {
        self.find(tag).map(Part::body)
    }

    pub fn path(&self) -> Option<String> {
        let units: Vec<u16> = self.part(b"PPTH")?.chunks_exact(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).take_while(|unit| *unit != 0).collect();
        String::from_utf16(&units).ok()
    }

    pub fn beats(&self) -> Option<Vec<Beat>> {
        let part = self.find(b"PQTZ")?;
        let count = u32_at(part.head(), 8) as usize;
        let beat = |row: &[u8]| Beat { count: u16_at(row, 0), tempo: u16_at(row, 2), at: u32_at(row, 4) };
        Some(part.body().chunks_exact(8).take(count).map(beat).collect())
    }

    pub fn cues(&self) -> Vec<Cue> {
        if self.modern() { super::cues::new_lists(self, false).unwrap_or_default() } else { self.old_cues() }
    }

    pub fn modern(&self) -> bool {
        self.find(b"PCO2").is_some()
    }

    pub fn old_cues(&self) -> Vec<Cue> {
        super::cues::old_lists(self)
    }

    pub fn strict_cues(&self) -> Option<Vec<Cue>> {
        super::cues::new_lists(self, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_2_to_an_4_a_file_comes_back_as_it_was() {
        let file = File::new(vec![Part::new(b"PPTH", &words(&[4]), &[0, b'a', 0, 0]), Part::new(b"ABCD", &[], &[1, 2, 3])]);
        let bytes = file.bytes();
        let again = File::read(&bytes).unwrap();
        assert_eq!((again.bytes(), again.path().as_deref()), (bytes.clone(), Some("a")));
        for bad in [&bytes[..bytes.len() - 1], &bytes[1..], b"PMAI", &[bytes.clone(), vec![0]].concat()] {
            assert!(File::read(bad).is_err());
        }
        let mut wide = bytes.clone();
        wide[32..36].copy_from_slice(&200_u32.to_be_bytes());
        assert!(File::read(&wide).is_err());
    }
}
