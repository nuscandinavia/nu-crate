use super::{
    safe::{changed_on, Saved},
    *,
};
use ::stick::hand::{self, Moment, Who, CALLERS};
use std::{cell::RefCell, os::unix::fs::symlink, rc::Rc, time::{Duration, UNIX_EPOCH}};

const DATE: u64 = 1_555_555_554;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Strange {
    Other,
    Empty,
    Folder,
    Link,
    Beside,
}

type Event = (Who, Moment, PathBuf);
type Run<'a> = &'a dyn Fn() -> Result<Value>;

impl Strange {
    fn put(self, at: &Path, text: &str) -> bool {
        if self == Self::Beside {
            let name = at.file_name().unwrap().to_string_lossy().into_owned();
            let pair = at.with_file_name(format!("._{name}"));
            return !name.starts_with("._") && fs::remove_file(&pair).map_or_else(|error| error.kind() == std::io::ErrorKind::NotFound, |()| true) && fs::write(pair, text).is_ok();
        }
        let gone = match fs::symlink_metadata(at) {
            Ok(meta) if meta.is_dir() => fs::remove_dir(at),
            Ok(_) => fs::remove_file(at),
            Err(_) => Ok(()),
        };
        if gone.is_err() || !at.parent().is_some_and(Path::is_dir) {
            return false;
        }
        match self {
            Self::Other | Self::Beside => fs::write(at, text).unwrap(),
            Self::Empty => fs::File::create_new(at).unwrap().set_modified(UNIX_EPOCH + Duration::from_secs(DATE)).unwrap(),
            Self::Folder => {
                fs::create_dir(at).unwrap();
                fs::write(at.join("inside"), text).unwrap();
            }
            Self::Link => symlink(text, at).unwrap(),
        }
        true
    }

    fn found(self, root: &Path, text: &str) -> Option<PathBuf> {
        let mut open = vec![root.to_owned()];
        while let Some(folder) = open.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten() {
                let Ok(path) = entry.map(|entry| entry.path()) else { continue };
                let Ok(meta) = path.symlink_metadata() else { continue };
                let here = match self {
                    Self::Other | Self::Beside => meta.is_file() && meta.len() == text.len() as u64 && fs::read(&path).is_ok_and(|data| data == text.as_bytes()),
                    Self::Empty => meta.is_file() && meta.len() == 0 && meta.modified().unwrap() == UNIX_EPOCH + Duration::from_secs(DATE),
                    Self::Folder => meta.is_dir() && fs::read(path.join("inside")).is_ok_and(|data| data == text.as_bytes()),
                    Self::Link => meta.is_symlink() && fs::read_link(&path).unwrap() == Path::new(text),
                };
                if here {
                    return Some(path);
                }
                if meta.is_dir() {
                    open.push(path);
                }
            }
        }
        None
    }
}

fn kind(path: &Path) -> String {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let ext = path.extension().map(|ext| ext.to_string_lossy().into_owned()).unwrap_or_default();
    let plain = |text: &str| text.chars().filter(|sign| !sign.is_ascii_digit()).collect::<String>();
    if name.starts_with("._") { "._".into() } else if ext.is_empty() { plain(&name).chars().take(8).collect() } else { plain(&ext) }
}

#[derive(Default)]
struct Score {
    met: BTreeSet<Who>,
    faults: Vec<String>,
    count: usize,
    once: BTreeSet<(Strange, bool, Who, Moment, String)>,
    short: bool,
}

struct Case<'a> {
    name: &'static str,
    fresh: bool,
    root: &'a Path,
    stick: &'a Path,
    reset: &'a dyn Fn(),
    run: Run<'a>,
    after: Run<'a>,
}

fn watched(case: &Case) -> Vec<Event> {
    let events = Rc::new(RefCell::new(vec![]));
    let log = events.clone();
    (case.reset)();
    hand::trial(Some(Box::new(move |who, moment, path| {
        log.borrow_mut().push((who, moment, path.to_owned()));
        Ok(())
    })));
    let done = (case.run)();
    hand::trial(None);
    done.unwrap_or_else(|error| panic!("{} {error}", case.name));
    Rc::try_unwrap(events).unwrap().into_inner()
}

fn struck(case: &Case, strange: Strange, wanted: &(Who, Moment, String), text: &str) -> Option<(PathBuf, Result<Value>)> {
    (case.reset)();
    let spot = Rc::new(RefCell::new(None));
    let (put, wish, stick, word) = (spot.clone(), wanted.clone(), case.stick.to_owned(), text.to_owned());
    hand::trial(Some(Box::new(move |who, moment, path| {
        if put.borrow().is_none() && (who, moment, kind(path)) == wish {
            let at = stick.join(path);
            if (strange != Strange::Beside || at.starts_with(&stick)) && strange.put(&at, &word) {
                *put.borrow_mut() = Some(at);
            }
        }
        Ok(())
    })));
    let done = (case.run)();
    hand::trial(None);
    let at = spot.borrow_mut().take()?;
    Some((at, done))
}

fn table(case: &Case, kinds: &[Strange], score: &mut Score) {
    let mut spots = vec![];
    for (who, moment, path) in watched(case) {
        score.met.insert(who);
        let spot = (who, moment, kind(&path));
        if !spots.contains(&spot) {
            spots.push(spot);
        }
    }
    for strange in kinds {
        strikes(case, *strange, &spots, score);
    }
}

fn strikes(case: &Case, strange: Strange, spots: &[(Who, Moment, String)], score: &mut Score) {
    let faults = &mut score.faults;
    for spot in spots {
        let name = if score.short { String::new() } else { spot.2.clone() };
        let step = (strange, case.fresh, spot.0, spot.1, name);
        if std::env::var_os("NU_LONG").is_none() && score.once.contains(&step) {
            continue;
        }
        let private = case.root.join(format!("private {}", score.count));
        fs::write(&private, b"private work in progress").unwrap();
        let text = if strange == Strange::Link { private.to_str().unwrap().to_owned() } else { format!("private work in progress {}", score.count) };
        let Some((at, done)) = struck(case, strange, spot, &text) else { continue };
        score.count += 1;
        score.once.insert(step);
        let title = format!("{} {strange:?} {spot:?} {}", case.name, at.strip_prefix(case.root).unwrap_or(&at).display());
        let room = at.parent().filter(|room| !room.starts_with(case.root));
        let there = || strange.found(case.root, &text).or_else(|| strange.found(case.stick, &text)).or_else(|| strange.found(room?, &text));
        let said = match &done { Ok(done) => done.to_string(), Err(error) => format!("stopped: {error}") };
        match there() {
            None => faults.push(format!("LOST {title}: {said}")),
            Some(found) => {
                let on = found.strip_prefix(case.stick).ok().map(|path| path.to_string_lossy().into_owned());
                let named = on.as_ref().is_none_or(|path| said.contains(path.as_str()) || path.starts_with("NU CRATE set aside") && said.contains(path.split('/').next().unwrap()));
                let same = strange == Strange::Folder && spot.0 == Who::NewFolder;
                let pair = at.with_file_name(format!("._{}", at.file_name().unwrap().to_string_lossy()));
                let still = strange == Strange::Beside && found == pair || spot.0 == Who::Pair && found == at;
                if done.is_ok() && !named && !same && !still {
                    faults.push(format!("UNNAMED {title} at {on:?}: {said}"));
                }
            }
        }
        let next = (case.after)();
        let side = strange == Strange::Empty && ["-wal", "-shm"].iter().any(|end| at.to_string_lossy().ends_with(end));
        if there().is_none() && !side {
            faults.push(format!("LOST LATER {title}: {said} then {next:?}"));
        }
        assert_eq!(fs::read(&private).unwrap(), b"private work in progress", "{title}");
        for path in [there(), Some(private)].into_iter().flatten() {
            let _ = if path.is_dir() && !path.is_symlink() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        }
    }
}

fn names(folder: &Path) -> BTreeSet<std::ffi::OsString> {
    fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name()).filter(|name| ![".fseventsd", ".Spotlight-V100", ".Trashes", ".TemporaryItems"].iter().any(|own| name == own)).collect()
}

fn like(from: &Path, to: &Path) {
    let folder = |path: &Path| path.symlink_metadata().is_ok_and(|meta| meta.is_dir());
    let state = |path: &Path| {
        let meta = path.symlink_metadata().ok()?;
        Some((meta.is_file(), meta.len(), meta.created().unwrap(), meta.modified().unwrap(), fs::read(path).ok()?))
    };
    let wanted = names(from);
    for name in names(to).difference(&wanted) {
        let path = to.join(name);
        let _ = if folder(&path) { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
    }
    let (shadows, whole): (Vec<_>, Vec<_>) = wanted.iter().partition(|name| name.to_string_lossy().starts_with("._"));
    for name in whole.into_iter().chain(shadows) {
        let (source, target) = (from.join(name), to.join(name));
        if folder(&source) {
            if !folder(&target) {
                let _ = fs::remove_file(&target);
                fs::create_dir(&target).unwrap();
            }
            like(&source, &target);
        } else if state(&source) != state(&target) {
            let _ = if folder(&target) { fs::remove_dir_all(&target) } else { fs::remove_file(&target) };
            fs::write(&target, fs::read(&source).unwrap()).unwrap();
            let meta = source.metadata().unwrap();
            let times = std::os::darwin::fs::FileTimesExt::set_created(fs::FileTimes::new(), meta.created().unwrap()).set_modified(meta.modified().unwrap());
            fs::File::options().write(true).open(&target).unwrap().set_times(times).unwrap();
        }
    }
    for name in names(to).difference(&wanted) {
        let _ = fs::remove_file(to.join(name));
    }
}

fn put(saved: &Saved, shop: &Shop) {
    like(&saved.stick, &shop.stick);
    like(&saved.data, &shop.record());
}

fn before(shop: &mut Shop) {
    let rekordbox = shop.stick.join("PIONEER/rekordbox");
    fs::write(rekordbox.join("exportLibrary.db-shm"), [0; 64]).unwrap();
    fs::write(rekordbox.join("exportSyncCore.db"), b"core").unwrap();
    let old = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().path().join("backup");
    for n in 0..7 {
        let name = format!("2020-01-01-00-00-0{n}");
        let folder = old.join(if n == 0 { format!("{name}.part") } else { name.clone() });
        fs::create_dir_all(folder.join("PIONEER/rekordbox")).unwrap();
        fs::write(folder.join("PIONEER/rekordbox/export.pdb"), b"old").unwrap();
        fs::write(folder.join(".list"), format!("NU CRATE backup {name}\n{} PIONEER/rekordbox/export.pdb\n", blake3::hash(b"old").to_hex())).unwrap();
    }
}

struct State {
    name: &'static str,
    saved: Saved,
    spoil: fn(&Shop),
}

struct Part {
    from: PathBuf,
    to: PathBuf,
    aside: PathBuf,
    old: bool,
}

impl Part {
    fn renewed(&self) -> bool {
        self.old && self.to.exists() && !self.from.exists()
    }
}

fn parts(shop: &Shop) -> Vec<Part> {
    let journal = safe::journal(shop).unwrap();
    let spot = |part: &Value, name: &str| shop.stick.join(part[name].as_str().unwrap_or("none"));
    journal["moves"].as_array().unwrap().iter().map(|part| Part { from: spot(part, "from"), to: spot(part, "to"), aside: spot(part, "aside"), old: part["old"].is_string() }).collect()
}

fn half(shop: &Shop) -> bool {
    let parts = parts(shop);
    parts.iter().any(|part| part.renewed()) && parts.iter().any(|part| part.old && part.from.exists() && !part.aside.exists())
}

fn spoil_last(shop: &Shop) {
    let part = parts(shop).into_iter().rev().find(|part| part.from.exists()).unwrap();
    fs::write(part.from, b"damaged").unwrap();
}

fn states(shop: &Shop, saved: &Saved, holder: bool) -> Vec<State> {
    type Wish = (&'static str, fn(&Shop, &str) -> bool, fn(&Shop));
    let held = |shop: &Shop, _: &str| parts(shop).iter().any(|part| fs::read(&part.to).is_ok_and(|data| data.starts_with(b"NU CRATE ")));
    let mut wishes: Vec<Wish> = vec![
        ("copy", |shop, phase| phase == "copy" && shop.stick.join(".nu-crate-update").read_dir().unwrap().count() > 1, |_| {}),
        ("next", |shop, phase| phase == "copy" && shop.stick.join(".nu-crate-update/journal.next").exists(), |_| {}),
        ("swap", |_, phase| phase == "swap", |_| {}),
        ("clean", |_, phase| phase == "clean", |_| {}),
        ("back", |shop, phase| phase == "swap" && half(shop), spoil_last),
        ("spare", |shop, phase| phase == "swap" && half(shop), |shop| {
            spoil_last(shop);
            parts(shop).iter().filter(|part| part.aside.exists() && !part.to.to_string_lossy().contains("/Contents/")).for_each(|part| fs::remove_file(&part.aside).unwrap());
        }),
        ("aside", |shop, phase| phase == "swap" && half(shop), |shop| {
            spoil_last(shop);
            parts(shop).iter().filter(|part| part.renewed()).for_each(|part| fs::write(&part.to, b"changed").unwrap());
        }),
    ];
    if holder {
        wishes.push(("holder", held, |_| {}));
    }
    let mut out = vec![];
    for step in 0.. {
        put(saved, shop);
        FUSE.set(Some(step));
        let done = shop.run(true);
        let cut = FUSE.get() == Some(0);
        FUSE.set(None);
        let Some(journal) = safe::journal(shop) else {
            assert!(cut, "{:?} {done:?}", wishes.iter().map(|wish| wish.0).collect::<Vec<_>>());
            continue;
        };
        wishes.retain(|(name, wish, spoil)| {
            let there = wish(shop, journal["phase"].as_str().unwrap());
            if there {
                let saved = Saved { stick: shop.root.join(format!("{name} stick")), data: shop.root.join(format!("{name} data")) };
                copy(&shop.stick, &saved.stick);
                copy(&shop.record(), &saved.data);
                out.push(State { name, saved, spoil: *spoil });
            }
            !there
        });
        if wishes.is_empty() {
            return out;
        }
    }
    out
}

fn again(shop: &Shop, spare: &State) -> Option<State> {
    let there = |shop: &Shop| fs::read_dir(shop.stick.join(".nu-crate-update")).into_iter().flatten().flatten().any(|entry| {
        entry.file_name().to_string_lossy().ends_with("-back") && entry.path().is_dir() && names(&entry.path()).iter().any(|name| !name.to_string_lossy().starts_with("._"))
    });
    for step in 0.. {
        put(&spare.saved, shop);
        (spare.spoil)(shop);
        FUSE.set(Some(step));
        let _ = update::mend(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record()})).unwrap());
        let cut = FUSE.get() == Some(0);
        FUSE.set(None);
        if there(shop) {
            let saved = Saved { stick: shop.root.join("again stick"), data: shop.root.join("again data") };
            copy(&shop.stick, &saved.stick);
            copy(&shop.record(), &saved.data);
            return Some(State { name: "again", saved, spoil: |_| {} });
        }
        if !cut {
            return None;
        }
    }
    None
}

fn update(place: Option<&Path>, kinds: &[Strange], plain: bool, score: &mut Score) {
    let (mut shop, _, _) = changed_on(place);
    before(&mut shop);
    shop.more["trial"] = json!({"plain": plain});
    hand::plain(plain);
    let saved = Saved::of(&shop);
    let same = || Saved { stick: saved.stick.clone(), data: saved.data.clone() };
    let mut states = states(&shop, &saved, plain || place.is_some_and(only_plain));
    states.extend(again(&shop, states.iter().find(|state| state.name == "spare").unwrap()));
    states.push(State { name: "whole", saved: same(), spoil: |_| {} });
    states.push(State { name: "damaged", saved: same(), spoil: |shop| {
        let folder = fs::read_dir(shop.record()).unwrap().next().unwrap().unwrap().path();
        fs::write(folder.join("state.json"), b"{").unwrap();
    } });
    states.push(State { name: "fresh", saved: same(), spoil: |shop| {
        crate::trail::folder(&shop.stick).unwrap();
        fs::remove_dir_all(shop.record()).unwrap();
    } });
    for State { name, saved, spoil } in &states {
        let reset = || {
            FUSE.set(None);
            put(saved, &shop);
            spoil(&shop);
        };
        let mend = || update::mend(&serde_json::from_value(json!({"destination": shop.stick, "record": shop.record()})).unwrap());
        let whole = ["whole", "damaged", "fresh"].contains(name);
        let run = || if whole { shop.run(true) } else { mend() };
        let after = || mend().and_then(|_| shop.run(true));
        table(&Case { name, fresh: whole, root: &shop.root, stick: &shop.stick, reset: &reset, run: &run, after: &after }, kinds, score);
    }
    hand::plain(false);
}

fn only_plain(place: &Path) -> bool {
    let [one, two] = ["one", "two"].map(|name| place.join(name));
    fs::write(&one, b"one").unwrap();
    hand::trial(None);
    let done = hand::moved(Who::Aside, &one, &two).unwrap();
    assert!(done);
    let _ = rustix::fs::renameat_with(rustix::fs::CWD, &two, rustix::fs::CWD, &one, rustix::fs::RenameFlags::NOREPLACE);
    let moved = one.exists();
    let _ = (fs::remove_file(&one), fs::remove_file(&two));
    !moved
}

fn others(place: Option<&Path>, kinds: &[Strange], plain: bool, score: &mut Score) {
    hand::plain(plain);
    let mut shop = standard(3);
    if let Some(place) = place {
        shop.stick = place.to_owned();
    }
    let empty = || {
        if !fs::symlink_metadata(&shop.stick).is_ok_and(|meta| meta.is_dir()) {
            let _ = fs::remove_file(&shop.stick);
        }
        wipe(&shop.stick);
    };
    let check = || {
        let root = fs::File::open(&shop.stick)?;
        crate::format::try_file(&root)?;
        crate::device::empty_except(&root, &[]).map(|()| Value::Null)
    };
    table(&Case { name: "check", fresh: true, root: &shop.root, stick: &shop.stick, reset: &empty, run: &check, after: &check }, kinds, score);
    let mut order = shop.order();
    order.as_object_mut().unwrap().remove("record");
    let export = || crate::export(serde_json::from_value(order.clone()).unwrap(), false);
    if place.is_none() {
        table(&Case { name: "export", fresh: true, root: &shop.root, stick: &shop.stick, reset: &empty, run: &export, after: &|| Ok(Value::Null) }, kinds, score);
    }

    let tapes = || crate::tapes::run(&serde_json::from_value(json!({"destination": shop.stick, "folder": shop.root.join("Recordings"), "record": shop.record(), "go": true})).unwrap(), false);
    let tape = || {
        empty();
        for folder in [shop.root.join("Recordings"), shop.record()] {
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir(folder).unwrap();
        }
        fs::create_dir(shop.stick.join("PIONEER REC")).unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        wav(&shop.stick.join("PIONEER REC/REC001.WAV"), 5);
        fs::File::options().write(true).open(shop.stick.join("PIONEER REC/REC001.WAV")).unwrap().set_modified(old).unwrap();
        let part = shop.record().join(".nu-tape-1.part");
        fs::write(&part, b"half").unwrap();
        let look = hand::look(&part).unwrap();
        let note = json!({"node": [look.node.0, look.node.1], "born": look.born});
        fs::write(part.with_extension("note"), format!("{note}\n{}\n", &blake3::hash(b"half").to_hex()[..16])).unwrap();
    };
    let ran = || Ok(tapes());
    table(&Case { name: "tapes", fresh: true, root: &shop.root, stick: &shop.stick, reset: &tape, run: &ran, after: &ran }, kinds, score);
    hand::plain(false);
}

fn told(title: &str, score: &Score) -> Vec<Who> {
    let missed = CALLERS.iter().copied().filter(|who| !score.met.contains(who)).collect::<Vec<_>>();
    println!("{title}: {} strikes, not met: {missed:?}", score.count);
    missed
}

const KINDS: [Strange; 4] = [Strange::Other, Strange::Empty, Strange::Folder, Strange::Link];
const MORE: [Strange; 5] = [Strange::Other, Strange::Empty, Strange::Folder, Strange::Link, Strange::Beside];

fn all(plain: bool) {
    let mut score = Score::default();
    update(None, &KINDS, plain, &mut score);
    others(None, &KINDS, plain, &mut score);
    let missed = told(&format!("plain {plain}"), &score);
    assert_eq!(missed, if plain { vec![Who::Park, Who::Parked, Who::Pair, Who::Sheet, Who::Copy] } else { vec![Who::Holder, Who::Pair, Who::Sheet, Who::Copy] });
    assert!(score.faults.is_empty(), "{} of {}\n{}", score.faults.len(), score.count, score.faults.join("\n"));
}

#[test]
fn recovery_keeps_private_empty_files_even_if_the_marker_was_replaced() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    for plain in [false, true] {
        hand::plain(plain);
        for replace in [false, true] {
            let shop = Shop::new(0);
            let folder = &shop.root;
            let path = folder.join("open");
            let put = |file: &Path| {
                assert!(Strange::Empty.put(file, ""));
                fs::set_permissions(file, fs::Permissions::from_mode(0o600)).unwrap();
            };
            if replace {
                crate::ledger::open(folder).unwrap();
                let mut replaced = false;
                hand::trial(Some(Box::new(move |who, when, file| {
                    if !replaced && who == Who::Marker && when == Moment::Seen && file.file_name().is_some_and(|name| name == "open") {
                        replaced = true;
                        put(file);
                    }
                    Ok(())
                })));
            } else {
                put(&path);
                crate::ledger::close(folder, false).unwrap();
                assert!(path.exists());
            }
            crate::ledger::close(folder, true).unwrap();
            hand::trial(None);
            let kept = Strange::Empty.found(folder, "").unwrap();
            assert_eq!(fs::metadata(&kept).unwrap().mode() & 0o777, 0o600);
            assert!(!path.exists());
            assert_eq!(hand::renamed(), vec![kept.clone()]);
            crate::ledger::open(folder).unwrap();
            crate::ledger::close(folder, true).unwrap();
            assert!(!path.exists() && kept.exists());
        }
        hand::plain(false);
    }
}

#[test]
fn nothing_strange_goes_at_any_step() {
    all(false);
}

#[test]
fn nothing_strange_goes_at_any_step_on_a_drive_without_safe_moves() {
    all(true);
}

#[test]
fn nothing_strange_goes_on_the_formats_of_real_sticks() {
    let Some(places) = std::env::var_os("NU_HANDS_VOLUMES") else { return };
    let faults = std::thread::scope(|scope| {
        let work = std::env::split_paths(&places).map(|place| {
            scope.spawn(move || {
                let mut score = Score { short: true, ..Score::default() };
                update(Some(&place), &MORE, false, &mut score);
                others(Some(&place), &MORE, false, &mut score);
                wipe(&place);
                told(&place.display().to_string(), &score);
                score.faults
            })
        });
        work.collect::<Vec<_>>().into_iter().flat_map(|work| work.join().unwrap()).collect::<Vec<_>>()
    });
    assert!(faults.is_empty(), "{}\n{}", faults.len(), faults.join("\n"));
}
