use crate::book::{Book, AGAIN, VERSION};
use crate::db::{Row, Val};
use crate::py::{self, Ask};
use crate::trouble::{need, refused, Res};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

pub const SEEN: &str = "select s.ID, s.ContentID, s.TrackNo, c.ID is not null and not c.rb_local_deleted and coalesce(c.FolderPath,'')<>'' from djmdSongPlaylist s left join djmdContent c on c.ID=s.ContentID where s.PlaylistID=? and not s.rb_local_deleted order by s.TrackNo";

pub struct Seen {
    pub id: String,
    pub song: String,
    pub place: Option<i64>,
    pub shown: bool,
}

pub fn seen(book: &Book, list: &str) -> Res<Vec<Seen>> {
    let look = |r: Row| Seen { id: r.vals[0].text(), song: r.vals[1].text(), place: r.vals[2].whole(), shown: r.vals[3].truthy() };
    Ok(book.rows(SEEN, &[&list])?.into_iter().map(look).collect())
}

pub fn kind(book: &Book, list: &str) -> Res<Option<Val>> {
    Ok(book.row("select Attribute from djmdPlaylist where ID=? and not rb_local_deleted", &[&list])?.map(|r| r.vals[0].clone()))
}

pub fn words(v: &Value, key: &str) -> Vec<String> {
    v.list(key).iter().map(py::shown).collect()
}

pub fn known(plan: &Value) -> Res<()> {
    if plan.number("version") == Some(1) {
        Ok(())
    } else {
        refused(VERSION)
    }
}

pub fn numbered(book: &mut Book, list: &str) -> Res<()> {
    for (n, row) in seen(book, list)?.iter().enumerate() {
        let n = n as i64 + 1;
        if row.place != Some(n) {
            book.step("djmdSongPlaylist", &row.id, vec![("TrackNo", n.into())])?;
        }
    }
    Ok(())
}

pub fn even(rows: &[Seen]) -> bool {
    rows.iter().enumerate().all(|(n, r)| r.place == Some(n as i64 + 1))
}

pub struct Gone {
    pub tracks: i64,
    pub lists: i64,
}

pub fn change(book: &mut Book, plan: &Value) -> Res<Gone> {
    known(plan)?;
    let (mut songs, mut absent, mut entries) = (vec![], HashSet::new(), vec![]);
    let mut lists: BTreeMap<String, bool> = BTreeMap::new();
    for song in plan.list("songs") {
        let id = song.text("id").to_string();
        match book.row("select UUID, rb_local_deleted from djmdContent where ID=?", &[&id])? {
            Some(row) if !row.vals[1].truthy() => {
                if row.vals[0].text() != song.text("uuid") {
                    return refused(AGAIN);
                }
                songs.push(id);
            }
            _ => {
                absent.insert(id);
            }
        }
    }
    for item in plan.list("lists") {
        let id = item.text("id");
        let Some(kind) = kind(book, id)? else { continue };
        let shown: Vec<Seen> = seen(book, id)?.into_iter().filter(|r| r.shown).collect();
        let have: Vec<&String> = shown.iter().map(|r| &r.song).collect();
        let drop: HashSet<i64> = item.list("drop").iter().filter_map(py::int).collect();
        let was = words(item, "was");
        let left: Vec<(i64, &String)> = was.iter().enumerate().filter(|(_, t)| !absent.contains(*t)).map(|(n, t)| (n as i64, t)).collect();
        if have.iter().copied().eq(left.iter().filter(|(n, _)| !drop.contains(n)).map(|(_, t)| *t)) {
            continue;
        }
        if kind.whole() != Some(0) || !have.iter().copied().eq(left.iter().map(|(_, t)| *t)) {
            return refused(AGAIN);
        }
        entries.extend(shown.iter().zip(&left).filter(|(_, (n, _))| drop.contains(n)).map(|(row, _)| row.id.clone()));
        lists.insert(id.to_string(), true);
    }
    let marks = vec!["?"; 500].join(",");
    for some in songs.chunks(500) {
        let ids: Vec<Val> = (0..500).map(|n| some.get(n).map(Val::from).unwrap_or(Val::Null)).collect();
        let args: Vec<&dyn rusqlite::types::ToSql> = ids.iter().map(|v| v as _).collect();
        for row in book.rows(&format!("select ID, PlaylistID from djmdSongPlaylist where ContentID in ({marks}) and not rb_local_deleted order by PlaylistID, TrackNo, ID"), &args)? {
            entries.push(row.vals[0].text());
            lists.entry(row.vals[1].text()).or_insert(false);
        }
    }
    let mut known = HashSet::new();
    entries.retain(|e| known.insert(e.clone()));
    for (table, ids) in [("djmdSongPlaylist", &entries), ("djmdContent", &songs)] {
        for id in ids {
            book.step(table, id, vec![("rb_local_deleted", Val::Int(1))])?;
        }
    }
    let mut cut = 0;
    let mut homes = vec![];
    for (home, trimmed) in lists {
        if kind(book, &home)?.and_then(|k| k.whole()) == Some(0) {
            cut += trimmed as i64;
            homes.push(home);
        }
    }
    for home in &homes {
        numbered(book, home)?;
        need(even(&seen(book, home)?), "A playlist has gaps.")?;
    }
    for id in &songs {
        need(book.row("select 1 from djmdSongPlaylist where ContentID=? and not rb_local_deleted", &[id])?.is_none(), "A removal was not written as planned.")?;
    }
    for item in plan.list("lists").iter().filter(|i| homes.iter().any(|h| h == i.text("id"))) {
        let drop: HashSet<i64> = item.list("drop").iter().filter_map(py::int).collect();
        let gone: HashSet<&String> = songs.iter().collect();
        let was = words(item, "was");
        let want = was.iter().enumerate().filter(|(n, t)| !drop.contains(&(*n as i64)) && !absent.contains(*t) && !gone.contains(*t)).map(|(_, t)| t.clone());
        need(seen(book, item.text("id"))?.into_iter().filter(|r| r.shown).map(|r| r.song).eq(want), "A removal was not written as planned.")?;
    }
    Ok(Gone { tracks: songs.len() as i64, lists: cut })
}
