use crate::anlz::{self, last};
use crate::book::{Book, Cols};
use crate::db::{Row, Val};
use crate::guard::{self, Outcome, Step};
use crate::py::{self, plain, truthy, Ask};
use crate::say::say;
use crate::time;
use crate::trouble::{failed, need, refused, Res, Trouble};
use crate::writer::{filed, Fresh, TWICE};
use crate::xml::naive_millis;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

const FILE: [&str; 8] = ["FolderPath", "FileNameL", "FileSize", "FileType", "Length", "BitRate", "BitDepth", "SampleRate"];
const FACTS: [(&str, &str); 6] = [("FileSize", "size"), ("FileType", "kind"), ("Length", "seconds"), ("BitRate", "kbps"), ("BitDepth", "bits"), ("SampleRate", "rate")];
const PLACES: [(&str, &str, &str); 5] = [
    ("DjmdSongPlaylist", "djmdSongPlaylist", "PlaylistID"),
    ("DjmdSongMyTag", "djmdSongMyTag", "MyTagID"),
    ("DjmdSongTagList", "djmdSongTagList", ""),
    ("DjmdSongRelatedTracks", "djmdSongRelatedTracks", "RelatedTracksID"),
    ("DjmdSongSampler", "djmdSongSampler", "SamplerID"),
];
const STALE: &str = "Rekordbox has changed since this check. Check again.";
const CHANGED: &str = "Rekordbox has changed since, so this cannot be undone.";
const CARRY: [(&str, &str, Option<(&str, &str)>); 19] = [
    ("color", "ColorID", None), ("genre", "GenreID", Some(("djmdGenre", "Name"))), ("label", "LabelID", Some(("djmdLabel", "Name"))), ("album", "AlbumID", Some(("djmdAlbum", "Name"))),
    ("artist", "ArtistID", Some(("djmdArtist", "Name"))), ("remixer", "RemixerID", Some(("djmdArtist", "Name"))), ("composer", "ComposerID", Some(("djmdArtist", "Name"))),
    ("original", "OrgArtistID", Some(("djmdArtist", "Name"))), ("lyricist", "Lyricist", None), ("key", "KeyID", Some(("djmdKey", "ScaleName"))), ("released", "ReleaseDate", None), ("year", "ReleaseYear", None),
    ("track", "TrackNo", None), ("disc", "DiscNo", None), ("subtitle", "Subtitle", None), ("isrc", "ISRC", None), ("cover", "ImagePath", None), ("added", "StockDate", None), ("comment", "Commnt", None),
];

fn table(class: &str) -> Option<&'static str> {
    let own = PLACES.iter().find(|p| p.0 == class).map(|p| p.1);
    own.or(match class {
        "DjmdContent" => Some("djmdContent"),
        "DjmdSongHistory" => Some("djmdSongHistory"),
        "DjmdRecommendLike" => Some("djmdRecommendLike"),
        _ => None,
    })
}

struct Ledger<'b, 'c> {
    book: &'b mut Book<'c>,
    rows: Vec<Value>,
    names: Vec<Value>,
}

fn marks(ids: &[String]) -> String {
    vec!["?"; ids.len()].join(",")
}

fn args(ids: &[String]) -> Vec<&dyn rusqlite::types::ToSql> {
    ids.iter().map(|i| i as _).collect()
}

impl Ledger<'_, '_> {
    fn set(&mut self, class: &str, id: &str, cols: Cols) -> Res<()> {
        let Some(own) = table(class) else { return refused(CHANGED) };
        let Some(row) = self.book.get(own, id)? else { return refused(CHANGED) };
        let cols: Cols = cols.into_iter().filter(|(k, v)| !row.at(k).same(v)).collect();
        if cols.is_empty() {
            return Ok(());
        }
        let change: Map<String, Value> = cols.iter().map(|(k, v)| (k.to_string(), json!([row.at(k).json(), v.json()]))).collect();
        self.book.step(own, id, cols)?;
        self.rows.push(json!([class, id, change]));
        Ok(())
    }

    fn rename(&mut self, id: &str, path: &str) -> Res<()> {
        let Some(row) = self.book.get("djmdContent", id)? else { return refused(STALE) };
        let place = row.text("AnalysisDataPath");
        let dat = place.trim_start_matches('/');
        if dat.is_empty() {
            return Ok(());
        }
        let mut written = vec![];
        for rel in parts(dat) {
            let Some(data) = self.book.area.read(&rel)?.filter(|d| d.starts_with(b"PMAI")) else { continue };
            let own = anlz::named(&data, path)?;
            if let (Some(old), Some(new)) = (own.old, own.new) {
                if old != new {
                    self.names.push(json!([rel, old, new]));
                    written.push(Fresh { rel, data: own.data });
                }
            }
        }
        if !written.is_empty() {
            filed(self.book, id, written).map_err(|why| match why {
                Trouble::Refused(why) if why == TWICE => Trouble::Refused(format!("“{}” shares its analysis files with another track. Analyze both again in Rekordbox or leave them out.", crate::cues::title(&row))),
                why => why,
            })?;
        }
        Ok(())
    }
}

fn parts(dat: &str) -> Vec<String> {
    let stem = match (dat.rfind('.'), dat.rfind('/')) {
        (Some(dot), slash) if slash.is_none_or(|s| dot > s + 1) => &dat[..dot],
        _ => dat,
    };
    [".DAT", ".EXT", ".2EX"].iter().map(|end| format!("share/{stem}{end}")).collect()
}

fn found(book: &Book, wanted: &Value, path: &str) -> Res<Row> {
    let id = wanted.get("id").map(py::shown).unwrap_or_default();
    match book.get("djmdContent", &id)? {
        Some(row) if row.text("UUID") == wanted.text("uuid") && plain(&row.text("FolderPath")) == plain(path) && !row.on("rb_local_deleted") => Ok(row),
        _ => refused(STALE),
    }
}

fn there(path: &str, facts: &Value) -> Res<()> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() && Some(m.len() as i64) == facts.number("size") => Ok(()),
        _ => refused("A file has changed since this check. Check again."),
    }
}

fn described(path: &str, facts: &Value) -> Cols<'static> {
    let mut cols: Cols = FACTS.iter().filter_map(|(k, v)| Some((*k, facts.number(v)?.into()))).collect();
    cols.extend([("FolderPath", path.into()), ("FileNameL", last(path).into())]);
    cols
}

fn relink(book: &mut Ledger, job: &Value) -> Res<()> {
    let row = found(book.book, job, job.text("path"))?;
    book.book.area.check_analysis(job.text("anlz"), &row.text("AnalysisDataPath"))?;
    if Path::new(job.text("to")).is_symlink() {
        return refused("Choose the original audio file instead of its link.");
    }
    there(job.text("to"), &job["facts"])?;
    book.set("DjmdContent", &row.id(), described(job.text("to"), &job["facts"]))?;
    book.rename(&row.id(), job.text("to"))
}

fn blank(v: &Val) -> bool {
    !v.truthy() || matches!(v.text().trim(), "" | "0")
}

fn lacks(book: &Book, row: &Row, column: &str, linked: Option<(&str, &str)>) -> Res<bool> {
    let v = row.at(column);
    match linked {
        Some((table, label)) if !blank(v) => Ok(book.row(&format!("select {label} from {table} where ID=?"), &[&v.text()])?.is_none_or(|r| blank(&r.vals[0]))),
        _ => Ok(blank(v)),
    }
}

fn carried(book: &Book, keep: &Row, drop: &[Row], job: &Value) -> Res<Cols<'static>> {
    let mut cols: Cols = vec![];
    for add in job.list("adds") {
        let Some((_, column, linked)) = CARRY.iter().find(|c| c.0 == add.text("name")) else { return refused(crate::book::VERSION) };
        let v = if *column == "Commnt" {
            let same = |row: &Row, own: &Value| row.text("Commnt") == own.text("comment");
            if !same(keep, &job["keep"]) || !drop.iter().zip(job.list("drop")).all(|(r, j)| same(r, j)) {
                return refused(STALE);
            }
            add.text("text").into()
        } else {
            let from = add.get("from").map(py::shown).unwrap_or_default();
            let Some(source) = drop.iter().find(|d| d.id() == from) else { return refused(STALE) };
            if lacks(book, source, column, *linked)? {
                return refused(STALE);
            }
            let v = source.at(column).clone();
            if !lacks(book, keep, column, *linked)? && !(*column == "StockDate" && v.text() < keep.text(column)) {
                return refused(STALE);
            }
            v
        };
        cols.retain(|c| c.0 != *column);
        cols.push((column, v));
    }
    Ok(cols)
}

fn merge(book: &mut Ledger, job: &Value) -> Res<Vec<(String, Cols<'static>)>> {
    let keep = found(book.book, &job["keep"], job["keep"].text("path"))?;
    let drop = job.list("drop").iter().map(|d| found(book.book, d, d.text("path"))).collect::<Res<Vec<_>>>()?;
    let (own, ids): (String, Vec<String>) = (keep.id(), drop.iter().map(Row::id).collect());
    if ids.is_empty() || ids.contains(&own) || ids.iter().collect::<HashSet<_>>().len() < ids.len() {
        return refused("This group cannot be merged.");
    }
    let within = marks(&ids);
    if book.book.row(&format!("select 1 from djmdSongHotCueBanklist where ContentID in ({within}) and rb_local_deleted=0 limit 1"), &args(&ids))?.is_some() {
        return refused("A track is used in a hot cue bank. Take it out there first.");
    }
    let adds = carried(book.book, &keep, &drop, job)?;
    if let Some((_, cover)) = adds.iter().find(|a| a.0 == "ImagePath") {
        for row in drop.iter().filter(|r| r.at("ImagePath").same(cover)) {
            book.set("DjmdContent", &row.id(), vec![("ImagePath", keep.at("ImagePath").clone())])?;
        }
    }
    let mut wanted: Cols = vec![];
    let file = job.get("file").map(py::shown).unwrap_or_default();
    if let Some(source) = drop.iter().find(|d| d.id() == file).filter(|s| plain(&s.text("FolderPath")) != plain(&keep.text("FolderPath"))) {
        let path = source.text("FolderPath");
        there(&path, &job["facts"])?;
        let new = described(&path, &job["facts"]);
        book.set("DjmdContent", &own, new.clone())?;
        book.set("DjmdContent", &source.id(), FILE.iter().map(|k| (*k, keep.at(k).clone())).collect())?;
        book.book.area.check_analysis(job["keep"].text("anlz"), &keep.text("AnalysisDataPath"))?;
        book.rename(&own, &path)?;
        wanted.extend(new);
    }
    let rated = job.get("rating").is_none_or(truthy);
    let best = drop.iter().filter(|_| rated).chain([&keep]).map(|r| r.int("Rating")).max().unwrap_or(0);
    let Some(plays) = drop.iter().chain([&keep]).try_fold(0i64, |n, r| n.checked_add(r.int("DJPlayCount"))) else {
        return refused("The play count is too large.");
    };
    let mut totals: Cols = vec![("Rating", best.into()), ("DJPlayCount", plays.into())];
    totals.retain(|(k, v)| v.int() != keep.int(k));
    totals.extend(adds);
    book.set("DjmdContent", &own, totals.clone())?;
    wanted.extend(totals);
    let mut checks = vec![(own.clone(), wanted)];
    for (class, table, place) in PLACES {
        let spot = |r: &Row| if place.is_empty() { String::new() } else { r.text(place) };
        let mut held: HashSet<String> = book.book.rows(&format!("select * from {table} where ContentID=? and rb_local_deleted=0"), &[&own])?.iter().map(spot).collect();
        for row in book.book.rows(&format!("select * from {table} where ContentID in ({within}) and rb_local_deleted=0 order by TrackNo, ID"), &args(&ids))? {
            let cols = if held.insert(spot(&row)) { vec![("ContentID", own.as_str().into())] } else { vec![("rb_local_deleted", Val::Int(1))] };
            book.set(class, &row.id(), cols)?;
        }
    }
    for row in book.book.rows(&format!("select ID from djmdSongHistory where ContentID in ({within}) and rb_local_deleted=0 order by ID"), &args(&ids))? {
        book.set("DjmdSongHistory", &row.id(), vec![("ContentID", own.as_str().into())])?;
    }
    if book.book.row("select 1 from sqlite_master where type='table' and name='djmdRecommendLike'", &[])?.is_some() {
        let pair = |r: &Row| BTreeSet::from([r.text("ContentID1"), r.text("ContentID2")]);
        let all = book.book.rows("select * from djmdRecommendLike where rb_local_deleted=0 order by ID", &[])?;
        let (mine, others): (Vec<_>, Vec<_>) = all.iter().partition(|r| pair(r).iter().any(|i| ids.contains(i)));
        let mut known: HashSet<BTreeSet<String>> = others.into_iter().map(pair).collect();
        for row in mine {
            let new = ["ContentID1", "ContentID2"].map(|k| if ids.contains(&row.text(k)) { own.clone() } else { row.text(k) });
            let cols = if new[0] == new[1] || !known.insert(BTreeSet::from(new.clone())) {
                vec![("rb_local_deleted", Val::Int(1))]
            } else {
                vec![("ContentID1", new[0].as_str().into()), ("ContentID2", new[1].as_str().into())]
            };
            book.set("DjmdRecommendLike", &row.id(), cols)?;
        }
    }
    for id in &ids {
        book.set("DjmdContent", id, vec![("rb_local_deleted", Val::Int(1))])?;
        checks.push((id.clone(), vec![("rb_local_deleted", Val::Int(1))]));
    }
    Ok(checks)
}

fn undo(book: &mut Ledger, receipt: &Value) -> Res<()> {
    for item in receipt.list("rows").iter().rev() {
        let (class, id) = (item.get(0).and_then(Value::as_str).unwrap_or(""), item.get(1).map(py::shown).unwrap_or_default());
        let Some(own) = table(class) else { return refused(CHANGED) };
        let Some(row) = book.book.get(own, &id)? else { return refused(CHANGED) };
        let empty = Map::new();
        let change = item.get(2).and_then(Value::as_object).unwrap_or(&empty);
        let pair = |v: &Value, n: usize| Val::of(v.get(n).unwrap_or(&Value::Null));
        if change.iter().any(|(k, v)| !row.at(k).same(&pair(v, 1)) || !row.names.contains(k)) {
            return refused(CHANGED);
        }
        book.set(class, &id, change.iter().map(|(k, v)| (k.as_str(), pair(v, 0))).collect())?;
    }
    for item in receipt.list("names") {
        let word = |n: usize| item.get(n).and_then(Value::as_str).unwrap_or("").to_string();
        let (rel, old, new) = (word(0), word(1), word(2));
        let Some(data) = book.book.area.read(&rel)? else { continue };
        let path = old.strip_prefix("?/").map(|n| format!("/{n}")).unwrap_or_else(|| old.clone());
        let own = anlz::named(&data, &path)?;
        if own.old.as_deref() != Some(&new) {
            return refused(CHANGED);
        }
        book.names.push(json!([rel, new, old]));
        let dat = format!("{}.DAT", rel.strip_prefix("share").unwrap_or(&rel).rsplit_once('.').map(|p| p.0).unwrap_or(&rel));
        match book.book.row("select ID from djmdContent where AnalysisDataPath=? limit 1", &[&dat])? {
            Some(row) => filed(book.book, &row.id(), vec![Fresh { rel, data: own.data }])?,
            None => book.book.area.stage(&rel, own.data)?,
        }
    }
    Ok(())
}

fn timed(book: &mut Book) -> Res<()> {
    if !book.area.has_tree()? {
        return Ok(());
    }
    for row in book.rows("select ID, updated_at from djmdPlaylist", &[])? {
        let (id, Some(at)) = (row.id(), time::read(&row.text("updated_at"))) else { continue };
        if id.parse::<i64>().is_err() {
            continue;
        }
        let Some(own) = book.area.lists()?.time(&id)? else { continue };
        let gap = (at.secs * 1000 - own) as f64 + at.micros as f64 / 1000.0;
        if gap.abs() > 1000.0 {
            book.area.lists()?.stamp(&id, naive_millis(at))?;
        }
    }
    book.area.save_lists()
}

struct Files<'p> {
    plan: &'p Value,
    receipt: Option<&'p Value>,
}

impl Step for Files<'_> {
    fn change(&self, book: &mut Book) -> Res<Outcome> {
        let mut own = Ledger { book, rows: vec![], names: vec![] };
        if let Some(receipt) = self.receipt {
            undo(&mut own, receipt)?;
        }
        for job in self.plan.list("relink") {
            relink(&mut own, job)?;
        }
        let mut checks = vec![];
        for job in self.plan.list("merge") {
            checks.push(merge(&mut own, job)?);
        }
        if own.rows.is_empty() {
            return refused("There is nothing to change.");
        }
        let (rows, names) = (own.rows, own.names);
        timed(book)?;
        let mut paths = std::collections::HashMap::<String, usize>::new();
        if !self.plan.list("relink").is_empty() {
            for row in book.rows("select FolderPath from djmdContent where rb_local_deleted=0", &[])? {
                *paths.entry(plain(&row.vals[0].text())).or_default() += 1;
            }
        }
        for job in self.plan.list("relink") {
            let row = found(book, job, job.text("to"))?;
            let path = plain(&row.text("FolderPath"));
            if paths.get(&path) != Some(&1) {
                return refused("That file already belongs to another track.");
            }
        }
        for (job, all) in self.plan.list("merge").iter().zip(&checks) {
            let ids = words(job);
            for (_, table, _) in PLACES.iter().chain(&[("", "djmdSongHistory", "")]) {
                let left = book.row(&format!("select 1 from {table} where ContentID in ({}) and rb_local_deleted=0 limit 1", marks(&ids)), &args(&ids))?;
                need(left.is_none(), "The merge is not complete.")?;
            }
            for (n, (id, cols)) in all.iter().enumerate() {
                let Some(row) = book.get("djmdContent", id)? else { return failed("The kept track is not there.") };
                need(n > 0 || !row.on("rb_local_deleted"), "The kept track is not there.")?;
                let last = |k: &str| cols.iter().rev().find(|c| c.0 == k).map(|c| &c.1);
                need(cols.iter().all(|(k, _)| last(k).is_some_and(|v| v.stored_as(row.at(k)))), "The kept track is not as planned.")?;
            }
        }
        Ok(py::map(vec![("rows", rows.into()), ("names", names.into())]))
    }
}

fn words(job: &Value) -> Vec<String> {
    job.list("drop").iter().filter_map(|d| d.get("id")).map(py::shown).collect()
}

pub fn run(plan: &Value, library: &Path, backups: Option<&Path>) -> Res<()> {
    crate::shape::files(plan)?;
    let receipt = plan.get("undo").map(|path| crate::tracks::read(Path::new(&py::shown(path)))).transpose()?;
    let tag = if receipt.is_some() { "undo-files" } else if plan.some("merge").is_some() { "merge" } else { "relink" };
    let own = guard::alone(library, backups)?;
    for song in plan.list("relink").iter().chain(plan.list("merge").iter().map(|job| &job["keep"])) {
        crate::area::owned(&own.share, song.text("anlz"))?;
    }
    let after = |outcome: &Outcome, saved: &Path, _: i64, _: &Value| crate::sets::receipt(saved, &Value::Object(outcome.clone()));
    let (outcome, saved) = guard::write(&own, tag, &Files { plan, receipt: receipt.as_ref() }, &after)?;
    let count = outcome["rows"].as_array().map(Vec::len).unwrap_or(0);
    say("done", vec![("receipt", saved.join("receipt.json").to_string_lossy().into()), ("rows", count.into())]);
    Ok(())
}
