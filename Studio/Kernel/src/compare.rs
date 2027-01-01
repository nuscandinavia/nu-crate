use crate::added::look::{Known, Shelf, Spot};
use crate::journal::hand;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::null_mut;

#[derive(Deserialize, Default)]
struct Ask {
    first: Vec<String>,
    second: Vec<String>,
    #[serde(default)]
    songs: Vec<Known>,
    #[serde(default)]
    same: Vec<Vec<String>>,
}

#[derive(Serialize, Debug, PartialEq, Default)]
struct Answer<'a> {
    first: Vec<&'a str>,
    both: Vec<&'a str>,
    second: Vec<&'a str>,
    files: Vec<&'a str>,
}

struct Copies<'a> {
    songs: HashMap<&'a str, &'a Known>,
    groups: HashMap<&'a str, usize>,
}

impl<'a> Copies<'a> {
    fn new(ask: &'a Ask) -> Self {
        let groups = ask.same.iter().enumerate().flat_map(|(n, ids)| ids.iter().map(move |id| (id.as_str(), n)));
        Self { songs: ask.songs.iter().map(|s| (s.0.as_str(), s)).collect(), groups: groups.collect() }
    }

    fn also(&self, list: &[&'a str], other: &[&str]) -> HashSet<&'a str> {
        let mut shelf = Shelf::default();
        for (n, song) in other.iter().enumerate().filter_map(|(n, id)| Some((n, self.songs.get(id)?))) {
            shelf.put(Spot::Here(n), &song.2, &song.3, &song.1, song.4);
        }
        let groups: HashSet<_> = other.iter().filter_map(|id| self.groups.get(id)).collect();
        let grouped = |id: &str| self.groups.get(id).is_some_and(|n| groups.contains(n));
        let alike = |id: &str| self.songs.get(id).is_some_and(|s| !shelf.like(&s.2, &s.3, &s.1, s.4).is_empty());
        list.iter().copied().filter(|id| grouped(id) || alike(id)).collect()
    }
}

fn once(ids: &[String]) -> Vec<&str> {
    let mut seen = HashSet::new();
    ids.iter().map(String::as_str).filter(|id| seen.insert(*id)).collect()
}

fn compare(ask: &Ask) -> Answer<'_> {
    let (first, second) = (once(&ask.first), once(&ask.second));
    let (here, there): (HashSet<&str>, HashSet<&str>) = (first.iter().copied().collect(), second.iter().copied().collect());
    let left: Vec<&str> = first.iter().copied().filter(|id| !there.contains(id)).collect();
    let right: Vec<&str> = second.iter().copied().filter(|id| !here.contains(id)).collect();
    let copies = Copies::new(ask);
    let (from, to) = (copies.also(&left, &second), copies.also(&right, &first));
    Answer {
        both: first.iter().copied().filter(|id| there.contains(id) || from.contains(id)).collect(),
        files: left.iter().copied().filter(|id| from.contains(id)).collect(),
        first: left.iter().copied().filter(|id| !from.contains(id)).collect(),
        second: right.iter().copied().filter(|id| !to.contains(id)).collect(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_compare(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let Ok(ask) = serde_json::from_slice::<Ask>(std::slice::from_raw_parts(input, length)) else { return null_mut() };
    match catch_unwind(AssertUnwindSafe(|| serde_json::to_vec(&compare(&ask)))) {
        Ok(Ok(found)) => hand(found, size),
        _ => null_mut(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_owned).collect()
    }

    fn song(id: &str, title: &str, artist: &str, seconds: f64) -> Known {
        Known(id.into(), format!("/Music/{id}.aiff"), title.into(), artist.into(), seconds)
    }

    #[test]
    fn three_lists_keep_the_order_of_their_playlist() {
        let ask = Ask { first: ids("e b a c"), second: ids("c x b w"), ..Ask::default() };
        assert_eq!(compare(&ask), Answer { first: vec!["e", "a"], both: vec!["b", "c"], second: vec!["x", "w"], files: vec![] });
    }

    #[test]
    fn a_song_listed_twice_shows_once() {
        let ask = Ask { first: ids("a a b b"), second: ids("b c c"), ..Ask::default() };
        assert_eq!(compare(&ask), Answer { first: vec!["a"], both: vec!["b"], second: vec!["c"], files: vec![] });
    }

    #[test]
    fn empty_and_equal_playlists() {
        assert_eq!(compare(&Ask::default()), Answer::default());
        let ask = Ask { first: ids("a b"), ..Ask::default() };
        assert_eq!(compare(&ask).first, ["a", "b"]);
        let ask = Ask { first: ids("a b"), second: ids("b a"), ..Ask::default() };
        assert_eq!(compare(&ask), Answer { both: vec!["a", "b"], ..Answer::default() });
    }

    #[test]
    fn another_file_of_a_song_counts_as_the_song() {
        let songs = vec![
            song("a", "Näme", "Someone", 200.4),
            song("b", "NAME", "someone", 202.9),
            song("c", "Name (Extended Mix)", "Someone", 320.),
            song("d", "Name", "Someone", 260.),
            song("e", "Other", "", 200.),
            song("f", "Other", "", 200.),
        ];
        let ask = Ask { first: ids("c a e"), second: ids("f b d"), songs, ..Ask::default() };
        assert_eq!(compare(&ask), Answer { first: vec!["c", "e"], both: vec!["a"], second: vec!["f", "d"], files: vec!["a"] });
    }

    #[test]
    fn two_files_of_one_song_never_hide_the_other_playlist() {
        let songs = vec![song("a", "Name", "Someone", 200.), song("b", "Name", "Someone", 200.)];
        let ask = Ask { first: ids("a b"), second: ids("a"), songs, ..Ask::default() };
        assert_eq!(compare(&ask), Answer { both: vec!["a", "b"], files: vec!["b"], ..Answer::default() });
    }

    #[test]
    fn copies_found_by_the_library_check_count_too() {
        let ask = Ask { first: ids("a b"), second: ids("x y"), same: vec![ids("a x"), ids("b q")], ..Ask::default() };
        assert_eq!(compare(&ask), Answer { first: vec!["b"], both: vec!["a"], second: vec!["y"], files: vec!["a"] });
    }

    #[test]
    fn broken_input_gives_nothing() {
        let mut size = 0;
        unsafe {
            assert!(nu_studio_compare(b"[]".as_ptr(), 2, &mut size).is_null());
            assert!(nu_studio_compare(std::ptr::null(), 0, &mut size).is_null());
        }
    }
}
