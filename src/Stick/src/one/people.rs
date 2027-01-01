use super::read::Rest;
use crate::model::{Library, People, Song};
use std::collections::{BTreeMap, HashMap};

#[derive(Default)]
pub struct Table {
    pub rows: Vec<(String, bool)>,
    found: HashMap<String, u32>,
}

impl Table {
    pub fn get(&mut self, name: &str, searched: bool) -> u32 {
        if name.is_empty() {
            return 0;
        }
        if let Some(id) = self.found.get(name) {
            return *id;
        }
        self.rows.push((name.to_owned(), searched));
        let id = self.rows.len() as u32;
        self.found.insert(name.to_owned(), id);
        id
    }

    fn name(&self, id: u32) -> &str {
        (id as usize).checked_sub(1).and_then(|at| self.rows.get(at)).map_or("", |(name, _)| name.trim())
    }
}

#[derive(Clone, Default)]
pub struct Album {
    pub name: String,
    pub artist: Option<u32>,
}

#[derive(Clone, Copy, Default)]
pub struct Refs {
    pub artist: u32,
    pub album: u32,
    pub genre: u32,
    pub label: u32,
    pub key: u32,
    pub roles: [Option<u32>; 4],
}

#[derive(Default)]
pub struct Named {
    pub artists: Table,
    pub albums: Vec<Album>,
    pub genres: Table,
    pub labels: Table,
    pub keys: Table,
    pub songs: Vec<Refs>,
}

fn wanted(people: &People) -> [&str; 4] {
    [&people.remixer, &people.original, &people.composer, &people.lyricist].map(|name| name.trim())
}

impl Named {
    pub fn new(library: &Library, rest: Option<&Rest>) -> Self {
        let mut out = Self::default();
        let mut albums = Table::default();
        for song in &library.songs {
            let refs = Refs {
                artist: out.artists.get(&song.artist, true),
                album: albums.get(&song.album, true),
                genre: out.genres.get(&song.genre, true),
                label: out.labels.get(&song.label, true),
                key: out.keys.get(&song.key, true),
                roles: [None; 4],
            };
            out.songs.push(refs);
        }
        out.albums = albums.rows.iter().map(|(name, _)| Album { name: name.clone(), artist: None }).collect();
        let mut order: Vec<usize> = (0..library.songs.len()).collect();
        order.sort_unstable_by_key(|at| library.songs[*at].id);
        if let Some(rest) = rest {
            out.carry(library, rest, &order);
        }
        out.roles(library, &order);
        out.split(library, &order);
        out
    }

    fn carry(&mut self, library: &Library, rest: &Rest, order: &[usize]) {
        let places: HashMap<u32, usize> = order.iter().map(|at| (library.songs[*at].id, *at)).collect();
        for (role, people) in rest.people.iter().enumerate() {
            for (id, name) in people {
                if let Some(at) = places.get(id) {
                    self.songs[*at].roles[role] = Some(self.artists.get(name, false));
                }
            }
        }
        for (album, artist) in &rest.albums {
            if let Some(at) = self.albums.iter().position(|own| own.name == *album && own.artist.is_none()) {
                self.albums[at].artist = Some(self.artists.get(artist, false));
            }
        }
    }

    fn roles(&mut self, library: &Library, order: &[usize]) {
        for at in order {
            for (role, want) in wanted(&library.songs[*at].people).into_iter().enumerate() {
                let have = self.songs[*at].roles[role];
                if self.artists.name(have.unwrap_or(0)) != want {
                    self.songs[*at].roles[role] = Some(self.artists.get(want, true));
                }
            }
        }
    }

    fn split(&mut self, library: &Library, order: &[usize]) {
        let mut groups: BTreeMap<u32, BTreeMap<&str, Vec<usize>>> = BTreeMap::new();
        for at in order.iter().filter(|at| self.songs[**at].album != 0) {
            let song: &Song = &library.songs[*at];
            groups.entry(self.songs[*at].album).or_default().entry(song.people.album.trim()).or_default().push(*at);
        }
        for (album, artists) in groups {
            let row = album as usize - 1;
            let held = self.albums[row].artist.unwrap_or(0);
            let mut sides: Vec<(u32, Vec<usize>)> = artists.into_iter().map(|(name, songs)| (self.artists.get(name, true), songs)).collect();
            let stays = sides.iter().position(|(artist, _)| *artist == held).or_else(|| (0..sides.len()).max_by_key(|at| sides[*at].1.len()));
            let Some(stays) = stays else { continue };
            let (first, _) = sides.remove(stays);
            if first != held {
                self.albums[row].artist = Some(first);
            }
            for (artist, songs) in sides {
                self.albums.push(Album { artist: Some(artist), ..self.albums[row].clone() });
                songs.iter().for_each(|at| self.songs[*at].album = self.albums.len() as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(id: u32, album: &str, people: &str) -> Song {
        Song { id, album: album.into(), people: People { album: people.into(), ..People::default() }, ..Song::default() }
    }

    #[test]
    fn ol_41_an_album_splits_only_when_its_artists_differ() {
        let library = Library { songs: vec![song(1, "One", "B"), song(2, "One", "B"), song(3, "Two", "A"), song(4, "Two", "C"), song(5, "", "D")], ..Library::default() };
        let rest = Rest { albums: vec![("Two".into(), "A".into())], ..Rest::default() };
        let named = Named::new(&library, Some(&rest));
        let artist = |at: usize| named.albums.get(named.songs[at].album.wrapping_sub(1) as usize).map(|album| named.artists.name(album.artist.unwrap_or(0)));
        assert_eq!((0..5).map(artist).collect::<Vec<_>>(), [Some("B"), Some("B"), Some("A"), Some("C"), None]);
        assert_eq!(named.albums.len(), 3);
    }

    #[test]
    fn ol_41_equal_groups_leave_the_row_to_the_last() {
        let library = Library { songs: vec![song(1, "One", "B"), song(2, "One", "C")], ..Library::default() };
        let named = Named::new(&library, None);
        assert_eq!((named.songs[0].album, named.songs[1].album), (2, 1));
    }

    #[test]
    fn ol_40_a_person_keeps_the_row_that_is_there() {
        let mut first = song(1, "", "");
        first.artist = "One".into();
        first.people.remixer = " Two ".into();
        first.people.composer = "One".into();
        let named = Named::new(&Library { songs: vec![first], ..Library::default() }, None);
        assert_eq!(named.songs[0].roles, [Some(2), None, Some(1), None]);
        assert_eq!(named.artists.rows, [("One".to_owned(), true), ("Two".to_owned(), true)]);
    }
}
