use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{hash_map::DefaultHasher, BTreeMap},
    fs::{self, File},
    hash::{Hash, Hasher},
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{DirBuilderExt, MetadataExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::Sender,
    thread,
};

use crate::Message;

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

#[derive(Deserialize)]
pub struct Engine {
    schema: u32,
    #[serde(default)]
    program: Option<Program>,
    #[serde(default)]
    python: PathBuf,
    #[serde(default)]
    driver: PathBuf,
    profile: PathBuf,
    #[serde(default)]
    modules: Vec<PathBuf>,
    #[serde(default)]
    environment: BTreeMap<String, PathBuf>,
    shared: Vec<PathBuf>,
    models: BTreeMap<String, Vec<PathBuf>>,
    #[serde(default)]
    depends: Vec<PathBuf>,
    #[serde(skip)]
    root: PathBuf,
}

#[derive(Deserialize)]
struct Program {
    name: String,
    store: PathBuf,
    #[serde(default)]
    version: u32,
}

impl Program {
    fn file(&self) -> Option<PathBuf> {
        let own = std::env::current_exe().ok()?.canonicalize().ok()?;
        Some(own.parent()?.join(&self.name)).filter(|file| file.is_file())
    }
}

pub struct Driver {
    child: Child,
    pipe: ChildStdin,
    pub number: u32,
}

impl Drop for Driver {
    fn drop(&mut self) {
        unsafe { kill(-(self.child.id() as i32), 9) };
        let _ = self.child.wait();
    }
}

impl Driver {
    pub fn send(&mut self, line: Value) -> bool {
        writeln!(self.pipe, "{line}").and_then(|_| self.pipe.flush()).is_ok()
    }
}

fn stamp(path: &Path, h: &mut impl Hasher) {
    path.hash(h);
    if let Ok(m) = fs::metadata(path) {
        (m.len(), m.mtime(), m.mtime_nsec()).hash(h);
    }
}

const GONE: &str = "A part of NU CRATE is missing. Install it again.";

fn room(work: &Path) -> Result<PathBuf, String> {
    let run = work.join("run");
    let _ = fs::remove_dir_all(&run);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(run.join("tmp"))
        .map_err(|e| format!("The analysis folder cannot be used. {e}"))?;
    fs::canonicalize(run).map_err(|e| e.to_string())
}

fn darwin(name: &str) -> Result<PathBuf, String> {
    let out = Command::new("/usr/bin/getconf").arg(name).output().map_err(|e| e.to_string())?;
    fs::canonicalize(String::from_utf8_lossy(&out.stdout).trim()).map_err(|e| e.to_string())
}

impl Engine {
    pub fn read(file: &Path) -> Result<Engine, String> {
        let broken = GONE;
        let text = fs::read(file).map_err(|_| GONE)?;
        let mut e: Engine = serde_json::from_slice(&text).map_err(|_| broken)?;
        if e.schema != 1 {
            return Err(broken.into());
        }
        e.root = file.parent().and_then(Path::parent).ok_or(broken)?.into();
        Ok(e)
    }

    fn at(&self, path: &Path) -> PathBuf {
        match path.strip_prefix("Data") {
            Ok(rest) if self.program.is_some() => cue_kernel::place::data().join(rest),
            _ => self.root.join(path),
        }
    }

    pub fn missing(&self, model: &str) -> Option<String> {
        let gone = |list: &[PathBuf]| list.iter().any(|p| !self.at(p).exists());
        let Some(files) = self.models.get(model) else {
            return Some("This analysis model is not installed.".into());
        };
        let runtime = match &self.program {
            Some(program) => program.file().is_none() || gone(std::slice::from_ref(&self.profile)),
            None => gone(&[self.python.clone(), self.driver.clone(), self.profile.clone()]) || gone(&self.modules),
        };
        if runtime {
            Some(GONE.into())
        } else if gone(files) {
            Some("This analysis model is not installed.".into())
        } else if gone(&self.shared) {
            Some(GONE.into())
        } else {
            None
        }
    }

    pub fn token(&self, model: &str) -> u64 {
        let mut h = DefaultHasher::new();
        if self.program.is_some() {
            self.program.as_ref().map(|program| program.version).hash(&mut h);
            for p in self.shared.iter().chain(self.models.get(model).into_iter().flatten()) {
                p.hash(&mut h);
                fs::metadata(self.at(p)).map(|m| m.is_file().then(|| m.len())).ok().flatten().hash(&mut h);
            }
            return h.finish();
        }
        for folder in &self.modules {
            let mut files: Vec<_> = fs::read_dir(self.at(folder))
                .into_iter()
                .flatten()
                .flatten()
                .map(|f| f.path())
                .filter(|p| p.extension().is_some_and(|x| x == "py" || x == "joblib" || x == "json"))
                .collect();
            files.sort();
            files.iter().for_each(|p| stamp(p, &mut h));
        }
        let models = self.models.get(model).into_iter().flatten();
        for p in self.shared.iter().chain(&self.depends).chain(models).chain([&self.driver]) {
            stamp(&self.at(p), &mut h);
        }
        h.finish()
    }

    pub fn hints(&self) -> bool {
        self.program.is_some()
    }

    fn built(&self, program: &Program, mode: &str, work: &Path) -> Result<Command, String> {
        let gone = GONE;
        let file = program.file().ok_or(gone)?;
        let run = room(work)?;
        let base = run.parent().unwrap_or(&run);
        let home = base.join("home");
        let _ = fs::create_dir_all(&home);
        let log = File::create(work.join(if mode == "stems" { "stems.log" } else { "engine.log" })).map_err(|e| e.to_string())?;
        let profile = fs::canonicalize(self.at(&self.profile)).map_err(|_| gone)?;
        let (temp, cache) = (darwin("DARWIN_USER_TEMP_DIR")?, darwin("DARWIN_USER_CACHE_DIR")?.join(&program.name));
        let guard = |c: &mut Command| {
            c.arg("-f").arg(&profile);
            for (name, folder) in [("WORK", base), ("TEMP", &temp), ("CACHE", &cache)] {
                c.arg("-D").arg(format!("{name}={}", folder.display()));
            }
        };
        let mut check = Command::new("/usr/bin/sandbox-exec");
        guard(&mut check);
        let safe = check.arg("/usr/bin/true").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
        if !safe {
            return Err("macOS did not allow the analysis to start. Try again.".into());
        }
        let mut c = Command::new("/usr/bin/nice");
        c.args(["-n", "10"]);
        if safe {
            c.arg("/usr/bin/sandbox-exec");
            guard(&mut c);
        }
        c.arg(file).arg(mode).arg(fs::canonicalize(self.at(&program.store)).map_err(|_| gone)?);
        let weights = self.models.get(if mode == "stems" { "demucs" } else { mode }).and_then(|files| files.first());
        c.args(weights.map(|file| self.at(file)));
        c.current_dir(&run)
            .env("TMPDIR", run.join("tmp"))
            .env("CFFIXED_USER_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .process_group(0);
        Ok(c)
    }

    pub fn command(&self, mode: &str, work: &Path) -> Result<Command, String> {
        if let Some(program) = &self.program {
            return self.built(program, mode, work);
        }
        let stems = self.driver.with_file_name("stems.py");
        let driver = if mode == "stems" { &stems } else { &self.driver };
        let real = |p: &Path| fs::canonicalize(self.at(p)).map_err(|_| GONE);
        let python = self.at(&self.python);
        let python = fs::canonicalize(python.parent().unwrap_or(&python))
            .map_err(|_| GONE)?
            .join(python.file_name().unwrap_or_default());
        let run = room(work)?;
        let place = |name: &str, p: &Path| format!("{name}={}", p.display());
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let log = File::create(work.join("engine.log")).map_err(|e| e.to_string())?;
        let mut c = Command::new("/usr/bin/nice");
        c.args(["-n", "10", "/usr/bin/sandbox-exec", "-f"])
            .arg(real(&self.profile)?)
            .args(["-D", &place("WORK", run.parent().unwrap_or(&run))])
            .args(["-D", &place("TEMP", &darwin("DARWIN_USER_TEMP_DIR")?)])
            .args(["-D", &place("CACHE", &darwin("DARWIN_USER_CACHE_DIR")?)])
            .args(["-D", &place("COMPILED", &home.join("Library/Caches/org.python.python"))])
            .arg(python)
            .arg("-Bu")
            .arg(real(driver)?)
            .current_dir(&run)
            .env("TMPDIR", run.join("tmp"))
            .env("BEN", &run)
            .envs(["OMP", "OPENBLAS", "MKL"].map(|n| (format!("{n}_NUM_THREADS"), "1")))
            .env("VECLIB_MAXIMUM_THREADS", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log)
            .process_group(0);
        let modules = self.modules.iter().map(|p| real(p)).collect::<Result<Vec<_>, _>>()?;
        c.env("PYTHONPATH", std::env::join_paths(modules).map_err(|e| e.to_string())?);
        for (name, path) in &self.environment {
            c.env(name, real(path)?);
        }
        if mode != "stems" {
            c.arg(mode);
        }
        Ok(c)
    }

    pub fn start(&self, model: &str, work: &Path, number: u32, tell: &Sender<Message>) -> Result<Driver, String> {
        let mut c = self.command(model, work)?;
        let mut child = c.spawn().map_err(|_| "The analysis could not start. Try again.")?;
        let out = child.stdout.take().ok_or("The analysis could not start. Try again.")?;
        let pipe = child.stdin.take().ok_or("The analysis could not start. Try again.")?;
        let tell = tell.clone();
        thread::spawn(move || {
            for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                if let Ok(event) = serde_json::from_slice(&line) {
                    let _ = tell.send(Message::Driver(number, event));
                }
            }
            let _ = tell.send(Message::Ended(number));
        });
        Ok(Driver { child, pipe, number })
    }
}

pub struct Audio {
    pub path: PathBuf,
    pub copy: bool,
}

pub fn readable(path: &Path, work: &Path, direct: bool) -> Result<Audio, String> {
    let unread = "This file cannot be read.";
    if !path.is_file() {
        return Err("The file is missing.".into());
    }
    if direct {
        return Ok(Audio { path: path.into(), copy: false });
    }
    let out = Command::new("/usr/bin/afinfo").arg(path).output().map_err(|_| unread)?;
    let text = String::from_utf8_lossy(&out.stdout);
    let format = text.lines().find(|l| l.starts_with("Data format:")).ok_or(unread)?;
    let words: Vec<&str> = format.split_whitespace().collect();
    let ready = words.windows(2).any(|w| w == ["44100", "Hz,"]) && words.windows(2).any(|w| w == ["2", "ch,"]);
    let kind = path.extension().map(|x| x.to_ascii_lowercase()).unwrap_or_default();
    if ready && ["aif", "aiff", "wav", "flac", "mp3"].iter().any(|k| kind == *k) {
        return Ok(Audio { path: path.into(), copy: false });
    }
    let mut h = DefaultHasher::new();
    path.hash(&mut h);
    let to = work.join("run").join(format!("{:016x}.wav", h.finish()));
    let made = Command::new("/usr/bin/afconvert")
        .args(["-f", "WAVE", "-d", "LEF32@44100", "-c", "2"])
        .args([path, &to])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match made {
        Ok(s) if s.success() => Ok(Audio { path: to, copy: true }),
        _ => Err(unread.into()),
    }
}

pub fn flush() -> Value {
    json!({"flush": true})
}
