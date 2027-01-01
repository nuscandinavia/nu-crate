use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

fn tone(path: &Path, seconds: u32, seed: u32) {
    let bytes = 44100 * 4 * seconds;
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(bytes + 36).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 2, 0]);
    wav.extend_from_slice(&44100u32.to_le_bytes());
    wav.extend_from_slice(&(44100u32 * 4).to_le_bytes());
    wav.extend_from_slice(&[4, 0, 16, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&bytes.to_le_bytes());
    let mut state = seed.wrapping_mul(2_654_435_769) | 1;
    for at in 0..bytes / 4 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let level = if at % 22050 < 3000 { 1 } else { 5 };
        wav.extend_from_slice(&((state as i16) >> level).to_le_bytes());
        wav.extend_from_slice(&(((state >> 16) as i16) >> level).to_le_bytes());
    }
    fs::write(path, wav).unwrap();
}

fn wipe(place: &Path) {
    for entry in fs::read_dir(place).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "PIONEER" || name == "Contents" || name.starts_with(".nu-crate") {
            fs::remove_dir_all(entry.path()).unwrap();
        }
    }
}

fn run(tool: &str, mode: &str, order: &Value) -> (f64, u64) {
    let start = Instant::now();
    let mut child = Command::new("/usr/bin/time").args(["-l", tool, mode]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(format!("{order}\n").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let took = start.elapsed().as_secs_f64();
    drop(input);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let ends = text.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).filter(|line| line["done"] == json!(true) || line["done"]["done"] == json!(true)).count();
    assert_eq!(ends, order["drives"].as_array().map_or(1, Vec::len), "{}", text.lines().last().unwrap_or_default());
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    let most = said.lines().find(|line| line.contains("maximum resident")).and_then(|line| line.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
    (took, most / 1_000_000)
}

#[test]
fn how_long_one_two_and_three_take() {
    let Some(places) = std::env::var_os("NU_PACE_VOLUMES") else { return };
    let places = std::env::split_paths(&places).collect::<Vec<PathBuf>>();
    let old = std::env::var("NU_PACE_OLD").unwrap();
    let new = env!("CARGO_BIN_EXE_nu-studio-export");
    let room = tempfile::tempdir_in("target").unwrap();
    let root = room.path().canonicalize().unwrap();
    for (kind, count) in [("wav", 14u32), ("flac", 14)] {
        let tracks = (1..=count).map(|id| {
            let path = root.join(format!("{kind} {id}.wav"));
            tone(&path, 150, id);
            let path = if kind == "flac" {
                let next = path.with_extension("flac");
                assert!(Command::new("/usr/bin/afconvert").args(["-f", "flac", "-d", "flac"]).arg(&path).arg(&next).status().unwrap().success());
                fs::remove_file(&path).unwrap();
                next
            } else { path };
            json!({"id":id.to_string(),"path":path,"title":format!("Song {id}"),"artist":"Studio","duration":150.0,"bpm":120.0,"first":1.0,"rating":3,"color":0,"hot":{"A":0.5},"memory":[0.5]})
        }).collect::<Vec<_>>();
        let ids = (1..=count).map(|id| id.to_string()).collect::<Vec<_>>();
        let lists = json!([{"id":"901","name":"Night","parent":"root","order":1,"kind":0,"ids":ids,"unavailable":false}]);
        let order = |place: &Path, name: &str| json!({"destination":place,"record":root.join(name),"permit":true,"lists":lists,"convert":kind == "flac"});
        for (name, tool) in [("old", old.as_str()), ("new", new)] {
            fs::create_dir_all(root.join(name)).unwrap();
            let (mut total, mut most) = (0.0, 0);
            for place in &places {
                wipe(place);
                let mut one = order(place, name);
                one["tracks"] = json!(tracks);
                let (took, memory) = run(tool, "--update", &one);
                total += took;
                most = memory.max(most);
                println!("{kind} {name} in turn, {} done after {total:.1} s, {most} MB", place.file_name().unwrap().to_string_lossy());
            }
        }
        for many in 1..=places.len() {
            let drives = places[..many].iter().map(|place| {
                wipe(place);
                let mut one = order(place, &format!("group {many}"));
                one["songs"] = json!(ids);
                one
            }).collect::<Vec<_>>();
            fs::create_dir_all(root.join(format!("group {many}"))).unwrap();
            let (took, most) = run(new, "--together", &json!({"tracks":tracks,"drives":drives}));
            println!("{kind} new at once, {many}: {took:.1} s, {most} MB");
        }
    }
    places.iter().for_each(|place| wipe(place));
}
