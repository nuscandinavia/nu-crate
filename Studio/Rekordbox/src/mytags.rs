use crate::book::Book;
use crate::db::Val;
use crate::py::{shown, Ask};
use crate::removals::{known, words};
use crate::trouble::{need, refused, Res};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const AGAIN: &str = "Rekordbox has newer My Tags. Look at the list and try again.";
const ROOM: usize = 50;

#[derive(Clone)]
struct Tag {
    id: String,
    name: String,
    seq: Option<i64>,
    kind: Option<i64>,
    parent: String,
    uuid: String,
    gone: bool,
}

#[derive(Clone)]
struct Link {
    id: String,
    tag: String,
    song: String,
    gone: bool,
}

struct Edit<'b, 'c, 'p> {
    book: &'b mut Book<'c>,
    plan: &'p Value,
    tags: Vec<Tag>,
    links: Vec<Link>,
    touched: HashSet<String>,
    songs: HashSet<String>,
}

impl Edit<'_, '_, '_> {
    fn tag(&self, id: &str) -> Option<usize> {
        self.tags.iter().position(|t| t.id == id)
    }
    fn live(&self, id: &str) -> Option<usize> {
        self.tag(id).filter(|n| !self.tags[*n].gone)
    }
    fn inside(&self, group: &str) -> Vec<usize> {
        let mut all: Vec<usize> = (0..self.tags.len()).filter(|n| self.tags[*n].parent == group && self.tags[*n].kind != Some(1) && !self.tags[*n].gone).collect();
        all.sort_by_key(|n| (self.tags[*n].seq.unwrap_or(0), self.tags[*n].id.clone()));
        all
    }
    fn last(&self, group: &str) -> i64 {
        self.inside(group).iter().map(|n| self.tags[*n].seq.unwrap_or(0)).max().unwrap_or(0) + 1
    }
    fn put(&mut self, n: usize, usn: i64, cols: Vec<(&str, Val)>) -> Res<()> {
        let id = self.tags[n].id.clone();
        self.book.put("djmdMyTag", &id, usn, cols).map(|_| ())
    }
    fn number(&mut self, rows: Vec<usize>, usn: Option<i64>) -> Res<()> {
        for (n, row) in rows.into_iter().enumerate() {
            let n = n as i64 + 1;
            if self.tags[row].seq != Some(n) {
                let usn = usn.unwrap_or_else(|| self.book.next());
                self.put(row, usn, vec![("Seq", n.into())])?;
                self.tags[row].seq = Some(n);
            }
        }
        Ok(())
    }
    fn home(&self, group: &str) -> Res<()> {
        match self.live(group) {
            Some(n) if self.tags[n].kind == Some(1) => Ok(()),
            _ => refused(AGAIN),
        }
    }
    fn drop(&mut self, n: usize, usn: i64) -> Res<()> {
        let id = self.links[n].id.clone();
        self.book.put("djmdSongMyTag", &id, usn, vec![("rb_local_deleted", Val::Int(1))])?;
        self.links[n].gone = true;
        Ok(())
    }

    fn apply(&mut self) -> Res<()> {
        let plan = self.plan;
        for new in plan.list("create") {
            let (id, name, group, uuid) = (new.text("id"), new.text("name"), new.text("group"), new.text("uuid"));
            if let Some(n) = self.tag(id) {
                let own = &self.tags[n];
                if own.gone || (own.name.as_str(), own.parent.as_str(), own.uuid.as_str()) != (name, group, uuid) {
                    return refused(AGAIN);
                }
                continue;
            }
            self.home(group)?;
            let seq = self.last(group);
            self.book.add("djmdMyTag", vec![("ID", id.into()), ("Seq", seq.into()), ("Name", name.into()), ("Attribute", Val::Int(0)), ("ParentID", group.into()), ("UUID", uuid.into())])?;
            self.tags.push(Tag { id: id.into(), name: name.into(), seq: Some(seq), kind: Some(0), parent: group.into(), uuid: uuid.into(), gone: false });
            self.touched.insert(id.into());
        }
        for item in plan.list("rename") {
            let (id, name) = (item.text("id"), item.text("name"));
            let Some(n) = self.live(id).filter(|n| [item.text("was"), name].contains(&self.tags[*n].name.as_str())) else { return refused(AGAIN) };
            if self.tags[n].name != name {
                let usn = self.book.next();
                self.put(n, usn, vec![("Name", name.into())])?;
                self.tags[n].name = name.into();
                self.touched.insert(id.into());
            }
        }
        let mut order: Vec<String> = vec![];
        for item in plan.list("move") {
            let (id, group, was) = (item.text("id"), item.text("group"), item.text("was"));
            let Some(n) = self.live(id).filter(|n| [was, group].contains(&self.tags[*n].parent.as_str())) else { return refused(AGAIN) };
            if self.tags[n].parent != group {
                self.home(group)?;
                let (last, usn) = (self.last(group), self.book.next());
                self.put(n, usn, vec![("ParentID", group.into()), ("Seq", last.into())])?;
                self.tags[n].parent = group.into();
                self.tags[n].seq = Some(last);
                self.touched.insert(id.into());
                order.push(was.into());
            }
        }
        for item in plan.list("delete") {
            let (id, group) = (item.text("id"), item.text("group"));
            let Some(n) = self.live(id) else { continue };
            if (self.tags[n].name.as_str(), self.tags[n].parent.as_str()) != (item.text("name"), group) {
                return refused(AGAIN);
            }
            let usn = self.book.next();
            self.put(n, usn, vec![("rb_local_deleted", Val::Int(1))])?;
            self.tags[n].gone = true;
            self.number(self.inside(group), Some(usn))?;
            for link in 0..self.links.len() {
                if self.links[link].tag == id && !self.links[link].gone {
                    self.drop(link, usn)?;
                }
            }
            self.touched.insert(id.into());
        }
        let mut wanted: HashMap<String, Vec<String>> = HashMap::new();
        for item in plan.list("orders") {
            order.push(item.text("group").into());
            wanted.insert(item.text("group").into(), words(item, "ids"));
        }
        let mut done = HashSet::new();
        for group in order.into_iter().filter(|g| done.insert(g.clone())) {
            self.home(&group)?;
            let ids = wanted.get(&group).cloned().unwrap_or_default();
            let mut rows = self.inside(&group);
            rows.sort_by_key(|n| ids.iter().rposition(|id| *id == self.tags[*n].id).unwrap_or(ids.len()));
            self.number(rows, None)?;
        }
        for n in 0..self.tags.len() {
            if self.tags[n].kind != Some(1) || self.tags[n].gone {
                continue;
            }
            let id = self.tags[n].id.clone();
            let own = self.inside(&id);
            let twice = own.iter().filter(|n| self.touched.contains(&self.tags[**n].id)).any(|a| own.iter().filter(|b| self.tags[**b].name == self.tags[*a].name).count() > 1);
            let more = || plan.list("create").iter().chain(plan.list("move")).any(|new| new.text("group") == id);
            if twice || own.len() > ROOM && more() {
                return refused(AGAIN);
            }
        }
        self.tick()
    }

    fn tick(&mut self) -> Res<()> {
        let mut held: HashMap<(String, String), Vec<usize>> = HashMap::new();
        for (n, link) in self.links.iter().enumerate().filter(|(_, l)| !l.gone) {
            held.entry((link.tag.clone(), link.song.clone())).or_default().push(n);
        }
        for (on, part) in [(false, "off"), (true, "on")] {
            for pair in self.plan.list(part) {
                let (tag, song) = (pair.get(0).map(shown).unwrap_or_default(), pair.get(1).map(shown).unwrap_or_default());
                let Some(row) = self.book.row("select UUID, rb_local_deleted from djmdContent where ID=?", &[&song])?.filter(|r| !r.vals[1].truthy()) else { continue };
                let known = self.plan.get("songs").and_then(|s| s.get(&song)).and_then(Value::as_str);
                if known != Some(&row.vals[0].text()) || on && self.live(&tag).is_none() {
                    return refused(AGAIN);
                }
                let there = held.get(&(tag.clone(), song.clone())).cloned().unwrap_or_default();
                if on && there.is_empty() {
                    let (own, uuid) = (self.book.dice.uuid(), self.book.dice.uuid());
                    self.book.add("djmdSongMyTag", vec![("ID", own.as_str().into()), ("MyTagID", tag.as_str().into()), ("ContentID", song.as_str().into()), ("TrackNo", Val::Null), ("UUID", uuid.into())])?;
                    self.links.push(Link { id: own, tag: tag.clone(), song: song.clone(), gone: false });
                }
                if !on {
                    for link in &there {
                        let usn = self.book.next();
                        self.drop(*link, usn)?;
                    }
                }
                if on == there.is_empty() {
                    self.touched.insert(tag);
                    self.songs.insert(song);
                }
            }
        }
        Ok(())
    }

    fn proven(&self) -> Res<()> {
        for tag in self.tags.iter().filter(|t| self.touched.contains(&t.id)) {
            let Some(row) = self.book.get("djmdMyTag", &tag.id)? else { return refused(AGAIN) };
            let same = row.text("Name") == tag.name && row.text("ParentID") == tag.parent && row.at("Seq").whole() == tag.seq && row.on("rb_local_deleted") == tag.gone;
            need(same, "Rekordbox did not take the My Tags as planned.")?;
        }
        for pair in self.plan.list("on") {
            let (tag, song) = (pair.get(0).map(shown).unwrap_or_default(), pair.get(1).map(shown).unwrap_or_default());
            if self.songs.contains(&song) {
                let found = self.book.row("select 1 from djmdSongMyTag where MyTagID=? and ContentID=? and not rb_local_deleted", &[&tag, &song])?;
                need(found.is_some(), "Rekordbox did not take the My Tags as planned.")?;
            }
        }
        Ok(())
    }
}

pub struct New {
    pub tags: i64,
}

pub fn change(book: &mut Book, plan: &Value) -> Res<New> {
    known(plan)?;
    let start = book.usn;
    let tags = book.rows("select * from djmdMyTag order by rowid", &[])?;
    let links = book.rows("select ID, MyTagID, ContentID, rb_local_deleted from djmdSongMyTag order by rowid", &[])?;
    let tags = tags
        .iter()
        .map(|r| Tag { id: r.id(), name: r.text("Name"), seq: r.at("Seq").whole(), kind: r.at("Attribute").whole(), parent: r.text("ParentID"), uuid: r.text("UUID"), gone: r.on("rb_local_deleted") })
        .collect();
    let links = links.iter().map(|r| Link { id: r.vals[0].text(), tag: r.vals[1].text(), song: r.vals[2].text(), gone: r.vals[3].truthy() }).collect();
    let mut edit = Edit { book, plan, tags, links, touched: HashSet::new(), songs: HashSet::new() };
    edit.apply()?;
    edit.proven()?;
    let steps = edit.book.usn - start;
    Ok(New { tags: (edit.touched.len() as i64).max(steps.min(1)) })
}
