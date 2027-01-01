use crate::kin::{shelf, Sound};
use std::collections::{BTreeMap, HashMap};

pub const NAMES: [&str; 73] = [
    "", "140", "Acid", "Acid House", "Afro House", "Afrobeats", "Amapiano", "Ambient", "Baile Funk", "Bass House", "Bassline", "Breakbeat", "Breaks",
    "Brostep", "Dance", "Dancehall", "Deep House", "Deep Techno", "Disco", "DnB", "Downtempo", "Drum & Bass", "Dub", "Dub Techno", "Dubstep",
    "EDM", "Electro", "Electro House", "Electronica", "Footwork", "Funk", "Future Bass", "Future House", "Garage", "Gqom", "Grime",
    "Hard House", "Hard Techno", "Hardcore", "Hardstyle", "Hip-Hop", "House", "Indie Dance", "Jazz", "Jungle", "Latin", "Latin House",
    "Liquid", "Melodic House", "Melodic Techno", "Minimal", "Neurofunk", "Nu Disco", "Organic House", "Pop", "Progressive House", "Progressive Trance",
    "Psytrance", "R&B", "Reggae", "Reggaeton", "Rock", "Soul", "Soulful House", "Speed Garage", "Tech House", "Techno", "Trance", "Trap", "Tribal House",
    "Trip Hop", "UK Garage", "World",
];
const NEAR: usize = 15;
const LEAST: usize = 20;
pub const SHARE: f64 = 0.2;

fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>().replace("drumnbass", "drumbass").replace("drumandbass", "drumbass")
}

pub fn public(name: &str) -> Option<&'static str> {
    let own = plain(name);
    NAMES.iter().find(|known| !own.is_empty() && plain(known) == own).copied()
}

pub struct Known<'a> {
    pub uuid: &'a str,
    pub path: &'a str,
    pub genre: &'a str,
    pub bpm: f64,
}

pub struct Shelf {
    rows: Vec<shelf::Row>,
    places: shelf::Places,
    songs: Vec<(Sound, f64, u16)>,
    names: Vec<(&'static str, String)>,
}

fn apart(a: &Sound, b: &Sound) -> f64 {
    let axes: f64 = a.axes.iter().zip(&b.axes).map(|(a, b)| f64::from(i16::from(*a) - i16::from(*b)).powi(2)).sum();
    axes + f64::from(i16::from(a.energy) - i16::from(b.energy)).powi(2)
}

fn tempo(a: f64, b: f64) -> bool {
    [0.5, 1., 2.].iter().any(|scale| (a * scale / b - 1.).abs() < 0.06)
}

impl Shelf {
    pub fn new<'a>(rows: Vec<shelf::Row>, library: impl Iterator<Item = Known<'a>>) -> Self {
        let places = shelf::Places::new(&rows);
        let mut names: Vec<(&'static str, String)> = vec![];
        let mut found = HashMap::new();
        let mut songs = vec![];
        for song in library {
            let Some(name) = public(song.genre) else { continue };
            let sound = places.find(shelf::mark(song.uuid), shelf::mark(song.path)).and_then(|at| rows[at].sound);
            let at = *found.entry(name).or_insert_with(|| {
                names.push((name, song.genre.to_string()));
                names.len() - 1
            });
            songs.extend(sound.filter(|_| song.bpm > 0.).map(|sound| (sound, song.bpm, at as u16)));
        }
        Self { rows, places, songs, names }
    }

    pub fn near(&self, uuid: &str, path: &str, bpm: f64) -> Vec<(&'static str, f64)> {
        let Some(own) = self.places.find(shelf::mark(uuid), shelf::mark(path)).and_then(|at| self.rows[at].sound) else { return vec![] };
        self.votes(&own, bpm, None)
    }

    fn votes(&self, own: &Sound, bpm: f64, skip: Option<usize>) -> Vec<(&'static str, f64)> {
        let mut ranked: Vec<(f64, u16)> = self.songs.iter().enumerate()
            .filter(|(at, song)| Some(*at) != skip && tempo(bpm, song.1)).map(|(_, song)| (apart(own, &song.0), song.2)).collect();
        if ranked.len() < LEAST {
            return vec![];
        }
        ranked.select_nth_unstable_by(NEAR, |a, b| a.0.total_cmp(&b.0));
        let mut votes: BTreeMap<u16, usize> = BTreeMap::new();
        for (_, name) in &ranked[..NEAR] {
            *votes.entry(*name).or_default() += 1;
        }
        let mut votes: Vec<_> = votes.into_iter().map(|(name, n)| (self.names[name as usize].0, (100. * n as f64 / NEAR as f64).round() / 100.)).collect();
        votes.sort_by(|a, b| b.1.total_cmp(&a.1));
        votes.truncate(4);
        votes
    }

    pub fn own(&self, name: &str) -> Option<&str> {
        self.names.iter().find(|known| known.0 == name).map(|known| known.1.as_str())
    }

    pub fn check(&self) -> [usize; 4] {
        let mut out = [0; 4];
        for (at, song) in self.songs.iter().enumerate() {
            let votes = self.votes(&song.0, song.1, Some(at));
            let Some(first) = votes.first() else { continue };
            let own = self.names[song.2 as usize].0;
            out[0] += 1;
            out[1] += usize::from(first.0 == own);
            out[2] += usize::from(votes.iter().any(|vote| vote.0 == own && vote.1 >= SHARE));
            out[3] += usize::from(first.1 >= 0.7 && first.0 != own);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_names_are_known() {
        assert_eq!(["drum & bass", "Drum and Bass", "Drum'n'Bass", "Hip Hop", "tech house"].map(public), [Some("Drum & Bass"), Some("Drum & Bass"), Some("Drum & Bass"), Some("Hip-Hop"), Some("Tech House")]);
        assert_eq!(["", "Anna's wedding", "/Users/x"].map(public), [None; 3]);
    }

    #[test]
    fn neighbors_vote_and_keep_the_persons_spelling() {
        let row = |n: usize, energy: u8| shelf::Row { sound: Some(Sound { energy, ..Sound::default() }), ..shelf::Row::new(&format!("u{n}"), &format!("p{n}")) };
        let rows: Vec<_> = (0..60).map(|n| row(n, if n % 2 == 0 { 20 } else { 180 })).collect();
        let texts: Vec<_> = (0..60).map(|n| (format!("u{n}"), format!("p{n}"))).collect();
        let songs = texts.iter().enumerate().skip(2).map(|(n, (uuid, path))| Known { uuid, path, genre: if n % 2 == 0 { "tech house" } else { "Trance" }, bpm: 128. });
        let shelf = Shelf::new(rows, songs);
        assert_eq!(shelf.near("u0", "p0", 128.), [("Tech House", 1.)]);
        assert_eq!(shelf.near("u1", "p1", 128.), [("Trance", 1.)]);
        assert_eq!(shelf.own("Tech House"), Some("tech house"));
        assert!(shelf.near("u0", "p0", 90.).is_empty() && shelf.near("none", "none", 128.).is_empty());
    }
}
