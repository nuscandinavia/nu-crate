use super::{safe::{journal, mend, stays, Saved, STAGE}, *};
use ::stick::hand::{self, Moment, Who};
use std::{cell::RefCell, rc::Rc};

fn everywhere(work: &dyn Fn(Option<&Path>)) {
    work(None);
    for place in std::env::var_os("NU_HANDS_VOLUMES").iter().flat_map(std::env::split_paths) {
        work(Some(&place));
        wipe(&place);
    }
}

fn plain_shop(place: Option<&Path>, count: u32) -> Shop {
    let mut shop = standard(count);
    if let Some(place) = place {
        wipe(place);
        shop.stick = place.to_owned();
    }
    shop.lists.clear();
    shop.list("901", "One", "root", &(1..=count).collect::<Vec<_>>());
    shop.sync();
    shop
}

fn keep(shop: &mut Shop, ids: &[u32]) {
    shop.lists[0]["ids"] = json!(ids.iter().map(u32::to_string).collect::<Vec<_>>());
}

fn put(shop: &Shop) -> Value {
    update::reply(shop.run(true))
}

fn good(shop: &Shop) -> Value {
    let answer = put(shop);
    assert_eq!(answer["done"], json!(true), "{answer}");
    answer
}

fn above(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn beside(path: &str) -> String {
    path.rsplit_once('/').map_or_else(|| format!("._{path}"), |(folder, name)| format!("{folder}/._{name}"))
}

fn song(shop: &Shop, title: &str) -> (String, String) {
    let song = &older(&shop.stick).songs.into_iter().find(|song| song.title == title).unwrap();
    (song.path.trim_start_matches('/').to_owned(), song.analysis.trim_start_matches('/').to_owned())
}

fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let (mut out, mut open) = (vec![], vec![root.to_owned()]);
    while let Some(at) = open.pop() {
        for path in fs::read_dir(at).into_iter().flatten().flatten().map(|entry| entry.path()) {
            match path.symlink_metadata() {
                Ok(meta) if meta.is_dir() => open.push(path),
                Ok(meta) if meta.is_file() => out.push((path.clone(), fs::read(&path).unwrap_or_default())),
                _ => {}
            }
        }
    }
    out
}

fn paths(root: &Path) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (path, _) in files(root) {
        let path = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
        if !path.split('/').any(|part| part.starts_with('.')) {
            out.extend(path.match_indices('/').map(|(at, _)| path[..at].to_owned()));
            out.insert(path);
        }
    }
    out
}

fn named(shop: &Shop, answer: &Value, data: &[u8]) -> Vec<String> {
    let all = files(&shop.stick).into_iter().filter(|(_, there)| there == data).map(|(path, _)| path.strip_prefix(&shop.stick).unwrap().to_string_lossy().into_owned());
    let note = answer["note"].as_str().unwrap_or_default().to_owned();
    all.filter(|path| stays(answer).contains(path) || path.starts_with("NU CRATE set aside") && note.contains(path.split('/').next().unwrap())).collect()
}

fn there(shop: &Shop, data: &[u8]) -> usize {
    files(&shop.stick).iter().filter(|(_, there)| there == data).count()
}

fn killed(at: Who, when: Moment, name: &str, before: impl Fn(&Path) + 'static, stick: &Path) -> Rc<RefCell<bool>> {
    let hit = Rc::new(RefCell::new(false));
    let (seen, name, stick) = (hit.clone(), name.to_owned(), stick.to_owned());
    hand::trial(Some(Box::new(move |who, moment, path| {
        if who == at && path == Path::new(&name) {
            if moment == Moment::Seen && !*seen.borrow() {
                before(&stick.join(path));
            }
            if moment == when {
                *seen.borrow_mut() = true;
                FUSE.set(Some(0));
                return Err(std::io::Error::other("stopped"));
            }
        }
        Ok(())
    })));
    hit
}

fn trail(shop: &Shop) -> PathBuf {
    fs::read_dir(shop.record()).unwrap().map(|entry| entry.unwrap().path().join("trail")).find(|path| path.is_file()).unwrap()
}

const SPOILS: [&str; 5] = ["whole", "no last line", "lost", "torn", "another Mac"];

fn repaired(shop: &Shop, spoil: &str) -> Value {
    let path = trail(shop);
    let text = fs::read_to_string(&path).unwrap();
    let lines = text.lines().collect::<Vec<_>>();
    match spoil {
        "no last line" => fs::write(&path, lines[..lines.len() - 1].iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap(),
        "lost" => fs::remove_file(&path).unwrap(),
        "torn" => fs::write(&path, format!("{}\n{{\"hold\n{}\n", lines[0], lines[1..].join("\n"))).unwrap(),
        _ => {}
    }
    if spoil == "another Mac" {
        let order = json!({"destination": shop.stick, "record": shop.root.join("another")});
        let _ = fs::remove_dir_all(shop.root.join("another"));
        return update::reply(update::mend(&serde_json::from_value(order).unwrap()));
    }
    update::renamed(mend(shop))
}

#[test]
fn a_folder_with_nothing_but_companions_is_not_empty() {
    everywhere(&|place| for high in [false, true] {
        let mut shop = plain_shop(place, 2);
        let (sound, analysis) = song(&shop, "Song 2");
        let spots = [above(&sound), if high { above(above(&analysis)) } else { above(&analysis) }].map(|folder| format!("{folder}/._private notes"));
        spots.iter().for_each(|path| fs::write(shop.stick.join(path), path).unwrap());
        keep(&mut shop, &[1]);
        let answer = good(&shop);
        for path in &spots {
            assert_eq!(fs::read(shop.stick.join(path)).unwrap(), path.as_bytes(), "{answer}");
            assert!(stays(&answer).contains(path), "{path}: {answer}");
        }
        assert!(!shop.stick.join(&sound).exists() && !shop.stick.join(&analysis).exists());
        shop.check();
    });
}

#[test]
fn a_companion_that_comes_into_an_empty_folder_stays() {
    everywhere(&|place| {
        let mut shop = plain_shop(place, 4);
        let late = Rc::new(RefCell::new(vec![]));
        let (log, stick) = (late.clone(), shop.stick.clone());
        hand::trial(Some(Box::new(move |who, moment, path| {
            let mut all = log.borrow_mut();
            let text = format!("late {who:?} {} {}", all.len(), std::process::id());
            if moment == Moment::Seen && [Who::Folder, Who::OldBackup, Who::Room].contains(&who) && fs::write(stick.join(path).join("._late"), &text).is_ok() {
                all.push((who, path.to_owned(), text));
            }
            Ok(())
        })));
        let mut answers = vec![];
        for turn in 0..8 {
            keep(&mut shop, if turn % 2 == 0 { &[1, 3] } else { &[1, 2, 3, 4] });
            shop.songs.get_mut(&1).unwrap()["title"] = json!(format!("Turn {turn}"));
            answers.push(put(&shop));
        }
        hand::trial(None);
        let all = late.borrow().clone();
        for who in [Who::Folder, Who::OldBackup, Who::Room] {
            assert!(all.iter().any(|late| late.0 == who), "{who:?}");
        }
        let scratch = crate::scratch().unwrap();
        let there = [&shop.stick, &shop.root, &scratch].iter().flat_map(|root| files(root)).filter(|(path, _)| path.file_name().unwrap() == "._late").collect::<Vec<_>>();
        for (who, path, text) in &all {
            let found = there.iter().find(|(_, data)| data == text.as_bytes());
            assert!(found.is_some(), "{who:?} {}", path.display());
            if found.unwrap().0.starts_with(&scratch) {
                let _ = fs::remove_dir_all(found.unwrap().0.parent().unwrap());
            }
        }
        for (_, text) in there.iter().filter(|(path, _)| path.starts_with(&shop.stick)) {
            assert!(answers.iter().any(|answer| !named(&shop, answer, text).is_empty()), "{} {answers:?}", String::from_utf8_lossy(text));
        }
        assert_eq!(good(&shop)["done"], json!(true));
        shop.check();
    });
}

#[test]
fn private_companions_beside_every_name_stay() {
    everywhere(&|place| {
        for coming in [false, true] {
            let mut shop = plain_shop(place, 3);
            fs::write(shop.stick.join("PIONEER/rekordbox/exportSyncCore.db"), b"core").unwrap();
            let whole = paths(&shop.stick);
            if coming {
                keep(&mut shop, &[1]);
                good(&shop);
            }
            let spots = whole.iter().filter(|path| shop.stick.join(path).parent().unwrap().is_dir()).map(|path| (path.clone(), beside(path))).collect::<Vec<_>>();
            for (path, spot) in &spots {
                let _ = fs::remove_file(shop.stick.join(spot));
                fs::write(shop.stick.join(spot), format!("private words beside {path}")).unwrap();
            }
            let before = paths(&shop.stick);
            keep(&mut shop, if coming { &[1, 2, 3] } else { &[1] });
            shop.songs.get_mut(&1).unwrap()["title"] = json!("Another title");
            let answer = good(&shop);
            for (path, spot) in &spots {
                let text = format!("private words beside {path}");
                assert_eq!(there(&shop, text.as_bytes()), 1, "coming {coming} {spot}: {answer}");
                let calm = (place.is_none() || shop.stick.join(path).exists() || !before.contains(path)) && fs::read(shop.stick.join(spot)).is_ok_and(|data| data == text.as_bytes());
                assert!(calm || !named(&shop, &answer, text.as_bytes()).is_empty(), "coming {coming} {spot}: {answer}");
            }
            assert_eq!(good(&shop)["done"], json!(true));
            shop.check();
        }
    });
}

#[test]
fn words_that_somebody_put_on_a_song_stay_on_a_drive_that_keeps_them_beside_it() {
    everywhere(&|place| {
        let mut shop = plain_shop(place, 2);
        let (sound, analysis) = song(&shop, "Song 2");
        for path in [&sound, &analysis] {
            assert!(std::process::Command::new("/usr/bin/xattr").args(["-w", "user.private", "words of somebody else"]).arg(shop.stick.join(path)).status().unwrap().success());
        }
        let pairs = [&sound, &analysis].map(|path| beside(path)).into_iter().filter(|path| shop.stick.join(path).exists()).collect::<Vec<_>>();
        assert_eq!(pairs.len(), if place.is_some() { 2 } else { 0 });
        keep(&mut shop, &[1]);
        let answer = good(&shop);
        assert!(!shop.stick.join(&sound).exists(), "{answer}");
        for path in pairs {
            let data = fs::read(shop.stick.join(&path)).unwrap();
            assert!(data.windows(22).any(|part| part == b"words of somebody else"), "{path}");
            assert!(stays(&answer).contains(&path), "{path}: {answer}");
        }
        shop.check();
    });
}

#[test]
fn a_song_put_back_after_a_stop_stays() {
    everywhere(&|place| {
        let mut shop = plain_shop(place, 3);
        let saved = Saved::of(&shop);
        let (sound, analysis) = song(&shop, "Song 2");
        keep(&mut shop, &[1]);
        for path in [&sound, &analysis] {
            let was = shop.stick.join(path);
            let (data, date) = (fs::read(&was).unwrap(), fs::metadata(&was).unwrap().modified().unwrap());
            for when in [Moment::Taken, Moment::Done] {
                for spoil in SPOILS.into_iter().filter(|spoil| when == Moment::Taken || *spoil != "no last line") {
                    let title = format!("{path} {when:?} {spoil}");
                    saved.put(&shop);
                    let hit = killed(Who::Gone, when, path, |_| {}, &shop.stick);
                    let done = shop.run(true);
                    hand::trial(None);
                    FUSE.set(None);
                    assert!(*hit.borrow() && done.is_err(), "{title}");
                    assert_eq!(journal(&shop).unwrap()["phase"], json!("clean"));
                    let back = shop.stick.join(path);
                    assert!(!back.exists(), "{title}");
                    fs::create_dir_all(back.parent().unwrap()).unwrap();
                    fs::write(&back, &data).unwrap();
                    fs::File::options().write(true).open(&back).unwrap().set_modified(date).unwrap();
                    let answer = repaired(&shop, spoil);
                    assert!(fs::read(&back).is_ok_and(|now| now == data), "{title}: {answer}");
                    assert!(stays(&answer).contains(path), "{title}: {answer}");
                    good(&shop);
                    assert!(fs::read(&back).is_ok_and(|now| now == data), "{title}");
                    shop.check();
                }
            }
            saved.put(&shop);
        }
    });
}

#[test]
fn a_file_of_somebody_else_in_the_hold_comes_out_again() {
    everywhere(&|place| {
        let mut shop = plain_shop(place, 3);
        fs::write(shop.stick.join("PIONEER/rekordbox/exportSyncCore.db"), b"core").unwrap();
        let saved = Saved::of(&shop);
        let (sound, analysis) = song(&shop, "Song 2");
        keep(&mut shop, &[1, 3]);
        wav(&shop.root.join("music/3/Song 3.wav"), 99);
        let third = song(&shop, "Song 3").0;
        let base = "PIONEER/rekordbox/export.pdb".to_owned();
        let core = "PIONEER/rekordbox/exportSyncCore.db".to_owned();
        let mut met = BTreeSet::new();
        for (who, path) in [(Who::Gone, &sound), (Who::Gone, &analysis), (Who::Late, &core), (Who::Renew, &base), (Who::Park, &third), (Who::Gone, &third)] {
            for when in [Moment::Taken, Moment::Done] {
                for spoil in SPOILS {
                    let title = format!("{who:?} {path} {when:?} {spoil}");
                    saved.put(&shop);
                    let text = format!("private {title}");
                    let words = text.clone();
                    let hit = killed(who, when, path, move |at| {
                        fs::remove_file(at).unwrap();
                        fs::write(at, &words).unwrap();
                    }, &shop.stick);
                    let _ = shop.run(true);
                    hand::trial(None);
                    FUSE.set(None);
                    if !*hit.borrow() || !shop.stick.join(STAGE).exists() {
                        continue;
                    }
                    met.insert((who, format!("{when:?}")));
                    let answer = repaired(&shop, spoil);
                    assert_eq!((there(&shop, text.as_bytes()), named(&shop, &answer, text.as_bytes()).len()), (1, 1), "{title}: {answer}");
                    good(&shop);
                    assert_eq!(there(&shop, text.as_bytes()), 1, "{title}");
                    shop.check();
                }
            }
        }
        println!("{place:?} {met:?}");
        assert!(met.contains(&(Who::Gone, "Taken".into())) && (place.is_some() || met.iter().any(|(who, _)| *who == Who::Renew)), "{met:?}");
    });
}
