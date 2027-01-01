use crate::journal::hand;
use crate::takeover::xml::tags;
use serde::{Deserialize, Serialize};
use std::fs;
use std::panic::catch_unwind;
use std::path::{Component, Path, PathBuf};
use std::ptr::null_mut;

const BASE: &str = "master.db";
pub const USUAL: &str = "Library/Pioneer/rekordbox";
pub const SETTINGS: [&str; 2] = ["Library/Application Support/Pioneer/rekordbox7/rekordbox3.settings", "Library/Application Support/Pioneer/rekordbox6/rekordbox3.settings"];
const AGENT: &str = "Library/Application Support/Pioneer/rekordboxAgent/storage/options.json";
const MOST: u64 = 16 << 20;

#[derive(Deserialize)]
struct Request {
    home: PathBuf,
}

#[derive(Serialize, PartialEq, Debug)]
pub struct Found {
    pub state: &'static str,
    pub path: PathBuf,
    pub drive: String,
}

fn named(text: &str) -> Option<PathBuf> {
    let found = tags(text).filter(|tag| tag.kind == "VALUE" && tag.word("name").as_deref() == Some("masterDbDirectory")).last()?.word("val")?;
    let path = PathBuf::from(found.trim());
    let path = if path.file_name().is_some_and(|name| name == BASE) { path.parent()?.into() } else { path };
    (path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)).then_some(path)
}

pub fn read(path: PathBuf) -> Option<String> {
    fs::metadata(&path).ok().filter(|about| about.is_file() && about.len() < MOST)?;
    Some(String::from_utf8_lossy(&fs::read(path).ok()?).into_owned())
}

fn agent(text: &str) -> Option<PathBuf> {
    let all: serde_json::Value = serde_json::from_str(text).ok()?;
    let path = PathBuf::from(all["options"].as_array()?.iter().find(|o| o[0] == "db-path")?[1].as_str()?);
    let folder = if path.extension().is_some() { path.parent()?.to_owned() } else { path };
    Some(folder).filter(|path| path.is_absolute())
}

fn chosen(home: &Path) -> Option<PathBuf> {
    let paths: Vec<_> = SETTINGS.iter().filter_map(|name| named(&read(home.join(name))?)).collect();
    paths.iter().find(|path| has(path)).or(paths.first()).cloned().or_else(|| agent(&read(home.join(AGENT))?))
}

fn drive(path: &Path) -> Option<(PathBuf, String)> {
    let mut parts = path.strip_prefix("/Volumes").ok()?.components();
    let name = parts.next()?.as_os_str().to_string_lossy().into_owned();
    Some((Path::new("/Volumes").join(&name), name))
}

pub fn has(folder: &Path) -> bool {
    folder.join(BASE).is_file()
}

pub fn find(home: &Path) -> Found {
    let usual = home.join(USUAL);
    let found = |state, path: &Path, drive: String| Found { state, path: path.to_owned(), drive };
    let path = chosen(home).unwrap_or_else(|| usual.clone());
    if has(&path) {
        return found("here", &path, String::new());
    }
    if let Some((_, name)) = drive(&path).filter(|(root, _)| !root.exists()) {
        return found("away", &path, name);
    }
    if path != usual {
        return found("lost", &path, String::new());
    }
    let state = if usual.join("datafile.edb").is_file() { "old" } else { "none" };
    found(state, &usual, String::new())
}

#[no_mangle]
pub unsafe extern "C" fn nu_rekordbox_home(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let Ok(request) = serde_json::from_slice::<Request>(std::slice::from_raw_parts(input, length)) else { return null_mut() };
    catch_unwind(|| serde_json::to_vec(&find(&request.home)).ok()).ok().flatten().map_or(null_mut(), |found| hand(found, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Room(PathBuf);
    impl Room {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nu-home-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn put(&self, name: &str, text: &str) {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fn says(&self, folder: &str) {
            let folder = folder.replace('&', "&amp;");
            self.put(SETTINGS[1], &format!("<PROPERTIES>\n<VALUE name=\"other\" val=\"x\"/>\n<VALUE name=\"masterDbDirectory\" val=\"{folder}\"/></PROPERTIES>"));
        }
        fn state(&self) -> (&'static str, PathBuf, String) {
            let found = find(&self.0);
            (found.state, found.path, found.drive)
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn finds_every_kind_of_home() {
        let room = Room::new("kinds");
        let usual = room.0.join(USUAL);
        assert_eq!(room.state(), ("none", usual.clone(), String::new()));
        room.put("Library/Pioneer/rekordbox/datafile.edb", "x");
        assert_eq!(room.state().0, "old");
        room.put("Library/Pioneer/rekordbox/master.db", "x");
        assert_eq!(room.state(), ("here", usual.clone(), String::new()));
        room.says(usual.to_str().unwrap());
        assert_eq!(room.state().1, usual);
        room.says("/Volumes/No Such & Drive/PIONEER/rekordbox");
        assert_eq!(room.state(), ("away", "/Volumes/No Such & Drive/PIONEER/rekordbox".into(), "No Such & Drive".into()));
        room.put("Moved/A & B/master.db", "x");
        room.says(room.0.join("Moved/A & B").to_str().unwrap());
        assert_eq!(room.state(), ("here", room.0.join("Moved/A & B"), String::new()));
    }

    #[test]
    fn the_helper_of_rekordbox_knows_it_too() {
        let room = Room::new("agent");
        let say = |path: &str| room.put(AGENT, &serde_json::json!({"options": [["lang", "en"], ["db-path", path]]}).to_string());
        room.put("Other/master.db", "x");
        say(room.0.join("Other/master.db").to_str().unwrap());
        assert_eq!(room.state(), ("here", room.0.join("Other"), String::new()));
        say("/Volumes/No Such Drive/master.db");
        assert_eq!(room.state(), ("away", "/Volumes/No Such Drive".into(), "No Such Drive".into()));
        room.says(room.0.join("Other").to_str().unwrap());
        assert_eq!(room.state().0, "here");
        room.put(AGENT, "[]");
        assert_eq!(room.state().1, room.0.join("Other"));
    }

    #[test]
    fn settings_choose_the_library_before_the_agent() {
        let room = Room::new("prefer");
        room.put("Agent/master.db", "x");
        room.put(AGENT, &serde_json::json!({"options": [["db-path", room.0.join("Agent/master.db")]]}).to_string());
        room.says("relative");
        assert_eq!(room.state().1, room.0.join("Agent"));
        room.says(room.0.join("Six").to_str().unwrap());
        room.put("Six/master.db", "x");
        room.put(SETTINGS[0], &format!("<VALUE name=\"masterDbDirectory\" val=\"{}\"/>", room.0.join("Seven").display()));
        assert_eq!(room.state().1, room.0.join("Six"));
        room.put("Seven/master.db", "x");
        assert_eq!(room.state().1, room.0.join("Seven"));
    }

    #[test]
    fn a_library_that_moved_is_not_replaced_by_an_old_one() {
        let room = Room::new("lost");
        room.put("Library/Pioneer/rekordbox/master.db", "x");
        room.says("/gone/on/this/disk");
        assert_eq!(room.state(), ("lost", "/gone/on/this/disk".into(), String::new()));
        room.put(AGENT, &serde_json::json!({"options": [["db-path", room.0.join(USUAL).join(BASE)]]}).to_string());
        assert_eq!(room.state(), ("lost", "/gone/on/this/disk".into(), String::new()));
    }

    #[test]
    fn odd_settings_fall_back_to_the_usual_place() {
        let room = Room::new("odd");
        room.put("Library/Pioneer/rekordbox/master.db", "x");
        for text in ["", "\u{feff}<VALUE name=\"masterDbDirectory\"", "<VALUE name=\"masterDbDirectory\" val=\"relative\"/>", "<VALUE name=\"masterDbDirectory\" val=\"/a/../../b\"/>"] {
            room.put(SETTINGS[1], text);
            assert_eq!(room.state(), ("here", room.0.join(USUAL), String::new()), "{text}");
        }
    }
}
