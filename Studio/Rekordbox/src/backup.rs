use crate::area::{beside, grown, put, settle, settle_folder, Area};
use crate::fault;
use crate::hash;
use crate::py::{self, Ask};
use crate::time::Moment;
use crate::trouble::{failed, Res};
use crate::xml::TREE;
use serde_json::{json, Map, Value};
use std::fs::{self, File};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const FILES: [&str; 3] = ["master.db", "master.db-wal", TREE];
const KEEP_ALL: i64 = 30;
const SELF_KEPT: [&str; 4] = ["publish", "set", "undo-set", "before-restore"];
const TAGS: [&str; 7] = ["publish", "set", "undo-set", "before-restore", "merge", "relink", "undo-files"];

pub fn clone(from: &Path, to: &Path) -> Res<()> {
    fault::at("copy start")?;
    let _ = fs::remove_file(to);
    fs::copy(from, to)?;
    fault::at("copy done")
}

pub fn named(folder: &Path) -> Vec<(String, String, PathBuf)> {
    let mut out: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let b = name.as_bytes();
            let fits = b.len() > 16 && b[8] == b'-' && b[15] == b'-' && b[..8].iter().chain(&b[9..15]).all(u8::is_ascii_digit) && e.file_type().ok()?.is_dir();
            fits.then(|| (name.clone(), name[16..].to_string(), e.path()))
        })
        .collect();
    out.sort();
    out
}

pub fn manifest(folder: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(folder.join("manifest.json")).ok()?).ok()
}

pub fn belongs(folder: &Path, library: &Path) -> bool {
    manifest(folder).is_some_and(|m| Path::new(m.text("rb_dir")) == library)
}

pub fn prune(backups: &Path, library: &Path, tag: &str, kept: usize, new: &Path, spare: &[&Path]) {
    let own: Vec<_> = named(backups).into_iter().filter(|(_, t, path)| t == tag && path != new && !spare.contains(&path.as_path()) && !path.join(crate::guard::WAITING).is_file() && belongs(path, library)).collect();
    for (_, _, path) in own.iter().take((own.len() + 1).saturating_sub(kept)) {
        let _ = fs::remove_dir_all(path);
    }
}

fn thin(backups: &Path, library: &Path, spare: &[&Path]) -> Res<()> {
    let limit = Moment { secs: Moment::now().secs - KEEP_ALL * 86400, micros: 0 }.folder()[..8].to_string();
    let mut days: std::collections::BTreeMap<String, Vec<(PathBuf, Value)>> = Default::default();
    for (name, tag, path) in named(backups) {
        if name[..8] >= *limit || SELF_KEPT.contains(&tag.as_str()) || !path.join("master.db").is_file() {
            continue;
        }
        if let Some(own) = manifest(&path).filter(|m| m.text("rb_dir") == library.to_string_lossy()) {
            days.entry(name[..8].to_string()).or_default().push((path, own));
        }
    }
    for same in days.values_mut() {
        same.pop();
        for (path, own) in same.iter_mut().filter(|(path, _)| !spare.contains(&path.as_path())) {
            own["thinned"] = Moment::now().local_iso().into();
            put(&path.join("manifest.json"), py::indented(own).as_bytes())?;
            for name in ["master.db", "master.db-wal", "master.db-shm"] {
                let _ = fs::remove_file(path.join(name));
            }
        }
    }
    Ok(())
}

pub fn unfinished(backups: &Path, keep: Option<&str>) {
    for (_, tag, path) in named(backups) {
        if TAGS.contains(&tag.as_str()) && path.join(".nu-incomplete").is_file() && !path.join("manifest.json").is_file() && keep != path.to_str() {
            let _ = fs::remove_dir_all(path);
        }
    }
}

pub fn make(library: &Path, share: &Path, backups: &Path, tag: &str, extra: &[String], spare: &[&Path]) -> Res<PathBuf> {
    let dest = loop {
        let dest = backups.join(format!("{}-{tag}", Moment::now().folder()));
        match fs::DirBuilder::new().mode(0o700).create(&dest) {
            Ok(()) => break dest,
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(why) => return Err(why.into()),
        }
    };
    let marker = dest.join(".nu-incomplete");
    File::create_new(&marker)?;
    let filled = fill(library, share, &dest, extra);
    if filled.is_err() {
        let _ = fs::remove_dir_all(&dest);
        return filled.map(|_| dest);
    }
    fs::remove_file(marker)?;
    let _ = thin(backups, library, spare);
    Ok(dest)
}

fn fill(library: &Path, share: &Path, dest: &Path, extra: &[String]) -> Res<()> {
    let (mut files, mut extras) = (Map::new(), Map::new());
    let pairs = FILES.iter().map(|n| (true, n.to_string())).chain(extra.iter().map(|n| (false, n.clone())));
    for (own, name) in pairs {
        let Some(from) = (if own { Some(library.join(&name)) } else { Area::place(library, share, &name) }) else { continue };
        if !from.is_file() || name.ends_with("-wal") && fs::metadata(&from)?.len() == 0 {
            continue;
        }
        let to = if own { dest.join(&name) } else { dest.join("files").join(&name) };
        fs::create_dir_all(to.parent().unwrap_or(dest))?;
        clone(&from, &to)?;
        settle(&File::open(&to)?)?;
        let sum = hash::sha256_file(&from)?;
        if hash::sha256_file(&to)? != sum {
            return failed(format!("The backup of {name} does not match the original."));
        }
        if own { &mut files } else { &mut extras }.insert(name, sum.into());
    }
    if !files.contains_key("master.db") {
        return failed("No Rekordbox library was found.");
    }
    let mut all = json!({"rb_dir": library.to_string_lossy(), "created": Moment::now().local_iso(), "files": files, "extra": extras});
    if share != library.join("share") {
        all["share"] = share.to_string_lossy().into();
    }
    put(&dest.join("manifest.json"), py::indented(&all).as_bytes())?;
    settle_folder(dest);
    Ok(())
}

pub fn whole(saved: &Path) -> Res<()> {
    let name = saved.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(all) = manifest(saved) else { return failed(format!("The backup {name} cannot be read. Nothing was restored.")) };
    let part = |key: &str, home: PathBuf| all[key].as_object().into_iter().flatten().map(|(rel, sum)| (home.join(rel), sum.clone())).collect::<Vec<_>>();
    let held: Vec<_> = part("files", saved.into()).into_iter().chain(part("extra", saved.join("files"))).filter(|(path, _)| !path.to_string_lossy().ends_with("-shm")).collect();
    if all["files"].get("master.db").is_none() || held.iter().any(|(path, _)| !path.is_file()) {
        return failed(format!("The backup {name} is not complete. Nothing was restored."));
    }
    if held.iter().any(|(path, sum)| !hash::sha256_file(path).is_ok_and(|own| *sum == own.as_str())) {
        return failed(format!("The backup {name} is damaged. Nothing was restored."));
    }
    Ok(())
}

pub struct Old {
    pub rel: String,
    pub from: PathBuf,
    pub sum: String,
}

pub fn put_back(saved: &Path, library: &Path, share: Option<&Path>, more: &[Old], ready: impl FnOnce() -> Res<()>) -> Res<()> {
    let name = saved.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let Some(all) = manifest(saved) else { return failed(format!("The backup {name} cannot be read. Nothing was restored.")) };
    let share = share.map(Path::to_path_buf).or_else(|| all.get("share").and_then(Value::as_str).map(PathBuf::from)).unwrap_or_else(|| library.join("share"));
    if Path::new(all.text("rb_dir")) != library {
        return crate::trouble::refused("This backup belongs to another library.");
    }
    let none = Map::new();
    let (files, extras) = (all["files"].as_object().unwrap_or(&none), all["extra"].as_object().unwrap_or(&none));
    let mut plan = vec![];
    for (rel, sum) in files.iter().filter(|(rel, _)| !rel.ends_with("-shm")) {
        if !FILES.contains(&rel.as_str()) {
            return failed("The backup has an unexpected file.");
        }
        plan.push((saved.join(rel), library.join(rel), sum.as_str().unwrap_or("")));
    }
    let extras = extras.iter().map(|(rel, sum)| (saved, rel.as_str(), sum.as_str().unwrap_or("")));
    for (from, rel, sum) in extras.chain(more.iter().map(|old| (old.from.as_path(), old.rel.as_str(), old.sum.as_str()))) {
        let Some(to) = Area::place(library, &share, rel) else { return failed("The backup has an invalid file path.") };
        if !rel.starts_with("share/") || !crate::place::real(&to).starts_with(crate::place::real(&share)) || to.is_symlink() {
            return failed("The backup has an invalid file path.");
        }
        plan.push((from.join("files").join(rel), to, sum));
    }
    if !files.contains_key("master.db") || plan.iter().any(|(from, _, _)| !from.is_file()) {
        return failed(format!("The backup {name} is not complete. Nothing was restored."));
    }
    let staged = plan.iter().try_for_each(|(from, to, sum)| {
        let draft = beside(to, ".nu");
        grown(to, library, &share)?;
        clone(from, &draft)?;
        if hash::sha256_file(&draft)? != *sum {
            return failed(format!("The backup {name} is damaged. Nothing was restored."));
        }
        if let Ok(old) = fs::metadata(to) {
            let _ = fs::set_permissions(&draft, fs::Permissions::from_mode(old.permissions().mode()));
        }
        settle(&File::open(&draft)?)
    });
    staged.and_then(|_| fault::at("undo ready")).and_then(|_| ready()).inspect_err(|_| {
        for (_, to, _) in &plan {
            let _ = fs::remove_file(beside(to, ".nu"));
        }
    })?;
    for tail in ["master.db-wal", "master.db-shm"] {
        match fs::remove_file(library.join(tail)) {
            Err(why) if why.kind() != std::io::ErrorKind::NotFound => return Err(why.into()),
            _ => {}
        }
        fault::at("undo cleared")?;
    }
    settle_folder(library);
    if !files.contains_key(TREE) {
        let _ = fs::remove_file(library.join(TREE));
    }
    for (_, to, _) in &plan {
        fs::rename(beside(to, ".nu"), to)?;
        fault::at("undo moved")?;
    }
    let mut folders: Vec<_> = plan.iter().filter_map(|(_, to, _)| to.parent()).chain([library]).collect();
    folders.sort();
    folders.dedup();
    folders.iter().for_each(|f| settle_folder(f));
    settle(&File::open(library.join("master.db"))?)
}

pub fn same(saved: &Path, library: &Path) -> bool {
    let Some(all) = manifest(saved) else { return false };
    let Some(files) = all["files"].as_object() else { return false };
    let bare = files.contains_key("master.db-wal") || fs::metadata(library.join("master.db-wal")).map(|m| m.len()).unwrap_or(0) == 0;
    bare && files.iter().filter(|(rel, _)| !rel.ends_with("-shm")).all(|(rel, sum)| hash::sha256_file(&library.join(rel)).is_ok_and(|own| sum == own.as_str()))
}
