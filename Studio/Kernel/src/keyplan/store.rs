use super::commands::{all, find, foreign};
use super::keys::{refused, Layout, Stroke, CTRL};
use crate::journal::{settled, BARRIER};
use crate::tags::aside;
use serde_json::{json, Map, Value as V};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const SCHEMA: u64 = 1;
const LARGEST: u64 = 1 << 20;
const BASICS: &[(&str, &[&str])] = &[
    ("undo", &["command + z"]), ("redo", &["shift + command + z"]), ("settings", &["command + ,"]), ("browse.open", &["return"]),
    ("browse.up", &["cursor up"]), ("browse.down", &["cursor down"]), ("select.up", &["shift + cursor up"]), ("select.down", &["shift + cursor down"]),
    ("select.all", &["command + a"]), ("menu", &["ctrl + return", "shift + F10"]),
    ("remove", &["backspace"]), ("remove.all", &["command + backspace"]), ("rows.larger", &["command + +"]), ("rows.smaller", &["command + -"]),
];
const SPLIT: &[(&str, &[&str])] = &[
    ("play.1", &["spacebar", "v"]), ("load.1", &["option + cursor left"]), ("load.2", &["option + cursor right"]),
    ("memory.show.1", &["z"]), ("memory.show.2", &["."]), ("memory.clear.1", &["ctrl + shift + d"]), ("memory.clear.2", &["ctrl + shift + k"]),
];
const EXTRAS: &[(&str, &[&str])] = &[
    ("loop.2", &["y"]), ("hotcue.e.1", &["5"]), ("hotcue.e.2", &["0"]), ("tag", &["command + t"]), ("filter", &["shift + command + e"]),
    ("key.sync.1", &["shift + 4"]), ("key.sync.2", &["shift + 9"]),
    ("stem.vocals.1", &["option + 2"]), ("stem.melody.1", &["option + 3"]), ("stem.bass.1", &["option + 4"]), ("stem.drums.1", &["option + 5"]),
    ("stem.vocals.2", &["option + 7"]), ("stem.melody.2", &["option + 8"]), ("stem.bass.2", &["option + 9"]), ("stem.drums.2", &["option + 0"]),
    ("stem.solo.vocals.1", &["shift + option + 2"]), ("stem.solo.melody.1", &["shift + option + 3"]), ("stem.solo.bass.1", &["shift + option + 4"]), ("stem.solo.drums.1", &["shift + option + 5"]),
    ("stem.solo.vocals.2", &["shift + option + 7"]), ("stem.solo.melody.2", &["shift + option + 8"]), ("stem.solo.bass.2", &["shift + option + 9"]), ("stem.solo.drums.2", &["shift + option + 0"]),
    ("stem.reset.1", &["shift + option + 1"]), ("stem.reset.2", &["shift + option + 6"]),
    ("effect.toggle.1", &["q"]), ("effect.toggle.2", &["p"]), ("headphone.toggle.1", &["`"]), ("headphone.toggle.2", &["/"]),
    ("hotcue.panel.c.1", &["x"]), ("hotcue.panel.c.2", &[","]),
    ("play.3", &["shift + spacebar", "shift + v"]), ("play.4", &["shift + n"]), ("cue.3", &["shift + a"]), ("cue.4", &["shift + ;"]), ("load.3", &["shift + cursor left"]), ("load.4", &["shift + cursor right"]),
    ("hotcue.a.3", &["shift + 1"]), ("hotcue.b.3", &["shift + 2"]), ("hotcue.c.3", &["shift + 3"]), ("hotcue.d.3", &["shift + 4"]), ("hotcue.e.3", &["shift + 5"]),
    ("hotcue.a.4", &["shift + 6"]), ("hotcue.b.4", &["shift + 7"]), ("hotcue.c.4", &["shift + 8"]), ("hotcue.d.4", &["shift + 9"]), ("hotcue.e.4", &["shift + 0"]),
    ("load.next.3", &["shift + g"]), ("load.next.4", &["shift + h"]),
    ("jump.back.3", &["shift + s"]), ("jump.forward.3", &["shift + f"]), ("jump.back.4", &["shift + j"]), ("jump.forward.4", &["shift + l"]),
    ("memory.previous.3", &["shift + w"]), ("memory.next.3", &["shift + r"]), ("memory.previous.4", &["shift + u"]), ("memory.next.4", &["shift + o"]),
    ("effect.toggle.3", &["shift + q"]), ("effect.toggle.4", &["shift + p"]), ("grid.set.3", &["shift + e"]), ("grid.set.4", &["shift + i"]), ("loop.3", &["shift + t"]), ("loop.4", &["shift + y"]),
    ("headphone.toggle.3", &["shift + `"]), ("headphone.toggle.4", &["shift + /"]), ("memory.show.3", &["shift + z"]), ("memory.show.4", &["shift + ."]), ("hotcue.panel.c.3", &["shift + x"]), ("hotcue.panel.c.4", &["shift + ,"]),
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Template {
    #[default]
    Zk,
    Rekordbox,
    User,
}

impl Template {
    pub fn read(text: &str) -> Option<Self> {
        [Self::Zk, Self::Rekordbox, Self::User].into_iter().find(|template| template.word() == text)
    }
    pub fn word(self) -> &'static str {
        match self {
            Self::Zk => "zk",
            Self::Rekordbox => "rekordbox",
            Self::User => "user",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan(pub Vec<Vec<Stroke>>);

impl Plan {
    fn new() -> Self {
        Self(vec![vec![]; all().len()])
    }
    pub fn owner(&self, stroke: &Stroke, upper: bool) -> Option<usize> {
        self.0.iter().zip(all()).position(|(keys, command)| command.upper() == upper && keys.contains(stroke))
    }
    fn rival(&self, stroke: &Stroke, command: usize) -> Option<usize> {
        self.owner(stroke, all()[command].upper())
    }
    pub fn live(&self, four: bool) -> Vec<Vec<Option<Stroke>>> {
        let side = |upper: bool| self.0.iter().zip(all()).filter(move |(_, command)| command.upper() == upper).flat_map(|(keys, _)| keys);
        let above: HashSet<_> = side(true).filter(|_| four).collect();
        let below: HashSet<_> = side(false).collect();
        self.0.iter().zip(all()).map(|(keys, command)| keys.iter().map(|key| match (command.upper(), above.contains(key)) {
            (true, _) => four.then(|| key.clone()),
            (_, false) => Some(key.clone()),
            _ => Some(Stroke { mods: key.mods | CTRL, key: key.key.clone() }).filter(|moved| moved != key && !above.contains(moved) && !below.contains(moved)),
        }).collect()).collect()
    }
    fn add(&mut self, command: usize, stroke: Stroke) -> bool {
        let free = self.rival(&stroke, command).is_none();
        if free {
            self.0[command].push(stroke);
        }
        free
    }
    fn fill(&mut self, rows: &[(&str, &[&str])]) {
        for (name, keys) in rows {
            let Some(command) = find(name).filter(|command| self.0[*command].is_empty()) else { continue };
            for stroke in keys.iter().filter_map(|key| Stroke::read(key, &HashMap::new())) {
                self.add(command, stroke);
            }
        }
    }
    fn names(&self) -> Map<String, V> {
        all().iter().zip(&self.0).filter(|(command, _)| !command.fixed).map(|(command, keys)| (command.name.clone(), keys.iter().map(Stroke::write).collect())).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct User {
    base: Template,
    plan: Plan,
    stray: BTreeMap<String, V>,
}

pub enum Outcome {
    Done,
    Refused(&'static str),
    Taken(usize),
}

#[derive(Default)]
pub struct Shelf {
    file: Option<PathBuf>,
    zk: Option<Plan>,
    rekordbox: Option<Plan>,
    user: Option<User>,
    pub chosen: Template,
    past: Vec<(Template, Option<User>)>,
    held: bool,
    pub note: String,
    pub layout: Layout,
    pub four: bool,
}

fn slurp(path: &Path) -> io::Result<Vec<u8>> {
    if std::fs::metadata(path)?.len() > LARGEST {
        return Err(ErrorKind::InvalidData.into());
    }
    std::fs::read(path)
}

fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let Some(end) = rest.find(';') else { break };
        let word = &rest[1..end];
        let code = word.strip_prefix("#x").map(|hex| u32::from_str_radix(hex, 16)).or_else(|| word.strip_prefix('#').map(str::parse));
        let found = match word {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => code.and_then(Result::ok).and_then(char::from_u32),
        };
        match found {
            Some(c) => out.push(c),
            None => out += &rest[..=end],
        }
        rest = &rest[end + 1..];
    }
    out + rest
}

fn attributes(tag: &str) -> HashMap<&str, String> {
    let mut found = HashMap::new();
    let mut rest = tag;
    while let Some((name, more)) = rest.split_once('=') {
        let more = more.trim_start();
        let Some(quote) = more.chars().next().filter(|c| matches!(c, '"' | '\'')) else { break };
        let Some((value, after)) = more[1..].split_once(quote) else { break };
        found.insert(name.trim(), plain(value));
        rest = after;
    }
    found
}

pub struct Foreign {
    pub name: String,
    pub rows: Vec<(String, String, String)>,
}

pub fn mappings(bytes: &[u8]) -> Option<Foreign> {
    let text = String::from_utf8_lossy(bytes);
    let mut found = Foreign { name: String::new(), rows: vec![] };
    let mut known = false;
    for piece in text.split('<').skip(1) {
        let mut quote = None;
        let end = piece.find(|c: char| {
            match quote {
                Some(open) if open == c => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(c),
                None if c == '>' => return true,
                _ => {}
            }
            false
        });
        let tag = piece[..end.unwrap_or(piece.len())].trim_end_matches('/');
        let (kind, rest) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        let mut words = attributes(rest);
        match kind {
            "PROPERTIES" | "KEYMAPPINGS" => known = true,
            "VALUE" if words.get("name").is_some_and(|name| name == "keyMappingName") => found.name = words.remove("val").unwrap_or_default(),
            "MAPPING" => {
                if let (Some(id), Some(key)) = (words.remove("commandId"), words.remove("key")) {
                    found.rows.push((id, words.remove("description").unwrap_or_default(), key));
                }
            }
            _ => {}
        }
    }
    known.then_some(found)
}

impl Foreign {
    pub fn weigh(&self, layout: &Layout) -> (usize, usize) {
        let (plan, strange) = self.plan(layout, true);
        (plan.0.iter().map(Vec::len).sum(), strange.len())
    }
    fn plan(&self, layout: &Layout, checked: bool) -> (Plan, HashSet<String>) {
        let mut plan = Plan::new();
        let mut strange = HashSet::new();
        for (id, words, key) in &self.rows {
            let command = foreign(id, words).filter(|command| !checked || !all()[*command].fixed);
            match command.zip(Stroke::read(key, &layout.typed)) {
                Some((command, stroke)) if !checked || refused(&stroke, !all()[command].apart).is_none() => {
                    plan.add(command, stroke);
                }
                _ if id == "b137" => {}
                _ => {
                    strange.insert(id.clone());
                }
            }
        }
        (plan, strange)
    }
}

fn named(rows: &V, layout: &Layout) -> (Vec<(usize, Vec<Stroke>)>, BTreeMap<String, V>) {
    let (mut found, mut stray) = (vec![], BTreeMap::new());
    for (name, keys) in rows.as_object().into_iter().flatten() {
        match find(name).filter(|command| !all()[*command].fixed) {
            Some(command) => {
                let keys = keys.as_array().into_iter().flatten().filter_map(|key| Stroke::read(key.as_str()?, &layout.typed));
                found.push((command, keys.filter(|stroke| refused(stroke, !all()[command].apart).is_none()).collect()));
            }
            None if find(name).is_none() => {
                stray.insert(name.clone(), keys.clone());
            }
            None => {}
        }
    }
    found.sort_by_key(|(command, _)| *command);
    (found, stray)
}

impl Shelf {
    pub fn open(&mut self, zk: &Path, rekordbox: &Path, file: Option<PathBuf>) {
        let layout = std::mem::take(&mut self.layout);
        *self = Self { file, layout, four: self.four, ..Self::default() };
        self.zk = slurp(zk).ok().and_then(|bytes| mappings(&bytes)).map(|found| {
            let (mut plan, _) = found.plan(&self.layout, false);
            for set in ["memory.set.1", "memory.set.2", "undo"] {
                if let Some(command) = find(set) {
                    plan.0[command].clear();
                }
            }
            for (name, keys) in SPLIT {
                if let Some(command) = find(name) {
                    plan.0[command] = keys.iter().filter_map(|key| Stroke::read(key, &HashMap::new())).collect();
                }
            }
            plan.fill(EXTRAS);
            plan.fill(BASICS);
            plan
        });
        self.rekordbox = slurp(rekordbox).ok().and_then(|bytes| serde_json::from_slice::<V>(&bytes).ok()).filter(|table| table["schema"] == SCHEMA).map(|table| {
            let mut plan = Plan::new();
            for (command, keys) in named(&table["keys"], &Layout::default()).0 {
                for stroke in keys {
                    plan.add(command, stroke);
                }
            }
            plan.fill(BASICS);
            plan
        });
        if self.zk.is_none() || self.rekordbox.is_none() {
            self.note = "A keyboard layout is missing. Reinstall NU CRATE to get it back.".into();
        }
        self.load();
    }

    fn load(&mut self) {
        let Some(path) = self.file.clone() else { return };
        let bytes = match slurp(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return,
            Err(_) => vec![],
        };
        let saved = serde_json::from_slice::<V>(&bytes).ok().filter(|saved| saved["schema"].as_u64().is_some());
        let Some(saved) = saved else {
            self.held = aside(&path).is_err();
            self.note = if self.held { "Your shortcuts could not be read. Changes here are not saved." } else { "Your shortcuts could not be read. The old file is kept in the data folder." }.into();
            return;
        };
        if saved["schema"].as_u64() > Some(SCHEMA) {
            self.held = true;
            self.note = "Your shortcuts come from a newer NU CRATE. They stay as they are, and changes here are not saved.".into();
            return;
        }
        self.chosen = saved["template"].as_str().and_then(Template::read).unwrap_or_default();
        if saved["user"].is_object() {
            let base = saved["user"]["base"].as_str().and_then(Template::read).filter(|base| *base != Template::User).unwrap_or(Template::Rekordbox);
            let (rows, stray) = named(&saved["user"]["keys"], &self.layout);
            self.user = Some(User { base, plan: self.complete(base, rows), stray });
        }
    }

    fn complete(&self, base: Template, rows: Vec<(usize, Vec<Stroke>)>) -> Plan {
        let mut plan = Plan::new();
        let mut said = HashSet::new();
        for (command, keys) in rows {
            said.insert(command);
            for stroke in keys {
                plan.add(command, stroke);
            }
        }
        let full = self.template(base);
        for (command, keys) in full.0.into_iter().enumerate() {
            if !said.contains(&command) {
                for stroke in keys {
                    plan.add(command, stroke);
                }
            }
        }
        plan
    }

    fn save(&mut self) -> io::Result<()> {
        let Some(path) = self.file.as_ref().filter(|_| !self.held) else { return Ok(()) };
        let mut whole = json!({"schema": SCHEMA, "template": self.chosen.word()});
        if let Some(user) = &self.user {
            let mut keys = user.plan.names();
            keys.extend(user.stray.clone());
            whole["user"] = json!({"base": user.base.word(), "keys": keys});
        }
        put(path, serde_json::to_string_pretty(&whole)?.as_bytes())
    }

    fn template(&self, template: Template) -> Plan {
        match template {
            Template::Zk => self.zk.clone(),
            Template::Rekordbox => self.rekordbox.clone(),
            Template::User => self.user.as_ref().map(|user| user.plan.clone()).or_else(|| self.rekordbox.clone()),
        }.unwrap_or_else(Plan::new)
    }
    pub fn plan(&self) -> Plan {
        self.template(self.chosen)
    }
    fn base(&self) -> Template {
        self.user.as_ref().map_or(Template::Rekordbox, |user| user.base)
    }
    fn layered(&self, template: Template) -> bool {
        self.four || template == Template::Zk || template == Template::User && self.base() == Template::Zk
    }
    pub fn wide(&self) -> bool {
        self.layered(self.chosen)
    }
    pub fn mine(&self) -> bool {
        self.user.is_some()
    }
    pub fn undoable(&self) -> bool {
        !self.past.is_empty()
    }

    fn keep(&mut self, chosen: Template, user: Option<User>) -> io::Result<()> {
        let before = (self.chosen, self.user.clone());
        if before == (chosen, user.clone()) {
            return Ok(());
        }
        let edited = before.1 != user;
        (self.chosen, self.user) = (chosen, user);
        if let Err(error) = self.save() {
            (self.chosen, self.user) = before;
            return Err(error);
        }
        if edited {
            self.past.push(before);
            if self.past.len() > 100 {
                self.past.remove(0);
            }
        }
        Ok(())
    }

    fn change(&mut self, edit: impl FnOnce(&mut Plan)) -> io::Result<()> {
        let mut user = self.user.clone().unwrap_or_else(|| User { base: Template::Rekordbox, plan: self.template(Template::Rekordbox), stray: BTreeMap::new() });
        edit(&mut user.plan);
        let same = self.user.is_none() && user.plan == self.template(Template::Rekordbox);
        self.keep(Template::User, if same { None } else { Some(user) })
    }

    pub fn choose(&mut self, template: Template) -> io::Result<()> {
        self.keep(template, self.user.clone())
    }

    pub fn start(&mut self, base: Template) -> io::Result<()> {
        let user = (base != Template::Rekordbox || self.user.is_some()).then(|| User { base, plan: self.template(base), stray: BTreeMap::new() });
        self.keep(Template::User, user)
    }

    pub fn set(&mut self, command: usize, old: Option<&Stroke>, new: Stroke, how: &str) -> io::Result<Outcome> {
        let target = all().get(command).ok_or(ErrorKind::InvalidInput)?;
        if let Some(why) = refused(&new, !target.apart) {
            return Ok(Outcome::Refused(why));
        }
        if target.fixed {
            return Ok(Outcome::Refused("This one is fixed."));
        }
        let plan = self.template(Template::User);
        let old = old.filter(|old| plan.0[command].contains(old)).cloned();
        let rival = plan.rival(&new, command).filter(|owner| *owner != command);
        let over = plan.owner(&new, true).filter(|owner| self.layered(Template::User) && *owner != command && Some(*owner) != rival);
        let owner = over.or(rival);
        let aside = over.and(rival).map(|rival| (rival, plan.0[rival].iter().zip(&plan.live(true)[rival]).find(|(key, _)| **key == new).and_then(|(_, live)| live.clone())));
        if let Some(owner) = owner.filter(|_| !matches!(how, "swap" | "replace")) {
            return Ok(Outcome::Taken(owner));
        }
        let back = old.clone().filter(|back| how == "swap" && owner.is_none_or(|owner| plan.rival(back, owner).is_none_or(|other| other == command)));
        if let (Some(owner), Some(back)) = (owner, &back) {
            if let Some(why) = refused(back, !all()[owner].apart) {
                return Ok(Outcome::Refused(why));
            }
        }
        self.change(|plan| {
            if let Some((rival, moved)) = aside {
                plan.0[rival] = plan.0[rival].iter().filter_map(|key| if *key == new { moved.clone() } else { Some(key.clone()) }).collect();
            }
            if let Some(owner) = owner {
                let at = plan.0[owner].iter().position(|key| *key == new).unwrap_or(0);
                plan.0[owner].remove(at);
                if let Some(back) = back {
                    plan.0[owner].insert(at, back);
                }
            }
            let keys = &mut plan.0[command];
            let place = old.as_ref().and_then(|old| keys.iter().position(|key| key == old));
            match place {
                Some(at) if keys.contains(&new) => {
                    if old.as_ref() != Some(&new) {
                        keys.remove(at);
                    }
                }
                Some(at) => keys[at] = new,
                None if keys.contains(&new) => {}
                None => keys.push(new),
            }
        })?;
        Ok(Outcome::Done)
    }

    pub fn clear(&mut self, command: usize, stroke: Option<&Stroke>) -> io::Result<()> {
        if all().get(command).is_some_and(|command| !command.fixed) {
            self.change(|plan| plan.0[command].retain(|key| stroke.is_some_and(|stroke| stroke != key)))?;
        }
        Ok(())
    }

    fn usual(&self, plan: &Plan, command: usize, base: &Plan) -> Vec<Stroke> {
        base.0[command].iter().filter(|key| plan.rival(key, command).is_none_or(|owner| owner == command)).cloned().collect()
    }

    pub fn reset(&mut self, command: usize) -> io::Result<()> {
        if command < all().len() {
            let base = self.template(self.base());
            let keys = self.usual(&self.template(Template::User), command, &base);
            self.change(|plan| plan.0[command] = keys)?;
        }
        Ok(())
    }

    pub fn moved(&self) -> Vec<usize> {
        if self.chosen != Template::User || self.user.is_none() {
            return vec![];
        }
        let (plan, base) = (self.plan(), self.template(self.base()));
        (0..plan.0.len()).filter(|command| plan.0[*command] != self.usual(&plan, *command, &base)).collect()
    }

    pub fn undo(&mut self) -> io::Result<bool> {
        let Some((chosen, user)) = self.past.pop() else { return Ok(false) };
        let now = (self.chosen, self.user.clone());
        (self.chosen, self.user) = (if now.0 == Template::User { chosen } else { now.0 }, user.clone());
        if let Err(error) = self.save() {
            (self.chosen, self.user) = now;
            self.past.push((chosen, user));
            return Err(error);
        }
        Ok(true)
    }

    pub fn import(&mut self, path: &Path) -> io::Result<String> {
        let bytes = slurp(path)?;
        let own = serde_json::from_slice::<V>(&bytes).ok().filter(|own| own["schema"] == SCHEMA && own["keys"].is_object());
        let (rows, count, strange) = match own {
            Some(own) => {
                let rows = named(&own["keys"], &self.layout).0;
                let count = rows.iter().map(|(_, keys)| keys.len()).sum::<usize>();
                (rows, count, 0)
            }
            None => {
                let found = mappings(&bytes).filter(|found| !found.rows.is_empty()).ok_or(ErrorKind::InvalidData)?;
                let (plan, strange) = found.plan(&self.layout, true);
                let count = plan.0.iter().map(Vec::len).sum::<usize>();
                let basic = |name: &str| BASICS.iter().any(|(basic, _)| *basic == name);
                (plan.0.into_iter().enumerate().filter(|(n, keys)| !keys.is_empty() || !basic(&all()[*n].name)).collect(), count, strange.len())
            }
        };
        if count == 0 {
            return Err(ErrorKind::InvalidData.into());
        }
        let plan = self.complete(Template::Rekordbox, rows);
        self.keep(Template::User, Some(User { base: Template::Rekordbox, plan, stray: BTreeMap::new() }))?;
        let shortcuts = if count == 1 { "1 shortcut".to_string() } else { format!("{count} shortcuts") };
        Ok(match strange {
            0 => format!("{shortcuts} imported."),
            1 => format!("{shortcuts} imported. 1 function is not in NU CRATE."),
            _ => format!("{shortcuts} imported. {strange} functions are not in NU CRATE."),
        })
    }

    pub fn export(&self, path: &Path) -> io::Result<()> {
        put(path, serde_json::to_string_pretty(&json!({"schema": SCHEMA, "name": "NU CRATE shortcuts", "keys": self.plan().names()}))?.as_bytes())
    }
}

fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let draft = path.with_file_name(format!(".keyboard-{}", std::process::id()));
    let written = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            settled(&file, BARRIER)
        })
        .and_then(|()| std::fs::rename(&draft, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    written
}
