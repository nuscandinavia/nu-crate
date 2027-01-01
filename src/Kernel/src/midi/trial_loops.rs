use super::borrow::*;
use super::plan::{spell, Control, Goal, Kind, Plan};
use std::collections::BTreeMap;
use std::path::PathBuf;

const HAND: [&str; 4] = ["loop.in", "loop.out", "loop.out.exit", "loop.in.out"];

fn bare(control: &Control) -> String {
    let text = spell(&control.goal);
    match control.goal {
        Goal::Do(..) => text.rsplit_once('.').filter(|(_, deck)| *deck == "active" || deck.parse::<u8>().is_ok()).map_or(text.clone(), |(name, _)| name.into()),
        Goal::Layer(_) => text,
    }
}

fn files() -> Vec<PathBuf> {
    let stores = Stores::usual();
    let mut paths: Vec<PathBuf> = [stores.rekordbox, stores.djay].into_iter().flatten()
        .flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())).filter(|path| theirs(path)).collect();
    paths.sort();
    paths
}

fn swap(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let (mut out, from) = (bytes.to_vec(), from.as_bytes());
    let mut at = 0;
    while at + from.len() <= out.len() {
        if &out[at..at + from.len()] == from {
            out[at..at + from.len()].copy_from_slice(to.as_bytes());
        }
        at += 1;
    }
    out
}

fn read(path: &std::path::Path, bytes: &[u8]) -> Option<Borrowed> {
    if path.to_string_lossy().ends_with(".csv") { rekordbox(bytes, None) } else { djay(bytes, &path.file_stem()?.to_string_lossy()) }
}

#[test]
fn both_words_are_read_and_give_way() {
    let sheet = "@file,1,Test Box 5\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\n\
        LoopIn,LoopIn,Button,9010,0,1,,,9010,0,1,,,,Loop in\nLoopIn+Shift,LoopIn+Shift,Button,904C,0,1,,,,,,,,,Loop in adjust\n\
        4BeatLoopLongPress,LoopIn+LongPress,Button,9014,0,1,,,,,,,,,4 beat\nLoopOut,LoopOut,Button,9011,0,1,,,9011,0,1,,,,Loop out\n\
        LoopOut,LoopOut,Button,900B,0,1,,,,,,,,,Shared\nPlayPause,PlayPause,Button,900B,0,1,,,900B,0,1,,,Fast,Play\nReloopExit,ReloopExit,Button,904D,0,1,,,,,,,,,Exit\n";
    let made = rekordbox(sheet.as_bytes(), None).unwrap();
    let told: Vec<String> = made.plan.controls.iter().map(|c| format!("{} = {}", c.on.write(), spell(&c.goal))).collect();
    assert_eq!(told, [
        "note 1 20 = loop.beats.4.1", "note 2 20 = loop.beats.4.2", "note 1 11 = play.1", "note 2 11 = play.2", "note 1 77 = reloop.1", "note 2 77 = reloop.2",
        "note 1 16 = loop.in.1", "note 2 16 = loop.in.2", "note 1 17 = loop.out.1", "note 2 17 = loop.out.2",
    ]);
    assert_eq!(made.elsewhere, 2);
    assert!(made.plan.controls.iter().filter(|c| HAND.contains(&bare(c).as_str())).all(|c| !c.dark && c.light.is_none() && c.kind == Kind::Button));

    let row = |path: &str, number: u8, more: &str| format!("<dict><key>keyPath</key><string>turntable1.{path}</string><key>midiMessageType</key><integer>1</integer><key>midiChannel</key><integer>0</integer><key>midiData</key><integer>{number}</integer>{more}</dict>");
    let rows = [
        row("loopInOrMoveInPoint", 1, "<key>buttonMode</key><string>hold</string>"), row("loopOutOrMoveOutPoint", 2, ""), row("loopOutOrDouble", 3, ""), row("loopOutAndReloopOrUnloop", 4, ""),
        row("loopInOut", 5, ""), row("reloop", 6, ""), row("loopIn", 7, ""), row("playPause", 7, ""), row("cancelLoopIn", 8, ""),
    ].concat();
    let list = format!("<plist><dict><key>endpointName</key><string>Test Box 6</string><key>controls</key><array>{rows}</array></dict></plist>");
    let made = djay(list.as_bytes(), "Test Box 6").unwrap();
    let told: Vec<String> = made.plan.controls.iter().map(|c| format!("{} = {}", c.on.write(), spell(&c.goal))).collect();
    assert_eq!(told, [
        "note 1 7 = play.1", "note 1 1 = loop.in.1", "note 1 2 = loop.out.1", "note 1 3 = loop.out.1", "note 1 4 = loop.out.exit.1", "note 1 5 = loop.in.out.1", "note 1 6 = reloop.1",
    ]);
    assert!(made.plan.controls.iter().all(|c| c.kind == Kind::Button));
    assert_eq!((made.unknown, made.elsewhere), (1, 1));
}

#[test]
fn nothing_else_moved_in_the_installed_layouts() {
    let paths = files();
    if paths.is_empty() {
        return eprintln!("rekordbox and djay are not installed here, comparison skipped");
    }
    let (mut makers, mut stuck, mut shared, mut added) = (BTreeMap::<(&str, String), Vec<String>>::new(), vec![], vec![], 0);
    for path in &paths {
        let bytes = slurp(path).unwrap();
        let Some(new) = read(path, &bytes) else { continue };
        let old = [("LoopIn,", "LoopQq,"), ("LoopOut,", "LoopQqq,"), (".loopIn", ".loopQq"), (".loopOut", ".loopQqq"), (".reloop", ".reqqop")].iter().fold(bytes, |bytes, (from, to)| swap(&bytes, from, to));
        let old = read(path, &old).unwrap();
        let name = path.file_name().unwrap().to_string_lossy().split('.').next().unwrap().to_string();
        let (kept, fresh) = new.plan.controls.split_at(old.plan.controls.len());
        assert_eq!(kept, old.plan.controls, "{name}");
        assert!(fresh.iter().all(|c| HAND.contains(&bare(c).as_str()) || bare(c) == "reloop"), "{name}");
        assert!(new.unknown <= old.unknown && new.elsewhere >= old.elsewhere, "{name}");
        assert_eq!(Plan::read(new.plan.write().as_bytes()).unwrap().controls, new.plan.controls, "{name}");
        added += fresh.len();
        if new.elsewhere > old.elsewhere {
            shared.push(format!("{name} {}", new.elsewhere - old.elsewhere));
        }
        let has = |words: &[&str]| new.plan.controls.iter().any(|c| words.contains(&bare(c).as_str()));
        let (start, end) = (has(&["loop.in", "loop.in.out"]), has(&["loop.out", "loop.out.exit", "loop.in.out"]));
        if !start && !end {
            continue;
        }
        let from = if path.to_string_lossy().ends_with(".csv") { REKORDBOX } else { DJAY };
        let maker = if from == REKORDBOX { "AlphaTheta and Pioneer DJ".into() } else { name.split(' ').next().unwrap().to_string() };
        let wheel = if has(&["jog", "jog.bend", "jog.search"]) { "" } else { " (no wheel)" };
        let half = if start && end { "" } else if start { " (only In)" } else { " (only Out)" };
        makers.entry((from, maker)).or_default().push(format!("{name}{half}{wheel}"));
        if !has(&["loop", "reloop", "loop.out.exit", "loop.in.out"]) {
            stuck.push(name);
        }
    }
    println!("{} files, {added} controls added", paths.len());
    for ((from, maker), names) in &makers {
        println!("{from} {maker} {}: {}", names.len(), names.join(", "));
    }
    println!("without a button that leaves the loop {}: {}", stuck.len(), stuck.join(", "));
    println!("shares its button with another function, which stays {}: {}", shared.len(), shared.join(", "));
}
