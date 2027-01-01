//! The same ordered tree drives export, verification, and side-by-side browsing.
use crate::{audio, Result};
use ::stick::model::{Library, List};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Shelf {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) parent: String,
    order: i64,
    pub(crate) kind: u8,
    #[serde(default)]
    pub(crate) ids: Vec<String>,
    #[serde(default)]
    pub(crate) unavailable: bool,
}

pub(crate) const ROOT: &str = "root";

fn parent(id: u32) -> String {
    if id == 0 {
        ROOT.to_owned()
    } else {
        id.to_string()
    }
}

// Device IDs are unsigned words. Preserve Rekordbox IDs exactly. Studio's
// local playlists use UUIDs, so give them a stable numeric ID and reject
// collisions instead of changing their identity with each selection.
pub(crate) fn numeric(id: &str) -> Result<u32> {
    if id.bytes().all(|c| c.is_ascii_digit()) {
        let value = id.parse::<u32>()?;
        if value == 0 || value.to_string() != id {
            return Err("Invalid playlist ID".into());
        }
        return Ok(value);
    }
    if id.is_empty() || id == ROOT || id.len() > 128 || id.chars().any(char::is_control) {
        return Err("Invalid Studio playlist ID".into());
    }
    let digest = blake3::hash(id.as_bytes());
    Ok(u32::from_le_bytes(digest.as_bytes()[..4].try_into()?).max(1))
}

// Do not pass a missing parent or cycle to the GUI. Sort ties stably using
// input order. An iterative walk bounds even an untrusted device's depth.
pub(crate) fn ordered(mut rows: Vec<Shelf>) -> Result<Vec<Shelf>> {
    if rows.len() > 16384 {
        return Err("Playlist tree exceeds the Studio limit".into());
    }
    rows.sort_by_key(|s| s.order);
    let total = rows.len();
    let mut keys = BTreeSet::new();
    let mut children = BTreeMap::<String, Vec<Shelf>>::new();
    for row in rows {
        if row.id.is_empty() || row.id == ROOT || !keys.insert(row.id.clone()) {
            return Err("Duplicate or missing playlist identity".into());
        }
        children.entry(row.parent.clone()).or_default().push(row);
    }
    let mut out = Vec::with_capacity(total);
    let mut stack = vec![(ROOT.to_owned(), 0)];
    while let Some((container, depth)) = stack.pop() {
        if depth > 64 {
            return Err("Playlist tree exceeds 64 levels".into());
        }
        let branch = children.remove(&container).unwrap_or_default();
        // Flatten for Swift while retaining stable order within each folder.
        for row in branch.iter().rev().filter(|row| row.kind == 1) {
            stack.push((row.id.clone(), depth + 1));
        }
        out.extend(branch);
    }
    if out.len() != total {
        return Err("Missing folder or circular playlist tree".into());
    }
    Ok(out)
}

pub fn select(
    name: Option<String>,
    rows: Option<Vec<Shelf>>,
    tracks: &[audio::Track],
) -> Result<Vec<List>> {
    let rows = match (name, rows) {
        (Some(name), None) => {
            crate::text_check(&name)?;
            return Ok(vec![List { id: 1, name, songs: (1..).take(tracks.len()).collect(), ..List::default() }]);
        }
        (None, Some(rows)) if !rows.is_empty() => ordered(rows)?,
        _ => return Err("Provide one playlist name or a nonempty selection of lists".into()),
    };
    let mut by_id = BTreeMap::new();
    for (index, track) in (1_u32..).zip(tracks) {
        if by_id
            .insert(track.content_id()?.to_string(), index)
            .is_some()
        {
            return Err("Include shared tracks just once in the track table".into());
        }
    }
    let mut used = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut items = Vec::with_capacity(rows.len());
    let mut places = BTreeMap::<u32, u32>::new();
    for row in rows {
        let id = numeric(&row.id)?;
        if !seen.insert(id) {
            return Err("Conflicting device playlist IDs".into());
        }
        if row.unavailable || !matches!(row.kind, 0 | 1 | 4) {
            return Err(format!("Unavailable playlist — {}", row.name).into());
        }
        // A two-space playlist deliberately holds separator tracks.
        if row.name != "  " {
            crate::text_check(&row.name)?;
        }
        let mut songs = Vec::new();
        if row.kind != 1 {
            // Keep repeated plays, including repeated tracks in a history list.
            for track in row.ids {
                let &idx = by_id
                    .get(&track)
                    .ok_or_else(|| format!("Missing track {track} in {}", row.name))?;
                used.insert(idx);
                songs.push(idx);
            }
        }
        let parent = if row.parent == ROOT { 0 } else { numeric(&row.parent)? };
        let next = places.entry(parent).or_default();
        items.push(List { id, parent, order: *next, name: row.name, folder: row.kind == 1, songs });
        *next += 1;
    }
    if used.len() != tracks.len() {
        return Err("Selection contains tracks outside the selected playlists".into());
    }
    Ok(items)
}

#[derive(PartialEq, Eq)]
pub struct Catalog {
    pub lists: Vec<Shelf>,
    pub tracks: usize,
    pub unknown: usize,
}

type Owners = BTreeMap<u32, u64>;
type Members = BTreeMap<u32, Vec<u32>>;

// The track ID a player uses is local to that device. Never treat an absent
// master ID, or one shared by multiple device tracks, as a desktop match.
fn assemble(mut rows: Vec<Shelf>, owners: Owners, mut entries: Members) -> Result<Catalog> {
    let mut unique = BTreeSet::new();
    let mut ambiguous = BTreeSet::from([0]);
    for &id in owners.values() {
        if !unique.insert(id) {
            ambiguous.insert(id);
        }
    }
    let unknown = owners.values().filter(|v| ambiguous.contains(*v)).count();
    for row in &mut rows {
        let ids = entries.remove(&row.id.parse::<u32>()?).unwrap_or_default();
        if row.kind == 1 && !ids.is_empty() {
            return Err("Device folder contains loose tracks".into());
        }
        for id in ids {
            let master = owners
                .get(&id)
                .ok_or("Playlist references a missing device track")?;
            row.ids.push(if ambiguous.contains(master) {
                format!("device:{id}")
            } else {
                master.to_string()
            });
        }
    }
    if !entries.is_empty() {
        return Err("Playlist entry has no parent".into());
    }
    Ok(Catalog {
        lists: ordered(rows)?,
        tracks: owners.len(),
        unknown,
    })
}

pub fn catalog(library: &Library) -> Result<Catalog> {
    if library.lists.len() > 16384 || library.lists.iter().map(|list| list.songs.len()).sum::<usize>() > 2_000_000 {
        return Err("The library exceeds the Studio listing limit".into());
    }
    let mut owners = Owners::new();
    for song in &library.songs {
        if owners.insert(song.id, song.content).is_some() {
            return Err("Two songs share one number".into());
        }
    }
    let rows = library.lists.iter().map(|list| Shelf {
        id: list.id.to_string(),
        name: list.name.clone(),
        parent: parent(list.parent),
        order: list.order.into(),
        kind: u8::from(list.folder),
        ids: vec![],
        unavailable: false,
    });
    let entries = library.lists.iter().filter(|list| !list.songs.is_empty()).map(|list| (list.id, list.songs.clone())).collect();
    assemble(rows.collect(), owners, entries)
}

pub fn verify(lists: &[List], contents: &[u64], library: &Library) -> Result<()> {
    let rows = lists.iter().map(|list| Shelf {
        id: list.id.to_string(),
        name: list.name.clone(),
        parent: parent(list.parent),
        order: list.order.into(),
        kind: u8::from(list.folder),
        unavailable: false,
        ids: list.songs.iter().map(|at| contents[*at as usize - 1].to_string()).collect(),
    });
    let expected = Catalog { tracks: contents.len(), lists: ordered(rows.collect())?, unknown: 0 };
    if expected != catalog(library)? {
        return Err("Playlist IDs, hierarchy, membership or order changed during export".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambiguous_desktop_owners_are_not_marked_as_local() {
        let rows = vec![Shelf {
            id: "1".into(),
            name: "Set".into(),
            parent: "root".into(),
            order: 0,
            kind: 0,
            ids: vec![],
            unavailable: false,
        }];
        let owners = Owners::from([(1, 0), (2, 7), (3, 7), (4, 11)]);
        let entries = Members::from([(1, vec![4, 3, 2, 1])]);
        let result = assemble(rows, owners, entries).unwrap();
        assert_eq!(result.unknown, 3);
        assert_eq!(
            result.lists[0].ids,
            ["11", "device:3", "device:2", "device:1"]
        );
    }
}
