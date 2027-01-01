use super::{
    cues::lists,
    file::{words, File, Part},
    grid,
};
use crate::model::{Beat, Trio, Waves};

pub fn path(text: &str) -> Part<'static> {
    let body: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect();
    Part::new(b"PPTH", &words(&[body.len() as u32]), &body)
}

pub fn no_index() -> Part<'static> {
    Part::new(b"PVBR", &[0; 4], &[0; 1604])
}

fn wave(tag: &[u8; 4], head: &[u32], body: &[u8]) -> Part<'static> {
    Part::new(tag, &words(head), body)
}

pub fn fresh(name: &str, beats: &[Beat], waves: &Waves) -> Trio {
    let columns = |bytes: &[u8], size: u32| bytes.len() as u32 / size;
    let mut dat = vec![
        path(name),
        no_index(),
        grid::plain(beats),
        wave(b"PWAV", &[waves.pwav.len() as u32, 0x0001_0000], &waves.pwav),
        wave(b"PWV2", &[waves.pwv2.len() as u32, 0x0001_0000], &waves.pwv2),
    ];
    dat.extend(lists(&[], false));
    let mut ext = vec![path(name), wave(b"PWV3", &[1, columns(&waves.pwv3, 1), 0x0096_0000], &waves.pwv3)];
    ext.extend(lists(&[], true));
    ext.push(wave(b"PWV5", &[2, columns(&waves.pwv5, 2), 0x0096_0305], &waves.pwv5));
    ext.push(wave(b"PWV4", &[6, columns(&waves.pwv4, 6), 0], &waves.pwv4));
    let gains: Vec<u8> = waves.gains.into_iter().flat_map(u16::to_be_bytes).collect();
    let two = vec![
        path(name),
        wave(b"PWV7", &[3, columns(&waves.pwv7, 3), 0x0096_0000], &waves.pwv7),
        wave(b"PWV6", &[3, columns(&waves.pwv6, 3)], &waves.pwv6),
        Part::new(b"PWVC", &[0; 2], &gains),
    ];
    Trio { dat: File::new(dat).bytes(), ext: File::new(ext).bytes(), two: File::new(two).bytes() }
}
