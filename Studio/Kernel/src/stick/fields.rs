use serde::Serialize;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Kind {
    pub name: &'static str,
    pub body: usize,
    pub whole: bool,
    pub brand: &'static str,
    pub version: &'static str,
    pub usual: &'static [u8],
}

pub const SCREEN: Kind = Kind {
    name: "DEVSETTING.DAT",
    body: 32,
    whole: false,
    brand: "PIONEER DJ",
    version: "7.2.11",
    usual: &[0x78, 0x56, 0x34, 0x12, 1, 0, 0, 0, 1, 1, 4, 1, 2, 1],
};
pub const PLAYER: Kind = Kind {
    name: "MYSETTING.DAT",
    body: 40,
    whole: false,
    brand: "PIONEER",
    version: "0.001",
    usual: &[
        0x78, 0x56, 0x34, 0x12, 2, 0, 0, 0, 0x81, 0x83, 0x81, 0x88, 0x81, 1, 0x82, 0x81, 0x81, 1, 1, 1, 0x82, 0x80, 0x80, 0x81, 0x80, 0x81,
        0x80, 0, 0, 0x81, 0, 0, 0x81, 0x81, 0x81, 0x80, 0x81, 0x80,
    ],
};
pub const PLAYER2: Kind = Kind {
    name: "MYSETTING2.DAT",
    body: 40,
    whole: false,
    brand: "PIONEER",
    version: "0.001",
    usual: &[0x81, 0x80, 0x83, 0x83, 0x81, 0, 0, 0, 0, 0, 0x80, 0x81, 0x85],
};
pub const MIXER: Kind = Kind {
    name: "DJMMYSETTING.DAT",
    body: 52,
    whole: true,
    brand: "PioneerDJ",
    version: "1.000",
    usual: &[
        0x78, 0x56, 0x34, 0x12, 1, 0, 0, 0, 0x20, 0, 0, 0, 0x81, 0x82, 0x80, 0x80, 0x81, 0x81, 0x80, 0x81, 0x80, 0x80, 0x85, 0x82, 0x80,
    ],
};
pub const KINDS: [Kind; 4] = [SCREEN, PLAYER, PLAYER2, MIXER];

#[derive(Serialize)]
pub struct Choice {
    #[serde(skip)]
    pub byte: u8,
    pub id: &'static str,
    pub name: &'static str,
}

#[derive(Serialize)]
pub struct Field {
    pub id: &'static str,
    #[serde(skip)]
    pub file: Kind,
    #[serde(skip)]
    pub at: usize,
    pub group: &'static str,
    pub name: &'static str,
    pub choices: Vec<Choice>,
}

type Row = (&'static str, Kind, usize, &'static str, &'static str, &'static [(u8, &'static str, &'static str)]);

const SWITCH: &[(u8, &str, &str)] = &[(0x80, "off", "Off"), (0x81, "on", "On")];

const ROWS: &[Row] = &[
    ("waveform", SCREEN, 10, "screen", "Waveform", &[(1, "blue", "Blue"), (3, "rgb", "RGB"), (4, "threeBand", "3-band")]),
    ("playhead", SCREEN, 13, "screen", "Playhead", &[(2, "left", "Left"), (1, "center", "Center")]),
    ("overview", SCREEN, 9, "screen", "Overview", &[(1, "half", "Half"), (2, "full", "Full")]),
    ("key", SCREEN, 12, "screen", "Keys", &[(1, "classic", "Musical"), (2, "alphanumeric", "Camelot")]),
    ("playMode", PLAYER, 23, "playing", "Play mode", &[(0x80, "continue", "Continue"), (0x81, "single", "Single")]),
    ("lock", PLAYER, 21, "playing", "Eject/load lock", &[(0x80, "unlock", "Unlock"), (0x81, "lock", "Lock")]),
    ("needle", PLAYER, 29, "playing", "Needle lock", &[(0x80, "unlock", "Unlock"), (0x81, "lock", "Lock")]),
    ("quantize", PLAYER, 10, "playing", "Quantize", SWITCH),
    ("quantizeBeat", PLAYER, 24, "playing", "Quantize beat value", &[(0x83, "1/8", "1/8"), (0x82, "1/4", "1/4"), (0x81, "1/2", "1/2"), (0x80, "1", "1")]),
    ("sync", PLAYER, 22, "playing", "Sync", SWITCH),
    ("hotLoad", PLAYER, 25, "playing", "Hot cue auto load", &[(0x80, "off", "Off"), (0x81, "on", "On"), (0x82, "rekordbox", "rekordbox setting")]),
    ("autoCue", PLAYER, 34, "playing", "Auto cue", SWITCH),
    (
        "cueLevel",
        PLAYER,
        11,
        "playing",
        "Auto cue level",
        &[
            (0x80, "-36", "−36 dB"),
            (0x81, "-42", "−42 dB"),
            (0x82, "-48", "−48 dB"),
            (0x83, "-54", "−54 dB"),
            (0x84, "-60", "−60 dB"),
            (0x85, "-66", "−66 dB"),
            (0x86, "-72", "−72 dB"),
            (0x87, "-78", "−78 dB"),
            (0x88, "memory", "Memory"),
        ],
    ),
    ("time", PLAYER, 32, "playing", "Time mode", &[(0x80, "elapsed", "Elapsed"), (0x81, "remain", "Remain")]),
    ("jogMode", PLAYER, 33, "playing", "Jog mode", &[(0x80, "cdj", "CDJ"), (0x81, "vinyl", "Vinyl")]),
    ("range", PLAYER, 36, "playing", "Tempo range", &[(0x80, "6", "±6"), (0x81, "10", "±10"), (0x82, "16", "±16"), (0x83, "wide", "Wide")]),
    ("master", PLAYER, 35, "playing", "Master tempo", SWITCH),
    (
        "jump",
        PLAYER2,
        12,
        "playing",
        "Beat jump beat value",
        &[
            (0x80, "1/2", "1/2"),
            (0x81, "1", "1"),
            (0x82, "2", "2"),
            (0x83, "4", "4"),
            (0x84, "8", "8"),
            (0x85, "16", "16"),
            (0x86, "32", "32"),
            (0x87, "64", "64"),
        ],
    ),
    ("vinyl", PLAYER2, 0, "playing", "Vinyl speed adjust", &[(0x80, "both", "Touch & release"), (0x81, "touch", "Touch"), (0x82, "release", "Release")]),
    (
        "language",
        PLAYER,
        12,
        "display",
        "Language",
        &[
            (0x81, "en", "English"),
            (0x82, "fr", "Français"),
            (0x83, "de", "Deutsch"),
            (0x84, "it", "Italiano"),
            (0x85, "nl", "Nederlands"),
            (0x86, "es", "Español"),
            (0x87, "ru", "Русский"),
            (0x88, "ko", "한국어"),
            (0x89, "zh-Hans", "简体中文"),
            (0x8a, "zh-Hant", "繁體中文"),
            (0x8b, "ja", "日本語"),
            (0x8c, "pt", "Português"),
            (0x8d, "sv", "Svenska"),
            (0x8e, "cs", "Čeština"),
            (0x8f, "hu", "Magyar"),
            (0x90, "da", "Dansk"),
            (0x91, "el", "Ελληνικά"),
            (0x92, "tr", "Türkçe"),
        ],
    ),
    ("lcd", PLAYER, 9, "display", "LCD brightness", &[(0x81, "1", "1"), (0x82, "2", "2"), (0x83, "3", "3"), (0x84, "4", "4"), (0x85, "5", "5")]),
    ("jogLcd", PLAYER2, 3, "display", "Jog LCD brightness", &[(0x81, "1", "1"), (0x82, "2", "2"), (0x83, "3", "3"), (0x84, "4", "4"), (0x85, "5", "5")]),
    (
        "jogDisplay",
        PLAYER2,
        1,
        "display",
        "Jog display mode",
        &[(0x80, "auto", "Auto"), (0x81, "info", "Info"), (0x82, "simple", "Simple"), (0x83, "artwork", "Artwork")],
    ),
    ("meter", PLAYER2, 10, "display", "Waveform/phase meter", &[(0x80, "waveform", "Waveform"), (0x81, "phase", "Phase meter")]),
    ("divisions", PLAYER2, 4, "display", "Waveform divisions", &[(0x80, "time", "Time scale"), (0x81, "phrase", "Phrase")]),
    ("phase", PLAYER, 37, "display", "Phase meter", &[(0x80, "1", "Type 1"), (0x81, "2", "Type 2")]),
    ("onAir", PLAYER, 8, "lights", "On Air display", SWITCH),
    ("ring", PLAYER, 14, "lights", "Jog ring brightness", &[(0x80, "off", "Off"), (0x81, "1", "1"), (0x82, "2", "2")]),
    ("ringMark", PLAYER, 15, "lights", "Jog ring indicator", SWITCH),
    ("slip", PLAYER, 16, "lights", "Slip flashing", SWITCH),
    ("disc", PLAYER, 20, "lights", "Disc slot illumination", &[(0x80, "off", "Off"), (0x81, "1", "1"), (0x82, "2", "2")]),
    ("pads", PLAYER2, 2, "lights", "Pad/button brightness", &[(0x81, "1", "1"), (0x82, "2", "2"), (0x83, "3", "3"), (0x84, "4", "4")]),
    ("hotColor", PLAYER, 26, "lights", "Hot cue color", SWITCH),
    ("faders", MIXER, 12, "mixing", "Channel fader curve", &[(0x80, "top", "Steep top"), (0x81, "linear", "Linear"), (0x82, "bottom", "Steep bottom")]),
    (
        "longFaders",
        MIXER,
        24,
        "mixing",
        "Channel fader curve, long fader",
        &[(0x80, "exponential", "Exponential"), (0x81, "smooth", "Smooth"), (0x82, "linear", "Linear")],
    ),
    (
        "crossfader",
        MIXER,
        13,
        "mixing",
        "Crossfader curve",
        &[(0x80, "constant", "Constant power"), (0x81, "slow", "Slow cut"), (0x82, "fast", "Fast cut")],
    ),
    ("preEq", MIXER, 14, "mixing", "Headphones pre EQ", &[(0x80, "post", "Post EQ"), (0x81, "pre", "Pre EQ")]),
    ("split", MIXER, 15, "mixing", "Headphones mono split", &[(0x80, "stereo", "Stereo"), (0x81, "mono", "Mono split")]),
    ("fxQuantize", MIXER, 16, "mixing", "Beat FX quantize", SWITCH),
    ("lowCut", MIXER, 17, "mixing", "Mic low cut", &[(0x80, "off", "Off"), (0x81, "on", "On, for MC")]),
    ("talkMode", MIXER, 18, "mixing", "Talk over mode", &[(0x80, "advanced", "Advanced"), (0x81, "normal", "Normal")]),
    ("talkLevel", MIXER, 19, "mixing", "Talk over level", &[(0x80, "-24", "−24 dB"), (0x81, "-18", "−18 dB"), (0x82, "-12", "−12 dB"), (0x83, "-6", "−6 dB")]),
    (
        "midi",
        MIXER,
        20,
        "mixing",
        "MIDI channel",
        &[
            (0x80, "1", "1"),
            (0x81, "2", "2"),
            (0x82, "3", "3"),
            (0x83, "4", "4"),
            (0x84, "5", "5"),
            (0x85, "6", "6"),
            (0x86, "7", "7"),
            (0x87, "8", "8"),
            (0x88, "9", "9"),
            (0x89, "10", "10"),
            (0x8a, "11", "11"),
            (0x8b, "12", "12"),
            (0x8c, "13", "13"),
            (0x8d, "14", "14"),
            (0x8e, "15", "15"),
            (0x8f, "16", "16"),
        ],
    ),
    ("midiButton", MIXER, 21, "mixing", "MIDI button type", &[(0x80, "toggle", "Toggle"), (0x81, "trigger", "Trigger")]),
    (
        "mixerDisplay",
        MIXER,
        22,
        "mixerLights",
        "Display brightness",
        &[(0x80, "white", "White"), (0x81, "1", "1"), (0x82, "2", "2"), (0x83, "3", "3"), (0x84, "4", "4"), (0x85, "5", "5")],
    ),
    ("mixerLight", MIXER, 23, "mixerLights", "Indicator brightness", &[(0x80, "1", "1"), (0x81, "2", "2"), (0x82, "3", "3")]),
];

pub fn all() -> Vec<Field> {
    ROWS.iter()
        .map(|&(id, file, at, group, name, choices)| Field {
            id,
            file,
            at,
            group,
            name,
            choices: choices.iter().map(|&(byte, id, name)| Choice { byte, id, name }).collect(),
        })
        .collect()
}
