use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Turn {
    #[default]
    Off,
    Aiff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum List {
    Off,
    #[default]
    New,
    Month,
    Genre,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub path: String,
    #[serde(default)]
    pub since: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub on: bool,
    pub folders: Vec<Folder>,
    pub tidy: bool,
    pub home: String,
    pub template: String,
    pub turn: Turn,
    pub list: List,
    pub plain: Option<bool>,
    pub clear: bool,
    pub cues: bool,
}

pub const TEMPLATE: &str = "{artist} - {title}";

impl Default for Rules {
    fn default() -> Self {
        Self { on: false, folders: vec![], tidy: false, home: String::new(), template: TEMPLATE.into(), turn: Turn::Off, list: List::New, plain: None, clear: false, cues: true }
    }
}

impl Rules {
    pub fn follow(&mut self, before: &Rules, now: f64) {
        self.folders.retain(|f| f.path.starts_with('/') && f.path.len() > 1);
        let mut once = std::collections::HashSet::new();
        self.folders.retain(|f| once.insert(crate::added::files::key(&f.path)));
        for folder in &mut self.folders {
            let old = before.folders.iter().find(|f| f.path == folder.path).filter(|_| before.on);
            folder.since = old.map_or(now, |f| f.since);
        }
        if self.template.trim().is_empty() {
            self.template = TEMPLATE.into();
        }
        if !self.home.starts_with('/') {
            self.tidy = false;
        }
    }
}
