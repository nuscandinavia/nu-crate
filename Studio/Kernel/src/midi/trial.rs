use super::borrow::*;
use super::plan::{goal, label, spell, Goal, Key, Kind, Plan, Shape, Steps};
use std::collections::{BTreeMap, HashMap};

const SHEET: &str = "\u{feff}@file,1,Test Box 2\r\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\r\n,,,,,,,,,,,,,,\r\n\
PlayPause,PlayPause,Button,900B,0,1,,,900B,0,1,,,Fast,Play\r\n\
#Cue,Cue,Button,900C,0,1,,,,,,,,,off\r\n\
JumpToTrackStart,Cue+Shift,Button,9048,0,1,,,,,,,,,start\r\n\
Load,Load,Button,,9646,9647,,,,,,,,,Load\r\n\
TempoSlider,TempoSlider,KnobSliderHiRes,B000,0,1,,,,,,,,Fast,Tempo\r\n\
EQHigh,EQHigh,KnobSlider,B007,0,1,,,,,,,,,High\r\n\
Gain,Gain,KnobSliderHiRes,B005,0,1,,,,,,,,,Gain\r\n\
Browse,Browse,Rotary,B640,,,,,,,,,,,Browse\r\n\
SamplerVolume,SamplerVolume,KnobSlider,B025,0,1,,,,,,,,,Uses the low half of 5\r\n\
JogPitchBend,JogRotate,JogRotate,B021,0,1,,,,,,,,RO,Bend\r\n\
JogScratch,JogRotate,JogRotate,B021,0,1,,,,,,,,RO,Scratch\r\n\
PAD3_HotCue,PAD3,Pad,9702,0,2,,,9702,0,2,,,Fast,Cue\r\n\
PAD3_HotCue+Shift,PAD3+Shift,Pad,9802,0,2,,,,,,,,Fast,Clear\r\n\
PAD6_BeatLoop,PAD6,Pad,9765,0,2,,,,,,,,Fast,Half\r\n\
PAD4_BeatJump,PAD4,Pad,9723,0,2,,,,,,,,Fast,Two forward\r\n\
Parameter1Left_HotCue,CuePrev,Button,9051,0,1,,,,,,,,,Call Memory Cue (<)\r\n\
Parameter1Right_HotCue,CueNext,Button,9053,0,1,,,,,,,,,No function assigned here\r\n\
CFXParameterCH2,CFX2,KnobSliderHiRes,B618,,,,,,,,,,Fast,Filter\r\n\
LoadedIndicator,,Indicator,,,,,,9F00,0,1,,,,Out only\r\n\
Sing,Sing,Button,9060,0,1,,,,,,,,,Unknown\r\n";

const SMALL_LIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>endpointName</key><array><string>TEST BOX &amp; 2</string><string>BOX&#x32;</string></array>
<key>USBID</key><real>305419896</real>
<!-- <key>none</key> -->
<key>controls</key><array>
<dict><key>headingTitle</key><string>Shift</string></dict>
<dict><key>keyPath</key><string>application.modifier</string><key>midiChannel</key><integer>15</integer><key>midiData</key><integer>8</integer><key>midiMessageType</key><integer>1</integer></dict>
ROWS
</array></dict></plist>"#;

fn row(path: &str, kind: u8, channel: u8, number: u8, more: &str) -> String {
    format!("<dict><key>keyPath</key><string>{path}</string><key>midiMessageType</key><integer>{kind}</integer><key>midiChannel</key><integer>{channel}</integer><key>midiData</key><integer>{number}</integer>{more}</dict>\n")
}

fn list() -> String {
    let word = |key: &str, value: &str| format!("<key>{key}</key><string>{value}</string>");
    let rows = [
        row("turntable1.playPause", 1, 2, 10, "<key>output</key><dict><key>midiMinValue</key><real>1</real></dict>"),
        row("turntable1.gotoZero", 1, 2, 9, "<key>modifier</key><true/>"),
        row("turntable1.speed", 3, 2, 31, "<key>flipped</key><true/>"),
        row("turntable2.speed", 3, 3, 31, ""),
        row("turntable1.autoLoopDurationRotary", 3, 2, 32, &word("controlType", "rotary")),
        row("turntable1.scratchingMove", 3, 2, 77, &(word("controlType", "rotary-absolute") + "<key>rotarySensitivity</key><real>20</real>")),
        row("turntable1.cueOrJumpIfAlreadySet3", 1, 2, 17, &word("condition", "padMode1 == 11 &amp;&amp; (GlobalOther != 3)")),
        row("turntable1.cueOrJumpIfAlreadySet4", 1, 2, 18, &word("condition", "padMode1 == 11")),
        row("turntable1.autoLoop05BeatInterval", 1, 2, 17, &word("condition", "padMode1 == 7")),
        row("turntable1.clearCuePoint3", 1, 2, 17, &(word("condition", "padMode1 == 11") + "<key>modifier</key><true/>")),
        row("turntable1.skipForward4Beats", 1, 2, 40, &word("condition", "shiftHeld == 1")),
        row("turntable1.playPause", 1, 2, 41, &word("condition", "what is this")),
        row("turntable1.key", 1, 2, 42, &word("condition", "modifier1 == 7 AND modifier5==true")),
        row("turntable1.key", 1, 2, 43, &word("condition", "modifier1 == 7")),
        row("turntable1.sing", 1, 2, 43, &word("condition", "modifier1 == 8")),
        row("turntable1.fx1WetDryValue", 3, 4, 4, ""),
        row("turntable2.fx1WetDryValue", 3, 4, 4, ""),
        row("turntable1.bpmSync", 1, 2, 50, &word("buttonMode", "on")),
        row("turntable1.bpmSync", 1, 2, 51, &word("buttonMode", "off")),
        row("musicLibrary.libraryRotary", 3, 15, 5, &(word("controlType", "rotary") + "<key>flipped</key><true/>")),
        row("mixer.lineVolume2", 3, 1, 14, ""),
        row("mixer.crossfade", 6, 15, 0, ""),
        row("sampler.sing", 1, 0, 1, ""),
        row("turntable1", 1, 0, 2, ""),
    ];
    SMALL_LIST.replace("ROWS", &rows.concat())
}

fn told(plan: &Plan) -> Vec<String> {
    plan.controls.iter().map(|c| {
        let extra = [c.layer.as_deref().map(|l| format!(" {l}")), c.invert.then(|| " reversed".into()), (c.kind == Kind::Jog).then(|| format!(" {}", c.turn))];
        format!("{} = {}{}", c.on.write(), spell(&c.goal), extra.into_iter().flatten().collect::<String>())
    }).collect()
}

#[test]
fn a_rekordbox_sheet_is_read() {
    let made = rekordbox(SHEET.as_bytes(), Some(900.0)).unwrap();
    assert_eq!((made.plan.name.as_str(), made.unknown, made.elsewhere), ("Test Box 2", 6, 0), "{:#?}", told(&made.plan));
    assert_eq!(told(&made.plan), [
        "note 1 11 = play.1", "note 2 11 = play.2", "note 1 72 = start.1", "note 2 72 = start.2", "note 7 70 = load.1", "note 7 71 = load.2",
        "cc 1 0+32 = tempo.1", "cc 2 0+32 = tempo.2", "cc 1 7 = high.1", "cc 2 7 = high.2", "cc 1 5 = trim.1", "cc 2 5 = trim.2", "cc 7 64 = browse",
        "cc 1 33 = jog.1 900", "cc 2 33 = jog.2 900", "note 8 2 = hotcue.c.1", "note 10 2 = hotcue.c.2", "note 9 2 = hotcue.clear.c.1", "note 11 2 = hotcue.clear.c.2",
        "note 8 101 = loop.beats.half.1", "note 10 101 = loop.beats.half.2", "note 8 35 = jump.forward.beats.2.1", "note 10 35 = jump.forward.beats.2.2",
        "note 1 81 = memory.previous.1", "note 2 81 = memory.previous.2", "cc 7 24+56 = filter.2",
    ]);
    let play = &made.plan.controls[0];
    assert!(!play.dark && play.light.is_none());
    assert_eq!(Plan::read(made.plan.write().as_bytes()).unwrap(), made.plan);
}

#[test]
fn a_djay_list_is_read() {
    let made = djay(list().as_bytes(), "Test Box").unwrap();
    assert_eq!(told(&made.plan), [
        "note 16 8 = layer.shift", "note 3 10 = play.1", "note 3 9 = start.1 shift", "cc 3 31+63 = tempo.1 reversed", "cc 4 31+63 = tempo.2", "cc 3 32 = loop.size.1",
        "cc 3 77 = jog.1 720", "note 3 17 = hotcue.c.1", "note 3 18 = hotcue.d.1", "note 3 17 = hotcue.clear.c.1 shift", "note 3 40 = jump.forward.beats.4.1 shift",
        "cc 5 4+36 = effect.amount.active", "note 3 50 = sync.1", "note 3 51 = sync.1", "cc 16 5 = browse", "cc 2 14+46 = fader.2", "bend 16 = crossfader", "note 3 42 = keylock.1",
    ]);
    assert_eq!((made.unknown, made.elsewhere), (2, 3));
    assert_eq!(made.plan.matches, ["TEST BOX & 2", "BOX2"]);
    let light = made.plan.controls[1].light.as_ref().unwrap();
    assert_eq!((light.on, light.off), (127, 1));
    let kind = |n: usize| made.plan.controls[n].kind;
    assert_eq!((kind(12), kind(13)), (Kind::On, Kind::Off));
    assert_eq!(Plan::read(made.plan.write().as_bytes()).unwrap(), made.plan);
}

#[test]
fn stem_buttons_are_borrowed() {
    let head = &SHEET[..SHEET.find("PlayPause").unwrap()];
    let rows = "ActivePartVocal,Pad1,Pad,9010,7,9,,,9010,7,9,,,Fast,a\r\nActivePartInst,Pad2,Pad,9011,7,9,,,,,,,,,b\r\nPartIsolator,X,Button,9039,0,1,,,9039,0,1,,,,c\r\n\
        PartIsolatorInst,EQMid,KnobSliderHiRes,B00C,0,1,,,,,,,,,d\r\nFXPartSelectVocalOn,,Button,9714,,,,,9714,,,,,,e\r\nVocalPartInstDoubles,,Button,,9628,9629,,,,,,,,,f\r\n";
    let three = rekordbox(format!("{head}{rows}").as_bytes(), None).unwrap();
    assert_eq!(told(&three.plan), [
        "note 8 16 = stem.vocals.1", "note 10 16 = stem.vocals.2", "note 8 17 = stem.music.1", "note 10 17 = stem.music.2", "note 1 57 = stem.knobs", "note 2 57 = stem.knobs",
        "cc 1 12+44 = stem.knob.music.1", "cc 2 12+44 = stem.knob.music.2", "note 7 40 = stem.double.vocals.1", "note 7 41 = stem.double.vocals.2",
    ]);
    let four = rekordbox(format!("{head}{rows}ActivePartBass,Pad3,Pad,9012,7,9,,,,,,,,,g\r\n").as_bytes(), None).unwrap();
    assert!(told(&four.plan).contains(&"note 8 17 = stem.melody.1".to_string()));

    let word = |key: &str, value: &str| format!("<key>{key}</key><string>{value}</string>");
    let made = |rows: &[String]| told(&djay(SMALL_LIST.replace("ROWS", &rows.concat()).as_bytes(), "x").unwrap().plan);
    let on = |page: u8| word("condition", &format!("GlobalPadModeToReplaceWithNeuralMix == {page}"));
    let spare = made(&[
        row("turntable1.cueOrJumpIfAlreadySet1", 1, 7, 0, &word("condition", "GlobalPadModeToReplaceWithNeuralMix != 1")), row("turntable1.sing", 1, 7, 16, &word("condition", "GlobalPadModeToReplaceWithNeuralMix != 11")),
        row("turntable1.unmixerGenericChannel1Active", 1, 7, 0, &on(1)), row("turntable1.unmixerGenericChannel1Active", 1, 7, 16, &on(11)),
        row("turntable1.unmixerGenericChannel4SoloExclusive", 1, 7, 23, &on(11)), row("turntable1.unmixerGenericChannel1ScheduleActive", 1, 7, 17, &on(11)), row("turntable1.padModeUnmixer", 1, 0, 5, &on(11)),
    ]);
    assert_eq!(spare, ["note 16 8 = layer.shift", "note 8 1 = hotcue.a.1", "note 8 16 = stem.vocals.1", "note 8 23 = stem.solo.drums.1"].map(|text| text.replace("note 8 1 ", "note 8 0 ")));
    let paged = made(&[
        row("turntable2.cueOrJumpIfAlreadySet1", 1, 4, 20, &word("condition", "padMode1 == 0")), row("turntable2.padModeUnmixer", 1, 4, 7, &on(8)),
        row("turntable2.unmixerGenericChannel1Active", 1, 4, 20, &word("condition", "padMode1 == 7 &amp;&amp; GlobalPadModeToReplaceWithNeuralMix == 8")),
        row("turntable2.unmixerFourTrackChannel4Solo", 1, 4, 24, &word("condition", "padMode1 == 0")),
    ]);
    assert_eq!(paged, ["note 16 8 = layer.shift", "note 5 20 = hotcue.a.2", "note 5 24 = stem.solo.vocals.2"]);
    let paged = made(&[
        row("turntable2.cueOrJumpIfAlreadySet1", 1, 4, 20, &word("condition", "padMode1 == 0")), row("turntable2.padModeUnmixer", 1, 4, 7, &on(8)),
        row("turntable2.unmixerGenericChannel1Active", 1, 4, 20, &word("condition", "padMode1 == 7 &amp;&amp; GlobalPadModeToReplaceWithNeuralMix == 8")),
    ]);
    assert_eq!(paged, ["note 16 8 = layer.shift", "note 5 20 = hotcue.a.2", "note 5 7 = layer.stems-2", "note 5 20 = stem.vocals.2 stems-2"]);
}

#[test]
fn reverse_controls_are_read() {
    let sheet = "@file,1,Test Lever\r\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\r\n\
SlipReverse,Censor,Button,9015,0,1,,,9015,0,1,,,Fast,SLIP Reverse\r\n\
Reverse,Censor+Shift,Button,9038,0,1,,,9038,0,1,,,Fast,Reverse\r\n";
    let made = rekordbox(sheet.as_bytes(), None).unwrap();
    assert_eq!(told(&made.plan), ["note 1 21 = slip.reverse.1", "note 2 21 = slip.reverse.2", "note 1 56 = reverse.1", "note 2 56 = reverse.2"]);
    assert!(made.plan.controls.iter().all(|c| c.kind == Kind::Button && !c.dark && c.light.is_none()));
    let lever = "@file,1,Test Lever\r\n#name,function,type,input,deck1,deck2,deck3,deck4,output,deck1,deck2,deck3,deck4,option,comment\r\n\
DirectionSlipRev,SlipReverse,Button,9015,0,1,,,,,,,,Dual,SLIP Reverse (momentary)\r\n\
DirectionFwdRev,DirectionFwdRev,Button,9038,0,1,,,,,,,,Dual,Reverse On/Off\r\n\
ReverseIndicator,ReverseIndicator,Indicator,,,,,,9039,0,1,,,Blink=250,Indicator\r\n";
    let made = rekordbox(lever.as_bytes(), None).unwrap();
    assert_eq!(told(&made.plan), ["note 1 21 = slip.reverse.1", "note 2 21 = slip.reverse.2", "note 1 56 = reverse.1", "note 2 56 = reverse.2"]);
    let [slip, _, back, other] = &made.plan.controls[..] else { panic!() };
    assert_eq!((slip.kind, back.kind), (Kind::Button, Kind::Hold));
    assert_eq!([back, other].map(|c| c.light.as_ref().unwrap().to.write()), ["note 1 57", "note 2 57"]);
    let hold = "<key>buttonMode</key><string>hold</string>";
    let rows = [row("turntable1.reverse", 1, 0, 1, ""), row("turntable2.reverse", 1, 0, 2, hold), row("turntable1.censor", 1, 0, 3, ""), row("turntable2.censor", 1, 0, 4, hold)];
    let made = djay(SMALL_LIST.replace("ROWS", &rows.concat()).as_bytes(), "Test Lever").unwrap();
    assert_eq!(told(&made.plan)[1..], ["note 1 1 = reverse.1", "note 1 2 = reverse.2", "note 1 3 = slip.reverse.1", "note 1 4 = slip.reverse.2"]);
    assert_eq!(made.plan.controls[1..].iter().map(|c| c.kind).collect::<Vec<_>>(), [Kind::Button, Kind::Hold, Kind::Button, Kind::Button]);
}

#[test]
fn damaged_profiles_are_left_alone() {
    let (sheet, list) = (SHEET.as_bytes(), list());
    for cut in 0..sheet.len() {
        rekordbox(&sheet[..cut], None);
    }
    for cut in (0..list.len() - 30).step_by(7) {
        assert!(djay(&list.as_bytes()[..cut], "x").is_none(), "{cut}");
    }
    for text in ["", "\0\0\0", "bplist00", "<plist>", "<plist><dict>", "<plist><array/></plist>", "a,b,c", "@file,1,X", "<plist><dict><key>controls</key><string>a</string></dict></plist>"] {
        assert!(djay(text.as_bytes(), "x").is_none() && rekordbox(text.as_bytes(), None).is_none(), "{text}");
    }
    assert!(djay(("<plist>".to_string() + &"<array>".repeat(100_000)).as_bytes(), "x").is_none());
    let mut seed = 11u32;
    let mut packed = b"bplist00\xa2\x01\x02\xd1\x03\x04\x10\x07\x53abc\x23\x40\x09\0\0\0\0\0\0\x08\x0b\x0e\x10\x14\0\0\0\0\0\0\x01\x01\0\0\0\0\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x1d".to_vec();
    for _ in 0..20_000 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let at = 8 + (seed >> 8) as usize % (packed.len() - 8);
        let old = std::mem::replace(&mut packed[at], (seed >> 24) as u8);
        assert!(djay(&packed, "x").is_none());
        if seed & 3 != 0 {
            packed[at] = old;
        }
    }
    let folder = std::env::temp_dir().join(format!("nu-midi-lend-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut stores = Stores::new(Some(folder.join("none")), Some(folder.join("none")));
    assert!(stores.meet("Test Box 2", 0).is_empty());
    let (a, b) = (folder.join("a"), folder.join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(a.join("Test Box 2.midi.csv"), SHEET).unwrap();
    std::fs::write(a.join("Broken.midi.csv"), "@file,1,Test Box 3\n#na").unwrap();
    std::fs::write(b.join("index.plist"), "<plist><array><dict><key>name</key><string>Test Box</string><key>endpointNames</key><array><string>Other name</string></array><key>USBIDs</key><array><integer>305419896</integer></array></dict>\
        <dict><key>name</key><string>../a/Gone</string></dict><dict><key>name</key><string>Gone</string><key>endpointNames</key><array><string>Test Box 9</string></array></dict></array></plist>").unwrap();
    std::fs::write(b.join("Test Box.djayMidiMapping"), &list).unwrap();
    let mut stores = Stores::new(Some(a), Some(b));
    let ids = |lent: Vec<Lent>| lent.into_iter().map(|lent| lent.id).collect::<Vec<_>>();
    assert_eq!(ids(stores.meet("Test Box 2 MIDI 1", 0)), ["rekordbox-test-box-2"]);
    let both = stores.meet("Test Box 2", 305419896);
    assert_eq!(both.iter().map(|lent| lent.made.plan.name.as_str()).collect::<Vec<_>>(), ["Test Box 2 (rekordbox)", "Test Box (djay)"]);
    assert_eq!(ids(stores.meet("USB thing", 305419896)), ["djay-test-box"]);
    for name in ["Test Box 3", "Test Box 9", "Test Box 22", "Test Box", ""] {
        assert!(stores.meet(name, 0).is_empty(), "{name}");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

pub fn installed() -> Vec<Lent> {
    let mut stores = Stores::usual();
    let cards = stores.cards().to_vec();
    cards.iter().filter_map(|card| stores.fetch(card, None)).collect()
}

fn spot(key: Key) -> Key {
    if let Key::Fine(c, high, _) = key { Key::Cc(c, high) } else { key }
}

fn bare(goal: &Goal) -> String {
    let text = spell(goal);
    text.rsplit_once('.').filter(|(_, deck)| goal != &Goal::Layer("shift".into()) && (*deck == "active" || deck.len() == 1) && !text.starts_with("headphone.m")).map_or(text.clone(), |(name, _)| name.into())
}

#[test]
fn the_installed_profiles_agree() {
    let mut stores = Stores::usual();
    if stores.rekordbox.is_none() || stores.djay.is_none() {
        return eprintln!("rekordbox or djay is not installed here, comparison skipped");
    }
    let start = std::time::Instant::now();
    let cards = stores.cards().to_vec();
    println!("both indexes read in {:.1} ms, {} rekordbox, {} djay", start.elapsed().as_secs_f64() * 1e3, cards.iter().filter(|c| c.from == REKORDBOX).count(), cards.iter().filter(|c| c.from == DJAY).count());
    let mut times = vec![];
    let mut lent: BTreeMap<String, Lent> = BTreeMap::new();
    for card in &cards {
        let start = std::time::Instant::now();
        if let Some(one) = stores.fetch(card, None) {
            assert!(lent.insert(one.id.clone(), one).is_none(), "{}", card.id);
        }
        times.push(start.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    println!("one profile: middle {:.2} ms, worst {:.2} ms", times[times.len() / 2], times[times.len() - 1]);
    let count = |from: &str| lent.values().filter(|one| one.from == from).count();
    println!("usable: {} rekordbox, {} djay", count(REKORDBOX), count(DJAY));
    for from in [REKORDBOX, DJAY] {
        let sum = |part: fn(&Lent) -> usize| lent.values().filter(|one| one.from == from).map(part).sum::<usize>();
        println!("{from}: {} controls, {} of unknown functions, {} on other pages or settings", sum(|l| l.made.plan.controls.len()), sum(|l| l.made.unknown), sum(|l| l.made.elsewhere));
    }

    let mut pairs: BTreeMap<String, (bool, String)> = BTreeMap::new();
    for one in lent.values().filter(|one| one.from == REKORDBOX) {
        let name = &one.made.plan.matches[0];
        let Some(other) = stores.meet(name, 0).into_iter().find(|other| other.from == DJAY) else { continue };
        let exact = other.made.plan.matches.iter().any(|n| n.eq_ignore_ascii_case(name));
        let place = pairs.entry(other.id).or_insert((exact, one.id.clone()));
        if exact && !place.0 {
            *place = (exact, one.id.clone());
        }
    }
    let (mut both, mut same, mut turned, mut only) = (0, 0, 0, (0, 0));
    let mut causes: HashMap<(String, String), usize> = HashMap::new();
    let mut parts = vec![];
    for (theirs, (_, ours)) in &pairs {
        let (a, b) = (&lent[ours].made.plan, &lent[theirs].made.plan);
        let find = |plan: &Plan, key: Key| plan.controls.iter().filter(|c| spot(c.on) == key).min_by_key(|c| c.layer.is_some()).cloned();
        let (mut near, mut hit) = (0, 0);
        for control in &a.controls {
            let Some(other) = find(b, spot(control.on)) else {
                only.0 += 1;
                continue;
            };
            near += 1;
            if other.goal == control.goal {
                hit += 1;
                turned += usize::from((other.invert, other.steps) != (control.invert, control.steps));
                if (other.invert, other.steps) != (control.invert, control.steps) { println!("  turned differently: {ours} {} {:?}/{:?} {:?}/{:?}", spell(&control.goal), control.steps, control.invert, other.steps, other.invert); }
            } else {
                *causes.entry((bare(&control.goal), bare(&other.goal))).or_default() += 1;
            }
        }
        only.1 += b.controls.iter().filter(|c| c.layer.is_none() && find(a, spot(c.on)).is_none()).count();
        (both, same) = (both + near, same + hit);
        if near > 0 {
            parts.push((hit * 100 / near, near, ours.clone()));
        }
    }
    parts.sort();
    println!("{} controllers in both, {both} messages mapped by both, {same} to the same command: {:.1}%, {turned} of them turned the other way", pairs.len(), same as f64 * 100.0 / both as f64);
    println!("only in ours from rekordbox {}, only from djay {}", only.0, only.1);
    println!("lowest: {:?}", &parts[..parts.len().min(8)]);
    let mut causes: Vec<_> = causes.into_iter().collect();
    causes.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    for ((a, b), n) in causes.iter().take(24) {
        println!("  {n:4} rekordbox {a}, djay {b}");
    }
    assert!(same * 100 >= both * 85);

    let basics: Vec<(&str, Vec<&str>)> = [
        ("play", "play"), ("cue", "cue"), ("sync", "sync"), ("tempo", "tempo"), ("jog", "jog|jog.bend"), ("fader", "fader"), ("crossfader", "crossfader"), ("high", "high"), ("mid", "mid"),
        ("low", "low"), ("filter", "filter"), ("load", "load"), ("browse", "browse|browse.up"), ("hot cues 1-8", "hotcue"), ("loop", "loop|loop.beats.4|reloop"),
    ].iter().map(|(name, list)| (*name, list.split('|').collect())).collect();
    for from in [REKORDBOX, DJAY] {
        let decks: Vec<&Lent> = lent.values().filter(|one| one.from == from).filter(|one| (1..=2).all(|deck| one.made.plan.controls.iter().any(|c| spell(&c.goal) == format!("play.{deck}")))).collect();
        let has = |one: &Lent, words: &[&str]| {
            (1..=2).all(|deck| {
                let any = |word: &str| goal(&format!("{word}.{deck}")).or_else(|| goal(word)).is_some_and(|goal| one.made.plan.controls.iter().any(|c| c.goal == goal));
                if words[0] == "hotcue" { "abcdefgh".chars().all(|l| any(&format!("hotcue.{l}"))) } else { words.iter().any(|word| any(word)) }
            })
        };
        let line: Vec<String> = basics.iter().map(|(name, words)| format!("{name} {}", decks.iter().filter(|one| has(one, words)).count())).collect();
        let whole = decks.iter().filter(|one| basics.iter().all(|(_, words)| has(one, words))).count();
        let most = decks.iter().filter(|one| basics.iter().filter(|(_, words)| has(one, words)).count() >= 12).count();
        println!("{from}: {} profiles with two decks, {whole} have all 15 basics, {most} have at least 12: {}", decks.len(), line.join(", "));
    }
    let parts = |one: &Lent| ["vocals", "melody", "music", "bass", "drums", "solo", "level", "fx", "double", "knob", "instrumental", "acapella"].iter()
        .filter(|word| one.made.plan.controls.iter().any(|c| spell(&c.goal).starts_with(&format!("stem.{word}")))).copied().collect::<Vec<_>>().join(" ");
    let mut lists: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for one in lent.values().filter(|one| one.made.plan.controls.iter().any(|c| spell(&c.goal).starts_with("stem."))) {
        let page = one.made.plan.controls.iter().any(|c| spell(&c.goal).starts_with("layer.stems"));
        lists.entry(format!("{} | {}{}", one.from, parts(one), if page { " | page" } else { "" })).or_default().push(&one.id);
    }
    for (what, list) in &lists {
        println!("stems, {what}: {} {list:?}", list.len());
    }
    everything_is_covered(&stores, &lent);
    for from in [REKORDBOX, DJAY] {
        for word in ["slip", "key.sync", "reverse", "slip.reverse"] {
            let on = |light: bool| {
                let has = |one: &Lent| one.made.plan.controls.iter().any(|c| spell(&c.goal).starts_with(&format!("{word}.")) && (!light || !c.dark));
                lent.iter().filter(|(_, one)| one.from == from).filter(|(_, one)| has(one)).map(|(id, _)| id.clone()).collect::<Vec<_>>()
            };
            println!("{from} {word}: {} with the control, {} with its lamp: {:?}", on(false).len(), on(true).len(), on(false));
            assert!(!on(true).is_empty());
        }
    }
    for id in ["rekordbox-ddj-400", "djay-pioneer-ddj-400", "djay-denon-dj-prime-go-plus"] {
        if let Some(one) = lent.get(id) {
            println!("{id}: {} controls, {} unknown, {} elsewhere", one.made.plan.controls.len(), one.made.unknown, one.made.elsewhere);
        }
    }
}

fn everything_is_covered(stores: &Stores, lent: &BTreeMap<String, Lent>) {
    let groups: [(&str, &str, &[&str]); 30] = [
        ("play", ".playPause|", &["play"]), ("cue", ".cuePositionOrJumpConsideringPlayState1|", &["cue"]), ("sync", ".bpmSync|", &["sync"]), ("tempo", ".speed|", &["tempo"]),
        ("jog, scratch", ".scratchingMove|", &["jog"]), ("jog, bend", ".pitchBendMove|.scratchingNoTouchMove|", &["jog.bend", "jog"]), ("jog touch", ".scratchingMode|", &["jog.touch"]),
        ("channel fader", "mixer.lineVolume", &["fader"]), ("crossfader", "mixer.crossfade|", &["crossfader"]), ("trim", ".gain|", &["trim"]), ("high", ".highEQ|", &["high"]),
        ("mid", ".midEQ|", &["mid"]), ("low", ".lowEQ|", &["low"]), ("filter", ".filter|", &["filter"]), ("load", "musicLibrary.load", &["load"]),
        ("browse knob", "ibraryRotary|", &["browse"]), ("browse buttons", "musicLibrary.libraryUp|musicLibrary.libraryDown|", &["browse.up", "browse.down", "browse"]),
        ("hot cues", ".cueOrJumpIfAlreadySet", &["hotcue"]), ("loop", ".autoLoopOnOff|.loopingActive", &["loop", "reloop"]), ("loop length", ".autoLoop", &["loop"]),
        ("beat jump", ".skip", &["jump"]), ("key lock", ".key|", &["keylock"]), ("headphone cue", "mixer.monitorActive", &["headphone.toggle"]),
        ("effect", ".fx1", &["effect"]), ("shift", "application.modifier", &["layer"]), ("slip", ".deckSlipToggle|", &["slip"]), ("key sync", ".matchKey|", &["key.sync"]),
        ("stems", ".unmixerGenericChannel1Active|", &["stem"]),
        ("reverse", ".reverse|", &["reverse"]), ("slip reverse", ".censor|", &["slip.reverse"]),
    ];
    let folder = stores.djay.clone().unwrap();
    let (mut midi, mut hid, mut empty, mut lost, mut thin, mut no_index) = (0, 0, 0, vec![], vec![], vec![]);
    let mut table: Vec<(usize, usize, Vec<String>)> = vec![(0, 0, vec![]); groups.len()];
    let mut paths: Vec<_> = std::fs::read_dir(folder).unwrap().flatten().map(|entry| entry.path()).filter(|path| path.to_string_lossy().ends_with(".djayMidiMapping")).collect();
    paths.sort();
    for path in &paths {
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let file = plist(&slurp(path).unwrap()).unwrap_or_default();
        let rows: Vec<_> = file["controls"].as_array().cloned().unwrap_or_default();
        let sent: Vec<_> = rows.iter().filter(|row| row["midiMessageType"].is_number() && row["midiData"].is_number() && row["keyPath"].as_str().is_some_and(|path| !path.is_empty())).collect();
        if sent.is_empty() {
            if rows.iter().any(|row| !row["hidElementKey"].is_null()) { hid += 1 } else { empty += 1 }
            continue;
        }
        midi += 1;
        let Some(made) = djay(&slurp(path).unwrap(), &name) else {
            lost.push(name);
            continue;
        };
        if !lent.values().any(|one| one.from == DJAY && one.made.plan.name == format!("{name} (djay)")) {
            no_index.push(name.clone());
        }
        if made.plan.controls.is_empty() {
            lost.push(name.clone());
        }
        if made.plan.controls.len() < 10 {
            thin.push(format!("{name} {}", made.plan.controls.len()));
        }
        for ((title, words, ours), spot) in groups.iter().zip(&mut table) {
            let has = sent.iter().any(|row| {
                let path = format!("{}|", row["keyPath"].as_str().unwrap());
                words.split_inclusive('|').any(|word| path.contains(word))
            });
            if has {
                spot.0 += 1;
                if made.plan.controls.iter().any(|c| ours.iter().any(|word| spell(&c.goal).starts_with(word))) { spot.1 += 1 } else { spot.2.push(format!("{title}: {name}")) }
            }
        }
    }
    println!("djay files: {} in all, {midi} over MIDI, {hid} HID, {empty} without controls; {} of {midi} give a layout", paths.len(), midi - lost.len());
    println!("  nothing with an equal {lost:?}\n  under 10 controls {thin:?}\n  not in the index {no_index:?}");
    for ((title, ..), (have, mapped, missing)) in groups.iter().zip(&table) {
        println!("  {title}: {mapped} of {have} {:?}", &missing[..missing.len().min(4)]);
    }
    let wheels: Vec<_> = lent.values().filter(|one| one.from == DJAY).flat_map(|one| one.made.plan.controls.iter().filter(|c| spell(&c.goal).starts_with("jog.") && c.kind == Kind::Jog).map(|c| (one.id.clone(), c.steps, c.on.smooth(), c.turn)).take(1)).collect();
    for steps in [Steps::Twos, Steps::Offset, Steps::Position] {
        let mut turns: Vec<f64> = wheels.iter().filter(|(_, s, ..)| *s == steps).map(|(.., turn)| *turn).collect();
        turns.sort_by(f64::total_cmp);
        if !turns.is_empty() {
            println!("  wheels {steps:?}: {}, pulses per turn {} to {}, middle {}", turns.len(), turns[0], turns[turns.len() - 1], turns[turns.len() / 2]);
        }
    }
    for (id, steps, wide, turn) in wheels.iter().filter(|(_, steps, ..)| *steps == Steps::Position) {
        println!("  position wheel {id}: {steps:?}, 14-bit {wide}, {turn}");
    }
}

pub fn moves(plan: &Plan, n: usize) -> (Vec<u8>, f64, (String, bool)) {
    let control = &plan.controls[n];
    let press = |key: Key, down: bool| match key {
        Key::Note(c, n) => vec![0x90 | c, n, if down { 100 } else { 0 }],
        Key::Cc(c, n) => vec![0xb0 | c, n, if down { 127 } else { 0 }],
        _ => vec![],
    };
    let slide = |key: Key, value: u8| match key {
        Key::Cc(c, n) => vec![0xb0 | c, n, value],
        Key::Fine(c, h, l) => vec![0xb0 | c, h, value, 0xb0 | c, l, 5],
        Key::Bend(c) => vec![0xe0 | c, 5, value],
        _ => vec![],
    };
    let shift = control.layer.as_ref().and_then(|layer| plan.controls.iter().find(|c| c.goal == Goal::Layer(layer.clone())));
    let mut bytes = shift.map(|c| press(c.on, true)).unwrap_or_default();
    bytes.extend(match control.kind {
        Kind::Knob => slide(control.on, 100),
        Kind::Encoder | Kind::Jog => match control.steps {
            Steps::Twos | Steps::Sign => slide(control.on, 3),
            Steps::Offset => slide(control.on, 67),
            Steps::Position => [slide(control.on, 10), slide(control.on, 13)].concat(),
        },
        _ => [press(control.on, true), press(control.on, false)].concat(),
    });
    bytes.extend(shift.map(|c| press(c.on, false)).unwrap_or_default());
    let page = shift.filter(|c| c.kind == Kind::Toggle);
    bytes.extend(page.map(|c| [press(c.on, true), press(c.on, false)].concat()).unwrap_or_default());
    let level = match control.kind {
        _ if page.is_some() => 0.0,
        Kind::On | Kind::Hold => 0.0,
        Kind::Off => 1.0,
        _ => f64::NAN,
    };
    (bytes, level, (label(&control.goal), matches!(control.shape(), Shape::Button)))
}
