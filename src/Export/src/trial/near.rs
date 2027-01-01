use super::{safe::{mend, spot_of}, *};
use std::{os::unix::fs::symlink, time::{Duration, UNIX_EPOCH}};

const MINE: &[u8] = b"private notes of somebody else";
const NAMES: [&str; 9] = ["trail-file", "trail", "trail-note", "open", "pending.json", "state.json", "look.json", "seen.bin", "scan.bin"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Text,
    Link,
    Empty,
    Folder,
}

fn record(shop: &Shop) -> PathBuf {
    fs::read_dir(shop.record()).unwrap().map(|entry| entry.unwrap().path()).find(|path| path.is_dir()).unwrap()
}

fn titled(shop: &mut Shop, title: &str) -> Value {
    shop.songs.get_mut(&1).unwrap()["title"] = json!(title);
    update::reply(shop.run(true))
}

fn put(kind: Kind, at: &Path, target: &Path) {
    if is(kind, at, target) {
        return;
    }
    let _ = fs::remove_file(at);
    match kind {
        Kind::Text => fs::write(at, MINE).unwrap(),
        Kind::Link => symlink(target, at).unwrap(),
        Kind::Empty => fs::File::create_new(at).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(1_555_555_554)).unwrap(),
        Kind::Folder => {
            fs::create_dir(at).unwrap();
            fs::write(at.join("private.txt"), MINE).unwrap();
        }
    }
}

fn is(kind: Kind, path: &Path, target: &Path) -> bool {
    let Ok(meta) = path.symlink_metadata() else { return false };
    match kind {
        Kind::Text => meta.is_file() && fs::read(path).unwrap() == MINE,
        Kind::Link => meta.is_symlink() && fs::read_link(path).unwrap() == target,
        Kind::Empty => meta.is_file() && meta.len() == 0 && meta.modified().unwrap() == UNIX_EPOCH + Duration::from_secs(1_555_555_554),
        Kind::Folder => fs::read(path.join("private.txt")).is_ok_and(|data| data == MINE),
    }
}

#[test]
fn private_files_with_our_names_stay_in_the_record_folder() {
    for name in NAMES {
        for kind in [Kind::Text, Kind::Link, Kind::Empty, Kind::Folder] {
            let mut shop = standard(2);
            shop.sync();
            let (folder, target) = (record(&shop), shop.root.join("letter.txt"));
            fs::write(&target, MINE).unwrap();
            let spot = folder.join(name);
            put(kind, &spot, &target);
            let title = format!("{name} {kind:?}");
            assert_eq!(update::renamed(mend(&shop)), json!({"recovered": null}), "{title}");
            assert!(is(kind, &spot, &target), "{title}: nothing was open, so nothing moves");
            let there = || fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()).find(|path| is(kind, path, &target));
            let first = titled(&mut shop, "Another title");
            assert_eq!(first["done"], json!(true), "{title}: {first}");
            let said = |answer: &Value| there().is_some_and(|path| path == spot || answer["note"].as_str().is_some_and(|note| note.contains(path.to_str().unwrap())));
            assert!(said(&first), "{title}: {:?} {first}", there());
            let _ = update::reply(crate::returns::scan(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record(), "cues": true})).unwrap()));
            assert!(there().is_some(), "{title} after a look");
            FUSE.set(Some(60));
            let cut = titled(&mut shop, "A third title");
            FUSE.set(None);
            assert!(cut["error"].is_string(), "{title}: {cut}");
            put(kind, &spot, &target);
            let mended = update::renamed(mend(&shop));
            let last = titled(&mut shop, "A fourth title");
            assert_eq!(last["done"], json!(true), "{title}: {mended} {last}");
            assert!(there().is_some(), "{title} after a repair: {mended} {last}");
            assert_eq!(fs::read(&target).unwrap(), MINE, "{title}");
            shop.check();
        }
    }
}

#[test]
fn a_private_file_in_the_place_of_a_finished_look_stays() {
    let look = |shop: &Shop| update::reply(crate::returns::scan(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record(), "cues": true})).unwrap()));
    for name in ["scan.bin", "seen.bin"] {
        for kind in [Kind::Text, Kind::Link, Kind::Empty, Kind::Folder] {
            for again in [true, false] {
                let mut shop = standard(2);
                shop.sync();
                titled(&mut shop, "Another title");
                look(&shop);
                let (folder, target) = (record(&shop), shop.root.join("letter.txt"));
                assert!(folder.join("scan.bin").is_file());
                fs::write(&target, MINE).unwrap();
                put(kind, &folder.join(name), &target);
                let there = || fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()).find(|path| is(kind, path, &target));
                let mut said = String::new();
                for turn in 0..3 {
                    let answer = if again { look(&shop) } else { titled(&mut shop, &format!("Turn {turn}")) };
                    assert!(answer["error"].is_null(), "{name} {kind:?} {again}: {answer}");
                    said.push_str(answer["note"].as_str().unwrap_or_default());
                    let path = there().unwrap_or_else(|| panic!("LOST {name} {kind:?} {again}: {answer}"));
                    assert!(path == folder.join(name) || said.contains(path.to_str().unwrap()), "{name} {kind:?} {again}: {} {said}", path.display());
                }
                assert_eq!(fs::read(&target).unwrap(), MINE);
            }
        }
    }
}

#[test]
fn folders_of_somebody_else_stay_beside_the_backups() {
    let mut shop = standard(2);
    shop.sync();
    let backup = record(&shop).join("backup");
    let names = (1..=6).map(|n| format!("notes{n}")).chain(["notes.part", "2020-01-01-00-00-00", "2020-01-01-00-00-00.part"].map(str::to_owned)).collect::<Vec<_>>();
    for name in &names {
        fs::create_dir(backup.join(name)).unwrap();
        fs::write(backup.join(name).join("private.txt"), MINE).unwrap();
    }
    fs::write(backup.join("notes.part/.list"), b"NU CRATE backup other\n").unwrap();
    for turn in 0..8 {
        assert_eq!(titled(&mut shop, &format!("Turn {turn}"))["done"], json!(true));
    }
    for name in &names {
        assert_eq!(fs::read(backup.join(name).join("private.txt")).unwrap(), MINE, "{name}");
    }
    assert_eq!(fs::read_dir(&backup).unwrap().count(), names.len() + 5);
}

#[test]
fn a_personal_file_in_an_old_backup_stays() {
    let mut shop = standard(2);
    shop.sync();
    titled(&mut shop, "Turn");
    let backup = record(&shop).join("backup");
    let old = fs::read_dir(&backup).unwrap().map(|entry| entry.unwrap().path()).max().unwrap();
    let mine = ["private.txt", "PIONEER/private.txt", "PIONEER/rekordbox/exportExt.pdb"].map(|name| old.join(name));
    assert!(mine[2].is_file());
    mine.iter().for_each(|path| fs::write(path, MINE).unwrap());
    for turn in 0..8 {
        assert_eq!(titled(&mut shop, &format!("Turn {turn}"))["done"], json!(true));
    }
    assert!(mine.iter().all(|path| fs::read(path).unwrap() == MINE));
    assert!(!old.join("PIONEER/rekordbox/export.pdb").exists());
    assert_eq!(fs::read_dir(&backup).unwrap().count(), 6);
}

#[test]
fn a_companion_with_the_first_bytes_of_macos_stays() {
    for plain in [false, true] {
        let mut shop = standard(3);
        shop.more["trial"] = json!({"plain": plain});
        shop.sync();
        let one = shop.stick.join(spot_of(&shop, "Song 2"));
        let beside = one.with_file_name(format!("._{}", one.file_name().unwrap().to_str().unwrap()));
        let data = [&[0, 5, 22, 7][..], MINE].concat();
        fs::write(&beside, &data).unwrap();
        for list in &mut shop.lists[1..] {
            list["ids"] = json!(["1", "3"]);
        }
        let done = shop.run(true).unwrap();
        assert_eq!(done["removed"], json!(1), "{done}");
        assert!(!one.exists());
        assert_eq!(fs::read(&beside).unwrap(), data);
    }
    ::stick::hand::plain(false);
}

fn tree(root: &Path) -> Vec<(PathBuf, Vec<u8>, Option<std::time::SystemTime>)> {
    let (mut out, mut open) = (vec![], vec![root.to_owned()]);
    while let Some(at) = open.pop() {
        for entry in fs::read_dir(&at).unwrap() {
            let (path, meta) = entry.map(|entry| (entry.path(), entry.metadata().unwrap())).unwrap();
            if meta.is_dir() { open.push(path.clone()) }
            out.push((path.clone(), fs::read(&path).unwrap_or_default(), meta.is_file().then(|| meta.modified().unwrap())));
        }
    }
    out.sort();
    out
}

#[test]
fn links_in_the_record_are_never_followed() {
    for place in ["private", "", "backup", "backup/old", "backup/old/PIONEER"] {
        let mut shop = standard(2);
        shop.sync();
        titled(&mut shop, "Before");
        let folder = record(&shop);
        let old = fs::read_dir(folder.join("backup")).unwrap().map(|entry| entry.unwrap().path()).max().unwrap();
        let spot = match place {
            "private" => folder.join("backup"),
            _ => PathBuf::from(folder.join(place).to_str().unwrap().replace("/backup/old", old.to_str().unwrap().strip_prefix(folder.to_str().unwrap()).unwrap()).trim_end_matches('/')),
        };
        let away = shop.root.join("archive");
        fs::rename(&spot, &away).unwrap();
        for n in 1..=6 {
            fs::create_dir(away.join(format!("notes{n}"))).unwrap();
            fs::write(away.join(format!("notes{n}/private.txt")), MINE).unwrap();
        }
        if place == "private" {
            fs::create_dir(away.join("notes.part")).unwrap();
        }
        symlink(&away, &spot).unwrap();
        let before = tree(&away);
        assert!(before.len() > 12, "{place}");
        let mut notes = String::new();
        for turn in 0..8 {
            let answer = titled(&mut shop, &format!("Turn {turn}"));
            assert_eq!(answer["done"], json!(true), "{place}: {answer}");
            notes.push_str(answer["note"].as_str().unwrap_or_default());
            let _ = update::reply(crate::returns::scan(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record(), "cues": true})).unwrap()));
            assert_eq!(update::renamed(mend(&shop)), json!({"recovered": null}), "{place}");
        }
        assert_eq!(tree(&away), before, "{place}");
        let link = fs::read_dir(spot.parent().unwrap()).unwrap().map(|entry| entry.unwrap().path()).find(|path| fs::read_link(path).is_ok_and(|to| to == away)).unwrap();
        assert!(link == spot || notes.contains(link.to_str().unwrap()), "{place}: {} {notes}", link.display());
        assert!(!folder.join("backup").symlink_metadata().unwrap().is_symlink());
        shop.check();
    }
}

#[test]
fn a_link_that_comes_in_the_middle_of_an_update_is_not_followed() {
    for fuse in [20, 40, 60] {
        let mut shop = standard(3);
        shop.sync();
        FUSE.set(Some(fuse));
        let cut = titled(&mut shop, "Cut");
        FUSE.set(None);
        assert!(cut["error"].is_string(), "{fuse}: {cut}");
        let (folder, away) = (record(&shop), shop.root.join("archive"));
        fs::rename(folder.join("backup"), &away).unwrap();
        symlink(&away, folder.join("backup")).unwrap();
        let before = tree(&away);
        let mended = update::renamed(mend(&shop));
        for turn in 0..7 {
            let answer = titled(&mut shop, &format!("Turn {turn}"));
            assert_eq!(answer["done"], json!(true), "{fuse}: {mended} {answer}");
        }
        assert_eq!(tree(&away), before, "{fuse}");
        shop.check();
    }
}

#[test]
fn a_side_file_that_sqlite_did_not_write_stays() {
    for name in ["exportLibrary.db-wal", "exportLibrary.db-shm", "exportSyncCore.db-wal"] {
        let mut shop = standard(2);
        shop.sync();
        let path = format!("PIONEER/rekordbox/{name}");
        fs::write(shop.stick.join(&path), MINE).unwrap();
        for turn in 0..7 {
            let answer = titled(&mut shop, &format!("Turn {turn}"));
            assert_eq!((&answer["done"], &answer["stays"]), (&json!(true), &json!([path])), "{answer}");
        }
        assert_eq!(fs::read(shop.stick.join(&path)).unwrap(), MINE);
        shop.check();
    }
}

#[test]
fn work_files_of_a_pulled_drive_are_known_again() {
    use crate::{journal, trail::{self, Line}};
    let mut first = 6;
    for (case, ours) in [("whole", true), ("holes", true), ("half", true), ("strange", false), ("longer", false), ("other date", false), ("tail", false)] {
        for sums in [true, false] {
            let mut met = false;
            for fuse in first..80 {
                let mut shop = standard(3);
                shop.sync();
                shop.add(4);
                shop.lists[2]["ids"] = json!(["1", "2", "3", "4"]);
                FUSE.set(Some(fuse));
                let cut = update::reply(shop.run(true));
                FUSE.set(None);
                let title = format!("{case} {sums} {fuse}: {cut}");
                let folder = record(&shop);
                let Some(note) = fs::read(shop.stick.join(journal::JOURNAL)).ok().and_then(|data| journal::whole(&data)).filter(|note| note.phase == journal::Phase::Copy) else { continue };
                let lines = trail::lines(&folder, &note.update);
                let begun = |line: &Line| if let Line::Begun(slot, from) = line { Some((slot.clone(), serde_json::to_value(from).unwrap())) } else { None };
                let Some((slot, last)) = lines.iter().rev().find_map(begun) else { continue };
                let from = lines.iter().filter_map(begun).find(|(at, from)| *at == slot && from["sums"].is_null()).map(|(_, from)| from);
                let Some(from) = from.filter(|_| shop.stick.join(&slot).is_file()) else { continue };
                assert!(cut["error"].is_string(), "{title}");
                if lines.iter().any(|line| matches!(line, Line::Done(done, _) if *done == slot)) {
                    continue;
                }
                assert!(last["sums"].is_string(), "{title}");
                if !sums {
                    let text = fs::read_to_string(folder.join("trail")).unwrap();
                    let kept = text.lines().filter(|line| !(line.contains(&slot) && line.contains("sums"))).map(|line| format!("{line}
")).collect::<String>();
                    fs::write(folder.join("trail"), kept).unwrap();
                }
                let Ok(source) = fs::read(from["file"].as_str().unwrap()) else { continue };
                let start = from["at"].as_u64().unwrap() as usize;
                let source = source[start..].iter().copied().take(from["size"].as_u64().unwrap() as usize).collect::<Vec<_>>();
                if source.len() <= 3 * 4096 {
                    continue;
                }
                let part = |filler: u8| [&source[..4096], &[filler; 4096], &source[8192..]].concat();
                let data = match case {
                    "holes" => part(0),
                    "strange" => part(7),
                    "half" => source[..8192].to_vec(),
                    "longer" => [&source[..], b"more"].concat(),
                    "tail" => [&source[..8192], &[7; 1000]].concat(),
                    _ => source.clone(),
                };
                let file = fs::File::options().write(true).truncate(true).open(shop.stick.join(&slot)).unwrap();
                std::io::Write::write_all(&mut &file, &data).unwrap();
                match case {
                    "half" => ::stick::hand::signed(&file, &crate::grip::key(&note.update, &slot)).unwrap(),
                    "other date" => ::stick::hand::dated(&file, 1_700_000_000).unwrap(),
                    _ => crate::carry::dated(&file, crate::stick::birth(note.start)),
                }
                if case == "tail" {
                    let mark = crate::stick::held(&file).unwrap().mark();
                    let mut out = fs::File::options().append(true).open(folder.join("trail")).unwrap();
                    trail::written(&mut out, &Line::Done(slot.clone(), crate::proof::Seal { mark: Some(mark), sum: 0 })).unwrap();
                }
                drop(file);
                let mended = update::renamed(mend(&shop));
                let aside = tree(&shop.stick).into_iter().filter(|(path, ..)| path.to_string_lossy().contains("set aside")).collect::<Vec<_>>();
                assert_eq!(mended["recovered"], json!("undone"), "{title}: {mended}");
                assert_eq!((aside.is_empty(), mended["note"].is_null()), (ours, ours), "{title} {slot} {from} {last}: {mended} {:?}", aside.iter().map(|part| &part.0).collect::<Vec<_>>());
                assert!(ours || aside.iter().any(|(_, there, _)| *there == data), "{title}: {mended}");
                let last = update::reply(shop.run(true));
                assert_eq!(last["done"], json!(true), "{title}: {last}");
                shop.check();
                first = fuse;
                met = true;
                break;
            }
            assert!(met, "{case} {sums}");
        }
    }
}
