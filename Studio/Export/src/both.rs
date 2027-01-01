use crate::{look::fold, Result};
use ::stick::model::{Library, List, Names, Session, Song};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Default)]
pub struct Both {
    pub library: Library,
    pub crossed: bool,
}

fn next(ids: impl Iterator<Item = u32>) -> u32 {
    ids.max().unwrap_or(0).saturating_add(1)
}

fn turned(old: &Library, new: &Library) -> (HashMap<u32, u32>, bool) {
    let paths = new.songs.iter().map(|song| (fold(&song.path), song.id)).collect::<HashMap<_, _>>();
    let ids = new.songs.iter().map(|song| song.id).collect::<HashSet<_>>();
    let mut free = next(old.songs.iter().chain(&new.songs).map(|song| song.id));
    let mut out = HashMap::new();
    let mut crossed = false;
    for song in &old.songs {
        let id = match paths.get(&fold(&song.path)) {
            Some(id) => *id,
            None if !ids.contains(&song.id) => song.id,
            None => {
                free += 1;
                free - 1
            }
        };
        crossed |= id != song.id;
        out.insert(song.id, id);
    }
    (out, crossed)
}

fn sessions(old: &[Session], new: &[Session], turn: impl Fn(u32) -> u32) -> Vec<Session> {
    let mut out = new.to_vec();
    let mut taken = new.iter().map(|session| session.id).collect::<HashSet<_>>();
    let mut free = next(old.iter().chain(new).map(|session| session.id));
    let mut moved = HashMap::new();
    let mut added = vec![];
    for session in old {
        let songs = session.songs.iter().map(|id| turn(*id)).collect::<Vec<_>>();
        if let Some(same) = new.iter().find(|own| own.name == session.name && own.folder == session.folder && own.songs == songs) {
            moved.insert(session.id, same.id);
            continue;
        }
        let id = if taken.insert(session.id) {
            session.id
        } else {
            free += 1;
            free - 1
        };
        moved.insert(session.id, id);
        added.push(Session { id, order: session.id.into(), songs, ..session.clone() });
    }
    for session in &mut added {
        session.parent = moved.get(&session.parent).copied().unwrap_or(0);
    }
    out.extend(added);
    out
}

fn sorted(lists: &[List]) -> Vec<List> {
    let mut out = lists.to_vec();
    out.sort_by_key(|list| (list.parent, list.order, list.id));
    out
}

fn ranks(lists: &[List]) -> HashMap<u32, usize> {
    let mut count = HashMap::new();
    let rank = |list: &List| {
        let next = count.entry(list.parent).or_insert(0);
        *next += 1;
        (list.id, *next)
    };
    lists.iter().map(rank).collect()
}

pub fn both(old: Option<&Library>, new: Option<&Library>) -> Result<Both> {
    let (old, new) = match (old, new) {
        (Some(old), Some(new)) => (old, new),
        (one, other) => {
            let mut library = one.or(other).cloned().unwrap_or_default();
            library.lists = sorted(&library.lists);
            library.songs.sort_by_key(|song| song.id);
            library.names = Names::default();
            if other.is_none() {
                library.sessions.iter_mut().for_each(|session| session.order = session.id.into());
                library.songs.iter_mut().for_each(|song| (song.owner, song.content) = (0, 0));
            }
            return Ok(Both { library, crossed: false });
        }
    };
    let (ids, crossed) = turned(old, new);
    let turn = |id: u32| ids.get(&id).copied().unwrap_or(id);
    let mut library = Library { lists: sorted(&new.lists), names: Names::default(), ..new.clone() };
    let mut covers = library.covers.iter().map(|(id, path)| (path.clone(), *id)).collect::<BTreeMap<_, _>>();
    let there = new.songs.iter().map(|song| song.id).collect::<HashSet<_>>();
    let mut alone = old.songs.iter().map(|song| (turn(song.id), song)).filter(|(id, _)| !there.contains(id)).collect::<Vec<_>>();
    alone.sort_unstable_by_key(|(id, _)| *id);
    for (id, song) in alone {
        let mut song = Song { id, ..song.clone() };
        if let Some(path) = old.covers.get(&song.cover) {
            let next = if library.covers.contains_key(&song.cover) { next(library.covers.keys().copied()) } else { song.cover };
            song.cover = *covers.entry(path.clone()).or_insert(next);
            library.covers.insert(song.cover, path.clone());
        }
        if !crossed {
            (song.owner, song.content) = (0, 0);
        }
        library.songs.push(song);
    }
    let mut places = ranks(&sorted(&old.lists));
    places.extend(ranks(&library.lists));
    let known = new.lists.iter().map(|list| (list.id, list)).collect::<BTreeMap<_, _>>();
    for list in sorted(&old.lists) {
        let songs = list.songs.iter().map(|id| turn(*id)).collect::<Vec<_>>();
        match known.get(&list.id) {
            None => library.lists.push(List { songs, ..list }),
            Some(same) if crossed && (&same.name, same.folder, same.parent, &same.songs) != (&list.name, list.folder, list.parent, &songs) => {
                return Err(format!("The two libraries on this USB do not match. Open it in Rekordbox once. The playlist {} is different in them", list.name).into());
            }
            Some(_) => {}
        }
    }
    library.lists.sort_by_key(|list| (list.parent, places.get(&list.id).copied(), list.id));
    library.sessions = sessions(&old.sessions, &new.sessions, turn);
    Ok(Both { library, crossed })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: u32, name: &str) -> Song {
        Song { id, path: format!("/Contents/{name}.wav"), content: u64::from(id) + 100, owner: 7, ..Song::default() }
    }

    fn list(id: u32, songs: &[u32]) -> List {
        List { id, name: format!("List {id}"), songs: songs.to_vec(), ..List::default() }
    }

    fn played(id: u32, name: &str, songs: &[u32]) -> Session {
        Session { id, order: 50, name: name.into(), songs: songs.to_vec(), ..Session::default() }
    }

    #[test]
    fn ol_70_what_only_the_old_library_has_joins() {
        let new = Library { songs: vec![song(1, "a"), song(2, "b")], lists: vec![list(8, &[2, 1])], sessions: vec![played(1, "H1", &[1]), played(9, "H2", &[2])], ..Library::default() };
        let old = Library { songs: vec![song(2, "b"), song(3, "c")], lists: vec![list(5, &[3]), list(8, &[2])], sessions: vec![played(1, "H1", &[2]), played(4, "H2", &[2]), played(6, "H3", &[3, 3])], ..Library::default() };
        let both = both(Some(&old), Some(&new)).unwrap();
        assert!(!both.crossed);
        assert_eq!(both.library.songs.iter().map(|song| (song.id, song.owner, song.content)).collect::<Vec<_>>(), [(1, 7, 101), (2, 7, 102), (3, 0, 0)]);
        assert_eq!(both.library.lists.iter().map(|list| (list.id, list.songs.clone())).collect::<Vec<_>>(), [(5, vec![3]), (8, vec![2, 1])]);
        assert_eq!(both.library.sessions.iter().map(|session| (session.id, session.order, session.name.as_str())).collect::<Vec<_>>(), [(1, 50, "H1"), (9, 50, "H2"), (10, 1, "H1"), (6, 6, "H3")]);
    }

    #[test]
    fn a_list_of_only_one_library_keeps_its_place() {
        let at = |id: u32, parent: u32, order: u32| List { parent, order, ..list(id, &[]) };
        let new = Library { lists: vec![at(4, 0, 0), at(8, 0, 0), at(10, 0, 1), at(90, 0, 1), at(9, 8, 0), at(40, 8, 5)], ..Library::default() };
        let old = Library { lists: vec![at(8, 0, 0), at(5, 0, 0), at(10, 0, 1), at(3, 0, 1), at(77, 0, 1), at(9, 8, 2), at(50, 8, 3), at(30, 8, 4)], ..Library::default() };
        let found = both(Some(&old), Some(&new)).unwrap().library.lists;
        assert_eq!(found.iter().map(|list| list.id).collect::<Vec<_>>(), [4, 5, 8, 3, 10, 90, 77, 9, 40, 50, 30]);
    }

    #[test]
    fn ol_71_a_song_with_two_numbers_keeps_that_of_the_new_library() {
        let new = Library { songs: vec![song(1, "a"), song(2, "b")], lists: vec![list(8, &[1, 2])], ..Library::default() };
        let mut old = Library { songs: vec![song(2, "A"), song(1, "c"), song(12, "b")], lists: vec![list(8, &[2, 12]), list(40, &[1, 2])], sessions: vec![played(3, "H", &[1, 12])], ..Library::default() };
        old.songs[1].cover = 1;
        old.covers.insert(1, "/x/a1.jpg".into());
        let found = both(Some(&old), Some(&new)).unwrap();
        assert!(found.crossed);
        assert_eq!(found.library.songs.iter().map(|song| (song.id, song.content, song.cover)).collect::<Vec<_>>(), [(1, 101, 0), (2, 102, 0), (13, 101, 1)]);
        assert_eq!(found.library.lists[1].songs, [13, 1]);
        assert_eq!(found.library.sessions[0].songs, [13, 2]);
        old.lists[0].songs.pop();
        assert!(both(Some(&old), Some(&new)).is_err());
    }
}
