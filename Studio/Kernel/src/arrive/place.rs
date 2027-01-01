use super::names::Names;
use super::text::composed;
use crate::added::files::key;

const MOST: usize = 200;
const NEARLY: f64 = 0.9;
const MANY: usize = 30;

pub struct Facts<'a> {
    pub names: &'a Names,
    pub stem: &'a str,
    pub ending: &'a str,
    pub day: &'a str,
    pub seconds: f64,
}

pub fn clean(text: &str, strict: bool) -> String {
    let text: String = composed(text)
        .chars()
        .map(|c| match c {
            '/' | ':' | '\\' => '-',
            c if c.is_control() => ' ',
            '"' if strict => '\'',
            '?' | '*' | '<' | '>' | '|' if strict => ' ',
            c => c,
        })
        .collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut text = text.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']).to_owned();
    while text.len() > MOST {
        text.pop();
    }
    text.trim_end().to_owned()
}

fn filled(template: &str, facts: &Facts) -> String {
    let names = facts.names;
    let year = if names.year > 0 { names.year.to_string() } else { String::new() };
    let first = |text: &str| text.split([',', '/', ';']).next().unwrap_or("").trim().to_owned();
    let mut out = template.to_owned();
    let genre = first(&names.genre);
    for (token, value) in [
        ("{artist}", names.artist.as_str()), ("{title}", &names.title), ("{album}", &names.album), ("{label}", &names.label), ("{genre}", &genre), ("{year}", &year), ("{month}", facts.day.get(..7).unwrap_or("")),
    ] {
        out = out.replace(token, &value.replace(['/', ':', '\\'], "-"));
    }
    out
}

pub fn path(template: &str, facts: &Facts, strict: bool) -> Vec<String> {
    let whole = filled(template, facts);
    let mut parts: Vec<String> = whole.split('/').map(|part| clean(part.trim().trim_start_matches("- ").trim_end_matches(" -"), strict)).filter(|p| !p.is_empty()).collect();
    let bare = facts.names.title.is_empty() || whole.ends_with('/');
    if parts.is_empty() || bare {
        parts.push(clean(facts.stem, strict));
    }
    if parts.last().is_some_and(String::is_empty) {
        parts.pop();
        parts.push("Song".into());
    }
    parts
}

pub fn choices(parts: &[String], facts: &Facts, strict: bool) -> Vec<String> {
    let (name, folders) = parts.split_last().map_or(("Song", &[][..]), |(name, folders)| (name.as_str(), folders));
    let base = folders.iter().fold(String::new(), |all, part| format!("{all}{part}/"));
    let names = facts.names;
    let long = (facts.seconds / 60.0).floor();
    let length = format!("{long:.0} min {:02.0} s", (facts.seconds - long * 60.0).floor());
    let mut out = vec![format!("{base}{name}.{}", facts.ending)];
    let year = if names.year > 0 { names.year.to_string() } else { String::new() };
    for more in [&names.album, &names.label, &year, &length, &format!("{length}, {}", facts.day), &clean(facts.stem, strict)] {
        let more = clean(more, strict);
        if !more.is_empty() && !key(name).contains(&key(&more)) {
            out.push(format!("{base}{name} ({more}).{}", facts.ending));
        }
    }
    out.dedup();
    out
}

fn own(folder: &str) -> bool {
    let parts: Vec<&str> = folder.split('/').skip(1).collect();
    match parts.first() {
        Some(&"Volumes") => parts.len() > 1,
        Some(&"Users") => parts.len() > 2,
        first => first.is_some(),
    }
}

pub fn shelf(paths: &[String], here: impl Fn(&str) -> bool) -> Option<String> {
    let ours = |path: &&String| path.starts_with('/') && !path.contains("/PioneerDJ/") && !path.contains("/Library/") && !path.contains("/.Trash/");
    let mut songs: Vec<Vec<&str>> = paths.iter().filter(ours).map(|path| path.split('/').skip(1).collect()).collect();
    let all = songs.len();
    let mut at = String::new();
    for depth in 0.. {
        let mut counts = std::collections::BTreeMap::new();
        for song in songs.iter().filter(|song| song.len() > depth + 1) {
            *counts.entry(song[depth]).or_insert(0usize) += 1;
        }
        let Some((name, count)) = counts.into_iter().max_by_key(|(_, count)| *count) else { break };
        if own(&at) && (all < MANY || (count as f64) < NEARLY * all as f64) || count * 2 < all {
            break;
        }
        at = format!("{at}/{name}");
        songs.retain(|song| song.len() > depth + 1 && song[depth] == name);
    }
    (own(&at) && here(&at)).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_songs_go_where_the_music_is() {
        let many = |parts: &[(&str, usize)]| -> Vec<String> { parts.iter().flat_map(|(at, count)| (0..*count).map(move |n| format!("{at}/{n}.aiff"))).collect() };
        let shelf = |parts: &[(&str, usize)]| super::shelf(&many(parts), |_| true);
        let home = |at: &str| Some(at.to_owned());
        assert_eq!(shelf(&[("/Users/me/Music/DJ/House", 60), ("/Users/me/Music/DJ/Techno", 40), ("/Users/me/Downloads", 5)]), home("/Users/me/Music/DJ"));
        assert_eq!(shelf(&[("/Users/me/Music/DJ", 100)]), home("/Users/me/Music/DJ"));
        assert_eq!(shelf(&[("/Users/me/Music/DJ/House", 6)]), home("/Users/me/Music"));
        assert_eq!(shelf(&[("/Volumes/CRATE/A", 50), ("/Volumes/CRATE/B", 50)]), home("/Volumes/CRATE"));
        assert_eq!(shelf(&[("/Volumes/CRATE/A", 80), ("/Users/me/Music", 40)]), home("/Volumes/CRATE"));
        assert_eq!(shelf(&[("/Users/me/A", 40), ("/Users/me/B", 40), ("/Users/me/C", 40)]), None);
        assert_eq!(shelf(&[("/Users/me/A", 60), ("/Users/me/B", 40)]), home("/Users/me/A"));
        assert_eq!(shelf(&[("/Users/me/Music/PioneerDJ/Demo Tracks", 4)]), None);
        assert_eq!(shelf(&[]), None);
        assert_eq!(super::shelf(&many(&[("/Users/me/Music/DJ", 100)]), |_| false), None);
        assert_eq!(super::shelf(&["spotify:track:1".into(), "x".into(), "/".into()], |_| true), None);
    }

    fn names() -> Names {
        Names { title: "Paper / Harbor".into(), artist: "Lune: Atlas".into(), genre: "House, Deep".into(), album: "Tidal Rooms".into(), year: 2024, sure: true, ..Names::default() }
    }

    #[test]
    fn a_template_makes_safe_names() {
        let names = names();
        let facts = Facts { names: &names, stem: "01", ending: "mp3", day: "2026-12-25", seconds: 312.4 };
        assert_eq!(path("{artist} - {title}", &facts, false), ["Lune- Atlas - Paper - Harbor"]);
        assert_eq!(path("{genre}/{artist} - {title}", &facts, false), ["House", "Lune- Atlas - Paper - Harbor"]);
        assert_eq!(path("{month}/{artist} - {title}", &facts, false), ["2026-12", "Lune- Atlas - Paper - Harbor"]);
        let empty = Names { title: "../../etc".into(), ..Names::default() };
        let facts = Facts { names: &empty, ..facts };
        assert_eq!(path("{genre}/{artist} - {title}", &facts, false), ["-..-etc"]);
        let dots = Names { title: "..".into(), ..Names::default() };
        assert_eq!(path("{title}", &Facts { names: &dots, stem: "..", ..facts }, false), ["Song"]);
        let long = Names { title: "å".repeat(400), artist: "x".into(), ..Names::default() };
        assert!(path("{artist} - {title}", &Facts { names: &long, ..facts }, false)[0].len() <= MOST);
        let odd = Names { title: "What? \"Now\" *".into(), artist: "x".into(), ..Names::default() };
        assert_eq!(path("{artist} - {title}", &Facts { names: &odd, ..facts }, true), ["x - What 'Now'"]);
    }

    #[test]
    fn a_taken_name_gets_a_telling_ending_and_never_a_number() {
        let names = names();
        let facts = Facts { names: &names, stem: "01 raw", ending: "mp3", day: "2026-12-25", seconds: 312.4 };
        let all = choices(&path("{artist} - {title}", &facts, false), &facts, false);
        assert_eq!(all[1], "Lune- Atlas - Paper - Harbor (Tidal Rooms).mp3");
        assert_eq!(all[2], "Lune- Atlas - Paper - Harbor (2024).mp3");
        assert_eq!(all[3], "Lune- Atlas - Paper - Harbor (5 min 12 s).mp3");
        assert!(all.iter().all(|name| !name.contains("(1)")));
    }
}
