use serde::{Deserialize, Serialize};

pub const MOST: usize = 64 << 10;
pub const LARGEST: u64 = 1 << 40;
const BUILDS: u64 = 1 << 40;

pub type Number = [u32; 4];

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct Release {
    pub version: String,
    pub build: u64,
    pub minimum: String,
    pub page: String,
    pub size: u64,
    pub sha256: String,
}

pub fn number(text: &str) -> Option<Number> {
    let mut out = [0; 4];
    for (index, part) in text.split('.').enumerate() {
        let sound = (1..=9).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()) && (part == "0" || !part.starts_with('0'));
        *out.get_mut(index)? = sound.then(|| part.parse().ok()).flatten()?;
    }
    Some(out)
}

pub fn version(text: &str) -> Option<Number> {
    dated(text).or_else(|| number(text))
}

fn dated(text: &str) -> Option<Number> {
    let (day, again) = text.split_once('.').map_or((text, None), |(day, again)| (day, Some(again)));
    let &[a, b, c, d, b'-', e, f, b'-', g, h] = day.as_bytes() else { return None };
    let figure = |digits: &[u8]| digits.iter().try_fold(0, |sum, b| b.is_ascii_digit().then(|| sum * 10 + (b - b'0') as u32));
    let (year, month, day) = (figure(&[a, b, c, d])?, figure(&[e, f])?, figure(&[g, h])?);
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 => 28 + leap as u32,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    let again = again.map_or(Some(0), |n| build(n).filter(|_| !n.starts_with('0')).filter(|n| (2..100).contains(n)).map(|n| n as u32))?;
    (year >= 2027 && (1..=days).contains(&day)).then_some([year, month, day, again])
}

pub fn build(text: &str) -> Option<u64> {
    let sound = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    sound.then(|| text.parse().ok()).flatten().filter(|n| (1..BUILDS).contains(n))
}

fn word(text: &str, most: usize, spare: &str) -> bool {
    (1..=most).contains(&text.len()) && text.chars().all(|c| c.is_ascii_alphanumeric() || spare.contains(c)) && !matches!(text, "." | "..")
}

pub fn repository(text: &str) -> Option<(&str, &str)> {
    text.split_once('/').filter(|(owner, name)| {
        word(owner, 39, "-") && !owner.starts_with('-') && !owner.ends_with('-') && !owner.contains("--") && word(name, 100, "-_.")
    })
}

pub fn source(repository: &str) -> String {
    format!("https://github.com/{repository}/releases/latest/download/latest.json")
}

pub fn page(repository: &str, version: &str) -> String {
    format!("https://github.com/{repository}/releases/tag/{version}")
}

pub fn ours(page: &str, repository: &str) -> bool {
    let Some(rest) = page.strip_prefix("https://github.com/") else { return false };
    let parts: Vec<&str> = rest.split('/').collect();
    let [owner, name, "releases", place @ ..] = parts.as_slice() else { return false };
    let same = self::repository(repository).is_some_and(|(a, b)| a.eq_ignore_ascii_case(owner) && b.eq_ignore_ascii_case(name));
    same && match place {
        ["latest"] => true,
        ["tag", tag] => word(tag, 100, "-_."),
        _ => false,
    }
}

pub fn read(bytes: &[u8], repository: &str) -> Result<Release, &'static str> {
    if bytes.len() > MOST {
        return Err("The file is too large.");
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "The file is not UTF-8.")?;
    if !text.trim_start().starts_with('{') {
        return Err("Expected a JSON object.");
    }
    let out: Release = serde_json::from_str(text).map_err(|_| "The release fields are missing, repeated or malformed.")?;
    version(&out.version).ok_or("The version must be a date like 2027-01-01.")?;
    number(&out.minimum).ok_or("The minimum macOS must be a number like 14.0.")?;
    if !(1..BUILDS).contains(&out.build) || !(1..LARGEST).contains(&out.size) {
        return Err("The build or download size is out of range.");
    }
    if !ours(&out.page, repository) {
        return Err("The page is not a release of this repository on GitHub.");
    }
    if out.sha256.len() != 64 || !out.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Expected a SHA-256 digest with 64 hexadecimal digits.");
    }
    Ok(out)
}
