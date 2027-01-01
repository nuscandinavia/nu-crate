use super::style;
use std::ops::Range;

pub const KINDS: usize = 23;
pub const NAMES: [&str; KINDS] = [
    "Rollers", "Liquid", "Neuro", "Jump Up", "4x4", "Jungle", "Dancefloor", "Deep", "Bassline", "Brostep", "House", "Bass House", "UK Garage", "Techno", "Hard Dance", "Afro",
    "Brazilian Funk", "Club", "Breaks", "Trap", "Hip-Hop", "Pop", "Rock",
];
pub const PACKED: usize = KINDS.div_ceil(2);
const FULL: f32 = 15.;
const ROUNDS: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kind(pub [u8; PACKED]);

pub fn even(mut parts: [f32; KINDS]) -> [f32; KINDS] {
    let whole: f32 = parts.iter().sum();
    parts.iter_mut().for_each(|p| *p = if whole > 0. { *p / whole } else { 0. });
    parts
}

impl Kind {
    pub fn new(parts: &[f32; KINDS], kick: f32) -> Self {
        let parts = even(*parts);
        let small = |k: usize| parts.get(k).map_or((kick * FULL).round() as u8, |p| (p.sqrt() * FULL).round() as u8);
        Self(std::array::from_fn(|i| small(2 * i) | small(2 * i + 1) << 4))
    }

    pub fn parts(&self) -> [f32; KINDS] {
        even(std::array::from_fn(|k| f32::from(self.0[k / 2] >> (k % 2 * 4) & 15).powi(2)))
    }

    pub fn kick(&self) -> f32 {
        f32::from(self.0[PACKED - 1] >> 4) / FULL
    }

}

pub fn family(parent: u8) -> Range<usize> {
    match parent {
        1 => 0..style::DNB.len(),
        2 => style::DNB.len()..style::DNB.len() + style::DUB.len(),
        _ => 0..0,
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Trust {
    pub genre: f32,
    pub people: f32,
    pub label: f32,
    pub style: f32,
    pub alike: f32,
    pub doubt: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Clue {
    pub heard: Option<Kind>,
    pub genre: u32,
    pub label: u32,
    pub people: [u32; super::people::MOST],
    pub parent: u8,
    pub style: Option<[f32; style::STYLES]>,
}

#[derive(Clone)]
struct Group {
    sum: [f32; KINDS],
    count: f32,
}

impl Default for Group {
    fn default() -> Self {
        Self { sum: [0.; KINDS], count: 0. }
    }
}

impl Group {
    fn add(&mut self, parts: &[f32; KINDS]) {
        self.sum.iter_mut().zip(parts).for_each(|(s, p)| *s += p);
        self.count += 1.;
    }
    fn lean(&self, own: Option<&[f32; KINDS]>, usual: &[f32; KINDS], calm: f32) -> [f32; KINDS] {
        let count = self.count - f32::from(u8::from(own.is_some()));
        std::array::from_fn(|k| ((self.sum[k] - own.map_or(0., |o| o[k])).max(0.) / usual[k] + calm) / (count + calm))
    }
}

fn push(parts: &mut [f32; KINDS], lean: [f32; KINDS], trust: f32) {
    parts.iter_mut().zip(lean).for_each(|(p, l)| *p *= l.max(0.01).powf(trust));
}

fn alike(clues: &[Clue]) -> [[f32; KINDS]; KINDS] {
    let mut near = [[0f32; KINDS]; KINDS];
    for parts in clues.iter().filter_map(|c| c.heard).map(|h| h.parts()) {
        for (own, row) in parts.iter().zip(&mut near).filter(|(own, _)| **own > 0.) {
            row.iter_mut().zip(parts).for_each(|(r, p)| *r += own * p);
        }
    }
    near.map(even)
}

fn styled(clue: &Clue, parts: &mut [f32; KINDS], trust: f32) {
    if let Some(style) = clue.style {
        let own = &mut parts[family(clue.parent)];
        let whole: f32 = own.iter().sum();
        own.iter_mut().zip(style).for_each(|(p, s)| *p += (whole * s - *p) * trust);
    }
}

pub fn blend(clues: &[Clue], trust: &Trust) -> Vec<Option<[f32; KINDS]>> {
    let mut all = Group::default();
    clues.iter().filter_map(|c| c.heard).for_each(|h| all.add(&h.parts()));
    let usual = even(std::array::from_fn(|k| all.sum[k] / all.count.max(1.) + 0.004));
    let near = alike(clues);
    let size = |of: fn(&Clue) -> u32| clues.iter().map(of).max().unwrap_or(0) as usize + 1;
    let mut genres = vec![Group::default(); size(|c| c.genre)];
    let mut labels = vec![Group::default(); size(|c| c.label)];
    let mut people = vec![Group::default(); size(|c| c.people.into_iter().max().unwrap_or(0))];
    let sound = |c: &Clue| c.heard.map_or(usual, |h| h.parts());
    let mut parts: Vec<[f32; KINDS]> = clues.iter().map(sound).collect();
    for _ in 0..ROUNDS {
        genres.iter_mut().for_each(|g| *g = Group::default());
        clues.iter().zip(&parts).filter(|(c, _)| c.heard.is_some()).for_each(|(c, own)| genres[c.genre as usize].add(own));
        for (c, own) in clues.iter().zip(&mut parts).filter(|(c, _)| c.genre > 0) {
            *own = sound(c);
            push(own, genres[c.genre as usize].lean(None, &usual, 3.), trust.genre);
            *own = even(*own);
        }
    }
    let plain = |c: &Clue| c.genre == 0 || genres[c.genre as usize].count == 0.;
    for (c, own) in clues.iter().zip(&mut parts).filter(|(c, _)| c.parent > 0) {
        if plain(c) {
            let range = family(c.parent);
            own.iter_mut().enumerate().filter(|(k, _)| !range.contains(k)).for_each(|(_, p)| *p = 0.);
            *own = even(*own);
        }
        styled(c, own, trust.style);
    }
    let told = |c: &Clue| c.heard.is_some() || c.parent > 0 || !plain(c);
    for (c, own) in clues.iter().zip(&parts).filter(|(c, _)| told(c)) {
        labels[c.label as usize].add(own);
        c.people.iter().filter(|p| **p > 0).for_each(|p| people[*p as usize].add(own));
    }
    let finish = |(c, own): (&Clue, &[f32; KINDS])| {
        let mine = told(c).then_some(own);
        let folk: Vec<_> = c.people.iter().map(|p| &people[*p as usize]).filter(|g| g.count > f32::from(u8::from(mine.is_some()))).map(|g| g.lean(mine, &usual, 2.)).collect();
        if mine.is_none() && folk.is_empty() {
            return None;
        }
        let mut parts = *own;
        if !folk.is_empty() {
            push(&mut parts, std::array::from_fn(|k| folk.iter().map(|f| f[k]).sum::<f32>() / folk.len() as f32), trust.people);
        }
        if c.label > 0 {
            push(&mut parts, labels[c.label as usize].lean(mine, &usual, 4.), trust.label);
        }
        let mut parts = even(parts);
        styled(c, &mut parts, trust.style);
        let related: [f32; KINDS] = std::array::from_fn(|k| (0..KINDS).map(|l| parts[l] * near[l][k]).sum());
        let own = |k: usize| parts[k] + (related[k] - parts[k]) * trust.alike;
        Some(std::array::from_fn(|k| (own(k) + (usual[k] - own(k)) * trust.doubt) / usual[k].sqrt()))
    };
    clues.iter().zip(&parts).map(finish).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRUST: Trust = super::super::weights::WEIGHTS.trust;

    fn only(shares: &[(usize, f32)]) -> Kind {
        let mut parts = [0.; KINDS];
        shares.iter().for_each(|(k, p)| parts[*k] = *p);
        Kind::new(&parts, 0.)
    }
    fn at(name: &str) -> usize {
        NAMES.iter().position(|n| *n == name).unwrap()
    }
    fn top(parts: &Option<[f32; KINDS]>) -> &'static str {
        let parts = parts.unwrap();
        NAMES[(0..KINDS).max_by(|a, b| parts[*a].total_cmp(&parts[*b])).unwrap()]
    }

    #[test]
    fn a_kind_is_twelve_bytes_and_comes_back_close() {
        let mut parts = [0.; KINDS];
        parts[at("UK Garage")] = 0.6;
        parts[at("House")] = 0.3;
        parts[at("Rock")] = 0.1;
        let kind = Kind::new(&parts, 0.8);
        assert_eq!(std::mem::size_of_val(&kind), 12);
        assert!(kind.parts().iter().zip(parts).all(|(a, b)| (a - b).abs() < 0.04), "{:?}", kind.parts());
        assert!((kind.parts().iter().sum::<f32>() - 1.).abs() < 1e-5);
        assert!((kind.kick() - 0.8).abs() < 0.04);
        assert_eq!(Kind::default().parts(), [0.; KINDS]);
        assert_eq!(Kind::default().kick(), 0.);
    }

    #[test]
    fn what_a_genre_tag_means_comes_from_the_songs_that_carry_it() {
        let (house, garage) = (at("House"), at("UK Garage"));
        let mut clues: Vec<Clue> = (0..120).map(|i| Clue { heard: Some(if i < 60 { only(&[(house, 0.9), (garage, 0.1)]) } else { only(&[(garage, 0.9), (house, 0.1)]) }), genre: 1 + i / 60, ..Clue::default() }).collect();
        let unsure = Some(only(&[(house, 0.45), (garage, 0.55)]));
        clues.push(Clue { heard: unsure, ..Clue::default() });
        clues.push(Clue { heard: unsure, genre: 1, ..Clue::default() });
        clues.push(Clue { genre: 1, ..Clue::default() });
        clues.push(Clue::default());
        let all = blend(&clues, &TRUST);
        assert_eq!((top(&all[0]), top(&all[70])), ("House", "UK Garage"));
        assert_eq!((top(&all[120]), top(&all[121]), top(&all[122])), ("UK Garage", "House", "House"));
        assert!(all[123].is_none());
    }

    #[test]
    fn the_sound_outweighs_a_wrong_tag() {
        let (rollers, garage) = (at("Rollers"), at("UK Garage"));
        let mut clues: Vec<Clue> = (0..200).map(|i| Clue { heard: Some(only(&[(if i < 100 { rollers } else { garage }, 1.)])), genre: 1 + i / 100, ..Clue::default() }).collect();
        clues.push(Clue { heard: Some(only(&[(garage, 1.)])), genre: 1, ..Clue::default() });
        assert_eq!(top(&blend(&clues, &TRUST)[200]), "UK Garage");
    }

    #[test]
    fn an_artist_s_other_songs_help_a_song_nobody_has_heard() {
        let techno = at("Techno");
        let person = |n: u32| std::array::from_fn(|i| if i == 0 { n } else { 0 });
        let mut clues: Vec<Clue> = (0..20).map(|i| Clue { heard: Some(only(&[(if i < 6 { techno } else { i as usize % 9 }, 1.)])), people: person(if i < 6 { 1 } else { 0 }), ..Clue::default() }).collect();
        clues.push(Clue { people: person(1), ..Clue::default() });
        assert_eq!(top(&blend(&clues, &TRUST)[20]), "Techno");
    }

    #[test]
    fn an_empty_library_is_fine() {
        assert!(blend(&[], &TRUST).is_empty());
        assert!(blend(&[Clue::default()], &TRUST)[0].is_none());
    }
}
