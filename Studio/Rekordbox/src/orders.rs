use crate::book::{Book, AGAIN};
use crate::py::Ask;
use crate::removals::{even, kind, known, seen, words};
use crate::trouble::{need, refused, Res};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

type Name = (String, usize);

fn named(ids: &[String]) -> Vec<Name> {
    let mut seen: HashMap<&String, usize> = HashMap::new();
    ids.iter()
        .map(|id| {
            let n = seen.entry(id).or_default();
            *n += 1;
            (id.clone(), *n)
        })
        .collect()
}

fn laid(rows: &[(String, String)], wanted: &[String]) -> Vec<String> {
    let names = named(&rows.iter().map(|r| r.1.clone()).collect::<Vec<_>>());
    let place: HashMap<&Name, usize> = names.iter().enumerate().map(|(n, name)| (name, n)).collect();
    let wanted = named(wanted);
    let rank: HashMap<&Name, usize> = wanted.iter().enumerate().map(|(n, name)| (name, n)).collect();
    let mut known: Vec<&Name> = names.iter().filter(|n| rank.contains_key(n)).collect();
    known.sort_by_key(|n| rank[n]);
    let end = known.iter().map(|n| place[n] + 1).max().unwrap_or(0);
    let (mut after, mut last): (HashMap<Option<&Name>, Vec<&Name>>, Option<&Name>) = (HashMap::new(), None);
    for name in &names[..end] {
        if rank.contains_key(name) {
            last = Some(name);
        } else {
            after.entry(last).or_default().push(name);
        }
    }
    let mut order: Vec<&Name> = after.get(&None).cloned().unwrap_or_default();
    for name in known {
        order.push(name);
        order.extend(after.get(&Some(name)).into_iter().flatten());
    }
    order.extend(&names[end..]);
    order.into_iter().map(|n| rows[place[n]].0.clone()).collect()
}

fn agrees(a: &[String], b: &[String]) -> bool {
    let (a, b) = (named(a), named(b));
    let (own, other): (HashSet<&Name>, HashSet<&Name>) = (a.iter().collect(), b.iter().collect());
    a.iter().filter(|x| other.contains(x)).eq(b.iter().filter(|x| own.contains(x)))
}

pub struct New {
    pub lists: Vec<String>,
}

pub fn change(book: &mut Book, plan: &Value) -> Res<New> {
    known(plan)?;
    let mut lists = vec![];
    for item in plan.list("lists") {
        let id = item.text("id");
        let Some(own) = kind(book, id)? else { continue };
        let found = seen(book, id)?;
        let shown: Vec<String> = found.iter().filter(|r| r.shown).map(|r| r.song.clone()).collect();
        let now = words(item, "now");
        if agrees(&shown, &now) {
            continue;
        }
        if own.whole() != Some(0) || !agrees(&shown, &words(item, "was")) {
            return refused(AGAIN);
        }
        let places: HashMap<&String, Option<i64>> = found.iter().map(|r| (&r.id, r.place)).collect();
        let rows: Vec<(String, String)> = found.iter().map(|r| (r.id.clone(), r.song.clone())).collect();
        for (n, row) in laid(&rows, &now).iter().enumerate() {
            let n = n as i64 + 1;
            if places[row] != Some(n) {
                book.step("djmdSongPlaylist", row, vec![("TrackNo", n.into())])?;
            }
        }
        let after = seen(book, id)?;
        let shown: Vec<String> = after.iter().filter(|r| r.shown).map(|r| r.song.clone()).collect();
        need(even(&after) && after.len() == found.len() && agrees(&shown, &now), "A playlist is not in the planned order.")?;
        lists.push(id.to_string());
    }
    Ok(New { lists })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(text: &str) -> Vec<String> {
        text.chars().map(|c| c.to_string()).collect()
    }

    #[test]
    fn unknown_songs_stay_with_their_neighbor() {
        let rows: Vec<_> = list("aXbYcZ").into_iter().enumerate().map(|(n, s)| (n.to_string(), s)).collect();
        assert_eq!(laid(&rows, &list("cba")).join(""), "423015");
        assert!(agrees(&list("abc"), &list("aXbYc")) && !agrees(&list("abc"), &list("acb")) && agrees(&list("aab"), &list("aab")));
    }
}
