use super::{answer, find, read, swap, xml};
use serde_json::{json, Value as V};
use std::fs::{create_dir_all, write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setting(rows: &[(&str, &str)]) -> String {
    let rows: String = rows.iter().map(|(name, value)| format!("  <VALUE name=\"{name}\" val=\"{value}\"/>\n")).collect();
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n<PROPERTIES>\n{rows}</PROPERTIES>\n")
}

impl Home {
    fn new() -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let home = Self(std::env::temp_dir().join(format!("nu-takeover-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst))));
        create_dir_all(home.0.join("Applications")).unwrap();
        home
    }
    fn put(&self, path: &str, data: impl AsRef<[u8]>) -> &Self {
        let path = self.0.join(path);
        create_dir_all(path.parent().unwrap()).unwrap();
        write(path, data).unwrap();
        self
    }
    fn set(&self, path: &str, data: impl AsRef<[u8]>) -> &Self {
        self.put(&format!("Library/Application Support/Pioneer/rekordbox6/{path}"), data)
    }
    fn base(&self) -> &Self {
        self.put("Library/Pioneer/rekordbox/master.db", "x")
    }
    fn program(&self, folder: &str, version: &str) -> &Self {
        self.put(&format!("Applications/{folder}/rekordbox.app/Contents/Info.plist"), format!("<plist><dict><key>CFBundleShortVersionString</key>\n<string>{version}</string></dict></plist>"))
    }
    fn library(&self) -> find::Library {
        find::library(&self.0, &self.0.join("Applications"))
    }
    fn look(&self) -> V {
        let ask = json!({"do": "look", "home": self.0, "programs": self.0.join("Applications")});
        serde_json::from_slice(&answer(ask.to_string().as_bytes()).unwrap()).unwrap()
    }
}

fn header(name: &str, rows: &[(u32, bool)]) -> String {
    let rows: String = rows.iter().map(|(id, on)| format!("<COLUMN id=\"{id}\" visible=\"{}\" width=\"80\"/>", *on as u8)).collect();
    format!("<VALUE name=\"{name}\"><TABLELAYOUT sortedCol=\"58\" sortForwards=\"1\">{rows}</TABLELAYOUT></VALUE>")
}

fn keymap(name: &str, rows: &str) -> String {
    format!("<?xml version=\"1.0\"?><PROPERTIES><VALUE name=\"keyMappingName\" val=\"{name}\"/><VALUE name=\"keyMappingXml\"><KEYMAPPINGS basedOnDefaults=\"0\">{rows}</KEYMAPPINGS></VALUE></PROPERTIES>")
}

#[test]
fn finds_every_kind_of_home() {
    let home = Home::new();
    assert_eq!(home.library(), find::Library::default());

    home.put("Library/Pioneer/rekordbox/datafile.edb", "x");
    assert_eq!(home.library().state, find::State::Old);

    home.base().program("rekordbox 6", "6.8.5");
    let found = home.library();
    assert_eq!((found.state, found.version.as_str(), found.moved, found.other), (find::State::Ready, "6.8.5", false, false));
    assert_eq!(found.place, Some(home.0.join("Library/Pioneer/rekordbox")));

    home.program("rekordbox 7", "7.2.1");
    assert_eq!(home.library().version, "7.2.1");

    home.put("Musik & mehr/PIONEER/Master/master.db", "x").set("rekordbox3.settings", setting(&[("masterDbDirectory", &home.0.join("Musik &amp; mehr/PIONEER/Master").to_string_lossy())]));
    let found = home.library();
    assert_eq!((found.state, found.moved, found.other), (find::State::Ready, true, true));
    assert_eq!(found.place, Some(home.0.join("Musik & mehr/PIONEER/Master")));

    home.set("rekordbox3.settings", setting(&[("masterDbDirectory", &home.0.join("Musik &amp; mehr/PIONEER/Master/master.db").to_string_lossy())]));
    assert_eq!(home.library().place, Some(home.0.join("Musik & mehr/PIONEER/Master")));

    home.set("rekordbox3.settings", setting(&[("masterDbDirectory", &home.0.join("Gone").to_string_lossy())]));
    assert_eq!((home.library().state, home.library().other), (find::State::Lost, true));

    home.set("rekordbox3.settings", setting(&[("masterDbDirectory", "/Volumes/NU TEST NOT THERE/PIONEER/Master")]));
    let found = home.library();
    assert_eq!((found.state, found.drive.as_str(), found.other), (find::State::Away, "NU TEST NOT THERE", true));

    for bad in ["", "relative/place", "/a/../../b"] {
        home.set("rekordbox3.settings", setting(&[("masterDbDirectory", bad)]));
        assert_eq!((home.library().state, home.library().moved), (find::State::Ready, false), "{bad}");
    }
}

#[test]
fn reads_what_a_person_has_set() {
    let home = Home::new();
    let sound = "<VALUE name=\"audioDeviceManager_PerformanceMode_12\"><DEVICESETUP deviceType=\"CoreAudio\" audioOutputDeviceName=\"Mix &amp; Box 2\" audioInputDeviceName=\"\"/></VALUE>";
    let all = setting(&[
        ("DjLayout", "20"), ("EqualizerMode", "1"), ("DeckLoadLock", "2"), ("CrossFaderCurve", "8"), ("AutoGain", "1"), ("WholeWaveType", "2"), ("ColorTypeV600", "1"),
        ("KeyStringSetting", "1"), ("TrafficLightRange", "1"), ("playedTime", "30"), ("Player0_MasterTempo", "0"), ("Player1_MasterTempo", "0"),
        ("Player1_BeatJumpBeat", "11"), ("Player2_BeatJumpBeat", "11"), ("performaceKeyMapping", "1700000000001"), ("writeMytag", "1"), ("RekordboxName", "SECRET NAME"), ("token", "SECRET TOKEN"),
    ]).replace("</PROPERTIES>", &format!("{sound}</PROPERTIES>"));
    home.base().set("rekordbox3.settings", all)
        .set("PlaySettings.xml", setting(&[("TempoRange0", "6"), ("TempoRange1", "6")]))
        .set("browseSetting.xml", format!("<PROPERTIES>{}{}<VALUE name=\"TrafficLightKeyEnabled\" val=\"1\"/></PROPERTIES>",
            header("TableHeader-CollectionTracks", &[(21, true)]), header("TableHeader-PlaylistTracks", &[(74, true), (20, true), (58, true), (29, true), (21, true), (22, true), (31, true), (72, true), (24, false), (999, true)])))
        .set("KeyMappings/rekordbox_1700000000001.mappings", keymap("Meine Tasten", "<MAPPING commandId=\"b129\" description=\"Load track to Deck 1\" key=\"shift + cursor left\"/><MAPPING commandId=\"zzzz\" description=\"Etwas\" key=\"F9\"/>"))
        .set("MidiMappings/My Box.midi.csv", "@file,1,My Box\nPlayPause,PlayPause,Button,900B,,,,,,,,,,,\n").set("MidiMappings/Plain Box.midi.csv", "@file,1,Plain Box\n");
    let found = home.look();
    assert_eq!(found["sets"], json!({
        "studio.tempoRange": 6, "studio.keyLock": false, "studio.beatJump": 4, "studio.protectPlaying": true, "studio.eqMode": "EQ",
        "studio.crossfaderCurve": 0.25, "studio.autoGain": true, "studio.camelot": false, "studio.keyHighlights": true, "studio.showRelative": false, "studio.showAdjacent": false,
        "studio.playDelay": 30, "studio.myTagComments": true
    }));
    assert_eq!(found["columns"], json!(["position", "bpm", "title", "artist"]));
    assert_eq!((found["keys"]["kind"].as_str(), found["keys"]["name"].as_str(), found["keys"]["count"].as_u64(), found["keys"]["left"].as_u64()), (Some("own"), Some("Meine Tasten"), Some(1), Some(1)));
    assert_eq!(found["left"], json!(["NU CRATE has no Remixer or Lyricist column.", "Your mapping for My Box can be imported under Controllers."]));
    assert_eq!(found["midi"].as_array().unwrap().len(), 1);
    assert_eq!(found["midi"][0]["name"], "My Box");
    assert!(!found.to_string().contains("SECRET"));
    let lines: Vec<_> = found["lines"].as_array().unwrap().iter().map(|line| format!("{}: {}", line["name"].as_str().unwrap(), line["text"].as_str().unwrap())).collect();
    assert_eq!(lines, [
        "Decks: ±6% tempo, master tempo off, 4-bar jumps, playing decks locked", "Mixer: EQ, softer crossfader, auto gain",
        "Track list: 4 columns in Rekordbox order, keys as Am, My Tags in comments",
    ]);
}

#[test]
fn the_load_lock_starts_as_it_is_in_rekordbox() {
    let home = Home::new();
    let ask = |home: &Home| serde_json::from_slice::<V>(&answer(&serde_json::to_vec(&json!({"do": "lock", "home": home.0})).unwrap()).unwrap()).unwrap();
    assert_eq!(ask(&home), json!(false));
    for (value, on) in [("1", false), ("2", true), ("3", true), ("0", false), ("4", false), ("x", false)] {
        home.set("rekordbox3.settings", setting(&[("DeckLoadLock", value)]));
        assert_eq!(ask(&home), json!(on), "{value}");
    }
}

#[test]
fn stems_follow_the_switch_in_rekordbox() {
    let home = Home::new();
    let look = |rows: &[(&str, &str)]| {
        home.set("rekordbox3.settings", setting(rows));
        let found = home.look();
        (found["stems"].clone(), found["sets"]["studio.stems"].clone(), found["lines"].clone())
    };
    let row = json!([{"name": "Stems", "text": "On"}]);
    assert_eq!(look(&[("TrackSeparationEnable", "1"), ("Enable4Stems", "0")]), (json!(true), json!(true), row));
    assert_eq!(look(&[("TrackSeparationEnable", "0"), ("Enable4Stems", "1")]), (json!(false), V::Null, json!([])));
    assert_eq!(look(&[("DjLayout", "18"), ("StemWaveformDisplay", "1")]), (V::Null, V::Null, json!([])));
    for bad in ["", "2", "-1", "on", "true", "1.0", "99999999999999999999"] {
        assert_eq!(look(&[("TrackSeparationEnable", bad)]), (V::Null, V::Null, json!([])), "{bad}");
    }
    let whole = setting(&[("DjLayout", "18"), ("TrackSeparationEnable", "1")]);
    let at = whole.find("\"1\"").unwrap();
    for end in 0..=at + 1 {
        home.set("rekordbox3.settings", &whole[..end]);
        assert_eq!(home.look()["sets"], json!({}), "{end}");
    }
    let bare = Home::new();
    bare.put("Library/Pioneer/rekordbox/datafile.edb", "x");
    assert_eq!((&bare.look()["stems"], &bare.look()["sets"]), (&V::Null, &json!({})));
}

#[test]
fn stems_go_back_with_the_undo() {
    let map = |value: V| value.as_object().unwrap().clone();
    let usual = map(json!({"studio.stems": false}));
    let sets = || map(json!({"studio.stems": true}));
    let taken = swap::take(sets(), &map(json!({})), &usual);
    assert_eq!(taken, json!({"set": {"studio.stems": true}, "kept": {"studio.stems": null}, "own": []}));
    let undo = |now: V| swap::undo(&sets(), map(taken["kept"].clone()), &map(now));
    assert_eq!(undo(json!({"studio.stems": true})), json!({"set": {"studio.stems": null}}));
    assert_eq!(undo(json!({"studio.stems": false})), json!({"set": {}}));
    assert_eq!(swap::take(sets(), &map(json!({"studio.stems": true})), &usual)["set"], json!({}));
}

#[test]
fn leaves_what_it_does_not_know() {
    let home = Home::new();
    home.base().set("rekordbox3.settings", setting(&[
        ("DjLayout", "77"), ("EqualizerMode", "5"), ("DeckLoadLock", "9"), ("CrossFaderCurve", "99"), ("AutoGain", "x"), ("WholeWaveType", "2"), ("ColorTypeV600", "3"), ("writeMytag", "2"),
        ("KeyStringSetting", "0"), ("playedTime", "25"), ("Player0_MasterTempo", "0"), ("Player1_MasterTempo", "1"), ("Player1_BeatJumpBeat", "8"), ("Player2_BeatJumpBeat", "8"), ("performaceKeyMapping", "../../x"),
    ])).set("PlaySettings.xml", setting(&[("TempoRange0", "6"), ("TempoRange1", "16")]))
        .set("browseSetting.xml", format!("<PROPERTIES>{}</PROPERTIES>", header("TableHeader-PlaylistTracks", &[(999, true)])));
    let found = home.look();
    assert_eq!((&found["sets"], &found["lines"], &found["columns"], &found["left"]), (&json!({}), &json!([]), &json!([]), &json!([])));
    assert_eq!(found["keys"]["kind"], "standard");
    for (id, kind) in [("0000000000000", "standard"), ("0000000000010", "second"), ("9999999999999", "standard"), ("1700000000009", "unread")] {
        home.set("rekordbox3.settings", setting(&[("performaceKeyMapping", id)]));
        assert_eq!(home.look()["keys"]["kind"], kind, "{id}");
    }
    home.set("browseSetting.xml", format!("<PROPERTIES>{}</PROPERTIES>", header("TableHeader-CollectionTracks-FullArtwork", &[(61, true), (63, true), (34, true)])));
    assert_eq!(home.look()["columns"], json!(["art", "title", "artist", "key"]));
}

#[test]
fn damaged_files_change_nothing() {
    let home = Home::new();
    let whole = setting(&[("DjLayout", "18"), ("masterDbDirectory", "/Volumes/NU TEST NOT THERE/x"), ("AutoGain", "1")]);
    for file in ["rekordbox3.settings", "browseSetting.xml", "PlaySettings.xml"] {
        for bytes in [&b""[..], &[0xff; 4096], b"<PROPERTIES><VALUE name=\"DjLayout\" val=\"18", b"<<<>>>==\"\"''", b"\xef\xbb\xbf<VALUE name=", &[0; 99]] {
            home.set(file, bytes);
            let found = home.look();
            assert_eq!((&found["sets"], &found["columns"]), (&json!({}), &json!([])));
        }
    }
    for end in 0..whole.len() {
        home.set("rekordbox3.settings", &whole[..end]);
        home.look();
    }
    let mut seed = 7u64;
    for _ in 0..400 {
        let mut bytes = whole.clone().into_bytes();
        for _ in 0..6 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let at = (seed >> 33) as usize % bytes.len();
            bytes[at] = (seed >> 21) as u8;
        }
        home.set("rekordbox3.settings", bytes);
        home.look();
    }
    assert!(answer(b"{}").is_none() && answer(b"{\"do\":\"look\"}").is_none() && answer(&[0xff]).is_none());
}

#[test]
fn reading_writes_nothing() {
    let home = Home::new();
    home.base().set("rekordbox3.settings", setting(&[("DjLayout", "18")])).set("KeyMappings/rekordbox_0000000000000.mappings", keymap("Performance 1", ""));
    let state = |at: &Path| {
        let mut all = vec![];
        let mut open = vec![at.to_path_buf()];
        while let Some(folder) = open.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let info = entry.metadata().unwrap();
                all.push((entry.path(), info.len(), info.modified().unwrap()));
                if info.is_dir() {
                    open.push(entry.path());
                }
            }
        }
        all.sort();
        all
    };
    let before = state(&home.0);
    home.look();
    assert_eq!(before, state(&home.0));
}

#[test]
fn takes_once_and_goes_back() {
    let map = |value: V| value.as_object().unwrap().clone();
    let usual = map(json!({"a": 2, "b": true, "c": "ISO", "d": 0.5}));
    let taken = swap::take(map(json!({"a": 4, "b": false, "c": "EQ", "d": 0.5, "e": "[1]"})), &map(json!({"a": 2, "c": "STEMS"})), &usual);
    assert_eq!(taken, json!({"set": {"a": 4, "b": false, "e": "[1]"}, "kept": {"a": 2, "b": null, "e": null}, "own": ["c"]}));
    let back = swap::undo(&map(taken["set"].clone()), map(taken["kept"].clone()), &map(json!({"a": 4, "b": true, "c": "STEMS", "e": "[1]"})));
    assert_eq!(back, json!({"set": {"a": 2, "e": null}}));
    assert_eq!(swap::take(map(json!({"b": 1})), &map(json!({"b": true})), &usual)["set"], json!({}));
}

#[test]
fn reads_the_signs_in_a_name() {
    let text = "<A x='1' name=\"a &amp;amp; &#228;&#x41; > b\" /><B";
    let all: Vec<_> = xml::tags(text).collect();
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].kind, all[0].word("name").as_deref(), all[0].word("x").as_deref(), all[0].word("y")), ("A", Some("a &amp; äA > b"), Some("1"), None));
    assert_eq!(read::LARGEST, 16 << 20);
}
