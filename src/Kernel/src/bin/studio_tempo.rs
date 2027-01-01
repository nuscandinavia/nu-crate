//! Review active manual Studio tempos against audio. No live catalog, GPU or automatic changes.
use cue_kernel::{
    ask::{ask, store},
    journal,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value as V};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn stamp(path: &Path) -> Result<V> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file() {
        return Err("Expected a regular file".into());
    }
    Ok(json!([
        m.ino(),
        m.len(),
        m.mtime(),
        m.mtime_nsec(),
        m.ctime(),
        m.ctime_nsec()
    ]))
}
fn plain(path: &Path) -> Result<&Path> {
    if fs::symlink_metadata(path)?.file_type().is_symlink() {
        return Err("Refusing a link".into());
    }
    Ok(path)
}
fn read(path: &Path) -> Result<Vec<u8>> {
    Ok(fs::read(plain(path)?)?)
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
struct Track {
    id: String,
    uuid: String,
    stamp: String,
    path: String,
    duration: f64,
    genre: String,
    bpm: f64,
    first: f64,
}
impl Track {
    fn same_source(&self, t: &Track) -> bool {
        self.id == t.id
            && self.uuid == t.uuid
            && self.stamp == t.stamp
            && self.path == t.path
            && self.duration == t.duration
    }
    fn file(&self) -> Result<V> {
        let p = Path::new(&self.path);
        if !p.is_absolute() {
            return Err("The track path is incomplete".into());
        }
        stamp(p)
    }
}

fn active(rows: &[V], tracks: &[V]) -> Result<Vec<(Track, Track)>> {
    let mut manual = HashSet::new();
    for row in rows {
        let (old, new): (Track, Track) =
            (serde_json::from_value(row["original"].clone())?, serde_json::from_value(row["proposed"].clone())?);
        let action = row["action"].as_str().ok_or("Missing action")?;
        if !old.same_source(&new) {
            return Err("Changed source identity in Studio journal".into());
        }
        if action == "Change BPM" {
            manual.insert(old.id);
        }
    }
    let mut jobs = vec![];
    for (base, now) in journal::current(rows, tracks) {
        if cue_kernel::guide::acapella(now["title"].as_str().unwrap_or_default(), now["path"].as_str().unwrap_or_default()) {
            continue;
        }
        let (base, now): (Track, Track) = (serde_json::from_value(base)?, serde_json::from_value(now)?);
        if !manual.contains(&base.id) || now.bpm == base.bpm {
            continue;
        }
        if base.uuid.is_empty()
            || base.stamp.is_empty()
            || !(20.0..=400.0).contains(&now.bpm)
            || (now.bpm * 100. - (now.bpm * 100.).round()).abs() > 1e-6
            || !(0.0..now.duration).contains(&now.first)
        {
            return Err("Unverified catalog identity or grid".into());
        }
        jobs.push((base, now))
    }
    Ok(jobs)
}

enum Model {
    Own,
}
impl Model {
    fn start() -> Result<Self> {
        Ok(Self::Own)
    }
    fn measure(&mut self, t: &Track) -> Result<V> {
        match self {
            Self::Own => {
                let found = ask(&json!({"beat": {"path": t.path, "duration": t.duration, "bpm": t.bpm, "first": t.first, "genre": t.genre}}));
                found.filter(|found| !found.is_null()).ok_or_else(|| "The tempo check is not installed.".into())
            }
        }
    }
}

fn support(ms: &[f64], duration: f64, bpm: f64, first: f64) -> [usize; 4] {
    let period = 60000. / bpm;
    let mut hits = [0; 4];
    for &a in ms {
        let t = a - first * 1000.;
        let dt = t - (t / period).round() * period;
        if dt.abs() <= 4.0 {
            hits[((a * 4. / (1000. * duration)) as usize).min(3)] += 1
        }
    }
    hits
}
fn review(mut evidence: V, base: &Track, t: &Track) -> Result<V> {
    if let Some(msg) = evidence["problem"].as_str() {
        return Ok(json!({"status":"unavailable","detail":msg}));
    }
    let ms: Vec<f64> = serde_json::from_value(evidence["times"].take())?;
    let duration = evidence["seconds"].as_f64().ok_or("No audio duration")?;
    let manual = support(&ms, duration, t.bpm, t.first);
    let prior = support(&ms, duration, base.bpm, base.first);
    let whole = support(&ms, duration, t.bpm.round(), t.first);
    let hits = manual.iter().sum::<usize>();
    let possible = duration * t.bpm / 60.;
    let substantial = |n: usize| n >= 24 && n as f64 >= 0.12 * possible;
    let coherent = substantial(hits) && manual.iter().all(|&x| x >= 2);
    let dominant = evidence["vote"]["pulse"].as_f64().unwrap_or(0.);
    let regular = evidence["vote"]["fit"].as_i64().unwrap_or(0) >= 2;
    let same_pulse = [0.5, 1., 2.]
        .iter()
        .any(|s| (dominant * s - t.bpm).abs() <= 0.15);
    // Halving the pulse halves the number of opportunities to hit the grid.
    // Compare sustained coverage, not counts from incompatible denominators.
    let stronger = |other: [usize; 4], bpm: f64| {
        if !bpm.is_finite() || bpm <= 0.0 || other.iter().any(|&x| x < 2) {
            return false;
        }
        let raw = other.iter().sum::<usize>();
        let equivalent = raw as f64 * t.bpm / bpm;
        raw >= 24 && equivalent >= 0.12 * possible && equivalent > (hits + 12).max(hits * 2) as f64
    };
    let contradicted = stronger(prior, base.bpm) || stronger(whole, t.bpm.round());
    let (status, detail) = if contradicted {
        ("check", "More attacks match the previous or rounded grid.")
    } else if coherent && regular && same_pulse {
        (
            "supported",
            "Attacks match this tempo across all four quarters.",
        )
    } else if regular && !same_pulse && !coherent {
        ("check", "The measured pulse differs from this grid.")
    } else {
        ("insufficient", "Sparse or conflicting timing evidence.")
    };
    evidence
        .as_object_mut()
        .ok_or("Missing model evidence")?
        .remove("times");
    Ok(json!({"status":status,"detail":detail,"model":evidence,
        "gridHits":manual,"previousGridHits":prior,"integerGridHits":whole,"totalTransients":ms.len(),
        "integerDriftMs": (duration*1000.*(t.bpm-t.bpm.round())/t.bpm.round()).round()}))
}

fn run(dir: &Path) -> Result<V> {
    let journal = dir.join("changes.json");
    let cat = dir.join("catalog.json");
    let output = dir.join("tempo-review.json");
    if !journal.try_exists()? && !output.try_exists()? {
        return Ok(json!({"version":1,"reviews":[],"cached":0,"analyzed":0,"held":0}));
    }
    let lock = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(dir.join(".tempo.lock"))?;
    lock.try_lock()?;
    let snapshot = || -> Result<V> {
        Ok(json!([
            stamp(&cat)?,
            if journal.try_exists()? {
                stamp(&journal)?
            } else {
                V::Null
            }
        ]))
    };
    let revision = snapshot()?;
    let changes: Vec<V> = if journal.try_exists()? {
        cue_kernel::journal::read(plain(&journal)?)?
    } else {
        vec![]
    };
    let jobs = if changes.iter().any(|c| c["action"] == "Change BPM") {
        let catalog: V = serde_json::from_slice(&read(&cat)?)?;
        active(&changes, catalog["tracks"].as_array().ok_or("No tracks in the catalog")?)?
    } else {
        vec![]
    };
    let previous: V = if output.try_exists()? {
        serde_json::from_slice(&read(&output)?).unwrap_or(V::Null)
    } else {
        V::Null
    };
    let mut reviews = vec![];
    let mut cached = 0;
    let mut analyzed = 0;
    let mut model = None;
    let mut check_files = vec![];
    let mut version = V::Null;
    if let (false, Some(store)) = (jobs.is_empty(), store()) {
        version = json!(["listen", stamp(&store.join("cues.pak"))?]);
    }
    for (base, t) in jobs {
        let file = t.file().unwrap_or(V::Null);
        let input = json!({"id":t.id,"uuid":t.uuid,"stamp":t.stamp,"bpm":t.bpm,"first":t.first,"genre":t.genre,
            "bpm100":(t.bpm*100.).round() as i64,"oldBpm":base.bpm,"oldFirst":base.first,"file":file});
        if !file.is_null() {
            check_files.push((t.clone(), file.clone()));
            if previous["version"] == 1 && previous["modelRevision"] == version {
                if let Some(found) = previous["reviews"].as_array().and_then(|v| {
                    v.iter().find(|r| {
                        r["status"] != "unavailable"
                            && input.as_object().unwrap().iter().all(|(k, v)| &r[k] == v)
                    })
                }) {
                    cached += 1;
                    reviews.push(found.clone());
                    continue;
                }
            }
        }
        let mut report = if file.is_null() {
            json!({"status":"unavailable","detail":"Source unavailable or moved."})
        } else {
            if model.is_none() {
                model = Some(Model::start()?)
            }
            let measured = model.as_mut().unwrap().measure(&t)?;
            analyzed += 1;
            review(measured, &base, &t)?
        };
        report
            .as_object_mut()
            .unwrap()
            .extend(input.as_object().unwrap().clone());
        reviews.push(report)
    }
    let held = reviews
        .iter()
        .filter(|r| r["status"] != "supported")
        .count();
    let result = json!({"version":1,"modelRevision":version,"reviews":reviews,"cached":cached,"held":held,"analyzed":analyzed});
    if snapshot()? != revision
        || check_files
            .iter()
            .any(|(t, s)| t.file().ok().as_ref() != Some(s))
    {
        return Err("Input changed during local tempo review".into());
    }
    if result != previous {
        let tmp = dir.join(format!("tempo-{}.tmp", std::process::id()));
        let mut out = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        serde_json::to_writer(&mut out, &result)?;
        out.sync_all()?;
        if snapshot()? != revision {
            drop(out);
            fs::remove_file(tmp)?;
            return Err("Stale tempo review".into());
        }
        fs::rename(tmp, output)?;
    }
    Ok(result)
}
fn main() -> Result<()> {
    if std::env::args_os().len() != 1 {
        return Err("studio_tempo accepts no arguments".into());
    }
    println!("{}", run(&cue_kernel::place::data())?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(bpm: f64) -> Track {
        Track {
            id: "1".into(),
            uuid: "abc".into(),
            stamp: "s".into(),
            path: "/never-open".into(),
            bpm,
            first: 0.,
            duration: 120.,
            genre: "DNB".into(),
        }
    }
    fn edit(original: Track, proposed: Track, action: &str) -> V {
        json!({"original": original, "proposed": proposed, "action": action})
    }
    #[test]
    fn reconcile() {
        let base = serde_json::to_value(row(174.)).unwrap();
        let jobs = |rows: &[V], base: &V| active(rows, std::slice::from_ref(base));
        let example = || edit(row(174.), row(173.91), "Change BPM");
        let first = jobs(&[example()], &base).unwrap();
        assert_eq!(first[0].1.bpm, 173.91);
        let mut vocal = base.clone();
        vocal["title"] = json!("Song (Acapella)");
        assert!(jobs(&[example()], &vocal).unwrap().is_empty());
        assert!(jobs(&[example(), edit(row(173.91), row(174.), "Undo")], &base).unwrap().is_empty());
        assert!(jobs(&[edit(row(174.), row(173.913), "Change BPM")], &base).is_err());
        let mut other = row(173.91);
        other.path.push('x');
        assert!(jobs(&[edit(row(174.), other, "Change BPM")], &base).is_err());
        assert!(jobs(&[edit(row(174.), row(173.5), "Analysis")], &base).unwrap().is_empty());
        let mut labeled = base.clone();
        labeled["stamp"] = json!("r2");
        labeled["genre"] = json!("UKG");
        let (old, now) = jobs(&[example()], &labeled).unwrap().pop().unwrap();
        assert_eq!((old.bpm, now.bpm, now.stamp.as_str(), now.genre.as_str()), (174., 173.91, "r2", "UKG"));
        let mut retimed = base.clone();
        retimed["bpm"] = json!(175.);
        assert!(jobs(&[example()], &retimed).unwrap().is_empty());
    }
    #[test]
    fn half_time_retains_equal_coverage() {
        let data = json!({
            "times":(0..348).map(|i| i as f64*60000./174.).collect::<Vec<_>>(),
            "seconds":120.0,"vote":{"pulse":174.0,"fit":3}});
        let accepted = review(data, &row(174.), &row(87.)).unwrap();
        assert_eq!(accepted["status"], "supported");
    }
    #[test]
    fn do_not_round() {
        let human = row(173.93);
        let counts = |bpm: f64| {
            json!({
            "times":(0..345).map(|i| i as f64*60000./bpm).collect::<Vec<_>>(),
            "seconds":120.0,"vote":{"pulse":174.0,"fit":3}})
        };
        let accepted = review(counts(173.93), &row(174.), &human).unwrap();
        assert_eq!(accepted["status"], "supported");
        let refused = review(counts(174.), &row(174.), &human).unwrap();
        assert_eq!(refused["status"], "check");
        assert_eq!(human.bpm, 173.93);
        let quiet = review(json!({"times":[],"seconds":120.0}), &row(174.), &human).unwrap();
        assert_eq!(quiet["status"], "insufficient");
    }
}
