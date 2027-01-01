use super::{bytes, stick::LINE};
use crate::journal::hand;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::null_mut;

const BRIEF: i64 = 15;
const APART: i64 = 1_200;
const ONCE: i64 = 43_200;

#[derive(Deserialize)]
struct Stick {
    fresh: bool,
}

#[derive(Deserialize)]
struct Set {
    at: i64,
    own: bool,
    tracks: Vec<String>,
    times: Vec<Option<i64>>,
    #[serde(default)]
    stick: Option<Stick>,
    #[serde(default)]
    gone: Vec<(usize, String, Option<i64>)>,
}

#[derive(Deserialize)]
struct History {
    sets: Vec<Set>,
}

#[derive(Clone, Copy)]
struct Play<'a> {
    id: &'a str,
    known: bool,
    from: Option<i64>,
    to: Option<i64>,
}

fn gap(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    Some(b? - a?)
}

impl Set {
    fn plays(&self) -> Vec<Play<'_>> {
        let play = |id, known, at| Play { id, known, from: at, to: at };
        let mut here = self.tracks.iter().zip(&self.times).map(|(id, at)| play(id.as_str(), !id.starts_with(LINE), *at));
        let mut gone = self.gone.iter().peekable();
        let mut all = Vec::with_capacity(self.tracks.len() + self.gone.len());
        loop {
            let lost = gone.next_if(|g| g.0 <= all.len()).map(|g| play(g.1.as_str(), false, g.2));
            match lost.or_else(|| here.next()) {
                Some(next) => all.push(next),
                None => return all,
            }
        }
    }

    fn heard(&self) -> Vec<Play<'_>> {
        let all = self.plays();
        let mut out: Vec<Play> = Vec::with_capacity(all.len());
        for (n, play) in all.iter().enumerate() {
            let next = all.get(n + 1).filter(|next| next.id != play.id);
            if !self.own && next.and_then(|next| gap(play.from, next.from)).is_some_and(|g| (1..BRIEF).contains(&g)) {
                continue;
            }
            match out.last_mut().filter(|last| last.id == play.id) {
                Some(last) => last.to = play.to,
                None => out.push(*play),
            }
        }
        out
    }

    fn steps(&self) -> Vec<(&str, &str, i64)> {
        let near = |w: &&[Play]| w[0].known && w[1].known && gap(w[0].to, w[1].from).is_none_or(|g| g <= APART);
        self.heard().windows(2).filter(near).map(|w| (w[0].id, w[1].id, w[1].from.unwrap_or(self.at))).collect()
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
struct Neighbor(String, u32, i64);

#[derive(Serialize, Clone, Debug, PartialEq, Default)]
struct Sides {
    before: Vec<Neighbor>,
    after: Vec<Neighbor>,
}

pub struct Neighbors(HashMap<String, Sides>);

impl Neighbors {
    fn new(history: &History) -> Self {
        let mut times: HashMap<(&str, &str), Vec<i64>> = HashMap::new();
        for set in history.sets.iter().filter(|s| s.stick.as_ref().is_none_or(|k| !k.fresh)) {
            for (a, b, at) in set.steps() {
                let seen = times.entry((a, b)).or_default();
                match seen.iter_mut().find(|t| (**t - at).abs() < ONCE) {
                    Some(same) => *same = at.max(*same),
                    None => seen.push(at),
                }
            }
        }
        let mut all: HashMap<String, Sides> = HashMap::new();
        for ((a, b), seen) in times {
            let (count, last) = (seen.len() as u32, seen.into_iter().max().unwrap_or_default());
            all.entry(a.to_owned()).or_default().after.push(Neighbor(b.to_owned(), count, last));
            all.entry(b.to_owned()).or_default().before.push(Neighbor(a.to_owned(), count, last));
        }
        for side in all.values_mut().flat_map(|s| [&mut s.before, &mut s.after]) {
            side.sort_by(|a, b| Reverse((a.1, a.2)).cmp(&Reverse((b.1, b.2))).then_with(|| a.0.cmp(&b.0)));
        }
        Self(all)
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_neighbors_open(input: *const u8, length: usize) -> *mut Neighbors {
    let Ok(history) = serde_json::from_slice::<History>(bytes(input, length)) else { return null_mut() };
    catch_unwind(AssertUnwindSafe(|| Box::into_raw(Box::new(Neighbors::new(&history))))).unwrap_or(null_mut())
}

#[no_mangle]
pub unsafe extern "C" fn nu_neighbors_of(index: *const Neighbors, id: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let (Some(index), Ok(id)) = (index.as_ref(), std::str::from_utf8(bytes(id, length))) else { return null_mut() };
    match index.0.get(id).map(serde_json::to_vec) {
        Some(Ok(found)) if !size.is_null() => hand(found, size),
        _ => null_mut(),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_neighbors_close(index: *mut Neighbors) {
    if !index.is_null() {
        drop(Box::from_raw(index));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DAY: i64 = 86_400;

    fn read(sets: serde_json::Value) -> Neighbors {
        Neighbors::new(&serde_json::from_value(json!({ "sets": sets, "tracks": {} })).unwrap())
    }

    fn set(at: i64, own: bool, plays: &[(&str, i64)]) -> serde_json::Value {
        json!({"id": "x", "at": at, "own": own, "tracks": plays.iter().map(|p| p.0).collect::<Vec<_>>(), "times": plays.iter().map(|p| at + p.1).collect::<Vec<_>>()})
    }

    fn row(side: &[Neighbor]) -> Vec<(&str, u32)> {
        side.iter().map(|n| (n.0.as_str(), n.1)).collect()
    }

    #[test]
    fn songs_next_to_each_other_have_a_direction() {
        let all = read(json!([set(1000, false, &[("a", 0), ("b", 200), ("c", 400)])]));
        assert_eq!(row(&all.0["b"].before), [("a", 1)]);
        assert_eq!(row(&all.0["b"].after), [("c", 1)]);
        assert!(all.0["a"].before.is_empty() && all.0["c"].after.is_empty());
        assert!(!all.0.contains_key("d"));
    }

    #[test]
    fn a_song_loaded_twice_is_one_play() {
        let all = read(json!([set(1000, false, &[("a", 0), ("a", 900), ("b", 1800), ("b", 1805), ("c", 2000)])]));
        assert_eq!(row(&all.0["b"].before), [("a", 1)]);
        assert_eq!(row(&all.0["b"].after), [("c", 1)]);
        assert!(all.0["a"].before.is_empty());
    }

    #[test]
    fn a_song_left_after_a_few_seconds_is_passed_over() {
        let plays = [("a", 0), ("skip", 200), ("b", 208), ("c", 400)];
        let all = read(json!([set(1000, false, &plays)]));
        assert_eq!(row(&all.0["a"].after), [("b", 1)]);
        assert!(!all.0.contains_key("skip"));
        let own = read(json!([set(1000, true, &plays)]));
        assert_eq!(row(&own.0["a"].after), [("skip", 1)]);
        let together = read(json!([set(1000, false, &[("a", 0), ("b", 0), ("c", 200)])]));
        assert_eq!(row(&together.0["a"].after), [("b", 1)]);
    }

    #[test]
    fn a_long_pause_parts_two_songs() {
        let all = read(json!([set(1000, false, &[("a", 0), ("b", 1200), ("c", 2401)])]));
        assert_eq!(row(&all.0["b"].before), [("a", 1)]);
        assert!(all.0["b"].after.is_empty() && !all.0.contains_key("c"));
    }

    #[test]
    fn a_set_without_times_counts_by_its_order() {
        let all = read(json!([{"at": 5000, "own": false, "tracks": ["a", "b"], "times": [null, null]}]));
        assert_eq!(all.0["a"].after, [Neighbor("b".into(), 1, 5000)]);
    }

    #[test]
    fn a_song_that_left_the_library_stays_between_the_others() {
        let mut one = set(1000, false, &[("a", 0), ("b", 400)]);
        one["gone"] = json!([[1, "old", 1200]]);
        assert!(read(json!([one])).0.is_empty());
        let mut two = set(1000, false, &[("a", 0), ("b", 400)]);
        two["gone"] = json!([[1, "old", 1395]]);
        assert_eq!(row(&read(json!([two])).0["a"].after), [("b", 1)]);
        let line = read(json!([set(1000, false, &[("a", 0), ("line:usb-1:1", 200), ("b", 400), ("c", 600)])]));
        assert_eq!(row(&line.0["b"].after), [("c", 1)]);
        assert!(line.0["b"].before.is_empty() && !line.0.contains_key("a"));
    }

    #[test]
    fn often_comes_first_then_recent() {
        let all = read(json!([
            set(9 * DAY, false, &[("a", 0), ("new", 200)]),
            set(5 * DAY, false, &[("a", 0), ("often", 200)]),
            set(3 * DAY, false, &[("a", 0), ("old", 200)]),
            set(DAY, false, &[("a", 0), ("often", 200)]),
        ]));
        assert_eq!(row(&all.0["a"].after), [("often", 2), ("new", 1), ("old", 1)]);
        assert_eq!(all.0["a"].after[0].2, 5 * DAY + 200);
    }

    #[test]
    fn one_night_counts_once() {
        let night = [("a", 0), ("b", 200), ("a", 400), ("b", 600)];
        let all = read(json!([set(DAY, false, &night), set(DAY, false, &night), set(4 * DAY, true, &night[..2])]));
        assert_eq!(row(&all.0["a"].after), [("b", 2)]);
        assert_eq!(row(&all.0["b"].after), [("a", 1)]);
    }

    #[test]
    fn a_set_not_brought_in_from_a_stick_waits() {
        let mut one = set(1000, false, &[("a", 0), ("b", 200)]);
        one["stick"] = json!({"name": "STICK", "fresh": true, "lines": []});
        assert!(read(json!([one])).0.is_empty());
        one["stick"]["fresh"] = json!(false);
        assert_eq!(row(&read(json!([one])).0["a"].after), [("b", 1)]);
    }

    #[test]
    fn the_door_to_the_app_is_safe() {
        let text = serde_json::to_vec(&json!({"sets": [set(1000, false, &[("a", 0), ("b", 200)])]})).unwrap();
        unsafe {
            let index = nu_neighbors_open(text.as_ptr(), text.len());
            let mut size = 0;
            let found = nu_neighbors_of(index, b"a".as_ptr(), 1, &mut size);
            assert_eq!(std::slice::from_raw_parts(found, size), br#"{"before":[],"after":[["b",1,1200]]}"#);
            crate::journal::nu_journal_release(found, size);
            assert!(nu_neighbors_of(index, b"z".as_ptr(), 1, &mut size).is_null());
            nu_neighbors_close(index);
            assert!(nu_neighbors_open(b"[]".as_ptr(), 2).is_null());
            assert!(nu_neighbors_of(std::ptr::null(), b"a".as_ptr(), 1, &mut size).is_null());
            nu_neighbors_close(null_mut());
        }
    }
}
