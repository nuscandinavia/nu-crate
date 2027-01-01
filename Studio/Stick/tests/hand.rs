use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs::{self, File},
    io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, UNIX_EPOCH},
};
use stick::hand::{self, Answer, Hands, Holder, Moment, Place, Seen, Shift, Trade, Turn, Who};

const DATE: u64 = 1_555_555_554;
const OURS: &[u8] = b"written by NU CRATE";
const NEW: &[u8] = b"the next state";
const HOLD: Holder = Holder { text: "NU CRATE test holder", key: "test holder" };

#[derive(Clone, Copy, Debug, PartialEq)]
enum Strange {
    Other,
    Empty,
    Folder,
    Link,
    Beside,
    Inside,
}

impl Strange {
    fn puts(self, at: &Path, text: &str) -> bool {
        let name = at.file_name().unwrap().to_string_lossy().into_owned();
        match self {
            Self::Beside if name.starts_with("._") => false,
            Self::Beside => {
                let pair = at.with_file_name(format!("._{name}"));
                let _ = fs::remove_file(&pair);
                fs::write(pair, text).is_ok()
            }
            Self::Inside => at.is_dir() && fs::write(at.join("._late"), text).is_ok(),
            _ => {
                self.put(at, text);
                true
            }
        }
    }

    fn put(self, at: &Path, text: &str) {
        match fs::symlink_metadata(at) {
            Ok(meta) if meta.is_dir() => fs::remove_dir(at).unwrap(),
            Ok(_) => fs::remove_file(at).unwrap(),
            Err(_) => {}
        }
        match self {
            Self::Other | Self::Beside | Self::Inside => fs::write(at, text).unwrap(),
            Self::Empty => File::create_new(at).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(DATE)).unwrap(),
            Self::Folder => {
                fs::create_dir(at).unwrap();
                fs::write(at.join("inside"), text).unwrap();
            }
            Self::Link => symlink(text, at).unwrap(),
        }
    }

    fn is(self, path: &Path, text: &str) -> bool {
        let meta = path.symlink_metadata().unwrap();
        match self {
            Self::Other | Self::Beside | Self::Inside => meta.is_file() && fs::read(path).unwrap() == text.as_bytes(),
            Self::Empty => meta.is_file() && meta.len() == 0 && meta.modified().unwrap() == UNIX_EPOCH + Duration::from_secs(DATE),
            Self::Folder => meta.is_dir() && fs::read(path.join("inside")).is_ok_and(|data| data == text.as_bytes()),
            Self::Link => meta.is_symlink() && fs::read_link(path).unwrap() == Path::new(text),
        }
    }

    fn found(self, root: &Path, text: &str) -> bool {
        fs::read_dir(root).unwrap().any(|entry| {
            let path = entry.unwrap().path();
            self.is(&path, text) || path.symlink_metadata().unwrap().is_dir() && self.found(&path, text)
        })
    }
}

fn ours(seen: &mut Seen, _: bool) -> io::Result<bool> {
    seen.is(OURS)
}

fn at(root: &Path, name: &str) -> Place {
    Place::on(&File::open(root).unwrap(), name, true).unwrap().unwrap()
}

fn with<T>(root: &Path, work: impl FnOnce(&mut Hands<io::Error>) -> T) -> T {
    fs::create_dir_all(root.join("hold")).unwrap();
    work(&mut Hands { spot: &mut || Ok(at(root, "hold/1")), told: &mut |_: Turn| Ok(()), holder: HOLD })
}

type Work = fn(&Path) -> io::Result<()>;

const WORKS: [(&str, Work); 17] = [
    ("remove", |root| {
        fs::write(root.join("song"), OURS)?;
        with(root, |hands| hand::remove(Who::Gone, &at(root, "song"), hands, &mut ours)).map(|_| ())
    }),
    ("remove what is not proven", |root| {
        fs::write(root.join("song"), NEW)?;
        let out = with(root, |hands| hand::remove(Who::Gone, &at(root, "song"), hands, &mut |_, last| Ok::<_, io::Error>(!last)))?;
        assert!(out.answer != Answer::Done);
        Ok(())
    }),
    ("place", |root| {
        fs::write(root.join("slot"), OURS)?;
        hand::place(Who::New, &at(root, "slot"), &at(root, "song"), &HOLD).map(|_| ())
    }),
    ("trade", |root| {
        fs::write(root.join("slot"), NEW)?;
        fs::write(root.join("song"), OURS)?;
        hand::trade(Who::Place, &at(root, "slot"), &at(root, "song"), &mut ours).map(|_| ())
    }),
    ("discard", |root| {
        fs::write(root.join("slot"), OURS)?;
        hand::discard(Who::Slot, &at(root, "slot"), &mut ours).map(|_| ())
    }),
    ("remove a folder", |root| {
        fs::create_dir(root.join("empty"))?;
        with(root, |hands| hand::remove_folder(Who::Folder, &at(root, "empty"), None, hands)).map(|_| ())
    }),
    ("make a folder", |root| hand::make_folder(Who::NewFolder, &at(root, "made")).map(|_| ())),
    ("clear a pair", |root| {
        fs::write(root.join("song"), OURS)?;
        fs::write(root.join("._song"), pair())?;
        hand::clear_pair(&at(root, "song"))
    }),
    ("gone", |root| {
        fs::write(root.join("old"), OURS)?;
        hand::gone(Who::OldBackup, &root.join("old"), &mut ours).map(|_| ())
    }),
    ("gone folder", |root| {
        fs::create_dir(root.join("empty"))?;
        hand::gone_folder(Who::OldBackup, &root.join("empty")).map(|_| ())
    }),
    ("aside", |root| {
        fs::write(root.join("state.json"), OURS)?;
        hand::aside(Who::Damaged, &root.join("state.json"), "damaged").map(|_| ())
    }),
    ("store", |root| {
        fs::write(root.join("state.json"), OURS)?;
        hand::store(Who::Record, &root.join("state.json"), NEW, false, &mut ours).map(|_| ())
    }),
    ("store a new file", |root| hand::store(Who::Sheet, &root.join("state.json"), NEW, false, &mut ours).map(|_| ())),
    ("moved", |root| {
        fs::write(root.join("part"), OURS)?;
        hand::moved(Who::Backup, &root.join("part"), &root.join("whole")).map(|_| ())
    }),
    ("undo a copy", |root| {
        let file = hand::create(&root.join("copy"))?;
        hand::undo(Who::Copy, &root.join("copy"), &file).map(|_| ())
    }),
    ("draft", |root| {
        let mut draft = hand::Draft::new(Who::Part, root, ".nu-tape-")?;
        draft.log(b"one line\n")?;
        Ok(())
    }),
    ("room", |root| {
        let room = hand::Room::new(root, ".nu-room-")?;
        hand::folders(&room.path().join("inner"))?;
        hand::write(&room.path().join("inner/one.db"), OURS)?;
        fs::write(room.path().join("inner/one.db-journal"), b"")?;
        Ok(())
    }),
];

const HEAD: &str = "00051607000200004d6163204f53205820202020202020200002000000090000003200000eb00000000200000ee20000011e\
0000000000000000000000000000000000000000000000000000000000000000\
0000415454520000000000000ee2000000980000000b00000000000000000000000000000001\
000000980000000b000015636f6d2e6170706c652e70726f76656e616e63650001020028452e29bbe1c008";
const FORK: &[u8] = b"\0\0\x01\0\0\0\x01\0\0\0\0\0\0\0\0\x1eThis resource fork intentionally left blank   ";
const MAP: &[u8] = b"\0\0\x01\0\0\0\x01\0\0\0\0\0\0\0\0\x1e\0\0\0\0\0\0\0\0\0\x1c\0\x1e\xff\xff";

fn pair() -> Vec<u8> {
    let mut data = vec![0; 4096];
    for (at, byte) in data.iter_mut().take(HEAD.len() / 2).enumerate() {
        *byte = u8::from_str_radix(&HEAD[2 * at..2 * at + 2], 16).unwrap();
    }
    data[3810..3810 + FORK.len()].copy_from_slice(FORK);
    data[4066..].copy_from_slice(MAP);
    data
}

fn watched(root: &Path, work: Work) -> Vec<(Who, Moment)> {
    let met = Rc::new(RefCell::new(vec![]));
    let log = met.clone();
    hand::trial(Some(Box::new(move |who, moment, _| {
        log.borrow_mut().push((who, moment));
        Ok(())
    })));
    let done = work(root);
    hand::trial(None);
    done.unwrap();
    Rc::try_unwrap(met).unwrap().into_inner()
}

fn empty(root: &Path) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        let _ = if path.symlink_metadata().is_ok_and(|meta| meta.is_dir()) { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
    }
}

fn table(root: &Path, plain: bool) -> usize {
    hand::plain(plain);
    let mut count = 0;
    let mut met = BTreeSet::new();
    for (name, work) in WORKS {
        empty(root);
        let steps = watched(root, work);
        met.extend(steps.iter().map(|step| step.0));
        for wanted in 0..steps.len() {
            for strange in [Strange::Other, Strange::Empty, Strange::Folder, Strange::Link, Strange::Beside, Strange::Inside] {
                empty(root);
                let text = format!("private work in progress {count}");
                let spot = Rc::new(RefCell::new(None::<PathBuf>));
                let (put, word, base, mut step) = (spot.clone(), text.clone(), root.to_owned(), 0);
                hand::trial(Some(Box::new(move |_, _, path| {
                    if step == wanted {
                        let at = base.join(path);
                        if strange.puts(&at, &word) {
                            *put.borrow_mut() = Some(at);
                        }
                    }
                    step += 1;
                    Ok(())
                })));
                let done = work(root);
                hand::trial(None);
                let title = format!("{name} plain {plain} {strange:?} {:?}: {done:?}", steps[wanted]);
                if [Strange::Beside, Strange::Inside].contains(&strange) && spot.borrow().is_none() {
                    continue;
                }
                assert!(spot.borrow().is_some(), "{title}");
                assert!(strange.found(root, &text), "LOST {title}");
                count += 1;
            }
        }
    }
    hand::plain(false);
    assert!([Who::Copy, Who::Sheet, Who::Pair, Who::Part, Who::Room].iter().all(|who| met.contains(who)), "{met:?}");
    empty(root);
    count
}

fn places(name: &str) -> (Option<tempfile::TempDir>, Vec<PathBuf>) {
    let (dir, places) = match std::env::var_os("NU_HAND_VOLUMES") {
        Some(places) => (None, std::env::split_paths(&places).map(|place| place.join(name)).collect()),
        None => {
            let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
            let place = dir.path().join(name);
            (Some(dir), vec![place])
        }
    };
    places.iter().for_each(|place| fs::create_dir_all(place).unwrap());
    (dir, places)
}

#[test]
fn a_trade_says_where_the_old_file_is() {
    let (_dir, places) = places("trade");
    for place in places {
        for plain in [false, true] {
            hand::plain(plain);
            fs::write(place.join("slot"), NEW).unwrap();
            fs::write(place.join("song"), OURS).unwrap();
            let said = hand::trade(Who::Place, &at(&place, "slot"), &at(&place, "song"), &mut ours).unwrap();
            assert_eq!(fs::read(place.join("song")).unwrap(), NEW, "{} plain {plain}", place.display());
            match said {
                Trade::Held => assert_eq!(fs::read(place.join("slot")).unwrap(), OURS, "{} plain {plain}", place.display()),
                Trade::Over => assert!(!place.join("slot").exists(), "{} plain {plain}", place.display()),
                Trade::Kept => panic!("{} plain {plain}", place.display()),
            }
            println!("{} plain {plain}: {said:?}", place.display());
        }
        hand::plain(false);
        fs::remove_dir_all(&place).unwrap();
    }
}

#[test]
fn a_companion_of_macos_is_told_from_one_with_words_in_it() {
    let (_dir, places) = places("pair");
    for place in places {
        let song = place.join("song");
        fs::write(&song, OURS).unwrap();
        assert!(!at(&place, "song").strange_pair().unwrap(), "{}", place.display());
        fs::create_dir(place.join("folder")).unwrap();
        assert!(!at(&place, "folder").strange_pair().unwrap(), "{}", place.display());
        fs::remove_dir_all(&place).unwrap();
    }
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let strange = |data: &[u8]| {
        fs::write(dir.path().join("song"), OURS).unwrap();
        fs::write(dir.path().join("._song"), data).unwrap();
        at(dir.path(), "song").strange_pair().unwrap()
    };
    assert!(!strange(&pair()));
    assert!(strange(b"\0\x05\x16\x07 private words"));
    for spot in [60, 155 + 40, 2000, 3800] {
        let mut data = pair();
        data[spot..spot + 5].copy_from_slice(b"words");
        assert!(strange(&data), "{spot}");
    }
    let mut data = pair();
    data.extend(b"private words");
    assert!(strange(&data));
    assert!(strange(&pair()[..3900]));
    assert!(strange(b""));
}

#[test]
fn what_another_program_puts_between_two_steps_stays() {
    let (_dir, places) = places("hand");
    for place in places {
        for plain in [false, true] {
            println!("{} plain {plain}: {} strikes", place.display(), table(&place, plain));
        }
        fs::remove_dir_all(&place).unwrap();
    }
}

#[test]
fn a_place_that_is_taken_is_never_written_over() {
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let root = dir.path();
    for plain in [false, true] {
        hand::plain(plain);
        for strange in [Strange::Other, Strange::Empty, Strange::Folder, Strange::Link] {
            empty(root);
            fs::write(root.join("slot"), OURS).unwrap();
            strange.put(&root.join("song"), "mine");
            assert_eq!(hand::place(Who::New, &at(root, "slot"), &at(root, "song"), &HOLD).unwrap(), Shift::Taken);
            assert_eq!(hand::trade(Who::Place, &at(root, "slot"), &at(root, "song"), &mut ours).unwrap(), Trade::Kept);
            assert_eq!(hand::discard(Who::Slot, &at(root, "song"), &mut ours).unwrap(), Answer::Kept);
            assert_eq!(with(root, |hands| hand::remove(Who::Gone, &at(root, "song"), hands, &mut ours)).unwrap().answer, Answer::Kept);
            assert_eq!(hand::gone(Who::Gone, &root.join("song"), &mut ours).unwrap(), Answer::Kept);
            assert!(!hand::moved(Who::Backup, &root.join("slot"), &root.join("song")).unwrap());
            assert!(hand::create(&root.join("song")).is_err());
            assert!(strange.is(&root.join("song"), "mine"), "{plain} {strange:?}");
            assert_eq!(fs::read(root.join("slot")).unwrap(), OURS);
        }
    }
    hand::plain(false);
}

#[test]
fn a_strange_companion_goes_home_before_the_file_goes() {
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let root = dir.path();
    fs::write(root.join("song"), OURS).unwrap();
    fs::create_dir(root.join("hold")).unwrap();
    fs::write(root.join("hold/._1"), b"tags of another program").unwrap();
    let mut spot = || Ok::<_, io::Error>(at(root, "hold/1"));
    let mut hands = Hands { spot: &mut spot, told: &mut |_| Ok(()), holder: HOLD };
    let said = hand::remove(Who::Gone, &at(root, "song"), &mut hands, &mut ours);
    assert!(said.is_err(), "a strange companion at the hold is never moved onto");
    assert_eq!(fs::read(root.join("song")).unwrap(), OURS);
    assert_eq!(fs::read(root.join("hold/._1")).unwrap(), b"tags of another program");

    fs::write(root.join("._song"), b"tags of another program").unwrap();
    assert!(at(root, "song").strange_pair().unwrap());
    assert_eq!(hand::discard(Who::Slot, &at(root, "song"), &mut ours).unwrap(), Answer::Kept);
    assert_eq!(hand::trade(Who::Place, &at(root, "hold/._1"), &at(root, "song"), &mut ours).unwrap(), Trade::Kept);
    assert_eq!(fs::read(root.join("._song")).unwrap(), b"tags of another program");
}

#[test]
fn a_file_that_changed_since_the_first_look_comes_back() {
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let root = dir.path();
    let song = root.join("song");
    fs::write(&song, OURS).unwrap();
    let place = song.clone();
    hand::trial(Some(Box::new(move |_, moment, _| {
        if moment == Moment::Seen {
            let was = place.metadata()?.modified()?;
            let mut data = OURS.to_vec();
            data[3] ^= 1;
            fs::write(&place, data)?;
            File::options().write(true).open(&place)?.set_modified(was)?;
        }
        Ok(())
    })));
    let out = with(root, |hands| hand::remove(Who::Gone, &at(root, "song"), hands, &mut ours)).unwrap();
    hand::trial(None);
    assert_eq!(out.answer, Answer::Kept);
    assert_eq!(fs::read(&song).unwrap()[3], OURS[3] ^ 1);
    assert!(fs::read_dir(root.join("hold")).unwrap().next().is_none());
}

#[test]
fn a_folder_goes_through_the_hold_and_only_when_it_is_empty() {
    let (_dir, places) = places("folder");
    for place in places {
        fs::create_dir(place.join("empty")).unwrap();
        let out = with(&place, |hands| hand::remove_folder(Who::Folder, &at(&place, "empty"), None, hands)).unwrap();
        assert!(out.answer == Answer::Done && !place.join("empty").exists(), "{}", place.display());

        fs::create_dir(place.join("half")).unwrap();
        fs::write(place.join("half/._words"), b"private words").unwrap();
        let out = with(&place, |hands| hand::remove_folder(Who::Folder, &at(&place, "half"), None, hands)).unwrap();
        assert_eq!(out.answer, Answer::Kept);
        assert_eq!(fs::read(place.join("half/._words")).unwrap(), b"private words");
        assert_eq!(hand::gone_folder(Who::OldBackup, &place.join("half")).unwrap(), Answer::Kept);
        assert_eq!(fs::read(place.join("half/._words")).unwrap(), b"private words");

        fs::create_dir(place.join("marked")).unwrap();
        let _ = fs::remove_file(place.join("._marked"));
        fs::write(place.join("._marked"), b"private words").unwrap();
        let out = with(&place, |hands| hand::remove_folder(Who::Folder, &at(&place, "marked"), None, hands)).unwrap();
        assert!(out.answer == Answer::Done && !place.join("marked").exists());
        assert_eq!(fs::read(place.join("._marked")).unwrap(), b"private words", "{}", place.display());
        assert_eq!(hand::make_folder(Who::NewFolder, &at(&place, "marked")).unwrap(), Shift::Taken);
        fs::write(place.join("slot"), OURS).unwrap();
        assert_eq!(hand::place(Who::Place, &at(&place, "slot"), &at(&place, "marked"), &HOLD).unwrap(), Shift::Taken);
        assert_eq!(fs::read(place.join("._marked")).unwrap(), b"private words", "{}", place.display());
        fs::remove_dir_all(&place).unwrap();
    }
}
