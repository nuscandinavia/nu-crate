use crate::midi::buttons;
use std::collections::HashMap;
use std::sync::OnceLock;

pub struct Command {
    pub name: String,
    pub act: String,
    pub id: String,
    pub group: &'static str,
    pub deck: u8,
    pub short: String,
    pub long: String,
    pub label: String,
    pub badge: Option<char>,
    pub apart: bool,
    pub repeats: bool,
    pub anywhere: bool,
    pub fixed: bool,
}

impl Command {
    pub fn upper(&self) -> bool {
        self.deck > 2
    }
}

type Row = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str);

#[rustfmt::skip]
const ROWS: &[Row] = &[
    ("d", "play", "06", "Play", "Play or pause", ""),
    ("d", "cue", "07", "Cue", "Cue · Hold to preview", ""),
    ("d", "start", "57", "To start", "Back to the start", ""),
    ("dr", "seek.back", "09", "−5 s", "5 seconds back", ""),
    ("dr", "seek.forward", "08", "+5 s", "5 seconds forward", ""),
    ("dr", "jump.back", "a4", "", "Jump back", ""),
    ("dr", "jump.forward", "9d", "", "Jump forward", ""),
    ("dr", "jump.small.back", "a1", "", "Small jump back", ""),
    ("dr", "jump.small.forward", "9a", "", "Small jump forward", ""),
    ("d", "sync", "4b", "Sync", "Sync on or off", ""),
    ("d", "master", "4c", "Master", "Make this deck the master", ""),
    ("d", "keylock", "4d", "MT", "Master tempo · Keeps the key when the speed changes", "Master tempo"),
    ("dm", "slip", "e2", "Slip", "Slip on or off · The track runs on underneath", ""),
    ("dm", "reverse", "reverse", "Reverse", "Play backwards until you press it again", ""),
    ("dm", "slip.reverse", "slip.reverse", "Slip reverse", "Backwards while you hold it", ""),
    ("dm", "key.sync", "e3", "Key sync", "Shift the key to fit the master", ""),
    ("d", "tempo.down", "5e", "Tempo −", "1 BPM slower · 1% with tempo snap off", ""),
    ("d", "tempo.up", "tempo.up", "Tempo +", "1 BPM faster · 1% with tempo snap off", ""),
    ("d", "tempo.reset", "4e", "Reset tempo", "Back to the original tempo", ""),
    ("d", "bend.slower", "50", "Bend −", "Slower while you hold it", ""),
    ("d", "bend.faster", "4f", "Bend +", "Faster while you hold it", ""),
    ("d", "load.next", "1a", "Next track", "Load the next track in the list", ""),
    ("d", "load.previous", "1b", "Previous track", "Load the previous track in the list", ""),
    ("d", "memory.next", "39", "Memory next", "Jump to the next memory cue", ""),
    ("d", "memory.previous", "3a", "Memory back", "Jump to the previous memory cue", ""),
    ("d", "memory.set", "24", "Set memory", "Set a memory cue at the playhead", ""),
    ("d", "memory.clear", "3b", "Clear memory", "Clear the memory cue at the playhead", "Clear memory cue"),
    ("d", "memory.show", "3f", "Cue list", "Show the memory cues", "Memory cues"),
    ("d", "hotcue.panel.c", "hotcue.panel.c", "Edit cue", "Edit the nearest hot cue · Set it or correct the beatgrid", "Edit nearest hot cue"),
    ("d", "hotcue.a", "1e", "", "Hot cue A · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.b", "1f", "", "Hot cue B · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.c", "20", "", "Hot cue C · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.d", "54", "", "Hot cue D · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.e", "56", "", "Hot cue E · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.f", "hotcue.f", "", "Hot cue F · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.g", "hotcue.g", "", "Hot cue G · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.h", "hotcue.h", "", "Hot cue H · Sets it or saves the loop when the pad is empty", ""),
    ("d", "hotcue.clear.a", "21", "Clear", "Clear hot cue A", ""),
    ("d", "hotcue.clear.b", "22", "Clear", "Clear hot cue B", ""),
    ("d", "hotcue.clear.c", "23", "Clear", "Clear hot cue C", ""),
    ("d", "hotcue.clear.d", "55", "Clear", "Clear hot cue D", ""),
    ("d", "loop", "0c", "Loop", "Loop on or off · Reloop", ""),
    ("d", "loop.new", "a5", "Loop", "Loop on or off", "Loop on or off"),
    ("d", "loop.in", "0a", "Loop In", "Start of a loop at the playhead · Hold it for 4 beats", ""),
    ("d", "loop.out", "0b", "Loop Out", "End of the loop at the playhead", ""),
    ("d", "loop.half", "18", "Loop ½×", "Halve the loop", ""),
    ("d", "loop.double", "19", "Loop 2×", "Double the loop", ""),
    ("d", "loop.beats.half", "11", "½ beat", "Loop half a beat", ""),
    ("d", "loop.beats.1", "12", "1 beat", "Loop 1 beat", ""),
    ("d", "loop.beats.2", "13", "2 beats", "Loop 2 beats", ""),
    ("d", "loop.beats.4", "14", "4 beats", "Loop 4 beats", ""),
    ("d", "loop.beats.8", "15", "8 beats", "Loop 8 beats", ""),
    ("d", "loop.beats.16", "16", "16 beats", "Loop 16 beats", ""),
    ("d", "loop.beats.32", "17", "32 beats", "Loop 32 beats", ""),
    ("d", "grid.set", "45", "Align beat", "Set the beat at the playhead · The grid and all cues move with it", ""),
    ("dr", "grid.forward", "43", "Grid +1 ms", "Move the grid 1 ms later", ""),
    ("dr", "grid.back", "44", "Grid −1 ms", "Move the grid 1 ms earlier", ""),
    ("dr", "bpm.down", "46", "BPM −0.01", "Lower the BPM by 0.01", ""),
    ("dr", "bpm.up", "47", "BPM +0.01", "Raise the BPM by 0.01", ""),
    ("d", "grid.show", "af", "BPM panel", "Open the beatgrid and pitch panel", "Show grid panel"),
    ("d", "effect.toggle", "e0", "Effect", "Effect on or off", ""),
    ("d", "headphone.toggle", "e1", "CUE", "Hear this deck in the headphones", ""),
    ("dm", "stem.vocals", "stem.vocals", "Vocals", "Vocals on or off", ""),
    ("dm", "stem.melody", "stem.melody", "Inst", "Inst on or off", ""),
    ("dm", "stem.bass", "stem.bass", "Bass", "Bass on or off", ""),
    ("dm", "stem.drums", "stem.drums", "Drums", "Drums on or off", ""),
    ("dm", "stem.solo.vocals", "stem.solo.vocals", "Vocals solo", "Only the vocals", ""),
    ("dm", "stem.solo.melody", "stem.solo.melody", "Inst solo", "Only the instruments", ""),
    ("dm", "stem.solo.bass", "stem.solo.bass", "Bass solo", "Only the bass", ""),
    ("dm", "stem.solo.drums", "stem.solo.drums", "Drums solo", "Only the drums", ""),
    ("dm", "stem.reset", "stem.reset", "Stems reset", "All stems back to normal", ""),
    ("", "search.all", "7000", "Search all", "Search the whole collection", ""),
    ("", "search", "7003", "Search list", "Search in this list", ""),
    ("", "filter", "filter", "Filter bar", "Show or hide the filter bar", "Filter bar"),
    ("", "playlist.new", "500a", "New playlist", "Create a playlist", "New playlist"),
    ("", "load.1", "b129", "Load 1", "Load the selected track on deck 1", "Load on deck 1"),
    ("", "load.2", "b12a", "Load 2", "Load the selected track on deck 2", "Load on deck 2"),
    ("", "load.3", "b12b", "Load 3", "Load the selected track on deck 3", "Load on deck 3"),
    ("", "load.4", "b12c", "Load 4", "Load the selected track on deck 4", "Load on deck 4"),
    ("", "browse.open", "load", "Load", "Load the selected track on the active deck", "Load on the active deck"),
    ("", "double.1", "b12f", "Double 1", "Instant double on deck 1", ""),
    ("", "double.2", "b130", "Double 2", "Instant double on deck 2", ""),
    ("r", "browse.up", "browse.up", "Track up", "Select the track above", ""),
    ("r", "browse.down", "browse.down", "Track down", "Select the track below", ""),
    ("r", "select.up", "select.up", "Select up", "Add the track above to the selection", "Extend selection up"),
    ("r", "select.down", "select.down", "Select down", "Add the track below to the selection", "Extend selection down"),
    ("", "select.all", "select.all", "Select all", "Select every track in the list", "Select all tracks"),
    ("", "menu", "menu", "Track menu", "Open the menu of the selected tracks", "Track menu"),
    ("", "find", "b139", "Find track", "Show the loaded track in the list", "Find the loaded track"),
    ("", "tag", "tag", "Tag track", "Add the selected tracks to the Tag List or remove them", "Tag track"),
    ("", "taglist", "b11b", "Tag List", "Show the Tag List", ""),
    ("", "analyze", "analyze", "Analyze", "Analyze the selected tracks", "Analyze track"),
    ("", "analyze.key", "analyze.key", "Analyze key", "Find the key of the selected tracks", "Analyze key"),
    ("", "remove", "remove", "Remove", "Remove the selected tracks from this playlist", "Remove from playlist"),
    ("", "remove.all", "remove-all", "Remove", "Remove the selected tracks from the collection", "Remove from collection"),
    ("f", "undo", "b137", "Undo", "Undo the last edit or load", ""),
    ("f", "redo", "redo", "Redo", "Redo the last undone edit or load", ""),
    ("", "preview", "preview", "Preview", "Hear the selected track without loading it · Press again to stop", "Preview the track"),
    ("r", "preview.back", "preview.back", "Preview −", "Preview 32 beats back", ""),
    ("r", "preview.forward", "preview.forward", "Preview +", "Preview 32 beats forward", ""),
    ("", "headphone.split", "headphone.split", "Split cue", "Cue in the left ear, master in the right", ""),
    ("", "mic.toggle", "mic.toggle", "Mic", "Mic on or off", ""),
    ("", "mic.talkover", "mic.talkover", "Talkover", "Lower the music while you speak", ""),
    ("", "record.toggle", "d0f0", "Record", "Start or stop recording the mix", "Record the mix"),
    ("", "decks", "b04c", "Decks", "Show or hide the decks", ""),
    ("", "pads", "b04a", "Pads", "Show or hide the pads", ""),
    ("", "inspector", "b103", "Sidebar", "Show or hide the sidebar", "Sidebar"),
    ("", "zoom.in", "3000", "Zoom in", "Zoom into the waveform", ""),
    ("", "zoom.out", "3001", "Zoom out", "Zoom out of the waveform", ""),
    ("", "zoom.reset", "3002", "Reset zoom", "Back to the normal zoom", "Zoom reset"),
    ("a", "rows.larger", "rows+", "Larger rows", "Larger rows in the list", "Larger rows"),
    ("a", "rows.smaller", "rows-", "Smaller rows", "Smaller rows in the list", "Smaller rows"),
    ("f", "settings", "settings", "Settings", "Open Settings", "Settings"),
    ("d", "quantize", "1c", "Quantize", "Quantize on or off", ""),
    ("d", "reloop", "reloop", "Reloop", "Go back to the last loop", ""),
    ("d", "loop.out.exit", "loop.out.exit", "Out / exit", "End of the loop · Press again to leave it", ""),
    ("d", "loop.in.out", "loop.in.out", "In / Out", "Start of a loop · Press again for its end", ""),
    ("d", "loop.beats.eighth", "loop.beats.eighth", "⅛ beat", "Loop an eighth of a beat", ""),
    ("d", "loop.beats.quarter", "loop.beats.quarter", "¼ beat", "Loop a quarter of a beat", ""),
    ("d", "loop.beats.64", "loop.beats.64", "64 beats", "Loop 64 beats", ""),
    ("d", "key.up", "key.up", "Key +", "One semitone up", ""),
    ("d", "key.down", "key.down", "Key −", "One semitone down", ""),
    ("d", "key.reset", "key.reset", "Reset key", "Back to the original key", ""),
    ("d", "eject", "eject", "Eject", "Take the track off the deck", ""),
    ("d", "active", "active", "Select deck", "Make this the active deck", "Select deck"),
    ("d", "channel.reset", "channel.reset", "Reset channel", "Reset trim, EQ, filter and level", ""),
    ("", "playlist.previous", "playlist.previous", "Previous list", "Open the previous playlist", ""),
    ("", "playlist.next", "playlist.next", "Next list", "Open the next playlist", ""),
    ("", "active.next", "active.next", "Next deck", "Select the next deck", ""),
];

const DECKS: u8 = 4;
const HIDDEN: &[&str] = &["load", "double", "jog.touch"];

pub fn all() -> &'static [Command] {
    static LIST: OnceLock<Vec<Command>> = OnceLock::new();
    LIST.get_or_init(|| {
        let midi: HashMap<&str, &str> = buttons().map(|button| (button.name.as_str(), button.label.as_str())).collect();
        let mut list = vec![];
        let mut add = |marks: &str, name: &str, id: &str, short: &str, long: &str, label: &str| {
            let has = |mark| marks.contains(mark);
            let act = [".1", ".2", ".3", ".4"].iter().find_map(|side| name.strip_suffix(side)).filter(|act| !has('d') && HIDDEN.contains(act));
            let label = match (label, act, midi.get(name)) {
                ("", None, Some(label)) => label,
                ("", ..) => long.split(" · ").next().unwrap_or(long),
                (label, ..) => label,
            };
            let badge = name.strip_prefix("hotcue.").filter(|rest| !rest.starts_with("panel.")).and_then(|rest| rest.rsplit('.').next()).and_then(|letter| letter.chars().next()).map(|c| c.to_ascii_uppercase());
            let kin = |name: &str| name.split('.').next().unwrap_or_default().to_string();
            let group = buttons().find(|button| button.name == name).or_else(|| buttons().find(|button| kin(&button.name) == kin(name)));
            let group = group.map_or(if matches!(kin(name).as_str(), "rows" | "settings") { "view" } else { "browser" }, |button| button.group);
            for deck in if has('d') { 1..=DECKS } else { 0..=0 } {
                let side = if act.is_some() { name.as_bytes()[name.len() - 1] - b'0' } else { deck };
                list.push(Command {
                    name: if deck > 0 { format!("{name}.{deck}") } else { name.into() },
                    act: act.unwrap_or(name).into(),
                    id: if deck > 0 { format!("3{}{id}", deck - 1) } else { id.into() },
                    group, deck: side, short: short.into(), long: long.into(), label: label.into(), badge,
                    apart: !has('d'), repeats: has('r'), anywhere: has('a'), fixed: has('f'),
                });
            }
        };
        for (marks, name, id, short, long, label) in ROWS {
            if marks.contains('m') && !buttons().any(|button| button.name == *name) {
                continue;
            }
            add(marks, name, id, short, long, label);
        }
        for button in buttons() {
            let (name, label) = (button.name.as_str(), button.label.as_str());
            if HIDDEN.contains(&name) || ROWS.iter().any(|row| row.1 == name) {
                continue;
            }
            let short = match name.split('.').collect::<Vec<_>>()[..] {
                ["hotcue", "clear", _] => "Clear".into(),
                ["hotcue", "set", _] => "Set".into(),
                ["jump", way, "beats", size] => {
                    let size = if size == "half" { "½" } else { size };
                    format!("{}{size} {}", if way == "back" { "−" } else { "+" }, if ["½", "1"].contains(&size) { "beat" } else { "beats" })
                }
                _ => label.to_string(),
            };
            add(if button.deck { "d" } else { "" }, name, name, &short, label, "");
        }
        list
    })
}

pub fn find(name: &str) -> Option<usize> {
    static MAP: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    MAP.get_or_init(|| all().iter().enumerate().map(|(n, command)| (command.name.as_str(), n)).collect()).get(name).copied()
}

pub fn foreign(id: &str, words: &str) -> Option<usize> {
    let words = words.trim().to_lowercase();
    let last = id.strip_prefix("34").map(|code| format!("33{code}"));
    let id = last.as_deref().unwrap_or(id);
    let side = match id.get(..2) {
        Some("30") => ".1",
        Some("31") => ".2",
        Some("32") => ".3",
        Some("33") => ".4",
        _ => "",
    };
    let named = match id {
        "400b" => Some("remove.all".into()),
        "b133" => Some("double.1".into()),
        "b134" => Some("double.2".into()),
        _ if side.is_empty() => None,
        _ => {
            let letter = |start| words.strip_prefix(start).filter(|rest: &&str| rest.len() == 1);
            match (letter("set hot cue "), letter("clear hot cue "), words.as_str()) {
                (Some(letter), ..) => Some(format!("hotcue.{letter}{side}")),
                (_, Some(letter), _) => Some(format!("hotcue.clear.{letter}{side}")),
                (.., "increase tempo (medium)") => Some(format!("tempo.up{side}")),
                (.., "forward 16 beats") => Some(format!("jump.forward.beats.16{side}")),
                (.., "backward 16 beats") => Some(format!("jump.back.beats.16{side}")),
                _ => None,
            }
        }
    };
    let own = id.get(2..).is_some_and(|code| code == "56" || code.starts_with('e'));
    named.and_then(|name| find(&name)).or_else(|| all().iter().position(|command| command.id == id && id.len() == 4 && !own))
}
