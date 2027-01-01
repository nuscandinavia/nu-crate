use super::{inside, sheet_files};
use crate::{
    anlz::File as Sheet,
    files::{Phase, Step, Watch},
    library,
    look::tidy,
    model::{broken, Cue, Fault, Library, Look, People, Result, Song, Tag},
    names::{analysis_folder, fold},
    one,
    work::each,
};
use std::{collections::{BTreeMap, HashMap, HashSet}, fs, path::Path};

fn same<T: PartialEq>(found: &T, wanted: &T, what: impl std::fmt::Display) -> Result<()> {
    if found == wanted { Ok(()) } else { broken(format!("{what} did not verify")) }
}

fn sorted_tags(song: &Song) -> Vec<u32> {
    let mut tags = song.tags.clone();
    tags.sort_unstable();
    tags.dedup();
    tags
}

fn in_main(song: &Song) -> Song {
    let added = if song.added.is_empty() { &song.created } else { &song.added };
    Song { subtitle: String::new(), people: People::default(), converted: false, cues: None, added: added.clone(), tags: sorted_tags(song), ..song.clone() }
}

fn in_one(song: &Song) -> Song {
    let mut cues: Vec<Cue> = song.cues.iter().flatten().map(|cue| Cue { shade: 0, ..cue.clone() }).collect();
    cues.sort_by_key(|cue| (cue.kind, cue.at));
    let bitrate = if song.converted { 0 } else { song.bitrate };
    Song { converted: false, bitrate, tags: sorted_tags(song), cues: Some(cues), subtitle: song.subtitle.trim().to_owned(), ..song.clone() }
}

fn shelves(found: &Library, wanted: &Library, owned: bool, view: fn(&Song) -> Song) -> Result<()> {
    let songs: HashMap<u32, &Song> = found.songs.iter().map(|song| (song.id, song)).collect();
    same(&songs.len(), &wanted.songs.len(), "The number of songs")?;
    for song in &wanted.songs {
        let there = songs.get(&song.id).map(|song| view(song));
        same(&there, &Some(view(song)), &song.title)?;
    }
    let lists = |library: &Library| {
        let mut lists = library.lists.clone();
        lists.sort_unstable_by_key(|list| list.id);
        lists
    };
    same(&lists(found), &lists(wanted), "The playlists")?;
    same(&found.covers, &wanted.covers, "The covers")?;
    let look = |look: &Look| Look { menus: tidy(&look.menus), sorts: tidy(&look.sorts), ..look.clone() };
    same(&look(&found.look), &look(&wanted.look), "The menus")?;
    if owned { same(&found.owner, &wanted.owner, "The library number") } else { Ok(()) }
}

fn tagged(mut found: Library, tags: &library::Tags) -> Library {
    let mut marks: HashMap<u32, Vec<u32>> = HashMap::new();
    tags.songs.iter().for_each(|(song, tag)| marks.entry(*song).or_default().push(*tag));
    found.songs.iter_mut().for_each(|song| song.tags = marks.remove(&song.id).unwrap_or_default());
    found
}

fn sheets_there(stage: &Path, song: &Song) -> Result<()> {
    let wrong = || Fault::Unreadable(format!("The analysis of {} did not verify", song.title));
    let folder = song.analysis.rsplit_once('/').map_or("", |(folder, _)| folder);
    let [dat, ext, two] = sheet_files(folder).map(|path| fs::read(inside(stage, &path)));
    let (dat, ext, two) = (dat?, ext?, two?);
    let [dat, ext, two] = [&dat, &ext, &two].map(|bytes| Sheet::read(bytes));
    let (dat, ext, two) = (dat?, ext?, two?);
    let named = [&dat, &ext, &two].iter().all(|file| file.path().as_deref() == Some(song.path.as_str()));
    let waved = dat.part(b"PWAV").is_some() && ext.part(b"PWV5").is_some() && two.part(b"PWV7").is_some();
    let cued = song.cues.as_ref().is_none_or(|cues| ext.strict_cues().is_some_and(|found| found.len() == cues.len()));
    if named && waved && cued && dat.beats().is_some_and(|beats| !beats.is_empty()) { Ok(()) } else { Err(wrong()) }
}

pub fn check(stage: &Path, library: &Library, watch: &dyn Watch) -> Result<()> {
    let base = |name: &str| stage.join("PIONEER/rekordbox").join(name);
    let known: HashSet<u32> = library.tags.iter().map(|tag| tag.id).collect();
    let mut wanted = library.clone();
    wanted.songs.iter_mut().for_each(|song| song.tags.retain(|tag| known.contains(tag)));
    let mut keys = HashSet::with_capacity(library.songs.len());
    for song in &library.songs {
        if !keys.insert(fold(&song.path)) || !song.analysis.starts_with(&analysis_folder(&song.path)) {
            return broken(format!("The place of {} did not verify", song.title));
        }
    }
    std::thread::scope(|scope| {
        let one = scope.spawn(|| -> Result<Library> {
            let mut found = one::read(&base("exportLibrary.db"))?;
            let mut cues = one::cues(&found.rest);
            found.library.songs.iter_mut().for_each(|song| song.cues = cues.remove(&song.id));
            Ok(found.library)
        });
        let tags = library::tags(&fs::read(base("exportExt.pdb"))?)?;
        shelves(&tagged(library::read(&fs::read(base("export.pdb"))?)?, &tags), &wanted, false, in_main)?;
        same(&tags.owner, &wanted.owner, "The library number")?;
        let one = one.join().map_err(|_| Fault::Unreadable("The library could not be read".into()))??;
        shelves(&one, &wanted, true, in_one)?;
        let tags = |tags: &[Tag]| tags.iter().map(|tag| (tag.id, (tag.parent, tag.name.clone(), tag.group))).collect::<BTreeMap<_, _>>();
        same(&tags(&one.tags), &tags(&wanted.tags), "The tags")
    })?;
    each(library.songs.len(), watch, &|at, watch| {
        watch.check()?;
        let song = &library.songs[at];
        let held = fs::symlink_metadata(inside(stage, &song.path))?;
        if !held.is_file() || held.len() != u64::from(song.size) {
            return broken(format!("The sound of {} did not verify", song.title));
        }
        sheets_there(stage, song)?;
        watch.step(Step { phase: Phase::Verifying, song: at, done: 1, total: 1 });
        Ok(())
    })?;
    Ok(())
}
