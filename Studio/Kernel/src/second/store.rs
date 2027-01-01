use serde::{Deserialize, Serialize};
use serde_json::Value as V;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const FILE: &str = "second.json";
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct State {
    pub version: u32,
    pub asked: BTreeSet<String>,
    pub waiting: Vec<V>,
    pub spent: Vec<[f64; 2]>,
    pub rest: u64,
    pub trouble: u32,
    pub model: Option<String>,
    pub refused: BTreeMap<String, u64>,
    pub program: String,
    pub without: Vec<String>,
    pub old: Vec<String>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

pub fn mark(parts: &[&str]) -> String {
    let sum = parts.iter().flat_map(|part| part.bytes().chain([0])).fold(0xcbf2_9ce4_8422_2325u64, |sum, byte| (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    format!("{sum:016x}")
}

impl State {
    pub fn load(data: &Path) -> Self {
        fs::read(data.join(FILE)).ok().and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|state| state.version == VERSION).unwrap_or(Self { version: VERSION, ..Self::default() })
    }

    pub fn save(&self, data: &Path) -> std::io::Result<()> {
        let draft = data.join(format!(".{FILE}.{}", std::process::id()));
        let done = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
            .and_then(|mut file| file.write_all(&serde_json::to_vec(self)?))
            .and_then(|()| fs::rename(&draft, data.join(FILE)));
        if done.is_err() {
            let _ = fs::remove_file(draft);
        }
        done
    }

    pub fn with(&mut self, program: String) {
        if self.program != program {
            (self.program, self.without) = (program, vec![]);
        }
    }

    pub fn taken(&mut self, marks: &[String]) {
        self.waiting.retain(|change| !change["mark"].as_str().is_some_and(|mark| marks.iter().any(|taken| taken == mark)));
    }
}
