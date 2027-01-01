use crate::backup::{self, prune};
use crate::book::{Book, VERSION};
use crate::db;
use crate::guard::{self, keep, Mended, Outcome, Step, LAST, PENDING};
use crate::place;
use crate::py::{truthy, Ask};
use crate::say::say;
use crate::time::Moment;
use crate::trouble::{refused, Res, Trouble};
use crate::writer::{told, Totals, Writer};
use crate::{added, covers, lists, mytags, orders, past, removals, sets, shape, sieve};
use rusqlite::Connection;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::Path;

const TAG: &str = "publish";
const KEPT: usize = 10;

pub fn read(path: &Path) -> Res<Value> {
    let text = fs::read(path).map_err(|_| Trouble::Failed("The plan cannot be read.".into()))?;
    serde_json::from_slice(&text).map_err(|_| Trouble::Failed("The plan cannot be read.".into()))
}

struct Tracks {
    plan: RefCell<Value>,
    skipped: RefCell<Vec<Value>>,
}

impl Step for Tracks {
    fn change(&self, book: &mut Book) -> Res<Outcome> {
        let (start, sift) = (book.usn, !book.area.live);
        let (mut own, mut skipped) = (self.plan.borrow_mut(), self.skipped.borrow_mut());
        if sift {
            *skipped = sieve::sift(book, &mut own)?;
        }
        let plan = own.clone();
        let part = |key: &str| plan.some(key);
        let (mut all, mut out, mut wrapped) = (Totals::default(), Map::new(), false);
        let (mut fresh, mut images) = (None, Map::new());
        if let Some(plan) = part("added") {
            let new = added::change(book, plan)?;
            (wrapped, all.files) = (true, new.files);
            fresh = Some(new);
        }
        if let Some(plan) = part("tags") {
            let new = mytags::change(book, plan)?;
            wrapped = true;
            out.insert("tags".into(), new.tags.into());
        }
        if let Some(plan) = part("covers") {
            let new = covers::change(book, plan)?;
            wrapped = true;
            images = new.images;
        }
        let mut cut: Vec<&str> = vec![];
        if let Some(plan) = part("removed") {
            let gone = removals::change(book, plan)?;
            wrapped = true;
            all.tracks += gone.tracks;
            all.lists += gone.lists;
            cut = plan.list("lists").iter().map(|l| l.text("id")).collect();
        }
        let mut moved = vec![];
        if let Some(plan) = part("order") {
            let new = orders::change(book, plan)?;
            wrapped = true;
            all.lists += new.lists.len() as i64;
            all.lists -= cut.iter().collect::<HashSet<_>>().iter().filter(|id| new.lists.iter().any(|l| l == **id)).count() as i64;
            moved = new.lists;
        }
        if !plan.list("tracks").is_empty() || !plan.list("lists").is_empty() {
            let (done, cuts) = Writer { plan: &plan, }.change(book)?;
            all.tracks += done.tracks;
            all.lists += done.lists;
            all.files += done.files;
            skipped.extend(sieve::cut(&mut own, cuts));
        }
        let listed: HashSet<&str> = own.list("tracks").iter().map(|t| t.text("id")).collect();
        all.tracks += images.keys().filter(|id| !listed.contains(id.as_str())).count() as i64;
        let smart = part("smart");
        if let Some(plan) = smart {
            lists::change(book, plan)?;
            all.lists += plan.list("lists").len() as i64;
        }
        if let Some(new) = &fresh {
            all.tracks += new.songs.iter().filter(|id| !listed.contains(id.as_str()) && !images.contains_key(*id)).count() as i64;
            all.lists += new.lists.iter().filter(|id| !cut.contains(&id.as_str()) && !moved.contains(id)).count() as i64;
        }
        let dry = book.usn == start && (wrapped || smart.is_none());
        let (mut played, mut left) = (vec![], vec![]);
        for set in plan.list("sets") {
            let done = if sift { book.attempt(|book| sets::send(book, set)) } else { sets::send(book, set) };
            match done {
                Ok(done) => {
                    played.push(done);
                    left.push(set.clone());
                }
                Err(why) if !sift || why.everywhere() => return Err(why),
                Err(why) => skipped.push(json!({"set": set["set"]["mark"], "reason": told(why)})),
            }
        }
        if dry {
            if played.is_empty() {
                return Err(Trouble::Settled);
            }
            (all, out, images) = (Totals::default(), Map::new(), Map::new());
        }
        if part("sets").is_some() {
            own["sets"] = left.into();
            out.insert("sets".into(), played.into());
        }
        for (key, n) in [("tracks", all.tracks), ("lists", all.lists), ("files", all.files), ("steps", book.usn - start)] {
            out.insert(key.into(), n.into());
        }
        out.insert("images".into(), images.into());
        Ok(out)
    }
}

pub fn write(path: &Path, library: &Path, backups: Option<&Path>) -> Res<()> {
    let mut plan = read(path)?;
    if plan.number("schema") != Some(1) {
        return refused(VERSION);
    }
    shape::tracks(&plan)?;
    let own = guard::alone(library, backups)?;
    place::closed()?;
    let mut ids = Map::new();
    if plan.some("added").is_some() && !own.backups.join(PENDING).is_file() {
        let con = db::look(&own.library.join("master.db"))?;
        (plan, ids) = added::moved(&plan, &con)?;
    }
    let told = |outcome: &Outcome| {
        let made = outcome.get("sets").and_then(Value::as_array).map_or(0, Vec::len);
        let count = |key: &str| outcome.get(key).cloned().unwrap_or(0.into());
        [("tracks", count("tracks")), ("lists", count("lists")), ("files", count("files")), ("tags", count("tags")), ("sets", made.into())]
    };
    let after = |outcome: &Outcome, saved: &Path, now: i64, states: &Value| {
        sets::receipt(saved, &told(outcome).into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Map<_, _>>().into())?;
        let mut last = Map::new();
        last.insert("schema".into(), 1.into());
        last.insert("states".into(), states.clone());
        last.insert("backup".into(), saved.file_name().unwrap_or_default().to_string_lossy().into());
        last.insert("date".into(), Moment::now().float().into());
        last.insert("count".into(), now.into());
        last.insert("steps".into(), outcome.get("steps").cloned().unwrap_or(0.into()));
        last.extend(told(outcome).map(|(k, v)| (k.to_string(), v)));
        keep(&own.backups.join(LAST), &Value::Object(last))
    };
    let step = Tracks { plan: RefCell::new(plan),  skipped: RefCell::default() };
    let written = guard::write(&own, TAG, &step, &after);
    let (plan, skipped) = (step.plan.into_inner(), step.skipped.into_inner());
    let (outcome, saved) = match written {
        Err(Trouble::Settled) => {
            say("done", vec![("tracks", 0.into()), ("lists", 0.into()), ("files", 0.into()), ("ids", ids.into()), ("skipped", skipped.into())]);
            return Ok(());
        }
        other => other?,
    };
    let empty = vec![];
    let sets = outcome.get("sets").and_then(Value::as_array).unwrap_or(&empty);
    let made: Vec<Value> = plan.list("sets").iter().zip(sets).map(|(plan, row)| json!({"mark": plan["set"]["mark"], "history": row["history"]})).collect();
    let images = outcome.get("images").cloned().unwrap_or(0.into());
    prune(&own.backups, &own.library, TAG, KEPT, &saved, &[]);
    let mut rest = vec![("backup", saved.to_string_lossy().into()), ("images", images), ("ids", ids.into()), ("made", made.into()), ("skipped", skipped.into())];
    rest.extend(told(&outcome));
    say("done", rest);
    Ok(())
}

pub fn restore(library: &Path, backups: Option<&Path>) -> Res<()> {
    let own = guard::alone(library, backups)?;
    place::closed()?;
    place::free(&own.library)?;
    let left = own.backups.join(PENDING);
    let again = read(&left).is_ok_and(|v| v.some("again").is_some_and(truthy));
    if guard::recover(&own)? != Mended::Nothing {
        say("undone", vec![("again", again.into())]);
        return Ok(());
    }
    let mark = own.backups.join(LAST);
    if !mark.is_file() {
        return refused("There is no backup to restore.");
    }
    let last = read(&mark)?;
    let saved = own.backups.join(last.text("backup"));
    let Some(manifest) = backup::manifest(&saved).filter(|_| !last.text("backup").is_empty()) else { return refused("The backup is gone.") };
    if Path::new(manifest.text("rb_dir")) != own.library {
        return refused("The last publish went to another Rekordbox library. Nothing was restored.");
    }
    let (count, steps) = (last.number("count").unwrap_or(-1), last.number("steps").unwrap_or(0));
    if last.list("states").len() < 2 {
        return refused("This backup has no record of the expected library contents. Automatic restore stopped.");
    }
    if guard::count(&own.library)? != count || last["states"][1] != guard::fingerprint(&own.library)? || !guard::unchanged(&own, &last["states"], false)? {
        return refused("Rekordbox was changed after this publish. Restoring would undo that too.");
    }
    backup::whole(&saved).map_err(|why| if let Trouble::Failed(why) = why { Trouble::Refused(why) } else { why })?;
    let owner = |con: Res<Connection>| con.and_then(|con| db::one(&con, "select DBID from djmdProperty", &[])).map(|v| v.text());
    if owner(db::alone(&saved.join("master.db")))? != owner(db::look(&own.library.join("master.db")))? {
        return refused("The last publish went to another Rekordbox library. Nothing was restored.");
    }
    let extra: Vec<String> = manifest["extra"].as_object().into_iter().flatten().map(|(rel, _)| rel.clone()).collect();
    let new = backup::make(&own.library, &own.share, &own.backups, past::TAG, &extra, &[&saved])?;
    let bare = db::alone(&saved.join("master.db")).and_then(|con| db::count(&con)).ok();
    guard::marked(&own, &json!({"schema": 1, "library": own.library.to_string_lossy(), "backup": saved.to_string_lossy(), "counts": [count - steps, count], "again": true, "bare": bare, "states": last["states"]}))?;
    fs::remove_file(&mark)?;
    guard::undo(&saved, &own, &Value::Null)?;
    fs::remove_file(&left)?;
    prune(&own.backups, &own.library, past::TAG, past::KEPT, &new, &[]);
    say("undone", vec![("again", true.into())]);
    Ok(())
}

#[cfg(test)]
#[test]
fn pruning_stays_with_the_library() {
    let root = std::env::temp_dir().join(format!("nu-prune-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let make = |n, owner| {
        let folder = root.join(format!("20260101-00000{n}-publish"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("manifest.json"), json!({"rb_dir":owner}).to_string()).unwrap();
        folder
    };
    let other = make(1, "other");
    let old = make(2, "this");
    let new = make(3, "this");
    prune(&root, Path::new("this"), TAG, 1, &new, &[]);
    assert!(other.exists() && !old.exists() && new.exists());
    fs::remove_dir_all(root).unwrap();
}
