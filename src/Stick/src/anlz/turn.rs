use super::{
    cues::lists,
    file::{u16_at, u32_at, File, Part},
    fresh::{no_index, path},
    grid,
};
use crate::model::{Beat, Cue, Result, Trio};

#[derive(Clone, Copy, Debug, Default)]
pub struct Change<'a> {
    pub path: &'a str,
    pub cues: Option<&'a [Cue]>,
    pub beats: Option<&'a [Beat]>,
    pub converted: bool,
    pub seek: Option<&'a [u8]>,
}

const PAD: [u8; 19] = [0xcb, 0xe1, 0xee, 0xfa, 0xe5, 0xee, 0xad, 0xee, 0xe9, 0xd2, 0xe9, 0xeb, 0xe1, 0xe9, 0xf3, 0xe8, 0xe9, 0xf4, 0xe1];

fn mask(part: &mut Part) {
    let rest = part.rest();
    let (version, size, count) = (u16_at(rest, 0), usize::from(u16_at(rest, 2)), u16_at(rest, 4));
    let Some(body) = rest.get(6..) else { return };
    let plain = version < 2 && size >= 24 && body.len() >= 14 + size * usize::from(count) && (1..=3).contains(&u16_at(body, 0)) && u16_at(body, 6) == 0;
    if plain {
        for (at, byte) in part.rest_mut()[6..].iter_mut().enumerate() {
            *byte ^= PAD[(at + usize::from(version)) % 19].wrapping_add(count as u8);
        }
    }
}

fn waves(part: &mut Part) {
    match &part.tag {
        b"PWAV" if part.body().iter().any(|byte| byte & 31 < 2) => part.body_mut().iter_mut().for_each(|byte| *byte = *byte & 0xe0 | (*byte & 31).max(2)),
        b"PWV2" if part.body().iter().any(|byte| !(1..=15).contains(byte)) => part.body_mut().iter_mut().for_each(|byte| *byte = (*byte & 31).clamp(1, 15)),
        b"PWV4" => {
            let head = part.head();
            if head.len() == 12 && u32_at(head, 0) == 6 && u32_at(head, 4) as usize * 6 == part.body().len() {
                for column in part.body_mut().chunks_exact_mut(6) {
                    (column[1], column[2]) = (255, 127);
                }
            }
        }
        _ => {}
    }
}

fn given(file: &mut File<'_>, cues: &[Cue], modern: bool) {
    let listed = |part: &Part| part.is(b"PCOB") || part.is(b"PCO2");
    let at = file.parts.iter().position(listed);
    file.parts.retain(|part| !listed(part));
    let at = at.unwrap_or(file.parts.len());
    file.parts.splice(at..at, lists(cues, modern));
}

fn begin<'a>(bytes: &'a [u8], change: &Change) -> Result<File<'a>> {
    let mut file = File::read(bytes)?;
    file.parts.retain(|part| !part.is(b"PPTH"));
    file.parts.insert(0, path(change.path));
    for part in &mut file.parts {
        waves(part);
        if part.is(b"PSSI") {
            mask(part);
        }
    }
    Ok(file)
}

pub fn turn(from: &Trio, change: &Change) -> Result<Trio> {
    let mut dat = begin(&from.dat, change)?;
    let mut ext = begin(&from.ext, change)?;
    let two = begin(&from.two, change)?;
    if change.converted || dat.find(b"PVBR").is_none() {
        dat.parts.retain(|part| !part.is(b"PVBR"));
        dat.parts.insert(1, no_index());
    }
    if let Some(beats) = change.beats {
        let old = dat.beats().unwrap_or_default();
        dat.parts.iter_mut().filter(|part| part.is(b"PQTZ")).for_each(|part| *part = grid::plain(beats));
        ext.parts.iter_mut().filter(|part| part.is(b"PQT2")).for_each(|part| *part = grid::wide(part, &old, beats));
    }
    if let Some(cues) = change.cues {
        given(&mut dat, cues, false);
        given(&mut ext, cues, true);
    }
    let flac = change.path.len() > 5 && change.path.as_bytes()[change.path.len() - 5..].eq_ignore_ascii_case(b".flac");
    if !flac || change.converted {
        ext.parts.retain(|part| !part.is(b"PVB2"));
    } else if let (None, Some(table)) = (ext.find(b"PVB2"), change.seek) {
        ext.parts.push(Part::new(b"PVB2", &table[..20], &table[20..]));
    }
    Ok(Trio { dat: dat.bytes(), ext: ext.bytes(), two: two.bytes() })
}

#[cfg(test)]
mod tests {
    use super::super::file::words;
    use super::*;

    fn trio(more: Vec<Part>) -> Trio {
        let part = |tag: &[u8; 4], body: &[u8]| Part::new(tag, &[0; 4], body);
        let bytes = |parts: Vec<Part>| File::new(parts).bytes();
        let mut ext = vec![part(b"PPTH", &[0; 2]), part(b"PCOB", &[]), Part::new(b"PWV4", &words(&[6, 2, 0]), &[9; 12]), part(b"PCO2", &[])];
        ext.extend(more);
        Trio { dat: bytes(vec![part(b"XXXX", &[1]), part(b"PPTH", &[0; 2]), part(b"PWAV", &[0x20, 0xff]), part(b"PWV2", &[0, 16, 33])]), ext: bytes(ext), two: bytes(vec![]) }
    }

    fn song(version: u16, mood: u16) -> Part<'static> {
        let mut head: Vec<u8> = [version, 24, 1].into_iter().flat_map(u16::to_be_bytes).collect();
        head.extend(mood.to_be_bytes());
        head.extend([0; 12]);
        head.extend([5; 24]);
        Part::new(b"PSSI", &[], &head)
    }

    #[test]
    fn ex_1_to_ex_8_a_change_can_be_made_twice() {
        let from = trio(vec![song(1, 2), Part::new(b"PVB2", &[0; 20], &[1])]);
        let cues = [Cue { kind: 1, at: 5, ..Cue::default() }];
        let change = Change { path: "/Contents/a.wav", cues: Some(&cues), ..Change::default() };
        let once = turn(&from, &change).unwrap();
        assert_eq!(turn(&once, &change).unwrap(), once);
        let tags = |bytes: &[u8]| File::read(bytes).unwrap().parts.iter().map(|part| String::from_utf8_lossy(&part.tag).into_owned()).collect::<Vec<_>>();
        assert_eq!(tags(&once.dat), ["PPTH", "PVBR", "XXXX", "PWAV", "PWV2", "PCOB", "PCOB"]);
        assert_eq!(tags(&once.ext), ["PPTH", "PCOB", "PCOB", "PCO2", "PCO2", "PWV4", "PSSI"]);
        assert_eq!(tags(&once.two), ["PPTH"]);
        let dat = File::read(&once.dat).unwrap();
        assert_eq!((dat.part(b"PWAV").unwrap(), dat.part(b"PWV2").unwrap()), (&[0x22, 0xff][..], &[1, 15, 1][..]));
        let ext = File::read(&once.ext).unwrap();
        assert_eq!(ext.part(b"PWV4").unwrap()[..6], [9, 255, 127, 9, 9, 9]);
        assert_ne!(ext.find(b"PSSI"), File::read(&from.ext).unwrap().find(b"PSSI"));
    }

    #[test]
    fn an_33_only_what_is_plain_is_masked() {
        for part in [song(2, 2), song(1, 9), song(0, 0)] {
            let mut next = part.clone();
            mask(&mut next);
            assert_eq!(next, part);
        }
        let mut next = song(0, 3);
        mask(&mut next);
        assert_ne!(next, song(0, 3));
    }

    #[test]
    fn ex_7_the_table_of_a_flac() {
        let table = [1; 60];
        let change = Change { path: "/Contents/a.FLAC", seek: Some(&table), ..Change::default() };
        let once = turn(&trio(vec![]), &change).unwrap();
        let ext = File::read(&once.ext).unwrap();
        assert_eq!(ext.parts.last().map(|part| (part.head().len(), part.body().len())), Some((20, 40)));
        assert_eq!(turn(&once, &Change { seek: None, ..change }).unwrap(), once);
        let gone = turn(&once, &Change { converted: true, ..change }).unwrap();
        assert!(File::read(&gone.ext).unwrap().find(b"PVB2").is_none());
    }
}
