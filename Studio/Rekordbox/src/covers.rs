use crate::book::{Book, AGAIN};
use crate::db::{Row, Val};
use crate::hash;
use crate::py::{self, Ask};
use crate::removals::known;
use crate::trouble::{need, refused, Res};
use crate::writer::size;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;

pub const SIZES: [(&str, &str); 3] = [("", "artwork.jpg"), ("_m", "artwork_m.jpg"), ("_s", "artwork_s.jpg")];

pub type Pictures = Vec<(&'static str, Vec<u8>)>;

pub fn pictures(folder: &Path, name: &str) -> Res<Pictures> {
    let stem = match name.strip_suffix(".jpg") {
        Some(stem) if !name.contains('/') => stem,
        _ => return refused("A cover is not ready. Try again."),
    };
    let read = |(part, to): (&str, &'static str)| std::fs::read(folder.join(format!("{stem}{part}.jpg"))).ok().map(|data| (to, data));
    match SIZES.into_iter().map(read).collect::<Option<Pictures>>() {
        Some(all) => Ok(all),
        None => refused("A cover file is missing. Choose the cover again."),
    }
}

pub fn base(book: &Book) -> Res<String> {
    let kept = if crate::place::copied() { crate::place::kept(book.con)? } else { None };
    let root = kept.or_else(|| book.area.under.clone()).unwrap_or_else(|| book.area.share.clone());
    Ok(root.to_string_lossy().into_owned())
}

pub fn file(book: &mut Book, root: &str, song: &str, own: &str, path: &str, data: &[u8], uuid: String, made: Option<&str>) -> Res<()> {
    let mut cols: Vec<(&str, Val)> = vec![
        ("ID", format!("{own}_{}", py::quoted(path)).into()), ("ContentID", song.into()), ("Path", path.into()), ("Hash", hash::md5(data).into()), ("Size", Val::Int(data.len() as i64)),
        ("rb_local_path", format!("{root}{path}").into()), ("rb_file_hash_dirty", Val::Int(0)), ("rb_local_file_status", Val::Int(0)), ("rb_in_progress", Val::Int(0)), ("rb_process_type", Val::Int(0)),
        ("rb_priority", Val::Int(50)), ("rb_file_size_dirty", Val::Int(0)), ("UUID", uuid.into()),
    ];
    if let Some(at) = made {
        cols.push(("created_at", at.into()));
    }
    book.add("contentFile", cols)?;
    Ok(())
}

pub fn beside(path: &str, name: &str) -> String {
    format!("{}/{name}", path.rsplit_once('/').map(|p| p.0).unwrap_or(""))
}

pub struct New {
    pub images: Map<String, Value>,
}

pub fn change(book: &mut Book, plan: &Value) -> Res<New> {
    known(plan)?;
    let folder = Path::new(plan.text("folder"));
    let mut before: HashMap<String, Row> = HashMap::new();
    for song in plan.list("songs") {
        if let Some(row) = book.get("djmdContent", song.text("id"))? {
            before.insert(song.text("id").into(), row);
        }
    }
    let (mut done, mut files): (Vec<(String, String, String)>, HashMap<String, Pictures>) = (vec![], HashMap::new());
    for song in plan.list("songs") {
        let Some(row) = before.get(song.text("id")).filter(|r| !r.on("rb_local_deleted")) else { continue };
        let own = row.text("UUID");
        if own != song.text("uuid") {
            return refused(AGAIN);
        }
        let old = row.text("ImagePath");
        let path = match song.some("cover").and_then(Value::as_str) {
            Some(cover) => {
                let data = pictures(folder, cover)?;
                let Some(space) = hash::uuid_bytes(&own) else { return refused(AGAIN) };
                let mark = hash::uuid5(&space, &hash::hex(&hash::sha256(&data[0].1)));
                let path = format!("/PIONEER/Artwork/{}/{}/artwork.jpg", &mark[..3], &mark[3..]);
                files.insert(path.clone(), data);
                path
            }
            None => song.text("image").to_string(),
        };
        let length = size(&row.text("FolderPath"), row.at("FileSize"));
        if path == old && length.same(row.at("FileSize")) {
            continue;
        }
        let after = book.step("djmdContent", &row.id(), vec![("ImagePath", path.as_str().into()), ("FileSize", length)])?;
        need(after.text("ImagePath") == path, "A cover was not written as planned.")?;
        match done.iter_mut().find(|d| d.0 == row.id()) {
            Some(there) => *there = (row.id(), old, path),
            None => done.push((row.id(), old, path)),
        }
    }
    let root = base(book)?;
    for (id, _, path) in &done {
        let own = before[id].text("UUID");
        let Some(data) = files.get(path) else { continue };
        if book.row("select 1 from contentFile where ID=?", &[&format!("{own}_{}", py::quoted(path))])?.is_some() {
            continue;
        }
        let mark = hash::uuid5(&hash::uuid_bytes(&own).unwrap_or_default(), path);
        file(book, &root, id, &own, path, &data[0].1.clone(), mark, None)?;
    }
    for (_, _, path) in &done {
        for (name, data) in files.get(path).into_iter().flatten() {
            book.area.lay(&format!("share{}", beside(path, name)), data.clone())?;
        }
    }
    Ok(New { images: done.into_iter().map(|(id, old, _)| (id, old.into())).collect() })
}
