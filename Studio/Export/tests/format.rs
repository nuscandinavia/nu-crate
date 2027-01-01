use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

struct Image {
    node: String,
    mount: PathBuf,
    _folder: tempfile::TempDir,
}
impl Image {
    fn new(name: &str) -> Self {
        let folder = tempfile::tempdir_in("target").unwrap();
        let file = folder.path().join("d.sparseimage");
        let made = Command::new("/usr/bin/hdiutil")
            .args(["create", "-quiet", "-type", "SPARSE", "-size", "100m", "-layout", "NONE"])
            .args(["-fs", "HFS+", "-volname", name])
            .arg(&file)
            .status()
            .unwrap();
        assert!(made.success());
        let out = Command::new("/usr/bin/hdiutil")
            .args(["attach", "-nobrowse", "-noautoopen"])
            .arg(&file)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap();
        let node = text.split_whitespace().next().unwrap();
        let mount = text.find("/Volumes/").map(|at| text[at..].trim_end()).unwrap();
        Self {
            node: node.strip_prefix("/dev/").unwrap().into(),
            mount: mount.into(),
            _folder: folder,
        }
    }
}
impl Drop for Image {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(format!("/dev/{}", self.node))
            .status();
    }
}

fn helper(arg: &str, request: &Value) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_nu-studio-export"))
        .arg(arg)
        .env("NU_EXPORT_TEST_DISK", request["drive"].as_str().unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    input.write_all(format!("{request}\n").as_bytes()).unwrap();
    if arg == "--drive" {
        drop(input);
        return child.wait_with_output().unwrap();
    }
    let out = child.wait_with_output().unwrap();
    drop(input);
    out
}

fn last(out: &Output) -> Value {
    let text = String::from_utf8(out.stdout.clone()).unwrap();
    serde_json::from_str(text.lines().last().unwrap_or_default()).unwrap()
}

fn kept(path: &Path) {
    assert_eq!(fs::read(path.join("keep.txt")).unwrap(), b"keep");
}

#[test]
fn the_shipped_helper_never_formats_an_image_or_a_changed_drive() {
    let image = Image::new("SHIPPED");
    fs::write(image.mount.join("keep.txt"), b"keep").unwrap();
    let shown = last(&helper("--drive", &json!({"drive":image.node})));
    assert_eq!(shown["node"], json!(image.node));
    assert_eq!(shown["refused"], "This is a disk image, not a USB drive.");
    assert!(shown["contents"].is_null());
    let order = |identity: &Value, kind: &str, name: &str| {
        json!({"drive":image.node,"identity":identity,"filesystem":kind,"name":name})
    };
    for kind in ["fat32", "exfat"] {
        let out = helper("--format", &order(&shown["identity"], kind, "SET 1"));
        assert_eq!(String::from_utf8_lossy(&out.stdout).lines().count(), 1);
        let stop = last(&out);
        assert_eq!(stop["error"], "This is a disk image, not a USB drive. Nothing was erased.");
        assert_eq!((&stop["erased"], &stop["canceled"]), (&json!(false), &json!(false)));
        kept(&image.mount);
    }
    let stop = last(&helper("--format", &order(&json!("0".repeat(64)), "fat32", "SET 1")));
    assert!(stop["error"].as_str().unwrap().starts_with("The USB changed after you confirmed"));
    kept(&image.mount);
    let stop = last(&helper("--format", &order(&shown["identity"], "fat32", "set 1")));
    assert_eq!(stop["error"], "FAT32 names use capital letters. Nothing was erased.");
    for (kind, name) in [("apfs", "SET 1"), ("FAT32", "SET 1")] {
        let out = helper("--format", &order(&shown["identity"], kind, name));
        assert!(!out.status.success() && out.stdout.is_empty());
    }
    kept(&image.mount);
}

#[test]
fn the_shipped_helper_refuses_the_disk_inside_the_mac() {
    let shown = last(&helper("--drive", &json!({"drive":"disk0"})));
    assert_eq!(shown["refused"], "This is a drive inside the Mac. Only USB drives can be formatted here.");
    assert!(shown["contents"].is_null());
    for target in ["/", "/Volumes/Macintosh HD", "disk0s1", "/dev/disk0"] {
        assert!(!helper("--drive", &json!({"drive":target})).status.success(), "{target}");
    }
}
