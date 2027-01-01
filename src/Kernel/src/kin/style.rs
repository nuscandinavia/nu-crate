pub const STYLES: usize = 7;
pub const PARENTS: usize = 3;

pub const DNB: [&str; 7] = ["Rollers", "Liquid", "Neuro", "Jump Up", "4x4", "Jungle", "Dancefloor"];
pub const DUB: [&str; 3] = ["Deep", "Bassline", "Brostep"];
const WORDS: [(&str, u8, usize); 11] = [
    ("ROLL", 1, 0),
    ("LIQ", 1, 1),
    ("NEU", 1, 2),
    ("NEURO", 1, 2),
    ("JUMP", 1, 3),
    ("4X4", 1, 4),
    ("JUNG", 1, 5),
    ("JUNGLE", 1, 5),
    ("DANCE", 1, 6),
    ("BASS", 2, 1),
    ("BRO", 2, 2),
];
const CHOICE: f32 = 0.6;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mixture {
    pub parent: u8,
    pub parts: [u8; STYLES],
}

pub fn parent(genre: &str) -> u8 {
    let plain: String = genre.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
    match plain.as_str() {
        "dnb" | "db" | "drumbass" | "drumandbass" | "drumnbass" => 1,
        "dubstep" | "140" => 2,
        _ => 0,
    }
}

pub fn place(parent: u8, style: &str) -> Option<usize> {
    let names: &[&str] = match parent {
        1 => &DNB,
        2 => &DUB,
        _ => &[],
    };
    names.iter().position(|n| n.eq_ignore_ascii_case(style))
}

fn painted(_: u8, _: u8) -> Option<usize> {
    None
}

fn named(parent: u8, texts: [&str; 2]) -> [bool; STYLES] {
    let mut found = [false; STYLES];
    for word in texts.iter().flat_map(|t| t.split(|c: char| !c.is_alphanumeric())).filter(|w| !w.is_empty()) {
        for (name, of, at) in WORDS {
            found[at] |= of == parent && word.eq_ignore_ascii_case(name);
        }
    }
    found
}

impl Mixture {
    pub fn new(parent: u8, parts: &[f32]) -> Option<Self> {
        let whole: f32 = parts.iter().sum();
        if parent == 0 || parts.len() > STYLES || !whole.is_finite() || whole <= 0. || parts.iter().any(|p| *p < 0.) {
            return None;
        }
        let mut out = [0; STYLES];
        out.iter_mut().zip(parts).for_each(|(o, p)| *o = (p / whole * 255.).round() as u8);
        Some(Self { parent, parts: out })
    }

    pub fn only(parent: u8, style: usize) -> Self {
        Self { parent, parts: std::array::from_fn(|i| if i == style { 255 } else { 0 }) }
    }

    pub fn parts(&self) -> [f32; STYLES] {
        let whole = self.parts.iter().map(|p| f32::from(*p)).sum::<f32>().max(1.);
        self.parts.map(|p| f32::from(p) / whole)
    }

    pub fn top(&self) -> usize {
        (0..STYLES).rev().max_by_key(|i| self.parts[*i]).unwrap_or(0)
    }

    pub fn toward(self, choice: Self, share: f32) -> Self {
        let (own, chosen) = (self.parts(), choice.parts());
        let parts: [f32; STYLES] = std::array::from_fn(|i| own[i] * (1. - share) + chosen[i] * share);
        Self::new(self.parent, &parts).unwrap_or(self)
    }
}

pub fn chosen(parent: u8, words: [&str; 2], color: u8) -> Option<Mixture> {
    let named = named(parent, words);
    let parts = named.map(|n| f32::from(u8::from(n)));
    Mixture::new(parent, &parts).or_else(|| painted(parent, color).map(|at| Mixture::only(parent, at)))
}

pub fn settle(measured: Option<Mixture>, choice: Option<Mixture>) -> Option<Mixture> {
    match (measured, choice) {
        (Some(own), Some(choice)) if own.parent != choice.parent => Some(choice),
        (Some(own), Some(choice)) if choice.parts[own.top()] == 255 => Some(own),
        (Some(own), Some(choice)) => Some(own.toward(choice, CHOICE)),
        (own, choice) => own.or(choice),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mixture_keeps_its_shares() {
        let m = Mixture::new(1, &[0.55, 0.05, 0.40, 0., 0., 0., 0.]).unwrap();
        assert_eq!(m.top(), 0);
        assert!((m.parts()[2] - 0.40).abs() < 0.003);
        assert_eq!(Mixture::new(0, &[1.]), None);
        assert_eq!(Mixture::new(1, &[0.; 7]), None);
        assert_eq!(Mixture::new(1, &[f32::NAN]), None);
    }

    #[test]
    fn a_color_says_nothing_and_a_genre_has_many_spellings() {
        assert!((1..9).all(|color| chosen(1, ["", ""], color).is_none() && chosen(2, ["", ""], color).is_none()));
        assert_eq!(["Drum & Bass", "Drum and Bass", "drum'n'bass", "DnB", "D&B"].map(parent), [1; 5]);
        assert_eq!(["Dubstep", "Dub", "House", ""].map(parent), [2, 0, 0, 0]);
    }

}
