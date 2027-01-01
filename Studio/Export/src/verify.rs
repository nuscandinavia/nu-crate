use crate::{audio::Ready, lists, look, mirror::pictures, Result};
use ::stick::{
    anlz::File as Sheet,
    look::tidy,
    model::{Cue, Library, List, Look, Song},
    one,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Component, Path},
    sync::Arc,
};

fn looks(found: &Look, wanted: &Look) -> bool {
    tidy(&found.menus) == tidy(&wanted.menus)
        && tidy(&found.sorts) == tidy(&wanted.sorts)
        && (found.column, found.background, &found.name, &found.colors) == (wanted.column, wanted.background, &wanted.name, &wanted.colors)
}

fn sketch(cues: &[Cue]) -> Vec<(u32, u32, Option<u32>, u8, String)> {
    let mut out = cues.iter().map(|cue| (cue.slot(), cue.at, cue.end, if cue.plain() { cue.shade } else { cue.code }, cue.note.clone())).collect::<Vec<_>>();
    out.sort();
    out
}

fn sheets(root: &Path, ready: &Ready, song: &Song) -> Result<()> {
    let place = Path::new(song.analysis.trim_start_matches('/'));
    if !place.starts_with("PIONEER/USBANLZ") || place.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Invalid output analysis path".into());
    }
    let read = |kind: &str| fs::read(root.join(look::sibling(&song.analysis, kind)));
    let (dat, ext, two) = (read("DAT")?, read("EXT")?, read("2EX")?);
    let (dat, ext, two) = (Sheet::read(&dat)?, Sheet::read(&ext)?, Sheet::read(&two)?);
    let first = ready.trio()?.ok_or("Missing grid source")?;
    if dat.path().as_deref() != Some(&song.path)
        || dat.beats() != Sheet::read(&first.dat)?.beats()
        || dat.part(b"PWAV").is_none()
        || ext.part(b"PWV5").is_none()
        || two.part(b"PWV7").is_none()
    {
        return Err("Waveform, grid or audio link mismatch".into());
    }
    if let Some(cues) = &ready.song.cues {
        if sketch(&ext.strict_cues().ok_or("Unreadable cues")?) != sketch(cues) {
            return Err("Cue time, color, loop or comment mismatch".into());
        }
    }
    Ok(())
}

fn ordered(cues: &[Cue]) -> Vec<Cue> {
    let mut out = cues.iter().map(|cue| Cue { shade: 0, ..cue.clone() }).collect::<Vec<_>>();
    out.sort_by_key(|cue| (cue.kind, cue.at));
    out
}

fn words(found: &Song, wanted: &Song) -> bool {
    let named = |song: &Song| [&song.title, &song.artist, &song.album, &song.genre, &song.label, &song.key, &song.comment].map(Clone::clone);
    named(found) == named(wanted)
        && (found.rating, found.color, found.tempo, found.year, found.track, found.disc) == (wanted.rating, wanted.color, wanted.tempo, wanted.year, wanted.track, wanted.disc)
}

fn marks(song: &Song) -> BTreeSet<u32> {
    song.tags.iter().copied().collect()
}

fn by_content(library: &Library) -> BTreeMap<u64, &Song> {
    library.songs.iter().map(|song| (song.content, song)).collect()
}

pub fn check(root: &Path, songs: &[Arc<Ready>], wanted: &[List], look: &Look, step: &mut dyn FnMut(usize) -> Result<()>) -> Result<BTreeSet<String>> {
    let folder = root.join("PIONEER/rekordbox");
    let old = look::legacy(&fs::read(folder.join("export.pdb"))?, Some(&fs::read(folder.join("exportExt.pdb"))?))?;
    let new = one::read(&folder.join("exportLibrary.db"))?;
    if !looks(&old.look, look) || !looks(&new.library.look, look) {
        return Err("Browse menu readback mismatch".into());
    }
    let contents = songs.iter().map(|ready| ready.song.content).collect::<Vec<_>>();
    lists::verify(wanted, &contents, &old)?;
    lists::verify(wanted, &contents, &new.library)?;
    let mut cues = one::cues(&new.rest);
    let (old_songs, new_songs) = (by_content(&old), by_content(&new.library));
    let mut order = songs.iter().collect::<Vec<_>>();
    order.sort_unstable_by_key(|ready| ready.song.content);
    let mut audio = BTreeSet::new();
    for (at, ready) in order.into_iter().enumerate() {
        step(at)?;
        let wish = &ready.song;
        let first = old_songs.get(&wish.content).ok_or("Missing Device Library track")?;
        let second = new_songs.get(&wish.content).ok_or("Missing OneLibrary track")?;
        if !words(first, wish) || !words(second, wish) || first.path != second.path || first.analysis != second.analysis {
            return Err(format!("{} — playlist order or metadata mismatch", wish.title).into());
        }
        if marks(first) != marks(wish) || marks(second) != marks(wish) {
            return Err("My Tags readback mismatch".into());
        }
        if ordered(&cues.remove(&second.id).unwrap_or_default()) != ordered(wish.cues.as_deref().unwrap_or_default()) {
            return Err(format!("{} — OneLibrary cues differ", wish.title).into());
        }
        sheets(root, ready, first).map_err(|error| format!("{} — {error}", wish.title))?;
        for (library, song) in [(&old, first), (&new.library, second)] {
            let there = library.covers.get(&song.cover).map_or(vec![], |path| pictures(path));
            if there.is_empty() != ready.cover.is_none() || !there.iter().all(|path| root.join(path).is_file()) {
                return Err(format!("{} — cover mismatch", wish.title).into());
            }
        }
        audio.insert(first.path.clone());
    }
    if !cues.is_empty() {
        return Err("Unlinked cue".into());
    }
    Ok(audio)
}
