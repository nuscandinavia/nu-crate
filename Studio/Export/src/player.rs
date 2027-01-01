use crate::{browse, device, Result};
pub use ::stick::screen::Screen;
use ::stick::screen::{self, SAVED};
use rustix::fs::{self as at, Mode};
use serde_json::{json, Value};
use std::{collections::BTreeMap, ffi::OsStr, fs::File, io::Read, path::Path};

pub const DISPLAY: &str = screen::SCREEN;
const PROFILE: &str = "djprofile.nxs";
const PROFILE_SIZE: u64 = 160;

pub fn text(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn bytes(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || text.len() % 2 != 0 || text.len() > 1024 {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

pub fn files(
    display: Option<&Screen>,
    saved: &BTreeMap<String, String>,
) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = vec![];
    if let Some(display) = display.filter(|_| !saved.contains_key(DISPLAY)) {
        out.push((DISPLAY.to_owned(), display.bytes()));
    }
    for (name, value) in saved {
        screen::fits(name, &[]).ok_or("Unknown player settings file")?;
        let data = bytes(value)
            .filter(|data| screen::fits(name, data) == Some(true))
            .ok_or_else(|| format!("{name} is damaged. Copy it from the USB again"))?;
        out.push((name.clone(), data));
    }
    Ok(out)
}

pub fn profile(path: Option<&Path>) -> Option<(String, Vec<u8>)> {
    let path = path.filter(|path| path.is_absolute() && path.file_name() == Some(OsStr::new(PROFILE)))?;
    path.symlink_metadata().ok().filter(|found| found.is_file() && found.len() == PROFILE_SIZE)?;
    let mut data = vec![];
    File::open(path).ok()?.take(PROFILE_SIZE + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 == PROFILE_SIZE && data.iter().any(|&byte| byte != 0)).then(|| (PROFILE.to_owned(), data))
}

pub fn names(slots: &mut [String], names: &[String]) -> Result<()> {
    if names.is_empty() {
        return Ok(());
    }
    if names.len() != slots.len() {
        return Err("Name all eight colors".into());
    }
    for (slot, name) in slots.iter_mut().zip(names) {
        if name.chars().any(char::is_control) || name.encode_utf16().count() > 128 {
            return Err("Color names have at most 128 characters".into());
        }
        slot.clone_from(name);
    }
    Ok(())
}

pub fn verify(root: &Path, files: &[(String, Vec<u8>)]) -> Result<()> {
    for (name, expected) in files {
        if &std::fs::read(root.join("PIONEER").join(name))? != expected {
            return Err(format!("{name} readback mismatch").into());
        }
    }
    Ok(())
}

pub fn read(path: &Path) -> Result<Value> {
    if !path.is_absolute() || path.canonicalize()? != path {
        return Err("Choose an absolute folder without links".into());
    }
    let root = File::from(at::open(path, device::dir_flags(), Mode::empty())?);
    let none = "No saved player settings here. Save My Settings to a USB on the player first";
    let folder = device::open_folder(&root, OsStr::new("PIONEER")).map_err(|_| none)?;
    let mut found = BTreeMap::new();
    for (name, size) in SAVED {
        let Some(file) = browse::catalog(&folder, name)? else {
            continue;
        };
        let mut data = vec![];
        file.take(1024).read_to_end(&mut data)?;
        if !screen::intact(&data, size) {
            return Err(format!("{name} on this USB is damaged").into());
        }
        found.insert(name, text(&data));
    }
    if found.is_empty() {
        return Err(none.into());
    }
    Ok(json!({"name":path.file_name().unwrap_or_default().to_string_lossy(),"files":found}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::stick::screen::{Colors, Head, Keys, Overview};

    fn sample(body: &str, size: usize) -> Vec<u8> {
        let mut out = vec![0x60, 0, 0, 0];
        for name in ["PIONEER", "rekordbox", "0.001"] {
            let mut field = [0_u8; 32];
            field[..name.len()].copy_from_slice(name.as_bytes());
            out.extend(field);
        }
        out.extend((size as u32).to_le_bytes());
        out.extend(bytes(body).unwrap());
        out
    }

    #[test]
    fn saved_settings_need_an_intact_checksum() {
        let body = "78563412020000008183818881018281810101018280818180808000008100008181818181800000";
        let data = sample(&format!("{body}d48e0000"), 40);
        assert!(screen::intact(&data, 40));
        let name = "MYSETTING.DAT".to_owned();
        let saved = BTreeMap::from([(name.clone(), text(&data))]);
        assert_eq!(files(None, &saved).unwrap(), [(name.clone(), data.clone())]);
        for i in [0, 100, 114, 144] {
            let mut bad = data.clone();
            bad[i] ^= 1;
            let saved = BTreeMap::from([(name.clone(), text(&bad))]);
            assert!(files(None, &saved).is_err());
        }
        for (name, value) in [("djprofile.nxs", text(&data)), ("MYSETTING.DAT", "zz".into()), (DISPLAY, text(&data))] {
            assert!(files(None, &BTreeMap::from([(name.to_owned(), value)])).is_err());
        }
        assert!(files(None, &BTreeMap::new()).unwrap().is_empty());
    }

    #[test]
    fn a_screen_file_comes_before_the_separate_choices() {
        let display = Screen { waveform: Colors::Blue, playhead: Head::Left, key: Keys::Classic, overview: Overview::Half };
        let mut data = display.bytes();
        data[118] = 7;
        let sum = screen::sum(&data[104..136]).to_le_bytes();
        data[136..138].copy_from_slice(&sum);
        let saved = BTreeMap::from([(DISPLAY.to_owned(), text(&data))]);
        assert_eq!(files(Some(&display), &saved).unwrap(), [(DISPLAY.to_owned(), data)]);
    }

    #[test]
    fn a_profile_is_copied_whole_or_not_at_all() {
        let room = tempfile::tempdir_in("target").unwrap();
        let path = room.path().canonicalize().unwrap().join(PROFILE);
        assert!(profile(None).is_none() && profile(Some(&path)).is_none());
        let mut data = vec![0; PROFILE_SIZE as usize];
        std::fs::write(&path, &data).unwrap();
        assert!(profile(Some(&path)).is_none());
        data[2..8].copy_from_slice(&[0xd8, 0x9d, 0, 0, 0x5a, 0x11]);
        data[20..27].copy_from_slice(b"Example");
        std::fs::write(&path, &data).unwrap();
        assert_eq!(profile(Some(&path)), Some((PROFILE.to_owned(), data.clone())));
        assert!(profile(Some(Path::new(PROFILE))).is_none());
        let other = path.with_file_name("other.nxs");
        std::fs::write(&other, &data).unwrap();
        assert!(profile(Some(&other)).is_none());
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&other, &path).unwrap();
        assert!(profile(Some(&path)).is_none());
        std::fs::remove_file(&path).unwrap();
        for size in [159, 161] {
            data.resize(size, 0);
            std::fs::write(&path, &data).unwrap();
            assert!(profile(Some(&path)).is_none());
        }
    }

    #[test]
    fn color_names_are_all_or_none() {
        let mut slots = ::stick::model::Look::default().colors;
        let before = slots.clone();
        names(&mut slots, &[]).unwrap();
        assert!(names(&mut slots, &["Warm".to_owned()]).is_err());
        assert_eq!(slots, before);
        let mine = ["A", "B", "C", "D", "E", "F", "G", ""].map(str::to_owned);
        names(&mut slots, &mine).unwrap();
        assert_eq!(slots, mine);
    }
}
