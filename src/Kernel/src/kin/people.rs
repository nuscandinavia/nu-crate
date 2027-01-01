pub const MOST: usize = 6;
const MARKS: [&str; 9] = [",", "&", " x ", " feat. ", " feat ", " ft. ", " ft ", " vs. ", " vs "];
const TURNS: [&str; 10] = ["remix", "vip", "edit", "bootleg", "refix", "flip", "mix", "rework", "dub", "remaster"];
const PLAIN: [&str; 9] = ["original", "extended", "various artists", "va", "radio", "club", "unknown artist", "instrumental", "remastered"];

fn split(names: &str, found: &mut Vec<String>) {
    let mut parts = vec![names.to_lowercase()];
    for mark in MARKS.iter().chain(&[" and "]) {
        parts = parts.iter().flat_map(|p| p.split(mark).map(str::to_string)).collect();
    }
    for part in parts {
        let part = part.trim();
        if !part.is_empty() && !PLAIN.contains(&part) && !found.iter().any(|f| f == part) {
            found.push(part.to_string());
        }
    }
}

pub fn people(artist: &str, title: &str) -> Vec<String> {
    let mut found = vec![];
    split(artist, &mut found);
    for part in title.split(['(', '[']).skip(1) {
        let inside = part.split([')', ']']).next().unwrap_or("").trim();
        if let Some((names, turn)) = inside.rsplit_once(' ') {
            if TURNS.contains(&turn.to_lowercase().as_str()) {
                split(names, &mut found);
            }
        }
    }
    found.truncate(MOST);
    found
}

pub fn month(released: &str) -> u16 {
    let mut digits = released.bytes().filter(|b| *b != b'-').take_while(u8::is_ascii_digit).map(|b| u32::from(b - b'0'));
    let mut take = |n: usize| (0..n).map_while(|_| digits.next()).fold((0, 0), |(v, c), d| (v * 10 + d, c + 1));
    let (year, count) = take(4);
    if count < 4 || !(1900..=2200).contains(&year) {
        return 0;
    }
    let (month, count) = take(2);
    (year * 12 + if count == 2 { month.clamp(1, 12) } else { 6 }) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_everyone_on_a_song() {
        assert_eq!(people("Ana & Ben feat. Cleo", "Night (Dov Remix)"), ["ana", "ben", "cleo", "dov"]);
        assert_eq!(people("Ana", "Night (Original Mix)"), ["ana"]);
        assert_eq!(people("Ana", "Night (Ben VIP) [Extended Mix]"), ["ana", "ben"]);
        assert_eq!(people("Various Artists", "Night"), Vec::<String>::new());
        assert_eq!(people("Alexx", "Sand (Live)"), ["alexx"]);
        assert_eq!(people("", ""), Vec::<String>::new());
    }

    #[test]
    fn reads_dates_of_any_length() {
        assert_eq!(month("2024-05-01"), 2024 * 12 + 5);
        assert_eq!(month("20240501"), 2024 * 12 + 5);
        assert_eq!(month("2024"), 2024 * 12 + 6);
        assert_eq!([month(""), month("24"), month("1500"), month("0000-00-00")], [0; 4]);
    }
}
