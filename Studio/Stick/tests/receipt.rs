mod common;

use common::sticks;
use std::fs;
use stick::{library, one, receipt, sync};

#[test]
fn receipts_and_records_of_real_folders() {
    for folder in sticks("PIONEER/rbxport/manifest.json") {
        let bytes = fs::read(folder.join("PIONEER/rbxport/manifest.json")).unwrap();
        let mut found = receipt::read(&bytes).unwrap();
        let before = String::from_utf8(bytes).unwrap();
        assert!(before.contains(&found.structure().unwrap()), "{}", folder.display());
        let again = found.write().unwrap();
        let (a, b): (serde_json::Value, serde_json::Value) = (serde_json::from_str(&before).unwrap(), serde_json::from_slice(&again).unwrap());
        assert_eq!(a, b);
        let old = library::read(&fs::read(folder.join("PIONEER/rekordbox/export.pdb")).unwrap()).unwrap();
        let new = one::read(&folder.join("PIONEER/rekordbox/exportLibrary.db")).unwrap();
        let state = receipt::State::of(Some(&old), Some(&new));
        assert_eq!(serde_json::to_string_pretty(&state).unwrap(), serde_json::to_string_pretty(found.state.as_ref().unwrap()).unwrap(), "{}", folder.display());
    }
    for folder in sticks("playlists3Plus.sync") {
        let bytes = fs::read(folder.join("playlists3Plus.sync")).unwrap();
        let found = sync::read(&bytes).unwrap();
        println!("{found:?}");
    }
}
