use super::rules::Turn;
use crate::upkeep::sound::facts;
use serde_json::{json, Value};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

impl Turn {
    pub fn ending(self) -> &'static str {
        "aiff"
    }
    pub fn fits(self, kind: u32) -> bool {
        self == Turn::Aiff && matches!(kind, 5 | 11)
    }
}

pub fn run(tool: &Path, from: &Path, to: &Path, turn: Turn) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let ask = json!({"from": from, "to": to, "format": turn.ending()});
    let mut child = Command::new(tool).arg("--turn").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    if let Some(mut input) = child.stdin.take().map(crate::journal::quiet) {
        input.write_all(ask.to_string().as_bytes())?;
    }
    let out = child.wait_with_output()?;
    let answer: Value = serde_json::from_slice(&out.stdout).unwrap_or(Value::Null);
    if !out.status.success() || answer["done"].as_bool() != Some(true) {
        return Err(if answer["full"].as_bool() == Some(true) { io::Error::from_raw_os_error(28) } else { io::Error::other("turn") });
    }
    let (was, now) = (facts(from), facts(to));
    let same = was.zip(now).is_some_and(|(a, b)| (a.seconds - b.seconds).abs() < 0.25);
    if !same {
        return Err(io::Error::other("length"));
    }
    super::files::safe(&std::fs::File::open(to)?)
}
