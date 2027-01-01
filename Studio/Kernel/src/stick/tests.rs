use super::fields::{all, KINDS, MIXER, PLAYER, PLAYER2, SCREEN};
use super::files::{bytes, crc, seal, sealed, text, usual, BODY};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const SHARED: &str = "78563412020000008183818881018281810101018280818180808000008100008181818181800000";

fn file(kind: Kind, version: &str, body: &str) -> Vec<u8> {
    let mut out = vec![0x60, 0, 0, 0];
    for name in [kind.brand, "rekordbox", version] {
        let mut field = [0_u8; 32];
        field[..name.len()].copy_from_slice(name.as_bytes());
        out.extend(field);
    }
    out.extend((kind.body as u32).to_le_bytes());
    out.extend(bytes(body).unwrap());
    out.resize(BODY + kind.body + 4, 0);
    seal(&mut out, kind, kind.whole);
    out
}

fn mac() -> BTreeMap<String, String> {
    BTreeMap::from([
        (SCREEN.name.into(), text(&file(SCREEN, "7.0.2", "7856341201000000010101010201000000000000"))),
        (PLAYER.name.into(), text(&file(PLAYER, "0.001", SHARED))),
        (PLAYER2.name.into(), text(&file(PLAYER2, "0.001", "81808383818080000000808185"))),
        (MIXER.name.into(), text(&file(MIXER, "1.000", "78563412010000002000000081828080818180818080858280"))),
    ])
}

fn ask(rekordbox: BTreeMap<String, String>, own: &[(&str, &str)]) -> Settle {
    Settle { rekordbox, own: own.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Settle::default() }
}

fn written(reply: &Value, name: &str) -> Vec<u8> {
    bytes(reply["files"][name].as_str().unwrap_or_else(|| panic!("{name} is not written"))).unwrap()
}

#[test]
fn checksums_match_files_from_rekordbox() {
    assert_eq!(crc(b"123456789"), 0x31c3);
    let screen = file(SCREEN, "7.0.2", "7856341201000000010101010201000000000000");
    assert_eq!(screen[136..], [0xc3, 0x8e, 0, 0]);
    let player = file(PLAYER, "0.001", SHARED);
    assert_eq!(player[144..], [0xd4, 0x8e, 0, 0]);
}

#[test]
fn untouched_settings_are_written_byte_for_byte() {
    let mac = mac();
    let reply = settle(&ask(mac.clone(), &[]));
    assert_eq!((&reply["screen"], &reply["player"]), (&json!(true), &json!(true)));
    assert_eq!(reply["files"], json!(mac));
    for (name, value) in [
        ("waveform", "blue"), ("overview", "half"), ("key", "alphanumeric"), ("playhead", "center"), ("language", "en"), ("lcd", "3"), ("cueLevel", "memory"),
        ("range", "10"), ("jump", "16"), ("crossfader", "fast"), ("talkLevel", "-18"), ("mixerDisplay", "5"), ("mixerLight", "3"), ("midi", "1"),
    ] {
        assert_eq!(reply["values"][name], value, "{name}");
    }
    assert!(reply["values"].as_object().unwrap().values().all(|value| value.is_string()));
}

#[test]
fn every_choice_changes_its_own_byte_and_nothing_else() {
    let mac = mac();
    let untouched = settle(&ask(mac.clone(), &[]));
    let mut spots = BTreeSet::new();
    let mut names = BTreeSet::new();
    for field in all() {
        assert!(spots.insert((field.file.name, field.at)) && names.insert(field.id), "{}", field.id);
        assert!(field.at < field.file.body && field.choices.len() > 1);
        let mut seen = BTreeSet::new();
        for choice in &field.choices {
            assert!(seen.insert(choice.byte) && seen.len() == field.choices.iter().position(|c| c.id == choice.id).unwrap() + 1, "{} {}", field.id, choice.id);
            let reply = settle(&ask(mac.clone(), &[(field.id, choice.id)]));
            assert_eq!(reply["values"][field.id], choice.id);
            assert_eq!(reply["base"], untouched["values"]);
            for kind in KINDS {
                let (old, new) = (bytes(&mac[kind.name]).unwrap(), written(&reply, kind.name));
                let end = BODY + kind.body;
                assert!(sealed(&new, kind).is_some(), "{} {}", field.id, choice.id);
                let moved = (0..end).filter(|&i| old[i] != new[i]).collect::<Vec<_>>();
                let wanted = (kind == field.file && old[BODY + field.at] != choice.byte).then_some(BODY + field.at);
                assert_eq!(moved, wanted.into_iter().collect::<Vec<_>>(), "{} {}", field.id, choice.id);
                assert_eq!(new[end + 2..], [0, 0]);
            }
        }
    }
    assert_eq!(names.len(), 46);
}

#[test]
fn unknown_bytes_stay_and_read_as_unknown() {
    let mut mac = mac();
    for kind in KINDS {
        let mut data = bytes(&mac[kind.name]).unwrap();
        for i in 0..kind.body {
            data[BODY + i] = 0xee_u8.wrapping_sub(i as u8);
        }
        seal(&mut data, kind, kind.whole);
        mac.insert(kind.name.into(), text(&data));
    }
    let reply = settle(&ask(mac.clone(), &[]));
    assert_eq!(reply["files"], json!(mac));
    assert!(reply["values"].as_object().unwrap().values().all(Value::is_null));
    let reply = settle(&ask(mac.clone(), &[("quantize", "off"), ("language", "xx"), ("nothing", "on")]));
    let (old, new) = (bytes(&mac[PLAYER.name]).unwrap(), written(&reply, PLAYER.name));
    assert_eq!((0..144).filter(|&i| old[i] != new[i]).collect::<Vec<_>>(), [BODY + 10]);
    assert_eq!((&reply["values"]["quantize"], &reply["values"]["language"]), (&json!("off"), &Value::Null));
}

#[test]
fn damaged_files_are_left_out() {
    for i in [0, 100, 104, 114, 144] {
        let mut mac = mac();
        let mut data = bytes(&mac[PLAYER.name]).unwrap();
        data[i] ^= 1;
        assert!(sealed(&data, PLAYER).is_none());
        mac.insert(PLAYER.name.into(), text(&data));
        let reply = settle(&ask(mac.clone(), &[]));
        assert_eq!(written(&reply, PLAYER.name), usual(PLAYER));
        assert_eq!(reply["files"][MIXER.name], json!(mac[MIXER.name]));
    }
    let bad = KINDS.map(|kind| (kind.name.to_owned(), "zz".to_owned())).into();
    let reply = settle(&ask(bad, &[]));
    assert_eq!((&reply["screen"], &reply["player"], &reply["files"]), (&json!(false), &json!(false), &json!({})));
}

#[test]
fn without_rekordbox_nothing_is_written_until_asked() {
    let reply = settle(&ask(BTreeMap::new(), &[]));
    assert_eq!((&reply["screen"], &reply["player"], &reply["files"]), (&json!(false), &json!(false), &json!({})));
    assert_eq!((&reply["values"]["waveform"], &reply["values"]["cueLevel"]), (&json!("threeBand"), &json!("memory")));
    let reply = settle(&Settle { screen: Some(true), player: Some(true), ..ask(BTreeMap::new(), &[("overview", "full")]) });
    assert_eq!(text(&written(&reply, SCREEN.name)[100..]), "20000000785634120100000001020401020100000000000000000000000000000000000047eb0000");
    for kind in KINDS {
        assert!(sealed(&usual(kind), kind) == Some(kind.whole));
        assert!(kind == SCREEN || written(&reply, kind.name) == usual(kind));
    }
    for (field, value) in [("sync", "off"), ("hotLoad", "on"), ("master", "off"), ("quantize", "on"), ("range", "10"), ("crossfader", "fast"), ("jump", "16")] {
        assert_eq!(reply["values"][field], value, "{field}");
    }
    assert!(all().iter().all(|field| field.choices.iter().any(|choice| choice.byte == usual(field.file)[BODY + field.at])));
}

#[test]
fn a_copy_from_a_stick_comes_before_rekordbox() {
    let mine = file(PLAYER, "0.001", &SHARED.replace("8183", "8085"));
    let saved = BTreeMap::from([(PLAYER.name.to_owned(), text(&mine))]);
    let reply = settle(&Settle { saved: saved.clone(), ..ask(mac(), &[]) });
    assert_eq!(written(&reply, PLAYER.name), mine);
    assert_eq!(reply["files"][MIXER.name], json!(mac()[MIXER.name]));
    let reply = settle(&Settle { saved: saved.clone(), ..ask(BTreeMap::new(), &[]) });
    assert_eq!((&reply["screen"], &reply["files"]), (&json!(false), &json!(saved)));
    let reply = settle(&Settle { saved: saved.clone(), player: Some(false), screen: Some(false), ..ask(mac(), &[]) });
    assert_eq!(reply["files"], json!({}));
    let mut other = bytes(&mac()[MIXER.name]).unwrap();
    seal(&mut other, MIXER, false);
    let reply = settle(&Settle { saved: BTreeMap::from([(MIXER.name.to_owned(), text(&other))]), ..ask(mac(), &[("split", "mono")]) });
    assert_eq!(sealed(&written(&reply, MIXER.name), MIXER), Some(false));
}

fn room(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("nu-stick-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn looks_only_at_named_files_and_only_when_they_change() {
    let root = room("look");
    let library = root.join("device.json");
    let nothing = look(Some(&root), Some(&library), "");
    assert_eq!((&nothing["files"], &nothing["menus"], &nothing["profile"]), (&json!({}), &Value::Null, &Value::Null));
    for (name, data) in mac() {
        std::fs::write(root.join(name), bytes(&data).unwrap()).unwrap();
    }
    for (data, whole) in [(vec![0; 160], false), (vec![7; 159], false), (vec![7; 160], true)] {
        std::fs::write(root.join("djprofile.nxs"), data).unwrap();
        assert_eq!(look(Some(&root), None, "")["profile"].is_string(), whole);
    }
    std::fs::write(root.join("rb_other"), "x").unwrap();
    std::fs::write(&library, json!({"version": 1, "categories": ["KEY", "\u{FFFA}ARTIST\u{FFFB}", "KEY", "NEW"], "sorts": ["DEFAULT", "BPM"], "column": "BPM", "colors": ["A", "B", "C", "D", "E", "F", "G", "H"]}).to_string()).unwrap();
    let found = look(Some(&root), Some(&library), nothing["stamp"].as_str().unwrap());
    assert_eq!(found["files"], json!(mac()));
    assert_eq!(found["profile"], json!(root.join("djprofile.nxs")));
    assert_eq!(found["menus"], json!({"cats": ["KEY", "ARTIST"], "sorts": ["DEFAULT", "BPM"], "column": "BPM", "colors": ["A", "B", "C", "D", "E", "F", "G", "H"]}));
    assert!(look(Some(&root), Some(&library), found["stamp"].as_str().unwrap()).is_null());
    std::fs::write(root.join(PLAYER.name), vec![0; 4096]).unwrap();
    std::fs::write(root.join("djprofile.nxs"), "short").unwrap();
    std::fs::remove_file(root.join(MIXER.name)).unwrap();
    std::os::unix::fs::symlink(root.join(PLAYER2.name), root.join(MIXER.name)).unwrap();
    for (column, sorts) in [("DEFAULT", "DEFAULT"), ("NEW", "BPM")] {
        std::fs::write(&library, json!({"version": 1, "categories": ["KEY"], "sorts": [sorts], "column": column}).to_string()).unwrap();
        assert_eq!(look(None, Some(&library), "")["menus"], json!({"cats": ["KEY"], "sorts": [sorts], "column": "", "colors": []}));
    }
    std::fs::write(&library, "{").unwrap();
    let left = look(Some(&root), Some(&library), found["stamp"].as_str().unwrap());
    assert_eq!(left["files"].as_object().unwrap().keys().collect::<Vec<_>>(), [SCREEN.name, PLAYER2.name]);
    assert_eq!((&left["menus"], &left["profile"]), (&Value::Null, &Value::Null));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn answers_through_the_c_interface() {
    let call = |ask: &str| unsafe {
        let mut size = 0;
        let reply = nu_studio_stick(ask.as_ptr(), ask.len(), &mut size);
        (!reply.is_null()).then(|| serde_json::from_slice::<Value>(&Box::from_raw(std::ptr::slice_from_raw_parts_mut(reply, size))).unwrap())
    };
    let fields = call(r#"{"do":"fields"}"#).unwrap();
    assert_eq!(fields.as_array().unwrap().len(), 46);
    assert_eq!(fields[0], json!({"id": "waveform", "group": "screen", "name": "Waveform", "choices": [{"id": "blue", "name": "Blue"}, {"id": "rgb", "name": "RGB"}, {"id": "threeBand", "name": "3-band"}]}));
    assert_eq!(call(r#"{"do":"settle"}"#).unwrap()["files"], json!({}));
    assert!(call(r#"{"do":"look"}"#).unwrap().is_null());
    assert_eq!(call(r#"{"do":"look","folder":"/nowhere"}"#).unwrap()["files"], json!({}));
    assert!(call("{").is_none() && call(r#"{"do":"erase"}"#).is_none());
}
