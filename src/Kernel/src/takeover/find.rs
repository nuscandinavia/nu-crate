use super::slurp;
use crate::home::{find, has, USUAL};
use serde::Serialize;
use std::path::{Path, PathBuf};

const PROGRAMS: [(&str, &str); 4] = [("rekordbox 7", "7"), ("rekordbox 6", "6"), ("rekordbox 5", "5"), ("", "")];

#[derive(Serialize, Default, Debug, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Ready,
    Away,
    Lost,
    Old,
    #[default]
    None,
}

#[derive(Serialize, Default, Debug, PartialEq)]
pub struct Library {
    pub state: State,
    pub place: Option<PathBuf>,
    pub drive: String,
    pub version: String,
    pub moved: bool,
    pub other: bool,
}

pub fn settings(home: &Path) -> PathBuf {
    let all = ["rekordbox7", "rekordbox6"].map(|name| home.join("Library/Application Support/Pioneer").join(name));
    all.iter().find(|folder| folder.join("rekordbox3.settings").is_file()).unwrap_or(&all[1]).clone()
}

fn version(programs: &Path) -> String {
    for (folder, number) in PROGRAMS {
        let bundle = programs.join(folder).join("rekordbox.app");
        if !bundle.is_dir() {
            continue;
        }
        let list = slurp(&bundle.join("Contents/Info.plist"), 1 << 20).unwrap_or_default();
        let text = String::from_utf8_lossy(&list);
        let named = text.split_once("<key>CFBundleShortVersionString</key>").and_then(|(_, rest)| rest.split_once("<string>")).and_then(|(_, rest)| rest.split_once("</string>"));
        let named = named.map(|(found, _)| found.trim()).filter(|found| found.len() < 16 && found.starts_with(|c: char| c.is_ascii_digit()) && found.chars().all(|c| c.is_ascii_digit() || c == '.'));
        return named.unwrap_or(number).into();
    }
    String::new()
}

pub fn library(home: &Path, programs: &Path) -> Library {
    let (usual, found) = (home.join(USUAL), find(home));
    let state = match found.state {
        "here" => State::Ready,
        "away" => State::Away,
        "lost" => State::Lost,
        "old" => State::Old,
        _ => State::None,
    };
    let moved = state != State::None && found.path != usual;
    Library { state, drive: found.drive, version: version(programs), moved, other: moved && has(&usual), place: (state != State::None).then_some(found.path) }
}
