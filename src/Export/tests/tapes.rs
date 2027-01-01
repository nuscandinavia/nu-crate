use serde_json::{json, Value};
use std::{
    env,
    fs::{self, FileTimes},
    io::{BufRead, BufReader, Write},
    os::darwin::fs::FileTimesExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, UNIX_EPOCH},
};

const SIZE: u32 = 400 * 1024 * 1024;

fn sparse(path: &Path, seed: u8) {
    sized(path, seed, SIZE);
}

fn sized(path: &Path, seed: u8, size: u32) {
    let mut out = b"RIFF".to_vec();
    out.extend((size - 8).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend([16, 0, 0, 0, 1, 0, 2, 0, 0x44, 0xac, 0, 0, 0x10, 0xb1, 2, 0, 4, 0, 16, 0]);
    out.extend(b"data");
    out.extend((size - 44).to_le_bytes());
    out.push(seed);
    fs::write(path, out).unwrap();
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_len(size.into()).unwrap();
    let time = UNIX_EPOCH + Duration::from_secs(1_790_000_000 + u64::from(seed) * 3600);
    file.set_times(FileTimes::new().set_created(time).set_modified(time)).unwrap();
}

fn start(root: &Path) -> Child {
    copy(&root.join("USB"), &root.join("Recordings"), &root.join("data"))
}

fn copy(stick: &Path, folder: &Path, record: &Path) -> Child {
    let mut tool = Command::new(env!("CARGO_BIN_EXE_nu-studio-export")).arg("--tapes").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let order = json!({"destination": stick, "folder": folder, "record": record, "go": true});
    writeln!(tool.stdin.as_mut().unwrap(), "{order}").unwrap();
    tool
}

fn during(mut tool: Child, past: f64, act: &mut dyn FnMut(u32)) -> Value {
    let (mut last, mut acted) = (Value::Null, false);
    for line in BufReader::new(tool.stdout.take().unwrap()).lines() {
        last = serde_json::from_str(&line.unwrap()).unwrap();
        if !acted && last["stage"] == json!("writing") && last["part"].as_f64().unwrap() > past {
            act(tool.id());
            acted = true;
        }
    }
    assert!(tool.wait().unwrap().success());
    last
}

fn count(told: &Value, name: &str) -> usize {
    told[name].as_array().unwrap().len()
}

fn lines(tool: &mut Child, until: usize) -> Value {
    let mut last = Value::Null;
    for line in BufReader::new(tool.stdout.take().unwrap()).lines() {
        last = serde_json::from_str(&line.unwrap()).unwrap();
        if last["stage"] == json!("writing") && last["done"] == json!(until) && last["part"].as_f64().unwrap() > 0.51 * until as f64 {
            drop(tool.stdin.take());
        }
    }
    last
}

fn names(folder: &Path) -> Vec<String> {
    fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect()
}

#[test]
fn a_stop_or_a_kill_leaves_nothing_half_written() {
    let room = tempfile::tempdir_in("target").unwrap();
    let root = room.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("USB/PIONEER REC")).unwrap();
    sparse(&root.join("USB/PIONEER REC/REC001.WAV"), 1);
    sparse(&root.join("USB/PIONEER REC/REC002.WAV"), 2);

    let mut tool = start(&root);
    let mut out = BufReader::new(tool.stdout.take().unwrap()).lines();
    while !out.next().unwrap().unwrap().contains("writing") {}
    std::thread::sleep(Duration::from_millis(30));
    tool.kill().unwrap();
    tool.wait().unwrap();
    assert!(names(&root.join("Recordings")).is_empty());

    let mut tool = start(&root);
    let told = lines(&mut tool, 1);
    assert!(tool.wait().unwrap().success());
    assert_eq!((&told["canceled"], told["made"].as_array().unwrap().len()), (&json!(true), 1), "{told:#}");
    assert_eq!(names(&root.join("Recordings")).len(), 1);
    assert_eq!(names(&root.join("data")), ["tapes.bin"]);

    let mut tool = start(&root);
    let told = lines(&mut tool, 9);
    assert_eq!((told.get("error"), told["made"].as_array().unwrap().len(), told["left"].as_array().unwrap().len()), (None, 1, 0), "{told:#}");
    assert_eq!(names(&root.join("Recordings")).len(), 2);
    for name in names(&root.join("Recordings")) {
        assert_eq!(fs::metadata(root.join("Recordings").join(name)).unwrap().len(), u64::from(SIZE));
    }
}

#[test]
fn recordings_on_the_formats_of_real_sticks() {
    for stick in env::var_os("NU_TAPE_VOLUMES").iter().flat_map(env::split_paths) {
        let room = tempfile::tempdir_in("target").unwrap();
        let (folder, record) = (room.path().canonicalize().unwrap().join("Recordings"), room.path().canonicalize().unwrap().join("data"));
        let own = stick.join("PIONEER REC");
        fs::create_dir_all(&own).unwrap();
        for (name, seed) in [("REC001.WAV", 1), ("REC002.WAV", 2)] {
            sized(&own.join(name), seed, 3_000_000);
        }
        let run = || during(copy(&stick, &folder, &record), 2., &mut |_| {});
        let told = run();
        assert_eq!((count(&told, "made"), count(&told, "left")), (2, 0), "{told:#}");
        let name = stick.file_name().unwrap().to_string_lossy().into_owned();
        for (made, seed) in told["made"].as_array().unwrap().iter().zip([1_i64, 2]) {
            assert_eq!((&made["at"], &made["bytes"]), (&json!(1_790_000_000 + seed * 3600), &json!(3_000_000)), "{name}");
        }
        fs::rename(own.join("REC001.WAV"), own.join("First set.wav")).unwrap();
        fs::remove_file(told["made"][1]["path"].as_str().unwrap()).unwrap();
        let told = run();
        assert_eq!((count(&told, "made"), count(&told, "left")), (0, 0), "{told:#}");
        sized(&own.join("REC001.WAV"), 3, 3_000_000);
        let told = run();
        assert_eq!((count(&told, "made"), count(&told, "left")), (1, 0), "{told:#}");
        fs::remove_dir_all(own).unwrap();
    }
}

#[test]
fn a_full_disk_stops_before_or_on_the_way_and_leaves_nothing_half_written() {
    let Some(small) = env::var_os("NU_TAPE_SMALL").map(PathBuf::from) else { return };
    let room = tempfile::tempdir_in("target").unwrap();
    let root = room.path().canonicalize().unwrap();
    let own = root.join("USB/PIONEER REC");
    fs::create_dir_all(&own).unwrap();
    sparse(&own.join("REC001.WAV"), 1);
    let (folder, record, filler) = (small.join("Recordings"), root.join("data"), small.join("filler"));

    let fill = |bytes: Option<u64>| {
        let (mut file, block) = (fs::File::create(&filler).unwrap(), vec![7; 1 << 20]);
        let mut wrote = 0;
        while bytes.is_none_or(|bytes| wrote < bytes) && file.write_all(&block).is_ok() {
            wrote += block.len() as u64;
        }
        wrote
    };
    fill(Some(100 << 20));
    let told = during(copy(&root.join("USB"), &folder, &record), 2., &mut |_| {});
    assert_eq!((&told["kind"], count(&told, "made")), (&json!("room"), 0), "{told:#}");
    assert!(told["error"].as_str().unwrap().contains("GB more is needed"), "{told:#}");
    assert!(names(&folder).is_empty());

    fs::remove_file(&filler).unwrap();
    let told = during(copy(&root.join("USB"), &folder, &record), -1., &mut |_| {
        fill(None);
    });
    assert_eq!((&told["kind"], count(&told, "made")), (&json!("room"), 0), "{told:#}");
    assert_eq!(told["error"], json!("This Mac has no space left for recordings"));
    assert!(names(&folder).is_empty());

    fs::remove_file(&filler).unwrap();
    let told = during(copy(&root.join("USB"), &folder, &record), 2., &mut |_| {});
    assert_eq!((told.get("error"), count(&told, "made")), (None, 1), "{told:#}");
    fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_usb_pulled_in_the_middle_leaves_only_whole_recordings() {
    let Some(stick) = env::var_os("NU_TAPE_PULL").map(PathBuf::from) else { return };
    let node = env::var("NU_TAPE_NODE").unwrap();
    let room = tempfile::tempdir_in("target").unwrap();
    let root = room.path().canonicalize().unwrap();
    let own = stick.join("PIONEER REC");
    fs::create_dir_all(&own).unwrap();
    sized(&own.join("REC001.WAV"), 1, 60 << 20);
    sized(&own.join("REC002.WAV"), 2, 240 << 20);
    let told = during(copy(&stick, &root.join("Recordings"), &root.join("data")), 0.4, &mut |tool| {
        let signal = |name: &str| assert!(Command::new("kill").args([name, &tool.to_string()]).status().unwrap().success());
        signal("-STOP");
        assert!(Command::new("hdiutil").args(["detach", "-quiet", "-force", &node]).status().unwrap().success());
        signal("-CONT");
    });
    assert_eq!((&told["kind"], count(&told, "made")), (&json!("unplugged"), 1), "{told:#}");
    assert_eq!(names(&root.join("Recordings")).len(), 1);
    assert_eq!(names(&root.join("data")), ["tapes.bin"]);
}
