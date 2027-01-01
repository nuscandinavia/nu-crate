use super::scan::joined;
use super::store;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

const VERSION: u64 = 1;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Book {
    version: u64,
    #[serde(default)]
    pub apart: Vec<Vec<String>>,
    #[serde(default)]
    pub merged: Vec<(String, String)>,
    #[serde(default)]
    pub left: Vec<String>,
}

#[derive(Deserialize, Default)]
pub struct Edit {
    #[serde(default)]
    apart: Vec<Vec<String>>,
    #[serde(default)]
    together: bool,
    #[serde(default)]
    merged: Vec<(String, String)>,
    #[serde(default)]
    split: Vec<(String, String)>,
    #[serde(default)]
    left: Vec<String>,
    #[serde(default)]
    taken: Vec<String>,
}

impl Book {
    pub fn load(path: &Path) -> Self {
        store::load(path, VERSION).ok().flatten().unwrap_or_default()
    }

    fn apply(&mut self, edit: Edit) -> bool {
        self.version = VERSION;
        let before = self.clone();
        if edit.together {
            self.apart.clear();
        }
        for set in edit.apart {
            if !self.apart.iter().any(|a| joined(a.iter().cloned()) == joined(set.iter().cloned())) {
                self.apart.push(set);
            }
        }
        self.merged.retain(|m| !edit.split.contains(m) && !edit.merged.iter().any(|n| n.0 == m.0));
        self.merged.extend(edit.merged);
        self.left.retain(|p| !edit.taken.contains(p));
        for path in edit.left {
            if !self.left.contains(&path) {
                self.left.push(path);
            }
        }
        *self != before
    }

    pub fn change(path: &Path, edit: Edit) -> io::Result<Self> {
        let mut book = store::change(path, VERSION, |book: &mut Self| book.apply(edit))?;
        book.left.retain(|p| Path::new(p).is_file());
        Ok(book)
    }

    pub fn now<'a>(&'a self, mut id: &'a str) -> &'a str {
        for _ in 0..self.merged.len() {
            match self.merged.iter().find(|m| m.0 == id) {
                Some(next) => id = &next.1,
                None => break,
            }
        }
        id
    }
}
