use crate::book::Book;
use crate::db::{Row, Val};
use crate::py::{lines, Ask};
use crate::say::say;
use crate::trouble::{need, refused, Res};
use crate::xml;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

const SMART: i64 = 4;
const FOLDER: i64 = 1;
const LIMIT: i64 = 128;
const BROKEN: &str = "The playlist file of Rekordbox cannot be read. Nothing was written.";

struct Fresh {
    id: String,
    cols: Vec<(&'static str, Val)>,
}

struct Lists {
    rows: Vec<Row>,
    place: HashMap<String, usize>,
}

impl Lists {
    fn read(book: &Book) -> Res<Self> {
        let rows = book.rows("select * from djmdPlaylist order by rowid", &[])?;
        let place = rows.iter().enumerate().map(|(n, r)| (r.id(), n)).collect();
        Ok(Lists { rows, place })
    }
    fn get(&self, id: &str) -> Option<&Row> {
        self.place.get(id).map(|n| &self.rows[*n])
    }
    fn live(&self, id: &str, kind: i64) -> Option<&Row> {
        self.get(id).filter(|r| !r.on("rb_local_deleted") && r.at("Attribute").whole() == Some(kind))
    }
    fn children(&self, parent: &str) -> Vec<&Row> {
        let mut inside: Vec<&Row> = self.rows.iter().filter(|r| !r.on("rb_local_deleted") && home(r) == parent).collect();
        inside.sort_by_key(|r| r.int("Seq"));
        inside
    }
}

fn home(row: &Row) -> String {
    Some(row.text("ParentID")).filter(|p| !p.is_empty()).unwrap_or_else(|| "root".into())
}

fn planned(found: &Lists, lists: &[Value]) -> Res<(Vec<String>, Vec<Fresh>)> {
    let (mut moved, mut dead, mut fresh, mut clash): (Vec<(String, String, Option<i64>)>, Vec<String>, Vec<Fresh>, Vec<Value>) = Default::default();
    for item in lists {
        let id = item.text("id");
        let there = found.live(id, SMART).map(|r| json!({"name": r.text("Name"), "parent": home(r), "rule": r.text("SmartList")}));
        let base = item.get("base").filter(|b| !b.is_null());
        let same = match (&there, base) {
            (None, None) => found.get(id).is_none(),
            (Some(a), Some(b)) => a == b,
            _ => false,
        };
        if !same {
            clash.push(id.into());
            continue;
        }
        if item.text("act") == "remove" {
            dead.push(id.into());
            continue;
        }
        let node = xml::read(item.text("rule")).ok().filter(|n| n.name == "NODE");
        let number = id.trim().parse::<i128>().map(|n| (n + (1 << 31)).rem_euclid(1 << 32) - (1 << 31)).ok();
        if node.is_none() || item.text("act") == "add" && node.and_then(|n| n.get("Id")?.parse::<i128>().ok()) != number {
            return refused(format!("The rules of “{}” cannot be written.", item.text("name")));
        }
        let parent = if found.live(item.text("parent"), FOLDER).is_some() { item.text("parent") } else { "root" };
        fresh.push(Fresh { id: id.into(), cols: vec![("Name", item.text("name").into()), ("ParentID", parent.into()), ("SmartList", item.text("rule").into())] });
        let place = item.get("place").and_then(crate::py::int);
        if place.is_some() || there.is_none_or(|t| t.text("parent") != parent) {
            moved.push((id.into(), parent.into(), place));
        }
    }
    if !clash.is_empty() {
        say("clash", vec![("lists", clash.into())]);
        return refused("Rekordbox changed a list you changed as well. Choose which version to keep.");
    }
    let mut parents: BTreeSet<String> = moved.iter().map(|m| m.1.clone()).collect();
    parents.extend(moved.iter().map(|m| &m.0).chain(&dead).filter_map(|id| found.get(id)).map(home));
    for parent in parents {
        let mut order: Vec<String> = found.children(&parent).iter().map(|r| r.id()).filter(|id| !moved.iter().any(|m| m.0 == *id) && !dead.contains(id)).collect();
        let last = (order.len() + moved.len()) as i64;
        let mut here: Vec<(i64, String)> = moved.iter().filter(|m| m.1 == parent).map(|m| (m.2.unwrap_or(last), m.0.clone())).collect();
        here.sort();
        for (place, id) in here {
            let at = if place < 0 { (order.len() as i64 + place).max(0) as usize } else { (place as usize).min(order.len()) };
            order.insert(at, id);
        }
        for (n, id) in order.into_iter().enumerate() {
            let seq = Val::Int(n as i64 + 1);
            let own = fresh.iter().position(|f| f.id == id);
            if own.is_some() || found.get(&id).is_none_or(|r| !r.at("Seq").same(&seq)) {
                match own {
                    Some(at) => fresh[at].cols.push(("Seq", seq)),
                    None => fresh.push(Fresh { id, cols: vec![("Seq", seq)] }),
                }
            }
        }
    }
    for item in &mut fresh {
        if let Some(row) = found.get(&item.id) {
            item.cols.retain(|(k, v)| !row.at(k).same(v));
        }
    }
    fresh.retain(|f| !f.cols.is_empty());
    Ok((dead, fresh))
}

fn swapped(node: &str, key: &str, value: &str) -> String {
    let (mut out, mut rest, mark) = (String::new(), node, format!("{key}=\""));
    while let Some(n) = rest.find(&mark) {
        let from = n + mark.len();
        let Some(end) = rest[from..].find('"') else { break };
        out.push_str(&rest[..from]);
        out.push_str(value);
        rest = &rest[from + end..];
    }
    out + rest
}

fn tree(mut text: String, touched: &[Row], millis: i64) -> Res<String> {
    for row in touched {
        let (name, home) = (xml::hex(&row.id())?, xml::home(&home(row))?);
        let mark = format!("<NODE Id=\"{name}\"");
        let found: Vec<(usize, usize)> = text.match_indices(&mark).filter_map(|(at, _)| Some((at, at + text[at..].find('>')? + 1))).collect();
        if found.len() > 1 {
            return refused("The playlist file of Rekordbox lists a playlist twice. Nothing was written.");
        }
        if let Some((from, to)) = found.first() {
            let node = swapped(&swapped(&text[*from..*to], "ParentId", &home), "Timestamp", &millis.to_string());
            text.replace_range(from..to, &node);
            continue;
        }
        let line = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let node = format!("        <NODE Id=\"{name}\" ParentId=\"{home}\" Attribute=\"{}\" Timestamp=\"{millis}\" Lib_Type=\"0\" CheckType=\"0\"/>{line}", row.text("Attribute"));
        if let Some(end) = text.find("</PLAYLISTS>") {
            let at = text[..end].trim_end_matches([' ', '\t']).len();
            text.insert_str(at, &node);
        } else if let Some(at) = text.find("<PLAYLISTS/>") {
            text.replace_range(at..at + 12, &format!("<PLAYLISTS>{line}{node}    </PLAYLISTS>"));
        } else {
            return refused(BROKEN);
        }
    }
    Ok(text)
}

pub fn change(book: &mut Book, plan: &Value) -> Res<()> {
    let lists = plan.list("lists");
    if plan.number("version") != Some(1) || lists.is_empty() {
        return refused("There is nothing to write.");
    }
    let found = Lists::read(book)?;
    let (dead, mut fresh) = planned(&found, lists)?;
    let was = book.area.tree()?;
    for id in &dead {
        let usn = book.next();
        for song in book.rows("select ID from djmdSongPlaylist where PlaylistID=? and rb_local_deleted=0", &[id])? {
            book.put("djmdSongPlaylist", &song.id(), usn, vec![("rb_local_deleted", Val::Int(1))])?;
        }
        book.put("djmdPlaylist", id, usn, vec![("rb_local_deleted", Val::Int(1))])?;
    }
    let rank = |f: &Fresh| {
        let own = |key: &str| f.cols.iter().find(|c| c.0 == key).map(|c| c.1.clone()).or_else(|| found.get(&f.id).map(|r| r.at(key).clone())).unwrap_or(Val::Null);
        (Some(own("ParentID").text()).filter(|p| !p.is_empty()).unwrap_or_else(|| "root".into()), own("Seq").int())
    };
    fresh.sort_by_key(rank);
    let mut new = 0;
    for item in &fresh {
        if found.get(&item.id).is_some() {
            book.step("djmdPlaylist", &item.id, item.cols.clone())?;
        } else {
            let uuid = book.dice.uuid();
            let mut cols = item.cols.clone();
            cols.extend([("ID", item.id.as_str().into()), ("Attribute", Val::Int(SMART)), ("UUID", uuid.into())]);
            book.add("djmdPlaylist", cols)?;
            new += 1;
        }
    }
    let smart = book.row("select count(*) from djmdPlaylist where Attribute=? and rb_local_deleted=0", &[&SMART])?.map(|r| r.vals[0].int()).unwrap_or(0);
    if smart > LIMIT && new > 0 {
        return refused(format!("Rekordbox allows {LIMIT} intelligent playlists."));
    }
    let after = Lists::read(book)?;
    let touched: Vec<Row> = dead.iter().chain(fresh.iter().map(|f| &f.id)).filter_map(|id| after.get(id).cloned()).collect();
    let text = tree(was.clone(), &touched, book.now.secs * 1000 + book.now.micros / 1000)?;
    proven(&after, &touched, &fresh, &was, &text)?;
    if text != was {
        book.area.retext(text)?;
    }
    Ok(())
}

fn proven(after: &Lists, touched: &[Row], fresh: &[Fresh], was: &str, text: &str) -> Res<()> {
    const WRONG: &str = "Rekordbox did not take the lists as planned.";
    for item in fresh {
        let Some(row) = after.get(&item.id) else { return need(false, WRONG) };
        need(item.cols.iter().all(|(k, v)| v.stored_as(row.at(k))), WRONG)?;
        if item.cols.iter().any(|c| c.0 == "Seq") {
            need(after.children(&home(row)).iter().enumerate().all(|(n, r)| r.at("Seq").whole() == Some(n as i64 + 1)), WRONG)?;
        }
    }
    let (root, mut nodes) = (xml::read(text)?, vec![]);
    root.all("NODE", &mut nodes);
    let known: HashMap<&str, &xml::Node> = nodes.iter().filter_map(|n| Some((n.get("Id")?, *n))).collect();
    let mut names = HashSet::new();
    for row in touched {
        let id = xml::hex(&row.id())?;
        if nodes.iter().filter(|node| node.get("Id") == Some(&id)).count() != 1 {
            return refused(BROKEN);
        }
        let fine = known.get(id.as_str()).is_some_and(|n| n.get("ParentId") == xml::home(&home(row)).ok().as_deref() && n.get("Attribute") == Some(&row.text("Attribute")));
        need(fine || row.on("rb_local_deleted"), "The playlist file of Rekordbox was not written as planned.")?;
        names.insert(format!("<NODE Id=\"{id}\""));
    }
    let others = |t: &str| -> Vec<String> { lines(t).into_iter().filter(|line| !names.iter().any(|n| line.contains(n)) && line.trim() != "</PLAYLISTS>" && !line.trim_start().starts_with("<PLAYLISTS")).map(String::from).collect() };
    need(others(text) == others(was), "Another playlist changed in the playlist file of Rekordbox.")
}
