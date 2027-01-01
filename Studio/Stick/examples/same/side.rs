use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};
use stick::one::{self, Mode};

#[path = "../../tests/common/mod.rs"]
mod common;

pub use common::differs;

pub struct Side {
    pub tool: PathBuf,
    pub root: PathBuf,
}

pub struct Answer {
    pub value: Value,
    pub stages: Vec<String>,
    pub seconds: f64,
    pub memory: u64,
}

const LOOSE: [&str; 13] = ["token", "seconds", "backup", "free", "written", "update", "time", "copy_stamp", "structure", "short", "analysis", "stage_seconds", "modified"];

fn keyless(text: &str) -> String {
    let mut parts = text.split("folder-");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let hash = part.len() >= 16 && part.as_bytes()[..16].iter().all(u8::is_ascii_hexdigit);
        out.push_str(if hash { "folder-KEY" } else { "folder-" });
        out.push_str(if hash { &part[16..] } else { part });
    }
    out
}

pub fn mask(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, value) in map.iter_mut() {
                let clock = key == "at" && value.as_u64().is_some_and(|at| at > 1_700_000_000);
                if clock || LOOSE.contains(&key.as_str()) && !value.is_null() && !(key == "analysis" && value.is_string()) {
                    *value = json!("*");
                } else {
                    mask(value);
                }
            }
        }
        Value::Array(list) => list.iter_mut().for_each(mask),
        _ => {}
    }
}

fn proofless(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("wrote");
            map.remove("open");
            map.remove("files");
            map.values_mut().for_each(proofless);
        }
        Value::Array(list) => list.iter_mut().for_each(proofless),
        _ => {}
    }
}

impl Side {
    pub fn out(&self) -> PathBuf {
        self.root.join("out")
    }

    pub fn run(&self, word: &str, order: Option<&str>, path: Option<&Path>, timed: bool) -> Answer {
        let start = Instant::now();
        let mut command = Command::new(if timed { Path::new("/usr/bin/time") } else { &self.tool });
        if timed {
            command.arg("-l").arg(&self.tool);
        }
        if !word.is_empty() {
            command.arg(word);
        }
        command.args(path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().expect("the program does not start");
        let mut input = child.stdin.take().unwrap();
        if let Some(order) = order {
            let _ = input.write_all(order.replace("ROOM", self.root.to_str().unwrap()).as_bytes());
            let _ = input.write_all(b"\n");
        }
        let live = matches!(word, "--update" | "--preview" | "--watch" | "--together");
        let input = live.then_some(input);
        let mut text = String::new();
        child.stdout.take().unwrap().read_to_string(&mut text).unwrap();
        let mut error = String::new();
        child.stderr.take().unwrap().read_to_string(&mut error).unwrap();
        let done = child.wait().unwrap();
        let memory = error.lines().find_map(|line| line.trim().strip_suffix("maximum resident set size")?.trim().parse().ok()).unwrap_or(0);
        if !timed && !text.is_empty() && !error.is_empty() {
            eprintln!("{} says: {error}", self.tool.display());
        }
        drop(input);
        let text = keyless(&text.replace(self.root.to_str().unwrap(), "ROOM"));
        let mut lines: Vec<Value> = text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect();
        let value = lines.pop().unwrap_or_else(|| json!({"failed": error.trim().replace(self.root.to_str().unwrap(), "ROOM"), "code": done.code()}));
        let mut stages: Vec<String> = lines.iter().filter_map(|line| line["stage"].as_str()).filter(|stage| *stage != "copying").map(str::to_owned).collect();
        stages.dedup();
        Answer { value, stages, seconds: start.elapsed().as_secs_f64(), memory }
    }

    pub fn tree(&self, folder: &str) -> BTreeMap<String, String> {
        let root = self.root.join(folder);
        let mut out = BTreeMap::new();
        let mut open = vec![root.clone()];
        while let Some(at) = open.pop() {
            for entry in fs::read_dir(&at).into_iter().flatten().flatten() {
                let name = keyless(&entry.path().strip_prefix(&root).unwrap().to_string_lossy());
                if entry.file_type().unwrap().is_dir() {
                    out.insert(name + "/", String::new());
                    open.push(entry.path());
                } else {
                    let text = self.told(&name, &entry.path());
                    out.insert(name, text);
                }
            }
        }
        out
    }

    fn told(&self, name: &str, path: &Path) -> String {
        let data = fs::read(path).unwrap();
        let leaf = name.rsplit('/').next().unwrap();
        if leaf == "exportLibrary.db" && !data.is_empty() {
            return match one::open(path, Mode::Read) {
                Ok(db) => common::dump(&db),
                Err(error) => error.to_string(),
            };
        }
        if leaf.ends_with(".json") {
            let text = keyless(&String::from_utf8_lossy(&data).replace(self.root.to_str().unwrap(), "ROOM"));
            if let Ok(mut value) = serde_json::from_str::<Value>(&text) {
                mask(&mut value);
                proofless(&mut value);
                return serde_json::to_string_pretty(&value).unwrap();
            }
        }
        if leaf.ends_with(".sync") {
            let text = String::from_utf8_lossy(&data);
            return text.split("Timestamp=\"").map(|part| part.split_once('"').map_or(part, |(time, rest)| if time.len() > 6 { rest } else { part })).collect::<Vec<_>>().join("Timestamp=\"");
        }
        format!("{} {}", blake3::hash(&data).to_hex(), data.len())
    }
}
