mod added;
mod anlz;
mod area;
mod backup;
mod book;
mod covers;
mod cues;
mod db;
mod fault;
mod files;
mod flac;
mod grids;
mod guard;
mod hash;
mod layout;
mod length;
mod lists;
mod mytags;
mod orders;
mod past;
mod phrase;
mod place;
mod py;
mod removals;
#[cfg(test)]
mod rig;
mod say;
mod sets;
mod shape;
mod sieve;
mod snapshot;
mod time;
mod tracks;
#[cfg(test)]
mod trials;
mod trouble;
mod watch;
mod writer;
mod xml;

use std::path::PathBuf;
use trouble::Res;

const HELP: &str = "usage: studio_library snapshot [--library DIR] --out FILE
       studio_library tracks write --plan FILE [--library DIR] [--backups DIR]
       studio_library tracks restore [--library DIR] [--backups DIR]
       studio_library sets PLAN [--library DIR] [--backups DIR]
       studio_library files PLAN [--library DIR] [--backups DIR]
       studio_library backups [--library DIR] [--backups DIR]
       studio_library restore --backup NAME [--library DIR] [--backups DIR]
       studio_library where [--library DIR]
       --copy says that DIR is a copy Rekordbox does not use";

fn usage(why: &str) -> ! {
    eprintln!("{HELP}\nstudio_library: error: {why}");
    std::process::exit(2)
}

struct Words {
    copy: bool,
    plain: Vec<String>,
    named: Vec<(String, String)>,
}

impl Words {
    fn read(known: &[&str]) -> Self {
        let (mut copy, mut plain, mut named) = (false, vec![], vec![]);
        let mut words = std::env::args_os().skip(2).map(|w| w.into_string().unwrap_or_else(|w| usage(&format!("cannot read {w:?}"))));
        while let Some(word) = words.next() {
            let Some(name) = word.strip_prefix("--") else {
                plain.push(word);
                continue;
            };
            if name == "copy" {
                copy = true;
                continue;
            }
            let (name, value) = match name.split_once('=') {
                Some((name, value)) => (name.to_string(), Some(value.to_string())),
                None => (name.to_string(), None),
            };
            if !known.contains(&name.as_str()) {
                usage(&format!("unrecognized arguments: --{name}"));
            }
            match value.or_else(|| words.next()) {
                Some(value) => named.push((name, value)),
                None => usage(&format!("argument --{name}: expected one argument")),
            }
        }
        Words { copy, plain, named }.checked()
    }
    fn checked(self) -> Self {
        if self.copy && self.get("library").is_none() {
            usage("argument --copy: name the copy with --library");
        }
        self
    }
    fn get(&self, name: &str) -> Option<&str> {
        self.named.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    fn path(&self, name: &str) -> Option<PathBuf> {
        self.get(name).map(PathBuf::from)
    }
    fn library(&self) -> Res<PathBuf> {
        let library = self.path("library").unwrap_or_else(place::library);
        if self.copy {
            place::as_copy(&library)?;
        }
        Ok(library)
    }
    fn count(&self, n: usize) {
        if self.plain.len() > n {
            usage(&format!("unrecognized arguments: {}", self.plain[n..].join(" ")));
        }
    }
}

fn run() -> Res<i32> {
    let task = std::env::args().nth(1).unwrap_or_default();
    fault::at("start")?;
    match task.as_str() {
        "snapshot" => {
            let words = Words::read(&["library", "out"]);
            words.count(0);
            let Some(out) = words.path("out") else { usage("the following arguments are required: --out") };
            match snapshot::run(&words.library()?, &out)? {
                snapshot::End::Done => {}
                snapshot::End::Locked => return Ok(75),
            }
        }
        "tracks" => {
            let words = Words::read(&["library", "backups", "plan"]);
            words.count(1);
            let backups = words.path("backups");
            match words.plain.first().map(String::as_str) {
                Some("write") => {
                    let Some(plan) = words.path("plan") else { usage("the following arguments are required: --plan") };
                    tracks::write(&plan, &words.library()?, backups.as_deref())?
                }
                Some("restore") => tracks::restore(&words.library()?, backups.as_deref())?,
                _ => usage("argument task: choose write or restore"),
            }
        }
        "sets" | "files" => {
            let words = Words::read(&["library", "backups"]);
            words.count(1);
            let Some(plan) = words.plain.first() else { usage("the following arguments are required: plan") };
            let plan = tracks::read(plan.as_ref())?;
            let (library, backups) = (words.library()?, words.path("backups"));
            if task == "sets" {
                sets::run(&plan, &library, backups.as_deref())?
            } else {
                files::run(&plan, &library, backups.as_deref())?
            }
        }
        "backups" => {
            let words = Words::read(&["library", "backups"]);
            words.count(0);
            past::list(&words.library()?, words.path("backups").as_deref())?
        }
        "restore" => {
            let words = Words::read(&["library", "backups", "backup"]);
            words.count(0);
            let Some(name) = words.get("backup") else { usage("the following arguments are required: --backup") };
            past::restore(name, &words.library()?, words.path("backups").as_deref())?
        }
        "where" => {
            let words = Words::read(&["library"]);
            words.count(0);
            words.library()?;
            snapshot::look(words.path("library"))?
        }
        _ => usage("choose snapshot, tracks, sets, files, backups, restore or where"),
    }
    Ok(0)
}

static GOODBYE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

extern "C" fn unplugged(_: libc::c_int) {
    unsafe {
        if let Some(line) = GOODBYE.get() {
            libc::write(1, line.as_ptr().cast(), line.len());
        }
        libc::_exit(2)
    }
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let _ = GOODBYE.set(format!("{}\n", py::dumps(&serde_json::json!({"event": "refused", "reason": trouble::GONE}), py::TALK)));
    unsafe { libc::signal(libc::SIGBUS, unplugged as *const () as libc::sighandler_t) };
    let code = match std::panic::catch_unwind(run) {
        Ok(Ok(code)) => code,
        Ok(Err(why)) => guard::finish(Err(why)),
        Err(_) => guard::finish(trouble::failed("Something in the library was not as expected.")),
    };
    std::process::exit(code)
}
