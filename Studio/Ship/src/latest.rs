#[path = "../../Kernel/src/updates/release.rs"]
mod release;

use crate::{read, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

const KEYS: [&str; 4] = ["CFBundleShortVersionString", "CFBundleVersion", "LSMinimumSystemVersion", "NUReleases"];

fn plist(bytes: &[u8]) -> Result<[String; 4]> {
    let mut child = Command::new("/usr/bin/plutil")
        .args(["-convert", "json", "-o", "-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("plutil: {e}"))?;
    std::io::Write::write_all(&mut child.stdin.take().ok_or("plutil: no input")?, bytes).map_err(|e| format!("plutil: {e}"))?;
    let out = child.wait_with_output().map_err(|e| format!("plutil: {e}"))?;
    if !out.status.success() {
        return Err("Info.plist cannot be read.".into());
    }
    let all: Value = serde_json::from_slice(&out.stdout).map_err(|_| "Info.plist cannot be read.")?;
    for key in KEYS {
        if !all[key].is_string() {
            return Err(format!("Info.plist must contain a string for {key}."));
        }
    }
    Ok(KEYS.map(|key| all[key].as_str().unwrap_or_default().to_owned()))
}

fn draft(words: &[String; 4]) -> Result<Value> {
    let [version, build, minimum, repository] = words;
    release::version(version).filter(|n| n[0] >= 2027).ok_or(format!("VERSION “{version}” is not a date like 2027-01-01."))?;
    let build = release::build(build).ok_or(format!("BUILD “{build}” is not a whole number above 0."))?;
    release::number(minimum).ok_or(format!("The minimum macOS “{minimum}” is not a number like 14.0."))?;
    if !repository.is_empty() && release::repository(repository).is_none() {
        return Err(format!("NUReleases “{repository}” is not owner/repository."));
    }
    let page = if repository.is_empty() { String::new() } else { release::page(repository, version) };
    Ok(json!({"version": version, "build": build, "minimum": minimum, "page": page, "size": 0, "sha256": ""}))
}

fn encoded(all: &Value) -> Result<String> {
    let mut text = serde_json::to_string_pretty(all).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

fn save(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn write(app: &Path, out: &Path) -> Result<()> {
    let words = plist(&read(&app.join("Contents/Info.plist"))?)?;
    save(out, &encoded(&draft(&words)?)?)?;
    if words[3].is_empty() {
        println!("Update checks are off: NUReleases in Ship/Info.plist is empty");
    }
    println!("{} is waiting for the size and SHA-256 of the download", out.display());
    Ok(())
}

fn measure(path: &Path) -> Result<(u64, String)> {
    let fault = |e| format!("{}: {e}", path.display());
    let (mut file, mut hash, mut size) = (File::open(path).map_err(fault)?, Sha256::new(), 0);
    let mut part = vec![0; 1 << 20];
    loop {
        let count = file.read(&mut part).map_err(fault)?;
        if count == 0 {
            break;
        }
        hash.update(&part[..count]);
        size += count as u64;
    }
    Ok((size, hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()))
}

fn inside(zip: &Path) -> Result<[String; 4]> {
    let out = Command::new("/usr/bin/unzip").arg("-p").arg(zip).arg("NU CRATE.app/Contents/Info.plist").output().map_err(|e| format!("unzip: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("The zip has no NU CRATE.app at the top.".into());
    }
    plist(&out.stdout)
}

pub fn seal(file: &Path, download: &Path) -> Result<()> {
    let mut all: Value = serde_json::from_slice(&read(file)?).map_err(|e| format!("{}: {e}", file.display()))?;
    let page = all["page"].as_str().unwrap_or_default().to_owned();
    let repository = page.strip_prefix("https://github.com/").and_then(|rest| rest.rsplit_once("/releases/")).map(|(name, _)| name.to_owned());
    let repository = repository.ok_or("There is no release page yet. Set NUReleases in Ship/Info.plist and build again.")?;
    if !release::ours(&page, &repository) || page != release::page(&repository, all["version"].as_str().unwrap_or_default()) {
        return Err("The release page must point to the tag for this version.".into());
    }
    match download.extension().and_then(|end| end.to_str()) {
        Some("zip") => {
            let own = draft(&inside(download)?)?;
            for name in ["version", "build", "minimum", "page"] {
                if own[name] != all[name] {
                    return Err(format!("The app in the zip has {name} {}, latest.json has {}.", own[name], all[name]));
                }
            }
        }
        Some("dmg") => println!("Check the app inside the DMG yourself. Only the file size and SHA-256 are verified here."),
        _ => return Err("The download must be a zip or a dmg.".into()),
    }
    let (size, sha256) = measure(download)?;
    (all["size"], all["sha256"]) = (json!(size), json!(sha256));
    let text = encoded(&all)?;
    let done = release::read(text.as_bytes(), &repository)?;
    save(file, &text)?;
    println!("{} ({}) for macOS {}, {} bytes\n{}\n{}", done.version, done.build, done.minimum, done.size, done.sha256, done.page);
    println!("Upload this file as latest.json: {}", release::source(&repository));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(version: &str, build: &str, minimum: &str, repository: &str) -> [String; 4] {
        [version, build, minimum, repository].map(str::to_owned)
    }

    #[test]
    fn downloads_permission_explains_optional_moves() {
        let out = Command::new("/usr/bin/plutil").args(["-extract", "NSDownloadsFolderUsageDescription", "raw", "Info.plist"]).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && text.contains("move") && text.contains("automatic import"), "{text}");
    }

    #[test]
    fn a_draft_is_not_a_release_yet() {
        let all = draft(&words("2027-01-01", "12", "14.0", "someone/nu-crate")).unwrap();
        assert_eq!(all["page"], "https://github.com/someone/nu-crate/releases/tag/2027-01-01");
        assert!(release::read(&serde_json::to_vec(&all).unwrap(), "someone/nu-crate").is_err());
        assert_eq!(draft(&words("2027-01-01", "12", "14.0", "")).unwrap()["page"], "");
    }

    #[test]
    fn wrong_numbers_stop_the_release() {
        for bad in [words("1.1", "12", "14.0", ""), words("2027-02-30", "12", "14.0", ""), words("2027-01-01", "1.2", "14.0", ""), words("2027-01-01", "0", "14.0", ""), words("2027-01-01", "12", "", ""), words("2027-01-01", "12", "14.0", "https://github.com/a/b")] {
            assert!(draft(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_disk_image_must_have_a_matching_page_and_nonempty_download() {
        let room = std::env::temp_dir().join(format!("nu-image-{}", std::process::id()));
        std::fs::create_dir_all(&room).unwrap();
        let (file, dmg) = (room.join("latest.json"), room.join("test.dmg"));
        let mut all = draft(&words("2027-02-14", "13", "14.0", "someone/releases")).unwrap();
        let original = encoded(&all).unwrap();
        save(&file, &original).unwrap();
        save(&dmg, "").unwrap();
        assert!(seal(&file, &dmg).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
        save(&dmg, "abc").unwrap();
        seal(&file, &dmg).unwrap();
        let done = release::read(&read(&file).unwrap(), "someone/releases").unwrap();
        assert_eq!(done.size, 3);
        assert_eq!(done.sha256, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        all["version"] = json!("2027-02-15");
        save(&file, &encoded(&all).unwrap()).unwrap();
        assert!(seal(&file, &dmg).is_err());
        std::fs::remove_dir_all(room).unwrap();
    }

    #[test]
    fn a_zip_is_sealed_only_with_its_own_app() {
        let room = std::env::temp_dir().join(format!("nu-latest-{}", std::process::id()));
        let app = room.join("NU CRATE.app/Contents");
        std::fs::create_dir_all(&app).unwrap();
        let info = |build: &str| {
            let path = app.join("Info.plist");
            std::fs::write(&path, include_bytes!("../Info.plist")).unwrap();
            for (key, value) in KEYS.into_iter().zip(["2027-01-01", build, "14.0", "someone/nu-crate"]) {
                assert!(Command::new("/usr/bin/plutil").args(["-replace", key, "-string", value]).arg(&path).status().unwrap().success());
            }
        };
        let (file, zip) = (room.join("latest.json"), room.join("NU-CRATE-2027-01-01.zip"));
        let pack = || {
            let _ = std::fs::remove_file(&zip);
            assert!(Command::new("/usr/bin/ditto").args(["-c", "-k", "--keepParent"]).arg(room.join("NU CRATE.app")).arg(&zip).status().unwrap().success());
        };
        info("7");
        write(&room.join("NU CRATE.app"), &file).unwrap();
        pack();
        seal(&file, &zip).unwrap();
        let done = release::read(&std::fs::read(&file).unwrap(), "someone/nu-crate").unwrap();
        assert_eq!((done.build, done.size), (7, std::fs::metadata(&zip).unwrap().len()));
        let said = Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(&zip).output().unwrap().stdout;
        assert!(String::from_utf8_lossy(&said).starts_with(&done.sha256));
        info("8");
        pack();
        let before = std::fs::read(&file).unwrap();
        assert!(seal(&file, &zip).unwrap_err().contains("build"));
        assert_eq!(std::fs::read(&file).unwrap(), before);
        std::fs::remove_dir_all(&room).unwrap();
    }
}
