use crate::{
    kin::{hear::RAW, pulse::PULSE, Kind},
    place,
};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::Mutex,
};

const NAME: &str = "studio_engine";
static IDLE: Mutex<Vec<Line>> = Mutex::new(vec![]);

struct Line {
    child: Child,
    pipe: Option<ChildStdin>,
    out: BufReader<ChildStdout>,
}

impl Drop for Line {
    fn drop(&mut self) {
        drop(self.pipe.take());
        let _ = self.child.wait();
    }
}

pub fn program() -> Option<PathBuf> {
    let own = std::env::current_exe().ok().and_then(|own| own.canonicalize().ok());
    let folder = own.as_deref().and_then(Path::parent);
    let near = folder.into_iter().flat_map(|folder| [folder.join(NAME), folder.join("../Helpers").join(NAME)]);
    std::env::var_os("NU_ENGINE").map(PathBuf::from).into_iter().chain(near).chain([place::parts().join("Kernel/target/release").join(NAME)]).find(|file| file.is_file())
}

pub fn store() -> Option<PathBuf> {
    let parts = place::parts();
    let text = std::fs::read(parts.join("Analyse/engine.json")).ok()?;
    let engine: Value = serde_json::from_slice(&text).ok()?;
    engine["program"]["store"].as_str().map(|store| parts.join(store))
}

impl Line {
    fn start() -> Option<Self> {
        let models = place::parts().join("Analyse/models");
        let mut command = {
            let mut sandbox = Command::new("/usr/bin/sandbox-exec");
            sandbox.args(["-p", "(version 1)(allow default)(deny network*)(deny file-write*)"]).arg(program()?);
            sandbox
        };
        let mut child = command.arg("serve").arg(models).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let (pipe, out) = (child.stdin.take().map(crate::journal::quiet), BufReader::new(child.stdout.take()?));
        Some(Self { child, pipe, out })
    }

    fn ask(&mut self, question: &str) -> Option<Value> {
        let pipe = self.pipe.as_mut()?;
        pipe.write_all(question.as_bytes()).and_then(|_| pipe.flush()).ok()?;
        let mut line = String::new();
        (self.out.read_line(&mut line).ok()? > 0).then(|| serde_json::from_str(&line).ok())?
    }
}

pub fn ask(question: &Value) -> Option<Value> {
    let question = format!("{question}\n");
    let idle = || IDLE.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        let waiting = idle().pop();
        let known = waiting.is_some();
        let mut line = waiting.or_else(Line::start)?;
        if let Some(answer) = line.ask(&question) {
            idle().push(line);
            return Some(answer);
        }
        if !known {
            return None;
        }
    }
}

pub fn kind(raw: &[f32; RAW], pulse: &[f32; PULSE], bpm: f64) -> Option<Kind> {
    let (heard, bpm) = ([&raw[..], &pulse[..]].concat(), if bpm.is_finite() { bpm } else { 0. });
    let answer = ask(&json!({"kind": {"heard": heard, "bpm": bpm}}))?;
    serde_json::from_value(answer).ok().map(Kind)
}

pub fn score(rows: &[f32], count: usize) -> Option<Vec<f64>> {
    serde_json::from_value(ask(&json!({"score": {"rows": rows, "count": count}}))?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" {
        fn signal(number: i32, how: usize) -> usize;
    }

    #[test]
    fn a_helper_that_ended_does_not_end_the_app() {
        if std::env::var_os("NU_PIPE").is_none() {
            let done = Command::new(std::env::current_exe().unwrap()).args(["--exact", "ask::tests::a_helper_that_ended_does_not_end_the_app"]).env("NU_PIPE", "1").stdout(Stdio::null()).status().unwrap();
            assert!(done.success(), "{done}");
            return;
        }
        let mut child = Command::new("/usr/bin/true").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (pipe, out) = (child.stdin.take().map(crate::journal::quiet), BufReader::new(child.stdout.take().unwrap()));
        child.wait().unwrap();
        unsafe { signal(13, 0) };
        assert!(Line { child, pipe, out }.ask("{}\n").is_none());
    }
}
