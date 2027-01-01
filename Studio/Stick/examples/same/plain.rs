use crate::{
    shop::{rewrite, DAT, ONE},
    side::Side,
};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};
use stick::{
    anlz::{self, Change},
    library,
    model::{Song, Trio},
    names::{fold, turned, Places},
    one::{self, Mode},
};

const KINDS: [&str; 3] = ["DAT", "EXT", "2EX"];

fn songs(side: &Side) -> Option<Vec<Song>> {
    Some(library::read(&fs::read(side.out().join(DAT)).ok()?).ok()?.songs)
}

fn wanted(old: &Song, new: &[Song], source: &str) -> Option<String> {
    let (shelf, name) = old.path.rsplit_once('/')?;
    let marked = name.contains(&format!("-rbx-cdj-{}", old.id)) && name.ends_with(".aiff");
    let taken = new.iter().filter(|song| song.id != old.id).map(|song| fold(&song.path)).collect::<BTreeSet<_>>();
    let plain = Places::default().give("", "", &turned(source, "aiff"), 1).ok()?.audio;
    let stem = plain.rsplit('/').next()?.strip_suffix(".aiff")?;
    let tails = [String::new(), format!("-{}", old.id)].into_iter().chain((1..99).map(|n| format!("-{}-{n}", old.id)));
    tails.map(|tail| format!("{shelf}/{stem}{tail}.aiff")).find(|path| marked && !taken.contains(&fold(path)))
}

fn moved(out: &Path, old: &Song, new: &Song) {
    let [from, to] = [old, new].map(|song| [&song.path, &song.analysis].map(|path| out.join(path.trim_start_matches('/'))));
    fs::rename(&from[0], &to[0]).unwrap();
    let [dat, ext, two] = KINDS.map(|kind| fs::read(from[1].with_extension(kind)).unwrap());
    let made = anlz::turn(&Trio { dat, ext, two }, &Change { path: &new.path, converted: true, ..Change::default() }).unwrap();
    let [away, home] = [&from[1], &to[1]].map(|path| path.parent().unwrap());
    fs::remove_dir_all(away).unwrap();
    let _ = fs::remove_dir(away.parent().unwrap());
    fs::create_dir_all(home).unwrap();
    for (kind, data) in KINDS.iter().zip([made.dat, made.ext, made.two]) {
        fs::write(to[1].with_extension(kind), data).unwrap();
    }
}

pub fn settle(sides: &[Side], order: &Value) -> Result<usize, String> {
    let [a, b] = sides else { return Ok(0) };
    let (Some(old), Some(new)) = (songs(a), songs(b)) else { return Ok(0) };
    let pairs = old.iter().zip(&new).filter(|(old, new)| old.path != new.path).collect::<Vec<_>>();
    for (old, new) in &pairs {
        let track = order["tracks"].as_array().into_iter().flatten().find(|track| track["id"].as_str().and_then(|id| id.parse().ok()) == Some(old.content));
        let source = track.and_then(|track| track["path"].as_str()?.rsplit('/').next()).unwrap_or_default();
        if old.id != new.id || wanted(old, &self::songs(b).unwrap_or_default(), source).as_ref() != Some(&new.path) {
            return Err(format!("a name that nobody wanted:\n{}\n{}", old.path, new.path));
        }
    }
    if pairs.is_empty() {
        return Ok(0);
    }
    pairs.iter().for_each(|(old, new)| moved(&a.out(), old, new));
    let db = one::open(&a.out().join(ONE), Mode::Change).unwrap();
    for (old, new) in &pairs {
        let name = new.path.rsplit('/').next().unwrap();
        db.execute("UPDATE content SET path=?2,fileName=?3,analysisDataFilePath=?4 WHERE content_id=?1 AND path=?5", (old.id, &new.path, name, &new.analysis, &old.path)).unwrap();
    }
    rewrite(a, &|library| {
        for (old, new) in &pairs {
            let song = library.songs.iter_mut().find(|song| song.id == old.id).unwrap();
            (song.path, song.analysis) = (new.path.clone(), new.analysis.clone());
        }
    });
    Ok(pairs.len())
}
