mod common;

use common::sticks;
use std::{fs, path::Path};
use stick::{
    anlz::{self, Change, File},
    model::{Cue, Trio, Waves},
};

fn marked(ext: &File, dat: &File) -> Vec<Cue> {
    let mut cues = ext.strict_cues().unwrap();
    let old = dat.old_cues();
    for cue in cues.iter_mut().filter(|cue| cue.slot() == 0 && cue.end.is_some()) {
        cue.active = old.iter().any(|was| was.active && was.at == cue.at);
        cue.kind = Cue::kind_of(0, cue.active);
    }
    cues
}

#[test]
fn analysis_files_can_be_made_again_from_what_they_say() {
    let (mut sets, mut tables) = (0, 0);
    for folder in sticks("ANLZ0000.DAT").into_iter().filter(|folder| folder.to_str().unwrap().contains("/PIONEER/")) {
        let read = |ext: &str| fs::read(folder.join(format!("ANLZ0000.{ext}"))).unwrap();
        let trio = Trio { dat: read("DAT"), ext: read("EXT"), two: read("2EX") };
        let (dat, ext, two) = (File::read(&trio.dat).unwrap(), File::read(&trio.ext).unwrap(), File::read(&trio.two).unwrap());
        assert_eq!((dat.bytes(), ext.bytes(), two.bytes()), (trio.dat.clone(), trio.ext.clone(), trio.two.clone()));
        let path = dat.path().unwrap();
        assert_eq!(anlz::folder(&path), format!("/PIONEER{}", folder.to_str().unwrap().rsplit_once("/PIONEER").unwrap().1));
        let same = Change { path: &path, ..Change::default() };
        assert_eq!(anlz::turn(&trio, &same).unwrap(), trio);
        let cues = marked(&ext, &dat);
        let high = |list: &[Cue]| list.iter().filter(|cue| cue.slot() > 3).map(|cue| cue.at).collect::<Vec<_>>();
        if high(&ext.old_cues()) != high(&cues) {
            println!("{path} holds lists that differ");
            continue;
        }
        assert!(anlz::turn(&trio, &Change { cues: Some(&cues), ..same }).unwrap() == trio, "{path}");
        let table = Path::new(folder.to_str().unwrap().rsplit_once("/PIONEER").unwrap().0).join(path.trim_start_matches('/'));
        let kept = std::env::var_os("NU_SOUNDS").map(|room| Path::new(&room).join(path.rsplit('/').next().unwrap()));
        let table = if table.is_file() { table } else { kept.unwrap_or(table) };
        let table = if path.ends_with(".flac") && table.is_file() { anlz::seek(&table).unwrap() } else { None };
        tables += usize::from(table.is_some());
        if ext.find(b"PSSI").is_some() || ext.find(b"PVB2").is_some() && table.is_none() {
            continue;
        }
        let part = |file: &File, tag: &[u8; 4]| file.part(tag).unwrap().to_vec();
        let gains: Vec<u16> = part(&two, b"PWVC").chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
        let waves = Waves {
            pwav: part(&dat, b"PWAV"),
            pwv2: part(&dat, b"PWV2"),
            pwv3: part(&ext, b"PWV3"),
            pwv4: part(&ext, b"PWV4"),
            pwv5: part(&ext, b"PWV5"),
            pwv6: part(&two, b"PWV6"),
            pwv7: part(&two, b"PWV7"),
            gains: [gains[0], gains[1], gains[2]],
        };
        let first = anlz::fresh("?/a", &dat.beats().unwrap(), &waves);
        let made = anlz::turn(&first, &Change { cues: Some(&cues), seek: table.as_deref(), ..same }).unwrap();
        assert!(made == trio, "{} {path}", folder.display());
        sets += 1;
    }
    println!("{sets} sets made again, {tables} tables");
}
