use crate::tagfile::Tags;
use crate::upkeep::sound::{Facts, Sound, RATE};
use std::path::Path;

const MEMOS: [&str; 26] = [
    "new recording", "recording", "voice memo", "voice", "memo", "audio recording", "whatsapp audio", "whatsapp ptt", "ptt-", "aud-", "neue aufnahme", "aufnahme", "sprachmemo", "nouvel enregistrement", "enregistrement", "nueva grabación",
    "grabación", "nuova registrazione", "registrazione", "nieuwe opname", "opname", "nytt opptak", "opptak", "ny inspelning", "nova gravação", "gravação",
];
const SPOKEN: [&str; 12] = ["podcast", "podcasts", "audiobook", "audiobooks", "speech", "spoken word", "spoken & audio", "hörbuch", "lydbok", "interview", "sermon", "news"];
const BITS: [&str; 28] = [
    "loop", "loops", "kick", "kicks", "snare", "snares", "clap", "claps", "hat", "hats", "hihat", "perc", "percussion", "one shot", "oneshot", "one-shot", "fx", "sfx", "riser", "impact", "fill", "bass shot", "synth shot", "vocal chop", "crash", "ride",
    "tom", "sample",
];
const STEMS: [&str; 14] = ["vocals", "vocal", "drums", "drum", "bass", "other", "instrumental", "inst", "acapella", "melody", "synths", "fx", "music", "percussion"];
pub const SHORT: f64 = 60.0;
pub const TINY: f64 = 25.0;
pub const LONG: f64 = 25.0 * 60.0;

pub struct Head<'a> {
    pub path: &'a str,
    pub tags: &'a Tags,
    pub facts: &'a Facts,
}

fn starts(name: &str, word: &str) -> bool {
    name.strip_prefix(word).is_some_and(|rest| rest.is_empty() || !rest.starts_with(char::is_alphabetic) && rest.chars().all(|c| !c.is_alphabetic() || "atpmd".contains(c)))
}

fn memo(head: &Head) -> bool {
    let name = crate::added::files::stem(Path::new(head.path)).to_lowercase();
    let told = MEMOS.iter().any(|word| starts(&name, word));
    let bare = head.tags.artist.is_empty() && head.tags.album.is_empty();
    told && bare || head.facts.kind == 4 && marked(head.path)
}

fn marked(path: &str) -> bool {
    use std::os::unix::fs::FileExt;
    let Ok(file) = std::fs::File::open(path) else { return false };
    let len = file.metadata().map_or(0, |i| i.len());
    let mut block = vec![0; 256 << 10];
    [0, len.saturating_sub(block.len() as u64)].into_iter().any(|at| {
        let n = file.read_at(&mut block, at).unwrap_or(0);
        memchr::memmem::find(&block[..n], b"com.apple.VoiceMemos").is_some()
    })
}

pub fn evidence(tags: &Tags) -> usize {
    [!tags.artist.is_empty() && !tags.title.is_empty(), !tags.genre.is_empty(), !tags.isrc.is_empty(), !tags.label.is_empty(), !tags.album.is_empty() && tags.track > 0, tags.bpm > 0.0, tags.cover].iter().filter(|e| **e).count()
}

pub fn first(head: &Head) -> Option<&'static str> {
    let genre = head.tags.genre.to_lowercase();
    if SPOKEN.contains(&genre.trim()) {
        return Some("podcast");
    }
    if memo(head) {
        return Some("memo");
    }
    let name = crate::added::files::stem(Path::new(head.path)).to_lowercase();
    if name.ends_with(".stem") {
        return Some("stems");
    }
    if head.facts.seconds > LONG {
        return Some("long");
    }
    if head.facts.seconds < TINY || head.facts.seconds < SHORT && evidence(head.tags) < 2 {
        return Some("short");
    }
    None
}

pub fn sampled(names: &[(&str, f64)]) -> bool {
    let short = names.iter().filter(|(_, seconds)| *seconds < 45.0).count();
    names.len() >= 4 && short * 10 >= names.len() * 6 || names.len() >= 4 && {
        let bits = names.iter().filter(|(name, seconds)| {
            let low = name.to_lowercase();
            *seconds < 90.0 && low.split(|c: char| !c.is_alphanumeric()).any(|w| BITS.contains(&w))
        });
        bits.count() * 10 >= names.len() * 6
    }
}

pub fn parted(names: &[&str]) -> bool {
    let parts = names.iter().filter(|name| {
        let low = name.to_lowercase();
        let last = low.trim_end_matches([')', ']', ' ']).rsplit(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_owned();
        STEMS.contains(&last.as_str())
    });
    let count = parts.count();
    (3..=12).contains(&names.len()) && count >= 3 && count + 1 >= names.len()
}

pub fn spoken(sound: &Sound) -> bool {
    const FRAME: usize = RATE / 40;
    let from = sound.mid.len() / 10;
    let part = &sound.mid[from..(from + RATE * 180).min(sound.mid.len())];
    let frames: Vec<f32> = part.chunks_exact(FRAME).map(|c| c.iter().map(|x| x * x).sum::<f32>() / FRAME as f32).collect();
    if frames.len() < 400 {
        return false;
    }
    let (mut quiet, mut count) = (0, 0);
    for second in frames.chunks_exact(40) {
        let mean = second.iter().map(|x| x.sqrt()).sum::<f32>() / 40.0;
        if mean > 0.002 {
            quiet += second.iter().filter(|x| x.sqrt() < mean * 0.5).count();
            count += 40;
        }
    }
    let pause = quiet as f32 / count.max(1) as f32;
    let (mut low, mut held) = (0f32, 0f32);
    let turn = 1.0 - (-std::f32::consts::TAU * 90.0 / RATE as f32).exp();
    let whole: f32 = part.iter().map(|x| x * x).sum();
    for x in part {
        held += turn * (x - held);
        low += held * held;
    }
    let deep = low / whole.max(1e-9);
    let side: f32 = sound.side[from..(from + part.len()).min(sound.side.len())].iter().map(|x| x * x).sum::<f32>() / whole.max(1e-9);
    pause > 0.3 && deep < 0.12 && side < 0.05
}

pub fn silent(sound: &Sound) -> bool {
    sound.mid.iter().chain(&sound.side).step_by(7).all(|x| x.abs() < 0.0008)
}
