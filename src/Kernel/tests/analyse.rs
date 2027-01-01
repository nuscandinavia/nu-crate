use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    os::unix::fs::{FileExt, PermissionsExt},
    path::PathBuf,
    process::{Child, ChildStdin, Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

const HOME: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
static COUNT: AtomicU32 = AtomicU32::new(0);

const SANDBOX: &str = r#"(version 1)
(allow default)
(deny network*)
(deny file-write*)
(allow file-write* (subpath (param "WORK")) (subpath (param "TEMP")) (subpath (param "CACHE")) (subpath (param "COMPILED")) (regex #"^/dev/"))
"#;

const FAKE: &str = r#"#!/usr/bin/perl
use JSON::PP; use Cwd; $| = 1;
open(my $log, ">>", "../calls"); print $log "$$ $ARGV[2]\n"; close $log;
sub say_ { print encode_json($_[0]), "\n" }
say_({stage => "load"});
print "not json\n{\"half\":\n";
exit 1 if -e "../broken";
say_({stage => "ready"});
while (my $line = <STDIN>) {
  my $t = decode_json($line)->{track} or next;
  my ($p, $name) = ($t->{path}, $t->{title});
  say_({path => $p, stage => "stems", value => 0.5});
  if ($name eq "crash") { kill 9, $$ }
  if ($name eq "slow") { sleep 60 }
  if ($name eq "wait") { sleep 1 }
  if ($name eq "fail") { say_({path => $p, failure => "ValueError: Short audio"}); next }
  my $spy = open(my $f, ">", "$ENV{SPLIT}/spy") ? 1 : 0;
  my %e = (bpm => 120, first => 500, beats => 479, seconds => 240, family => "roll", notes => $spy ? ["spy"] : [], phase => 1,
    duration => 240000, voice => "0" x 1033, light => "0" x 1033,
    anchors => {drop1 => 32, drop2 => 72, outro => 104, extra1 => 0, extra2 => 0});
  $e{bpm} = 9000 if $name eq "fast";
  $e{anchors}{drop2} = 400 if $name eq "late";
  $e{voice} = "9x" if $name eq "noise";
  delete $e{beats} if $name eq "partial";
  delete $e{anchors} if $name eq "none";
  $e{notes} = ["inconsistent pulse windows"] if $name eq "unsure";
  if ($name =~ /^at (.+)$/) {
    my ($one, $two, $end, $lead, $again, $sung, @notes) = split /,/, $1;
    $e{anchors} = {drop1 => $one + 0, drop2 => $two eq "" ? undef : $two + 0, outro => $end eq "" ? undef : $end + 0, extra1 => $lead + 0, extra2 => $again + 0};
    substr($e{voice}, $sung * 6, 200) = "7" x 200 if $sung;
    $e{notes} = \@notes;
  }
  if ($name eq "bent" or $name eq "torn") { delete $e{anchors}; $e{tempo} = [[-2, 0.1], [200, 101.5], [478, $name eq "bent" ? 235.25 : 90]] }
  say_({path => $p, evidence => \%e});
}
"#;

struct Rig {
    root: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Running {
    child: Child,
    input: Option<ChildStdin>,
    lines: std::io::Lines<BufReader<std::process::ChildStdout>>,
}

impl Running {
    fn next(&mut self) -> Option<Value> {
        self.lines.next().map(|l| serde_json::from_str(&l.unwrap()).unwrap())
    }

    fn until(&mut self, test: impl Fn(&Value) -> bool) -> Value {
        loop {
            let v = self.next().expect("the helper ended early");
            if test(&v) {
                return v;
            }
        }
    }

    fn rest(mut self) -> Vec<Value> {
        let mut all = vec![];
        while let Some(v) = self.next() {
            all.push(v);
        }
        self.child.wait().unwrap();
        all
    }
}

impl Rig {
    fn new() -> Rig {
        let id = format!("nu-analyze-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let root = fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap().join(id);
        for folder in ["Analyse", "Profiles", "work", "music", "engine", "project"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let fake = root.join("engine/python");
        fs::write(&fake, FAKE).unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(root.join("Analyse/driver.py"), "").unwrap();
        fs::write(root.join("engine/lock"), "").unwrap();
        for name in ["ZK", "LINEAR"] {
            fs::copy(format!("{HOME}/Profiles/{name}.json"), root.join(format!("Profiles/{name}.json"))).unwrap();
        }
        fs::write(root.join("Analyse/private.sb"), SANDBOX).unwrap();
        let setup = json!({
            "schema": 1, "python": "engine/python", "driver": "Analyse/driver.py", "profile": "Analyse/private.sb",
            "modules": ["engine"], "environment": {"SPLIT": "project"}, "shared": [],
            "models": {"demucs": [], "spleeter": ["engine/missing.onnx"]}, "depends": [], "locks": ["engine/lock"]
        });
        fs::write(root.join("Analyse/engine.json"), setup.to_string()).unwrap();
        Rig { root }
    }

    fn track(&self, id: usize, name: &str) -> Value {
        let path = self.root.join(format!("music/{id}.wav"));
        let mut wav = b"RIFF\x24\x10\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x44\xac\0\0\x10\xb1\x02\0\x04\0\x10\0data\0\x10\0\0".to_vec();
        wav.resize(44 + 4096, 0);
        fs::write(&path, wav).unwrap();
        json!({"id": id.to_string(), "uuid": id.to_string(), "path": path, "artist": "A", "title": name,
            "genre": "DNB", "bpm": 120.0, "first": 0.02})
    }

    fn job(&self, names: &[&str]) -> Value {
        let tracks: Vec<_> = names.iter().enumerate().map(|(i, n)| self.track(i, n)).collect();
        json!({"schema": 1, "work": self.root.join("work"), "engine": self.root.join("Analyse/engine.json"),
            "profile": self.root.join("Profiles/ZK.json"), "stems": "demucs",
            "parts": {"grid": true, "hot": true, "memory": true}, "tracks": tracks})
    }

    fn start(&self, job: &Value) -> Running {
        let mut child = Command::new(env!("CARGO_BIN_EXE_studio_analyse"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{job}").unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        Running { child, input: Some(input), lines }
    }

    fn run(&self, job: &Value) -> Vec<Value> {
        self.start(job).rest()
    }

    fn calls(&self) -> Vec<i32> {
        let text = fs::read_to_string(self.root.join("work/calls")).unwrap_or_default();
        text.lines().map(|l| l.split(' ').next().unwrap().parse().unwrap()).collect()
    }
}

fn of<'a>(events: &'a [Value], kind: &str) -> Vec<&'a Value> {
    events.iter().filter(|e| e["event"] == kind).collect()
}

fn alive(pid: i32) -> bool {
    Command::new("/bin/kill").args(["-0", &pid.to_string()]).stderr(Stdio::null()).status().unwrap().success()
}

#[test]
fn a_job_runs_once_and_then_comes_from_memory() {
    let rig = Rig::new();
    let job = rig.job(&["one", "two", "three"]);
    let clock = Instant::now();
    let mut run = rig.start(&job);
    assert_eq!(run.next().unwrap()["event"], "stage");
    assert!(clock.elapsed() < Duration::from_secs(1));
    let events = run.rest();
    let results = of(&events, "result");
    assert_eq!(results.len(), 3);
    assert_eq!(events.last().unwrap()["event"], "done");
    let plan = &results[0]["plan"];
    assert_eq!(plan["bpm"], 120.0);
    assert_eq!(plan["first"], 1.0);
    assert_eq!(plan["hot"], json!({"A": 1.0, "B": 33.0, "C": 65.0, "D": 113.0, "E": 145.0, "H": 209.0}));
    assert_eq!(plan["memory"].as_array().unwrap().len(), 10);
    assert!(plan["memory"].as_array().unwrap().contains(&json!(81.0)));
    assert_eq!(results[0]["notes"], json!([]), "the engine reached outside its folder");
    assert!(!rig.root.join("project/spy").exists());
    let seen: Vec<f64> = events.iter().filter(|e| e["event"] == "stage" && e["id"] == "0").map(|e| e["progress"].as_f64().unwrap()).collect();
    assert!(seen.windows(2).all(|w| w[0] <= w[1]) && seen.last() == Some(&0.5));

    let again = rig.run(&job);
    assert_eq!(of(&again, "result").len(), 3);
    assert_eq!(again.len(), 4);
    assert!(again[0]["seconds"].is_null() && again[0]["plan"] == *plan);
    assert_eq!(rig.calls().len(), 1);
}

#[test]
fn a_locked_grid_stays_and_a_missing_one_is_not_invented() {
    let rig = Rig::new();
    let mut job = rig.job(&["one", "two", "three"]);
    job["tracks"][1]["locked"] = json!(true);
    job["tracks"][2]["gridless"] = json!(true);
    let events = rig.run(&job);
    let parts: Vec<_> = of(&events, "result").iter().map(|e| e["parts"]["grid"].clone()).collect();
    assert_eq!(parts, [json!(true), json!(false), json!(true)]);
    let locked = of(&events, "result")[1]["plan"].clone();
    assert_eq!((&locked["bpm"], &locked["first"]), (&json!(120.0), &json!(0.02)));

    job["parts"] = json!({"grid": false, "hot": true, "memory": true});
    let events = rig.run(&job);
    assert_eq!(of(&events, "result").len(), 2);
    assert_eq!(of(&events, "failed")[0]["reason"], "This track has no beatgrid to place cues on.");

    job["parts"] = json!({"grid": true, "hot": false, "memory": false});
    let events = rig.run(&job);
    assert_eq!(of(&events, "result").len(), 2);
    assert_eq!((&of(&events, "failed")[0]["id"], &of(&events, "failed")[0]["reason"]), (&json!("1"), &json!("The beatgrid is locked in Rekordbox.")));
}

#[test]
fn a_changed_profile_uses_the_same_evidence() {
    let rig = Rig::new();
    let mut job = rig.job(&["one"]);
    rig.run(&job);
    let text = fs::read_to_string(rig.root.join("Profiles/ZK.json")).unwrap();
    let mut other: Value = serde_json::from_str(&text).unwrap();
    other["id"] = json!("OTHER");
    other["hot"].as_array_mut().unwrap().retain(|h| h["slot"] != "H");
    other["memory"]["limit"] = json!(6);
    fs::write(rig.root.join("Profiles/OTHER.json"), other.to_string()).unwrap();
    job["profile"] = json!(rig.root.join("Profiles/OTHER.json"));
    let events = rig.run(&job);
    let plan = &of(&events, "result")[0]["plan"];
    assert!(plan["hot"].get("H").is_none() && plan["hot"]["C"] == 65.0);
    assert!(plan["memory"].as_array().unwrap().len() <= 6);
    assert_eq!(rig.calls().len(), 1);
}

#[test]
fn bad_tracks_do_not_stop_the_others() {
    let rig = Rig::new();
    let mut job = rig.job(&["one", "crash", "fail", "fast", "late", "noise", "partial", "none", "gone", "text", "two"]);
    fs::remove_file(rig.root.join("music/8.wav")).unwrap();
    fs::write(rig.root.join("music/9.wav"), "not audio").unwrap();
    let events = rig.run(&job);
    let why = |id: &str| {
        let hit = events.iter().find(|e| e["event"] == "failed" && e["id"] == id);
        hit.map(|e| e["reason"].as_str().unwrap().to_owned()).unwrap_or_default()
    };
    assert_eq!(why("1"), "The analysis stopped on this track.");
    assert_eq!(why("2"), "Shorter than 45 seconds.");
    for id in ["3", "4", "5", "6"] {
        assert_eq!(why(id), "The analysis gave an unusable result.", "{id}");
    }
    assert_eq!(why("8"), "The file is missing.");
    assert_eq!(why("9"), "This file cannot be read.");
    let results = of(&events, "result");
    assert_eq!(results.len(), 3);
    let none = results.iter().find(|r| r["id"] == "7").unwrap();
    assert_eq!(none["parts"], json!({"grid": true, "hot": false, "memory": false}));
    assert_eq!(events.last().unwrap()["event"], "done");
    assert_eq!(rig.calls().len(), 2);

    job["parts"]["grid"] = json!(false);
    job["tracks"] = json!([job["tracks"][0], job["tracks"][7]]);
    let events = rig.run(&job);
    let own = of(&events, "result");
    assert_eq!(own[0]["plan"]["hot"]["C"], 64.02);
    assert_eq!(own[0]["notes"], json!(["The drops do not fit this beatgrid."]));
    assert_eq!(of(&events, "failed")[0]["reason"], "No clear drops found.");
}

impl Rig {
    fn long(&self, id: usize, seconds: u32) -> Value {
        let track = self.track(id, "long");
        let bytes = seconds * 176_400;
        let file = File::options().write(true).open(self.root.join(format!("music/{id}.wav"))).unwrap();
        file.write_all_at(&(bytes + 36).to_le_bytes(), 4).unwrap();
        file.write_all_at(&bytes.to_le_bytes(), 40).unwrap();
        file.set_len(44 + bytes as u64).unwrap();
        track
    }
}

#[test]
fn long_songs_go_alone_and_the_longest_say_so() {
    let rig = Rig::new();
    let mut job = rig.job(&["wait", "", "one", "two", "", "three"]);
    job["tracks"][1] = rig.long(1, 1201);
    job["tracks"][4] = rig.long(4, 7200);
    let events = rig.run(&job);
    let at = |id: &str, test: &dyn Fn(&Value) -> bool| events.iter().position(|e| e["id"] == id && test(e)).unwrap();
    let sent = |id: &str| at(id, &|e| e["stage"] == "read");
    let done = |id: &str| at(id, &|e| e["event"] == "result");
    assert!(sent("1") > done("0") && sent("2") > done("1"));
    assert!(sent("3") < done("2"), "short songs still overlap");
    let failed = of(&events, "failed");
    assert_eq!(failed.len(), 1);
    assert_eq!((failed[0]["id"].as_str(), failed[0]["reason"].as_str()), (Some("4"), Some("2 hours or longer.")));
    assert_eq!(of(&events, "result").len(), 5);
    assert_eq!(rig.calls().len(), 1);
}

#[test]
fn only_the_public_edition_measures_again_for_the_octave_of_the_dj() {
    let rig = Rig::new();
    let mut job = rig.job(&["one"]);
    let again = 1;
    for (bpm, calls) in [(120., 1), (121., 1), (0., 1), (60., 1 + again), (240., 1 + 2 * again), (90., 1 + 2 * again)] {
        job["tracks"][0]["bpm"] = json!(bpm);
        assert_eq!(of(&rig.run(&job), "result").len(), 1, "{bpm}");
        assert_eq!(rig.calls().len(), calls, "{bpm}");
    }
}

#[test]
fn a_changing_tempo_brings_its_beats_and_no_cues() {
    let rig = Rig::new();
    let mut job = rig.job(&["bent", "torn"]);
    let events = rig.run(&job);
    let done = of(&events, "result")[0];
    assert_eq!(done["plan"]["beats"], json!([[-2.0, 0.1], [200.0, 101.5], [478.0, 235.25]]));
    assert_eq!((&done["plan"]["bpm"], &done["plan"]["hot"], &done["plan"]["memory"]), (&json!(120.0), &json!({}), &json!([])));
    assert!((done["plan"]["first"].as_f64().unwrap() - 1.103_96).abs() < 0.001);
    assert_eq!(done["parts"], json!({"grid": true, "hot": false, "memory": false}));
    assert_eq!((&done["notes"], &done["sure"]), (&json!(["The tempo changes. This grid stays in NU CRATE. Cues stay as they are."]), &json!(false)));
    assert_eq!(of(&events, "failed")[0]["reason"], "The analysis gave an unusable result.");
    job["parts"]["grid"] = json!(false);
    assert_eq!(of(&rig.run(&job), "failed")[0]["reason"], "The tempo changes during this track, so no cues were placed.");
    let steady = rig.job(&["one"]);
    assert!(of(&rig.run(&steady), "result")[0]["plan"].get("beats").is_none());
}

#[test]
fn uncertain_tracking_preserves_the_current_grid() {
    let rig = Rig::new();
    let events = rig.run(&rig.job(&["unsure"]));
    assert!(of(&events, "result").is_empty());
    assert_eq!(of(&events, "failed")[0]["reason"], "The tempo changes. The beats were unclear, so the grid and cues stayed as they were.");
}

#[test]
fn canceling_leaves_nothing_behind() {
    let rig = Rig::new();
    let mut run = rig.start(&rig.job(&["slow", "one"]));
    run.until(|e| e["progress"].as_f64().is_some_and(|p| p >= 0.5));
    let pid = rig.calls()[0];
    assert!(alive(pid));
    let second = rig.run(&rig.job(&["two"]));
    assert_eq!(second[0]["reason"], "Another analysis is running.");
    let clock = Instant::now();
    run.input = None;
    run.child.wait().unwrap();
    assert!(clock.elapsed() < Duration::from_secs(1));
    assert!(!alive(pid));
}

#[test]
fn it_starts_at_once_during_playback_and_imports() {
    let rig = Rig::new();
    let held = File::open(rig.root.join("engine/lock")).unwrap();
    held.lock().unwrap();
    let mut job = rig.job(&["one", "two"]);
    job["paused"] = json!(true);
    let mut run = rig.start(&job);
    let first = run.next().unwrap();
    assert!(first["event"] == "stage" && first["progress"].as_f64().unwrap() > 0.);
    let clock = Instant::now();
    writeln!(run.input.as_mut().unwrap(), "{}", json!({"paused": true})).unwrap();
    assert_eq!(of(&run.rest(), "result").len(), 2);
    assert!(clock.elapsed() < Duration::from_secs(3));
}

#[test]
fn it_goes_on_while_a_deck_plays() {
    let rig = Rig::new();
    let mut run = rig.start(&rig.job(&["one", "two", "last"]));
    writeln!(run.input.as_mut().unwrap(), "{}", json!({"hold": true})).unwrap();
    let events = run.rest();
    assert_eq!(of(&events, "result").len(), 3);
    assert!(of(&events, "held").is_empty());
}

#[test]
fn new_tracks_join_a_running_job() {
    let rig = Rig::new();
    let earlier = rig.job(&["known"]);
    rig.run(&earlier);
    let known = earlier["tracks"][0].clone();
    let mut run = rig.start(&json!({"tracks": (1..5).map(|i| rig.track(i, "wait")).collect::<Vec<_>>(), "schema": 1,
        "work": rig.root.join("work"), "engine": rig.root.join("Analyse/engine.json"), "profile": rig.root.join("Profiles/ZK.json"),
        "stems": "demucs", "parts": {"grid": true, "hot": true, "memory": true}}));
    run.until(|e| e["id"] == "2");
    let input = run.input.as_mut().unwrap();
    writeln!(input, "{}", json!({"tracks": [rig.track(8, "one"), rig.track(9, "two"), known], "next": true})).unwrap();
    writeln!(input, "{}", json!({"tracks": [rig.track(7, "last")]})).unwrap();
    writeln!(input, "{}", json!({"paused": true})).unwrap();
    let events = run.rest();
    let ids: Vec<&str> = of(&events, "result").iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["0", "1", "2", "8", "9", "3", "4", "7"]);
    assert_eq!(events.last().unwrap()["event"], "done");
    assert_eq!(rig.calls().len(), 2);
}

#[test]
fn a_refused_sandbox_never_runs_the_engine() {
    let rig = Rig::new();
    let job = rig.job(&["one"]);
    let setup = json!({
        "schema": 1, "program": {"name": rig.root.join("engine/python"), "store": "engine"},
        "profile": "Analyse/ship.sb", "shared": [], "models": {"demucs": []}
    });
    fs::write(rig.root.join("Analyse/engine.json"), setup.to_string()).unwrap();
    fs::write(rig.root.join("Analyse/ship.sb"), "(version 1) (deny default)").unwrap();
    let events = rig.run(&job);
    assert_eq!(events.last().unwrap(), &json!({"event":"refused","reason":"macOS did not allow the analysis to start. Try again."}));
    assert!(rig.calls().is_empty());
}

#[test]
fn refusals_say_why() {
    let rig = Rig::new();
    let job = rig.job(&["one"]);
    let reason = |job: &Value| rig.run(job).last().unwrap()["reason"].as_str().unwrap_or("").to_owned();
    let changed = |key: &str, value: Value| {
        let mut other = job.clone();
        other[key] = value;
        reason(&other)
    };
    assert_eq!(changed("stems", json!("spleeter")), "This analysis model is not installed.");
    assert_eq!(changed("stems", json!("other")), "This analysis model is not installed.");
    assert_eq!(changed("schema", json!(2)), "This analysis needs a newer NU CRATE.");
    assert_eq!(changed("tracks", json!(7)), "The analysis request is damaged.");
    assert_eq!(changed("parts", json!({"grid": false, "hot": false, "memory": false})), "Turn on beatgrid, hot cues or memory cues first.");
    assert_eq!(changed("profile", json!("/nowhere")), "The cue profile is missing.");
    assert_eq!(changed("engine", json!("/nowhere")), "A part of NU CRATE is missing. Install it again.");
    fs::write(rig.root.join("Profiles/BAD.json"), "{\"schema\": 1").unwrap();
    assert!(changed("profile", json!(rig.root.join("Profiles/BAD.json"))).starts_with("The cue profile is damaged."));
    fs::write(rig.root.join("work/broken"), "").unwrap();
    assert_eq!(reason(&job), "The analysis could not start. Try again.");
    fs::remove_file(rig.root.join("work/broken")).unwrap();
    assert_eq!(rig.run(&job).last().unwrap()["event"], "done");
}

#[test]
fn five_hundred_tracks() {
    let rig = Rig::new();
    let events = rig.run(&rig.job(&vec!["one"; 500]));
    let ids: Vec<usize> = of(&events, "result").iter().map(|e| e["id"].as_str().unwrap().parse().unwrap()).collect();
    assert_eq!(ids, (0..500).collect::<Vec<_>>());
    assert_eq!(rig.calls().len(), 1);
}

fn edited(track: &Value, steps: &[(&str, f64, f64, Value)]) -> Value {
    let mut track = track.clone();
    let mut now = json!({"bpm": track["bpm"], "first": track["first"], "hot": track["hot"].as_object().map_or(json!({}), |h| json!(h))});
    let mut story = vec![];
    for (action, bpm, first, hot) in steps {
        let next = json!({"bpm": bpm, "first": first, "hot": hot});
        story.push(json!({"action": action, "before": now, "after": next}));
        now = next;
    }
    for key in ["bpm", "first", "hot"] {
        track[key] = now[key].clone();
    }
    track["story"] = json!(story);
    track
}

#[test]
fn corrections_lead_the_new_cues() {
    let rig = Rig::new();
    let mut job = rig.job(&["one"]);
    let track = job["tracks"][0].clone();
    let mut answer = |steps: &[(&str, f64, f64, Value)]| {
        job["tracks"] = json!([edited(&track, steps)]);
        of(&rig.run(&job), "result")[0].clone()
    };
    let nudged = answer(&[("Align beat", 120., 0.35, json!({})), ("Align beat", 120., 0.41, json!({}))]);
    assert_eq!(nudged["plan"]["first"], 0.91);
    assert_eq!(nudged["plan"]["hot"]["C"], 64.91);
    assert_eq!(nudged["why"], json!(["Follows your grid."]));

    let moved = answer(&[("Set C", 120., 0.02, json!({"C": 48.02}))]);
    assert_eq!(moved["plan"]["bpm"], 120.0);
    assert_eq!(moved["plan"]["first"], 0.02);
    assert_eq!(moved["plan"]["hot"]["C"], 48.02);
    assert_eq!(moved["plan"]["hot"]["B"], 16.02);
    assert_eq!(moved["why"], json!(["Follows your C."]));

    let fake = answer(&[("Set B", 120., 0.02, json!({"B": 16.02})), ("Set C", 120., 0.02, json!({"B": 16.02, "C": 56.02}))]);
    assert_eq!((&fake["plan"]["hot"]["B"], &fake["plan"]["hot"]["C"]), (&json!(16.02), &json!(56.02)));
    assert!(fake["plan"]["memory"].as_array().unwrap().contains(&json!(48.02)));
    assert_eq!(fake["why"], json!(["Follows your B and C.", "4 bars before C are a fake-out, from your B."]));

    let later = answer(&[("Set C", 120., 0.02, json!({"C": 60.02})), ("Set C", 120., 0.02, json!({"C": 48.02}))]);
    assert_eq!(later["plan"], moved["plan"]);

    let half = answer(&[("Change BPM", 60., 0.02, json!({}))]);
    assert_eq!(half["plan"]["bpm"], 60.0);
    assert_eq!(rig.calls().len(), 1);

    job["tracks"] = json!([edited(&rig.track(5, "none"), &[("Set C", 120., 0.02, json!({"C": 48.02}))])]);
    let bare = of(&rig.run(&job), "result")[0].clone();
    assert_eq!((&bare["plan"]["hot"]["B"], &bare["plan"]["hot"]["C"]), (&json!(16.02), &json!(48.02)));
    assert_eq!(bare["notes"], json!(["The vocals were not measured, so every cue is blue."]));
}

fn bass(track: &Value, seconds: u32, gaps: &[(u32, u32)]) {
    let path = track["path"].as_str().unwrap();
    let file = File::options().write(true).open(path).unwrap();
    let bytes = seconds * 176_400;
    file.write_all_at(&(bytes + 36).to_le_bytes(), 4).unwrap();
    file.write_all_at(&bytes.to_le_bytes(), 40).unwrap();
    file.set_len(44 + bytes as u64).unwrap();
    let tone: Vec<u8> = (0..44100).flat_map(|i| {
        let t = i as f64 / 44100.;
        let x = ((t * 55. * std::f64::consts::TAU).sin() * 20000.) as i16;
        [x, x].into_iter().flat_map(i16::to_le_bytes)
    }).collect();
    for second in 1..seconds {
        let bar = (second - 1) / 2;
        if !gaps.iter().any(|&(a, z)| (a..z).contains(&bar)) {
            file.write_all_at(&tone, 44 + u64::from(second) * 176_400).unwrap();
        }
    }
}

fn cache(rig: &Rig) -> (PathBuf, Value) {
    let file = fs::read_dir(rig.root.join("work/evidence")).unwrap().next().unwrap().unwrap().path();
    let kept = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    (file, kept)
}

#[test]
fn the_last_return_is_cached_once_and_yields_to_the_dj() {
    let rig = Rig::new();
    let mut job = rig.job(&["three"]);
    let track = job["tracks"][0].clone();
    bass(&track, 240, &[(0, 32), (56, 72), (88, 96)]);
    let plan = |job: &Value| of(&rig.run(job), "result")[0]["plan"].clone();
    let found = plan(&job);
    assert_eq!(found["hot"]["E"], 193.);
    assert!(found["hot"].get("H").is_none());
    assert_eq!(plan(&job), found);
    let (file, mut old) = cache(&rig);
    assert_eq!(old["evidence"]["anchors"]["drop2"], 96);
    assert_eq!(old["evidence"]["flat"], false);
    old["evidence"]["anchors"] = old["original"].take();
    old["evidence"]["anchors"]["extra2"] = json!(4);
    old["evidence"]["anchors"]["outro"] = json!(112);
    old["evidence"].as_object_mut().unwrap().remove("flat");
    old.as_object_mut().unwrap().remove("version");
    old.as_object_mut().unwrap().remove("original");
    fs::write(&file, old.to_string()).unwrap();
    let fresh = plan(&job);
    assert_eq!(fresh["hot"]["E"], 193.);
    assert_eq!(fresh["hot"]["D"], 161.);
    assert_eq!(fresh["hot"]["H"], 225.);
    let (_, new) = cache(&rig);
    assert_eq!(new["evidence"]["anchors"]["extra2"], 0);
    assert_eq!(new["evidence"]["anchors"]["drop2"], 96);
    let written = fs::metadata(&file).unwrap().modified().unwrap();
    for (slot, time) in [("E", 145.), ("D", 105.), ("F", 73.)] {
        job["tracks"][0] = edited(&track, &[(&format!("Set {slot}"), 120., 1., json!({slot: time}))]);
        let own = plan(&job);
        assert_eq!(own["hot"]["E"], 145., "{slot}");
        assert_eq!(own["hot"][slot], time);
    }
    job["tracks"][0] = track;
    assert_eq!(plan(&job), fresh);
    assert_eq!(fs::metadata(&file).unwrap().modified().unwrap(), written);
    old["evidence"]["anchors"]["drop2"] = Value::Null;
    fs::write(&file, old.to_string()).unwrap();
    assert!(plan(&job)["hot"].get("E").is_none());
    assert_eq!(rig.calls().len(), 1);
}

#[test]
fn uninterrupted_bass_keeps_the_break_in_memory_and_respects_a_set_pad() {
    let rig = Rig::new();
    let mut job = rig.job(&["flat"]);
    let track = job["tracks"][0].clone();
    bass(&track, 240, &[(0, 32), (48, 49)]);
    let events = rig.run(&job);
    let plan = &of(&events, "result")[0]["plan"];
    assert!(plan["memory"].as_array().unwrap().contains(&json!(81.)));
    assert_eq!(cache(&rig).1["evidence"]["flat"], true);
    job["tracks"][0] = edited(&track, &[("Set F", 120., 1., json!({"F": 81.}))]);
    assert_eq!(of(&rig.run(&job), "result")[0]["plan"]["hot"]["F"], 81.);
    job["tracks"][0] = track;
    assert_eq!(of(&rig.run(&job), "result")[0]["plan"], *plan);
    assert_eq!(rig.calls().len(), 1);
}

#[test]
#[ignore = "times six minutes of stereo PCM on one thread"]
fn time_returns() {
    use cue_kernel::{keyfind::ear, returns, second::shape::Shape};
    let rig = Rig::new();
    let track = rig.track(0, "long");
    bass(&track, 360, &[(0, 32), (56, 72), (88, 96)]);
    let path = std::path::Path::new(track["path"].as_str().unwrap());
    for _ in 0..5 {
        let clock = Instant::now();
        let samples = ear::hear(path).unwrap();
        let decoded = clock.elapsed();
        let shape = Shape::new(&samples, 120., 1., "", false).unwrap();
        let found = returns::find(&shape, 128, Some(288), Some(416));
        assert_eq!(found.last, Some(384));
        eprintln!("decode {decoded:?}, total {:?}", clock.elapsed());
    }
}

#[test]
fn the_range_decides_the_count() {
    let rig = Rig::new();
    let mut job = rig.job(&["one"]);
    let mut asked = |range: Value| {
        job["tracks"][0]["range"] = range;
        let done = of(&rig.run(&job), "result")[0].clone();
        let proof: Value = serde_json::from_slice(&fs::read(rig.root.join("work/proof/0.json")).unwrap()).unwrap();
        (done, proof["plan"]["tempo_decision"]["range"].clone())
    };
    let (mut free, mark) = asked(Value::Null);
    free["seconds"] = Value::Null;
    assert!(free["plan"]["bpm"] == 120. && mark.is_null());
    for range in [[98, 195], [120, 130], [70, 120], [48, 255], [130, 140], [200, 210]] {
        assert_eq!(asked(json!(range)), (free.clone(), Value::Null), "{range:?}");
    }
    let places = |plan: &Value| ["C", "E", "H"].map(|slot| plan["hot"][slot].as_f64().unwrap());
    for (range, bpm, first, build) in [([128, 255], 240., 0., 49.), ([48, 95], 60., 1., 1.)] {
        let (done, mark) = asked(json!(range));
        let plan = &done["plan"];
        assert_eq!((plan["bpm"].as_f64(), plan["first"].as_f64(), plan["hot"]["B"].as_f64()), (Some(bpm), Some(first), Some(build)));
        assert_eq!(places(plan), places(&free["plan"]));
        assert_eq!((&done["notes"], mark), (&json!([]), json!([f64::from(range[0]), f64::from(range[1])])));
    }
    assert_eq!(rig.calls().len(), 1);
}

#[test]
fn a_library_tempo_yields_to_the_range_and_your_own_leads_it() {
    let rig = Rig::new();
    let mut job = rig.job(&["one"]);
    job["tracks"][0]["bpm"] = json!(240.);
    job["tracks"][0]["range"] = json!([98, 195]);
    let track = job["tracks"][0].clone();
    let mut answer = |track: &Value| {
        job["tracks"] = json!([track]);
        of(&rig.run(&job), "result")[0].clone()
    };
    assert_eq!(answer(&track)["plan"]["bpm"], 120.);
    let set = answer(&edited(&track, &[("Set C", 240., 0.02, json!({"C": 48.02}))]));
    assert_eq!((&set["plan"]["bpm"], &set["plan"]["hot"]["C"], &set["plan"]["hot"]["B"]), (&json!(120.), &json!(48.02), &json!(16.02)));
    assert_eq!(set["why"], json!(["Follows your C."]));
    let undone = answer(&edited(&track, &[("Change BPM", 120., 0.02, json!({})), ("Undo", 240., 0.02, json!({})), ("Set C", 240., 0.02, json!({"C": 48.02}))]));
    assert_eq!((&undone["plan"]["bpm"], &undone["why"]), (&json!(120.), &json!(["Follows your C."])));
    for bpm in [60., 240.] {
        let start = if bpm == 60. { 120. } else { 60. };
        let mut track = track.clone();
        track["bpm"] = json!(start);
        let own = answer(&edited(&track, &[("Change BPM", bpm, 0.02, json!({}))]));
        assert_eq!((&own["plan"]["bpm"], &own["why"]), (&json!(bpm), &json!(["Follows your grid."])));
    }
    let mut locked = track.clone();
    locked["locked"] = json!(true);
    let kept = answer(&locked);
    assert_eq!((&kept["parts"]["grid"], &kept["plan"]["bpm"]), (&json!(false), &json!(240.)));
}

#[test]
fn joined_songs_bring_their_range() {
    let rig = Rig::new();
    let mut job = rig.job(&["wait"]);
    job["tracks"][0]["range"] = json!([98, 195]);
    let mut run = rig.start(&job);
    run.until(|event| event["event"] == "stage" && event["stage"] == "stems");
    let mut next = rig.track(1, "two");
    next["range"] = json!([48, 95]);
    writeln!(run.input.as_mut().unwrap(), "{}", json!({"tracks": [next], "next": false})).unwrap();
    let events = run.rest();
    let tempos: Vec<_> = of(&events, "result").iter().map(|done| (done["id"].clone(), done["plan"]["bpm"].clone())).collect();
    assert_eq!(tempos, [(json!("0"), json!(120.)), (json!("1"), json!(60.))]);
}

#[test]
fn a_changing_tempo_is_counted_in_the_range_too() {
    let rig = Rig::new();
    let mut job = rig.job(&["bent"]);
    for (range, bpm, knots) in [([128, 255], 240., [-4., 400., 956.]), ([48, 95], 60., [-1., 100., 239.])] {
        job["tracks"][0]["range"] = json!(range);
        let done = of(&rig.run(&job), "result")[0].clone();
        assert_eq!(done["plan"]["bpm"], bpm);
        assert_eq!(done["plan"]["beats"], json!([[knots[0], 0.1], [knots[1], 101.5], [knots[2], 235.25]]));
    }
}

const SONGS: [&str; 14] = [
    "at 16,72,104,0,0,0", "at 17,72,104,1,0,0", "at 16,74,106,0,2,30", "at 20,76,108,4,4,60", "at 16,68,100,0,0,50", "at 24,80,,0,8,0", "at 32,72,104,0,0,0",
    "at 32,56,,0,0,0", "at 32,,104,0,0,40", "at 8,48,80,0,0,0", "at 32,72,78,0,0,0", "at 40,88,,8,8,40",
    "at 16,72,104,0,0,0,E may be a return within an earlier drop,drop disagreement", "at 16,73,104,0,1,20,C possible delayed drums,E possible delayed drums,accent",
];

fn ordered(text: &str) -> String {
    let word = |at: Option<char>| at.is_some_and(char::is_alphanumeric);
    let chars: Vec<char> = text.chars().collect();
    let turn = |n: usize| {
        let alone = !word(n.checked_sub(1).map(|n| chars[n])) && !word(chars.get(n + 1).copied());
        match chars[n] {
            'F' if alone => 'D',
            'D' if alone => 'E',
            'E' if alone => 'F',
            other => other,
        }
    };
    (0..chars.len()).map(turn).collect()
}

fn lettered(value: &Value) -> Value {
    match value {
        Value::String(text) => json!(ordered(text)),
        Value::Array(list) => Value::Array(list.iter().map(lettered).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(name, value)| (ordered(name), lettered(value))).collect()),
        other => other.clone(),
    }
}

fn sorted(mut value: Value) -> Value {
    let order = |list: &mut Value| {
        if let Some(list) = list.as_array_mut() {
            list.sort_by_key(|cue| cue.to_string());
        }
    };
    order(&mut value["plan"]["pinkHot"]);
    order(&mut value["plan"]["cues"]);
    value
}

fn moved(song: &Value, action: &str, slot: &str, by: f64) -> Value {
    let grid = json!({"bpm": song["bpm"], "first": song["first"], "hot": song["hot"]});
    let mut next = song.clone();
    if action == "Clear" {
        next["hot"].as_object_mut().unwrap().remove(slot);
    } else {
        next["hot"][slot] = json!(song["hot"][slot].as_f64().unwrap() + by);
    }
    let after = json!({"bpm": song["bpm"], "first": song["first"], "hot": next["hot"]});
    next["story"].as_array_mut().unwrap().push(json!({"action": format!("{action} {slot}"), "before": grid, "after": after}));
    next
}

impl Rig {
    fn laid(&self, profile: &str, tracks: &[Value], parts: [bool; 3]) -> (Vec<Value>, Vec<Value>) {
        let job = json!({"schema": 1, "work": self.root.join("work"), "engine": self.root.join("Analyse/engine.json"),
            "profile": self.root.join(format!("Profiles/{profile}.json")), "stems": "demucs",
            "parts": {"grid": parts[0], "hot": parts[1], "memory": parts[2]}, "tracks": tracks});
        let events = self.run(&job);
        let mut results: Vec<Value> = events.into_iter().filter(|e| e["event"] == "result" || e["event"] == "failed").collect();
        results.sort_by_key(|e| e["id"].as_str().unwrap().parse::<usize>().unwrap());
        results.iter_mut().filter(|e| e["event"] == "result").for_each(|e| e["seconds"] = json!(null));
        let proof = |t: &Value| fs::read_to_string(self.root.join(format!("work/proof/{}.json", t["id"].as_str().unwrap()))).unwrap_or_default();
        let proofs = tracks.iter().map(|t| serde_json::from_str(&proof(t)).unwrap_or_default()).collect();
        (results, proofs)
    }

    fn analyzed(&self) -> Vec<Value> {
        let songs: Vec<Value> = SONGS.iter().enumerate().map(|(n, name)| self.track(n, name)).collect();
        let (results, _) = self.laid("ZK", &songs, [true; 3]);
        songs.into_iter().zip(results).map(|(mut song, done)| {
            for field in ["bpm", "first", "hot", "memory"] {
                song[field] = done["plan"][field].clone();
            }
            song["story"] = json!([]);
            song
        }).collect()
    }

    fn hands(&self, laid: &[Value]) -> Vec<Value> {
        let mut all = vec![];
        for song in laid {
            for slot in song["hot"].as_object().unwrap().keys() {
                all.extend([-4., -0.5, 2., 4., 8., 14.].map(|by| moved(song, "Set", slot, by)));
                all.push(moved(song, "Clear", slot, 0.));
                all.push(moved(&moved(song, "Set", "C", 2.), "Set", slot, 4.));
            }
        }
        all.retain(|song| song["hot"].as_object().unwrap().values().all(|at| at.as_f64().unwrap() >= 0.));
        all
    }
}

fn same_in_other_letters(zk: &(Vec<Value>, Vec<Value>), other: &(Vec<Value>, Vec<Value>)) {
    assert_eq!((zk.0.len(), zk.1.len()), (other.0.len(), other.1.len()));
    for (a, b) in zk.0.iter().zip(&other.0) {
        assert_eq!(sorted(lettered(a)), sorted(b.clone()));
    }
    for (a, b) in zk.1.iter().zip(&other.1) {
        let mut b = b.clone();
        if !a.is_null() {
            assert_eq!(b["plan"].as_object_mut().unwrap().remove("letters"), Some(json!("ABCEFDGH")));
            assert!(a["plan"].get("letters").is_none());
        }
        assert_eq!(sorted(lettered(a)), sorted(b));
    }
}

#[test]
fn linear_is_zk_in_other_letters() {
    let rig = Rig::new();
    let laid = rig.analyzed();
    assert!(laid.iter().any(|song| ["F", "D", "E", "H"].iter().all(|slot| song["hot"][slot].is_f64())));
    assert!(laid.iter().any(|song| song["hot"].get("F").is_none() && song["hot"]["E"].is_f64()));
    let bare: Vec<Value> = SONGS.iter().enumerate().map(|(n, name)| rig.track(n, name)).collect();
    for parts in [[true; 3], [false, true, true]] {
        same_in_other_letters(&rig.laid("ZK", &bare, parts), &rig.laid("LINEAR", &bare, parts));
    }
}

#[test]
fn cues_set_by_hand_lead_to_the_same_places_in_both() {
    let rig = Rig::new();
    let songs = rig.hands(&rig.analyzed());
    assert!(songs.len() > 400, "{}", songs.len());
    let zk = rig.laid("ZK", &songs, [true; 3]);
    let told: Vec<&str> = zk.0.iter().filter_map(|done| done["told"].as_str()).collect();
    assert!(["from your F", "from your D", "from your E", "fake-out before E"].iter().all(|text| told.iter().any(|told| told.contains(text))));
    let old = rig.laid("LINEAR", &songs, [true; 3]);
    same_in_other_letters(&zk, &old);
    let turned: Vec<Value> = songs.iter().map(|song| {
        let mut song = song.clone();
        (song["hot"], song["story"]) = (lettered(&song["hot"]), lettered(&song["story"]));
        song
    }).collect();
    assert_eq!(rig.laid("LINEAR", &turned, [true; 3]), old);
    let whole = |song: &&Value| ["C", "D", "E", "F"].iter().all(|slot| song["story"][0]["before"]["hot"][slot].is_f64());
    let sure: Vec<Value> = turned.iter().filter(whole).cloned().collect();
    let plain: Vec<Value> = songs.iter().filter(whole).cloned().collect();
    assert!(sure.len() > 200);
    assert_eq!(rig.laid("ZK", &sure, [true; 3]), rig.laid("ZK", &plain, [true; 3]));
}

#[test]
fn a_cue_set_by_hand_stays_after_the_letters_changed() {
    let rig = Rig::new();
    let song = rig.analyzed().remove(0);
    let own = moved(&song, "Set", "E", 2.);
    let first = rig.laid("LINEAR", std::slice::from_ref(&own), [true; 3]).0.remove(0);
    assert_eq!(first["plan"]["hot"]["F"], own["hot"]["E"]);
    assert_eq!(first["why"][0], "Follows your F.");
    let mut next = own.clone();
    next["hot"] = first["plan"]["hot"].clone();
    let grid = |hot: &Value| json!({"bpm": own["bpm"], "first": own["first"], "hot": hot});
    let step = json!({"action": "Analyze, from your F", "before": grid(&own["hot"]), "after": grid(&next["hot"])});
    next["story"].as_array_mut().unwrap().push(step);
    let again = rig.laid("LINEAR", std::slice::from_ref(&next), [true; 3]).0.remove(0);
    assert_eq!((&again["plan"], &again["why"]), (&first["plan"], &first["why"]));
    let back = rig.laid("ZK", std::slice::from_ref(&next), [true; 3]).0.remove(0);
    assert_eq!(back["plan"]["hot"]["E"], own["hot"]["E"]);
    assert_eq!(back["why"][0], "Follows your E.");
    let memory = rig.laid("LINEAR", &[own], [true, false, true]).0.remove(0);
    assert_eq!(memory["why"][0], "Follows your E.");
}

#[test]
#[ignore = "needs NU_OLD, an earlier studio_analyse"]
fn an_earlier_build_says_the_same_byte_for_byte() {
    let rig = Rig::new();
    let mut songs = rig.analyzed();
    songs.extend(rig.hands(&songs));
    songs.extend(SONGS.iter().map(|name| rig.track(0, name)));
    songs.iter_mut().enumerate().for_each(|(n, song)| song["uuid"] = json!(format!("u{n}")));
    for (n, song) in songs.iter_mut().enumerate() {
        song["id"] = json!(n.to_string());
    }
    let say = |program: &str, parts: [bool; 3]| {
        let _ = fs::remove_dir_all(rig.root.join("work/proof"));
        let job = json!({"schema": 1, "work": rig.root.join("work"), "engine": rig.root.join("Analyse/engine.json"), "profile": rig.root.join("Profiles/ZK.json"),
            "stems": "demucs", "parts": {"grid": parts[0], "hot": parts[1], "memory": parts[2]}, "tracks": songs});
        let mut child = Command::new(program).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{job}").unwrap();
        let clock = Instant::now();
        let mut out = vec![];
        std::io::Read::read_to_end(child.stdout.as_mut().unwrap(), &mut out).unwrap();
        child.wait().unwrap();
        let proofs: Vec<Vec<u8>> = (0..songs.len()).map(|n| fs::read(rig.root.join(format!("work/proof/{n}.json"))).unwrap_or_default()).collect();
        (out, proofs, clock.elapsed())
    };
    let old = std::env::var("NU_OLD").unwrap();
    say(env!("CARGO_BIN_EXE_studio_analyse"), [true; 3]);
    for parts in [[true; 3], [false, true, true], [true, false, true], [true, true, false], [false, false, true]] {
        let (a, b) = (say(&old, parts), say(env!("CARGO_BIN_EXE_studio_analyse"), parts));
        assert!(a.0 == b.0 && a.1 == b.1 && a.0.len() > 10_000);
        println!("{} tracks, {} bytes, {} proofs, {:?} and {:?}", songs.len(), a.0.len(), a.1.iter().filter(|proof| !proof.is_empty()).count(), a.2, b.2);
    }
}
