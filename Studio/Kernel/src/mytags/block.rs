pub const OPEN: &str = "/*";
const CLOSE: &str = "*/";
const JOINT: &str = " / ";
const WORD: usize = 48;
const WORDS: usize = 40;
const FITS: usize = 253;
const WHOLE: usize = 248;

#[derive(Debug, Default, PartialEq)]
pub struct Block {
    spots: Vec<(usize, usize)>,
    pub words: Vec<String>,
}

fn words(inside: &str, known: &impl Fn(&str) -> bool) -> Vec<String> {
    let parts: Vec<&str> = inside.split(JOINT).collect();
    let mut found: Vec<String> = vec![];
    let mut at = 0;
    while at < parts.len() {
        let joined = (at + 2..=parts.len()).rev().map(|end| (end, parts[at..end].join(JOINT).trim().to_owned())).find(|(_, name)| known(name));
        if let Some((end, name)) = joined {
            found.push(name);
            at = end;
            continue;
        }
        let part = parts[at].trim();
        let pieces: Vec<&str> = part.split('/').map(str::trim).filter(|piece| !piece.is_empty()).collect();
        if !known(part) && pieces.len() > 1 && pieces.iter().all(|piece| known(piece)) {
            found.extend(pieces.into_iter().map(str::to_owned));
        } else if !part.is_empty() {
            found.push(part.to_owned());
        }
        at += 1;
    }
    found
}

pub fn read(text: &str, known: &impl Fn(&str) -> bool) -> Block {
    let mut block = Block::default();
    let mut at = 0;
    while let Some(start) = text[at..].find(OPEN).map(|n| at + n) {
        let inside = start + OPEN.len();
        let closed = text[inside..].find(CLOSE).map(|n| (inside + n, inside + n + CLOSE.len()));
        let (stop, end) = closed.unwrap_or((text.len(), text.len()));
        let own = words(&text[inside..stop], known);
        let some = own.iter().any(|word| known(word));
        let plain = closed.is_some() && own.len() <= WORDS && own.iter().all(|word| word.chars().count() <= WORD && !word.contains(OPEN));
        if some || plain {
            block.spots.push((start, end));
            for word in own {
                if !block.words.contains(&word) {
                    block.words.push(word);
                }
            }
            at = end;
        } else {
            at = inside;
        }
    }
    block
}

pub fn write(text: &str, block: &Block, kept: &[&str], more: &[&str], whole: bool) -> String {
    let first = block.spots.first().map_or(text.len(), |spot| spot.0);
    let mut rest = String::new();
    for (n, spot) in block.spots.iter().enumerate() {
        rest.push_str(&text[spot.1..block.spots.get(n + 1).map_or(text.len(), |next| next.0)]);
    }
    let before = if block.spots.is_empty() { text } else { text[..first].trim_end() };
    let mut size = before.chars().count() + rest.chars().count();
    let mut inside = String::new();
    for (n, word) in kept.iter().chain(more).enumerate() {
        let joint = if inside.is_empty() { 4 } else { JOINT.len() };
        let longer = joint + word.chars().count();
        if word.is_empty() || n >= kept.len() && (size + longer > FITS || whole && inside.is_empty() && size > WHOLE) {
            continue;
        }
        if !inside.is_empty() {
            inside.push_str(JOINT);
        }
        inside.push_str(word);
        size += longer;
    }
    if !inside.is_empty() {
        return format!("{before} {OPEN} {inside} {CLOSE}{rest}");
    }
    if block.spots.is_empty() {
        return text.to_owned();
    }
    let rest = rest.trim();
    if rest.is_empty() || before.is_empty() { format!("{before}{rest}") } else { format!("{before} {rest}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(name: &str) -> bool {
        ["ROLL", "RAP", "VOX", "Drum / Bass", "R&B/Soul", "A"].iter().any(|tag| tag.eq_ignore_ascii_case(name))
    }
    fn said(text: &str) -> Vec<String> {
        read(text, &known).words
    }
    fn swap(text: &str, kept: &[&str], more: &[&str]) -> String {
        write(text, &read(text, &known), kept, more, false)
    }

    #[test]
    fn every_way_to_write_a_block_is_read() {
        for text in ["/* ROLL / RAP */", " /* ROLL / RAP */", "8A /* ROLL / RAP */ late", "/*ROLL/RAP*/", "/* ROLL /RAP*/", "x /* ROLL */ y /* RAP */", "/* ROLL / RAP / ROLL */", "8A /* ROLL / RAP"] {
            assert_eq!(said(text), ["ROLL", "RAP"], "{text}");
        }
        assert_eq!(said("/* roll */"), ["roll"]);
        assert_eq!(said("/* Drum / Bass / ROLL */"), ["Drum / Bass", "ROLL"]);
        assert_eq!(said("/* ROLL / R&B/Soul / Acid/Tech */"), ["ROLL", "R&B/Soul", "Acid/Tech"]);
        assert_eq!(said("/* ROLL / 夜 / 9A */"), ["ROLL", "夜", "9A"]);
    }

    #[test]
    fn what_is_not_a_block_stays_text() {
        for text in ["", "8A", "http://a.b/*", "*/ ROLL /*", "/* cut off", "/*", "/**/", "/* */"] {
            assert_eq!(said(text), Vec::<String>::new(), "{text}");
        }
        let note = format!("/* {} */", "a long thought about this one ".repeat(3));
        assert_eq!(read(&note, &known), Block::default());
        assert_eq!(swap(&note, &[], &["ROLL"]), format!("{note} /* ROLL */"));
        assert_eq!(swap("http://a.b/*", &[], &["ROLL"]), "http://a.b/* /* ROLL */");
    }

    #[test]
    fn only_the_block_is_written() {
        assert_eq!(swap("/* ROLL / RAP */", &["RAP"], &[]), " /* RAP */");
        assert_eq!(swap("/* ROLL / RAP */", &["ROLL"], &[]), " /* ROLL */");
        assert_eq!(swap(" /* ROLL */", &[], &[]), "");
        assert_eq!(swap("8A - 174 /* ROLL */", &[], &[]), "8A - 174");
        assert_eq!(swap("8A /* ROLL */ late", &[], &[]), "8A late");
        assert_eq!(swap("/* ROLL */ late", &[], &[]), "late");
        assert_eq!(swap("8A /* ROLL */ late", &["ROLL"], &["VOX"]), "8A /* ROLL / VOX */ late");
        assert_eq!(swap("x /* ROLL */ y /* RAP */ z", &["ROLL", "RAP"], &["VOX"]), "x /* ROLL / RAP / VOX */ y  z");
        assert_eq!(swap("", &[], &["ROLL", "", "RAP"]), " /* ROLL / RAP */");
        assert_eq!(swap("8A", &[], &["ROLL"]), "8A /* ROLL */");
    }

    #[test]
    fn a_full_comment_keeps_its_words() {
        let long = "å".repeat(245);
        assert_eq!(swap(&long, &[], &["ABCDE", "A"]), format!("{long} /* A */"));
        assert_eq!(swap(&format!("{long} /* ROLL / RAP */"), &["ROLL", "RAP"], &["VOX"]), format!("{long} /* ROLL / RAP */"));
        let (fits, over) = ("å".repeat(248), "å".repeat(249));
        assert_eq!(write(&fits, &Block::default(), &[], &["A"], true), format!("{fits} /* A */"));
        assert_eq!(write(&over, &Block::default(), &[], &["A"], true), over);
    }
}
