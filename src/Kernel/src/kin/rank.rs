use super::{
    kind::{self, Clue, Kind, Trust, KINDS},
    people, shelf, style, Mixture, Sound, AXES, POINT, UNIT,
};
use crate::{
    keys, matching,
    sets::{Past, Seen},
};
use std::collections::{HashMap, HashSet};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Match {
    pub index: u32,
    pub pitch: f32,
    pub relation: u8,
    pub steps: i8,
    pub octave: i8,
    pub shift: i8,
    pub sets: u8,
    pub energy: u8,
    pub heard: u8,
    pub why: [u8; 2],
    pub fits: u8,
}

pub const UNKNOWN: u8 = 255;

pub mod why {
    pub const TEMPO: u8 = 1;
    pub const KEY: u8 = 2;
    pub const ENERGY: u8 = 3;
    pub const LIFT: u8 = 4;
    pub const SOUND: u8 = 5;
    pub const STYLE: u8 = 6;
    pub const PEOPLE: u8 = 7;
    pub const LABEL: u8 = 8;
    pub const SETS: u8 = 9;
    pub const LATELY: u8 = 10;
    pub const RATING: u8 = 11;
}

const TEMPO: usize = 0;
const KEY: usize = 1;
const ENERGY: usize = 2;
const SOUND: usize = 3;
const STYLE: usize = 4;
const PEOPLE: usize = 5;
const LABEL: usize = 6;
const SETS: usize = 7;
const LATELY: usize = 8;
const RATING: usize = 9;
pub const PARTS: usize = 10;
const REACH: f32 = 6.005;
const CLOSE: u8 = 3;
const PAIRS: usize = 8;
const OTHER: f32 = -1.5;
const NAMES: [u8; PARTS] = [
    why::TEMPO, why::KEY, why::ENERGY, why::SOUND, why::STYLE, why::PEOPLE, why::LABEL, why::SETS, why::LATELY, why::RATING,
];

#[derive(Clone, Copy, Debug, Default)]
pub struct Weights {
    pub pitch: f32,
    pub off: f32,
    pub far: f32,
    pub half: f32,
    pub exact: f32,
    pub key: [f32; 7],
    pub shifted: f32,
    pub apart: f32,
    pub drop: f32,
    pub sound: [f32; AXES],
    pub genre: f32,
    pub kind: f32,
    pub least: f32,
    pub kick: f32,
    pub trust: Trust,
    pub year: f32,
    pub people: f32,
    pub album: f32,
    pub label: f32,
    pub next: f32,
    pub near: f32,
    pub together: f32,
    pub again: f32,
    pub lately: f32,
    pub stars: f32,
    pub liked: f32,
    pub heard: f32,
    pub rest: f32,
}

#[derive(Default)]
pub struct Entry<'a> {
    pub uuid: &'a str,
    pub path: &'a str,
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub genre: &'a str,
    pub key: &'a str,
    pub label: &'a str,
    pub released: &'a str,
    pub words: &'a str,
    pub tags: &'a str,
    pub bpm: f64,
    pub rating: u8,
    pub color: u8,
}

#[derive(Clone, Copy, Default)]
struct Song {
    bpm: f64,
    key: u8,
    rating: u8,
    month: u16,
    genre: u32,
    label: u32,
    album: u32,
    twin: u32,
    people: [u32; people::MOST],
    sound: Option<Sound>,
    clue: Clue,
    kind: Option<[f32; KINDS]>,
}

#[derive(Default)]
struct Names {
    codes: HashMap<u64, u32>,
}

impl Names {
    fn code(&mut self, name: &str) -> u32 {
        if name.is_empty() {
            return 0;
        }
        let next = self.codes.len() as u32 + 1;
        *self.codes.entry(shelf::mark(name)).or_insert(next)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Ask<'a> {
    pub song: Option<usize>,
    pub bpm: f64,
    pub key: u8,
    pub free: bool,
    pub synced: bool,
    pub heard: &'a [u32],
}

pub struct Pool {
    songs: Vec<Song>,
    kin: Vec<(Option<Mixture>, Option<Kind>)>,
    past: Past,
    lately: Vec<f32>,
    usual: f32,
    names: [Names; 5],
    pub weights: Weights,
}

fn day(name: &str) -> String {
    name.trim().to_lowercase()
}

impl Pool {
    pub fn new(entries: &[Entry], rows: &[shelf::Row], plays: &[u32], ends: &[u32], weights: Weights) -> Option<Self> {
        let past = Past::new(plays, ends)?;
        if plays.iter().any(|p| *p as usize >= entries.len()) {
            return None;
        }
        let places = shelf::Places::new(rows);
        let mut pool = Self {
            songs: Vec::with_capacity(entries.len()),
            kin: Vec::with_capacity(entries.len()),
            lately: vec![],
            past,
            usual: 0.,
            names: Default::default(),
            weights,
        };
        for entry in entries {
            let row = places.find(shelf::mark(entry.uuid), shelf::mark(entry.path)).map(|at| rows[at]);
            pool.kin.push((row.and_then(|r| r.mixture), row.and_then(|r| r.kind)));
            let mut song = pool.song(entry, pool.songs.len());
            song.sound = row.and_then(|r| r.sound);
            pool.songs.push(song);
        }
        let mut months: Vec<u16> = pool.songs.iter().map(|s| s.month).filter(|m| *m > 0).collect();
        if !months.is_empty() {
            let middle = months.len() / 2;
            pool.usual = f32::from(*months.select_nth_unstable(middle).1);
        }
        pool.lately = pool.past.lately(entries.len());
        pool.blend();
        Some(pool)
    }

    fn song(&mut self, e: &Entry, at: usize) -> Song {
        let [genres, labels, albums, twins, folk] = &mut self.names;
        let found = people::people(e.artist, e.title);
        let mut codes = [0; people::MOST];
        let album = if e.album.is_empty() { String::new() } else { format!("{}\n{}", day(e.album), day(e.artist)) };
        let twin = if e.title.is_empty() { String::new() } else { format!("{}\n{}", day(e.title), found.first().map_or("", String::as_str)) };
        codes.iter_mut().zip(found).for_each(|(code, name)| *code = folk.code(&name));
        let parent = style::parent(e.genre);
        let (genre, label) = (genres.code(&day(e.genre)), labels.code(&day(e.label)));
        let mixture = style::settle(self.kin[at].0.filter(|m| m.parent == parent), style::chosen(parent, [e.words, e.tags], e.color));
        Song {
            bpm: e.bpm,
            key: keys::code(e.key),
            rating: e.rating.min(5),
            month: people::month(e.released),
            genre,
            label,
            album: albums.code(&album),
            twin: twins.code(&twin),
            people: codes,
            sound: None,
            clue: Clue { heard: self.kin[at].1, genre, label, people: codes, parent, style: mixture.map(|m| m.parts()) },
            kind: None,
        }
    }

    pub fn blend(&mut self) {
        let clues: Vec<Clue> = self.songs.iter().map(|s| s.clue).collect();
        for (song, kind) in self.songs.iter_mut().zip(kind::blend(&clues, &self.weights.trust)) {
            song.kind = kind;
        }
    }

    pub fn update<'a, 'b: 'a>(&mut self, changes: impl Iterator<Item = (usize, &'a Entry<'b>)>) -> bool {
        for (at, entry) in changes {
            if at >= self.songs.len() {
                return false;
            }
            let sound = self.songs[at].sound;
            self.songs[at] = Song { sound, ..self.song(entry, at) };
        }
        self.blend();
        true
    }

    pub fn len(&self) -> usize {
        self.songs.len()
    }

    pub fn covered(&self) -> usize {
        self.songs.iter().filter(|s| s.sound.is_some()).count()
    }

    pub fn past(&mut self, plays: &[u32], ends: &[u32]) -> bool {
        let Some(past) = Past::new(plays, ends).filter(|_| plays.iter().all(|p| (*p as usize) < self.songs.len())) else { return false };
        self.lately = past.lately(self.songs.len());
        self.past = past;
        true
    }

    pub fn key(&self, at: usize) -> u8 {
        self.songs.get(at).map_or(0, |s| s.key)
    }

    pub fn near(&self, song: u32) -> Vec<(u32, Seen, f32)> {
        self.past.around(song).into_iter().map(|(id, seen)| (id, seen, self.lately[id as usize])).collect()
    }

    pub fn energy(&self, at: usize) -> u8 {
        self.songs.get(at).and_then(|s| s.sound).map_or(UNKNOWN, |s| s.energy)
    }

    pub fn rank(&self, ask: &Ask) -> Vec<Match> {
        self.scored(ask, |_, _| true).0
    }

    pub fn list(&self, ask: &Ask) -> (Vec<Match>, usize) {
        let mut found = self.judge(ask, self.songs.iter().enumerate(), |_, _| true);
        let mut pairs: Vec<usize> = (0..found.len()).filter(|at| matches!(found[*at].0, Match { sets: 1.., fits: 1, heard: 0, .. })).collect();
        pairs.sort_by(|a, b| found[*b].2.total_cmp(&found[*a].2));
        pairs.truncate(PAIRS);
        let mut list: Vec<Match> = pairs.iter().map(|at| found[*at].0).collect();
        pairs.sort_unstable_by(|a, b| b.cmp(a));
        pairs.iter().for_each(|at| { found.remove(*at); });
        let known = list.len();
        list.extend(found.iter().map(|f| f.0));
        (list, known)
    }

    pub fn scored(&self, ask: &Ask, keep: impl Fn(usize, &Match) -> bool) -> (Vec<Match>, Vec<f32>) {
        self.judge(ask, self.songs.iter().enumerate(), keep).into_iter().map(|(m, score, _)| (m, score)).unzip()
    }

    pub(crate) fn scores_for(&self, ask: &Ask, candidates: &[usize]) -> impl Iterator<Item = (usize, f32)> {
        let songs = candidates.iter().map(|&at| (at, &self.songs[at]));
        self.judge(ask, songs, |_, _| true).into_iter().map(|(m, score, _)| (m.index as usize, score))
    }

    fn judge<'a>(&self, ask: &Ask, songs: impl ExactSizeIterator<Item = (usize, &'a Song)>, keep: impl Fn(usize, &Match) -> bool) -> Vec<(Match, f32, f32)> {
        let w = &self.weights;
        let me = ask.song.and_then(|at| self.songs.get(at)).copied().unwrap_or_default();
        let near = ask.song.map(|at| self.past.around(at as u32)).unwrap_or_default();
        let heard: HashSet<u32> = ask.heard.iter().copied().collect();
        let mut twins: HashSet<u32> = ask.heard.iter().filter_map(|h| self.songs.get(*h as usize)).map(|s| s.twin).collect();
        twins.insert(me.twin);
        twins.remove(&0);
        let mut found = Vec::with_capacity(songs.len());
        let mut parts: Vec<[f32; PARTS]> = Vec::with_capacity(songs.len());
        let (mut sums, mut known) = ([0f64; PARTS], [0u32; PARTS]);
        for (at, song) in songs.filter(|(at, _)| ask.song != Some(*at)) {
            let mut m = Match { index: at as u32, energy: song.sound.map_or(UNKNOWN, |s| s.energy), ..Match::default() };
            let mut p = [f32::NAN; PARTS];
            if let Some((pitch, octave)) = matching::tempo(song.bpm, ask.bpm) {
                (m.pitch, m.octave) = (pitch as f32, octave);
                let off = m.pitch.abs();
                p[TEMPO] = w.pitch * (off.min(20.) + (off - 20.).max(0.) * 0.25)
                    + w.off * off.min(2.)
                    + w.far * (off - 6.).clamp(0., 14.)
                    + if octave != 0 { w.half } else { 0. }
                    + if off < 0.05 { w.exact } else { 0. };
                if ask.free {
                    m.shift = (12. * (1. + pitch / 100.).log2()).round().clamp(-12., 12.) as i8;
                }
            }
            if ask.synced && !ask.free {
                m.shift = keys::reach(song.key, ask.key);
            }
            if let Some((relation, steps)) = matching::relate(keys::shifted(song.key, m.shift), ask.key) {
                (m.relation, m.steps) = (relation, steps);
                p[KEY] = w.key[usize::from(relation)] + if ask.synced && !ask.free { w.shifted * f32::from(m.shift.abs()) } else { 0. };
            }
            if let (Some(own), Some(other)) = (me.sound, song.sound) {
                let step = (f32::from(other.energy) - f32::from(own.energy)) / POINT;
                p[ENERGY] = w.apart * step.abs() + w.drop * (-step).max(0.);
                p[SOUND] = own.axes.iter().zip(other.axes).zip(w.sound).map(|((a, b), w)| w * f32::from((i16::from(*a) - i16::from(b)).abs())).sum::<f32>() / UNIT;
            }
            let mut same_kind = 0.;
            let month = |m: u16| if m == 0 { self.usual } else { f32::from(m) };
            p[STYLE] = w.year * (month(song.month) - month(me.month)).abs().min(60.) / 24.;
            if me.genre > 0 && me.genre == song.genre {
                p[STYLE] += w.genre;
            }
            if let (Some(own), Some(other)) = (me.clue.heard, song.clue.heard) {
                p[STYLE] += w.kick * (own.kick() - other.kick()).abs();
            }
            if let (Some(own), Some(other)) = (&me.kind, &song.kind) {
                let same: f32 = own.iter().zip(other).map(|(a, b)| a * b).sum();
                same_kind = same.max(1e-6).ln();
                p[STYLE] += w.kind * same_kind.max(w.least);
            }
            p[PEOPLE] = 0.;
            if me.people.iter().any(|a| *a > 0 && song.people.contains(a)) {
                p[PEOPLE] += w.people;
            }
            if me.album > 0 && me.album == song.album {
                p[PEOPLE] += w.album;
            }
            p[LABEL] = if me.label > 0 && me.label == song.label { w.label } else { 0. };
            let lately = self.lately[at];
            p[LATELY] = w.lately * lately;
            p[SETS] = 0.;
            if let Some(seen) = near.get(&(at as u32)) {
                let log = |v: u32| (v as f32).ln_1p();
                m.sets = seen.sets.min(255) as u8;
                m.fits = u8::from(same_kind > OTHER || seen.next > 0);
                p[SETS] = w.next * log(seen.next) + w.near * log(seen.near) + w.together * log(seen.together) + w.again * lately;
            }
            p[RATING] = w.stars * f32::from(song.rating) / 5. + if song.rating > 3 { w.liked } else { 0. };
            m.heard = u8::from(heard.contains(&(at as u32)) || twins.contains(&song.twin));
            if !keep(at, &m) {
                continue;
            }
            for i in 0..PARTS {
                if !p[i].is_nan() {
                    sums[i] += f64::from(p[i]);
                    known[i] += 1;
                }
            }
            found.push(m);
            parts.push(p);
        }
        let usual: [f32; PARTS] = std::array::from_fn(|i| if known[i] == 0 { 0. } else { (sums[i] / f64::from(known[i])) as f32 });
        let mut order: Vec<(f32, u32, f32)> = Vec::with_capacity(found.len());
        for (at, (m, p)) in found.iter_mut().zip(&parts).enumerate() {
            let lift: [f32; PARTS] = std::array::from_fn(|i| if p[i].is_nan() { 0. } else { p[i] - usual[i] });
            m.fits &= u8::from(m.relation <= CLOSE && m.pitch.abs() <= REACH);
            m.why = reasons(&lift, &me, &self.songs[m.index as usize]);
            let whole: f32 = lift.iter().sum();
            let lead = lift[TEMPO] + lift[KEY] + lift[STYLE];
            let score = if w.rest > 0. { lead + w.rest * ((whole - lead) / w.rest).tanh() } else { whole };
            order.push((-score - w.heard * f32::from(m.heard), at as u32, whole));
        }
        order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        order.iter().map(|o| (found[o.1 as usize], -o.0, o.2)).collect()
    }
}

fn reasons(lift: &[f32; PARTS], me: &Song, song: &Song) -> [u8; 2] {
    let (mut first, mut second) = ((0.05, 0), (0.05, 0));
    for (value, name) in lift.iter().zip(NAMES) {
        if *value > first.0 {
            second = first;
            first = (*value, name);
        } else if *value > second.0 {
            second = (*value, name);
        }
    }
    let up = matches!((me.sound, song.sound), (Some(a), Some(b)) if b.energy >= a.energy.saturating_add(20));
    [first.1, second.1].map(|name| if name == why::ENERGY && up { why::LIFT } else { name })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kin::weights::WEIGHTS;

    #[derive(Clone)]
    struct Draft {
        name: String,
        artist: String,
        genre: &'static str,
        key: &'static str,
        label: &'static str,
        words: &'static str,
        bpm: f64,
        rating: u8,
        color: u8,
        sound: Option<Sound>,
        mixture: Option<Mixture>,
    }

    fn song(n: usize) -> Draft {
        Draft {
            name: format!("song {n}"), artist: format!("artist {n}"), genre: "DNB", key: "8A", label: "", words: "", bpm: 174., rating: 0, color: 0,
            sound: Some(Sound { energy: 120, axes: [0; AXES] }), mixture: None,
        }
    }

    fn pool(songs: &[Draft], sets: &[&[u32]]) -> Pool {
        let entries: Vec<Entry> = songs.iter().map(entry).collect();
        let rows: Vec<shelf::Row> = songs.iter().map(|s| shelf::Row { sound: s.sound, mixture: s.mixture, ..shelf::Row::new(&s.name, "") }).collect();
        let ends: Vec<u32> = sets.iter().scan(0, |n, s| { *n += s.len() as u32; Some(*n) }).collect();
        Pool::new(&entries, &rows, &sets.concat(), &ends, WEIGHTS).unwrap()
    }
    fn entry(s: &Draft) -> Entry<'_> {
        Entry { uuid: &s.name, title: &s.name, artist: &s.artist, genre: s.genre, key: s.key, label: s.label, words: s.words, bpm: s.bpm, rating: s.rating, color: s.color, ..Entry::default() }
    }
    fn ask(pool: &Pool) -> Ask<'static> {
        Ask { song: Some(0), bpm: 174., key: pool.key(0), ..Ask::default() }
    }
    fn order(found: &[Match]) -> Vec<u32> {
        found.iter().map(|m| m.index).collect()
    }
    fn songs(count: usize, edit: impl Fn(usize, &mut Draft)) -> Vec<Draft> {
        (0..count).map(|n| { let mut s = song(n); edit(n, &mut s); s }).collect()
    }

    #[test]
    fn the_list_never_ends_and_never_repeats() {
        let keys = ["8A", "9A", "8B", "2A", "", "5B"];
        let pool = pool(&songs(60, |n, s| { s.key = keys[n % 6]; s.bpm = [174., 87., 128., 0., 176.][n % 5]; if n % 7 == 3 { s.sound = None } }), &[]);
        let found = pool.rank(&ask(&pool));
        let mut all = order(&found);
        all.sort_unstable();
        assert_eq!(all, (1..60).collect::<Vec<_>>());
        assert_eq!(found, pool.rank(&ask(&pool)));
    }

    #[test]
    fn tempo_and_key_lead() {
        let pool = pool(&songs(7, |n, s| { s.key = ["8A", "8A", "9A", "2A", "8A", "8A", "8A"][n]; s.bpm = [174., 174., 174., 174., 180., 140., 87.][n] }), &[]);
        let found = order(&pool.rank(&ask(&pool)));
        assert_eq!(found[0], 1);
        let at = |i: u32| found.iter().position(|f| *f == i).unwrap();
        assert!(at(2) < at(3) && at(4) < at(5) && at(6) < at(5));
    }

    #[test]
    fn the_same_energy_or_a_step_up_comes_before_a_drop() {
        let pool = pool(&songs(4, |n, s| s.sound = Some(Sound { energy: [120, 80, 160, 120][n], axes: [0; AXES] })), &[]);
        assert_eq!(order(&pool.rank(&ask(&pool))), [3, 2, 1]);
    }

    #[test]
    fn a_blend_of_styles_sits_near_both() {
        let mix = |parts: &[f32]| Mixture::new(1, parts);
        let blend = mix(&[0.55, 0., 0.45]);
        let pool = pool(&songs(6, |n, s| s.mixture = [blend, mix(&[0., 1.]), mix(&[1.]), mix(&[0., 0., 1.]), blend, mix(&[1. / 7.; 7])][n]), &[]);
        let found = order(&pool.rank(&ask(&pool)));
        let mut near = found[..3].to_vec();
        near.sort_unstable();
        assert_eq!((near, found[4]), (vec![2, 3, 4], 1));
    }

    #[test]
    fn a_song_without_measurements_is_not_pushed_down() {
        let far = Sound { energy: 20, axes: [96; AXES] };
        let pool = pool(&songs(40, |n, s| if n == 5 { (s.sound, s.key, s.bpm) = (None, "", 0.) } else if n > 5 { s.sound = Some(far); s.bpm = 150.; s.key = "2A" }), &[]);
        let at = order(&pool.rank(&ask(&pool))).iter().position(|i| *i == 5).unwrap();
        assert!((4..20).contains(&at), "{at}");
    }

    #[test]
    fn a_missing_style_is_guessed_from_artist_and_label() {
        let neuro = Mixture::only(1, 2);
        let pool = pool(&songs(8, |n, s| match n {
            0 => s.mixture = Some(neuro),
            1..=3 => { s.mixture = Some(neuro); s.artist = "one".into() }
            4 => s.artist = "one".into(),
            5 => {}
            _ => s.mixture = Some(Mixture::only(1, 1)),
        }), &[]);
        let found = order(&pool.rank(&ask(&pool)));
        assert!(found.iter().position(|i| *i == 4) < found.iter().position(|i| *i == 5));
    }

    #[test]
    fn songs_you_played_together_rise() {
        let pool = pool(&songs(12, |_, _| {}), &[&[0, 7, 3, 4, 5], &[1, 0, 7, 2, 9]]);
        let found = pool.rank(&ask(&pool));
        assert_eq!((found[0].index, found[0].sets), (7, 2));
        assert!(found[0].why.contains(&why::SETS));
        assert_eq!(found.iter().find(|m| m.index == 11).unwrap().sets, 0);
    }

    #[test]
    fn pairs_from_your_sets_stand_first() {
        let all = songs(24, |n, s| match n {
            3 => s.bpm = 140.,
            4 => s.key = "2A",
            5 => (s.key, s.bpm) = ("9A", 176.),
            20.. => s.artist = "artist 0".into(),
            _ => {}
        });
        let ranked = pool(&all, &[&[9, 5, 0, 3, 4, 6]]);
        let plain = ranked.rank(&ask(&ranked));
        let (found, known) = ranked.list(&ask(&ranked));
        let mut first = order(&found[..known]);
        first.sort_unstable();
        assert_eq!(first, [5, 6, 9]);
        let kept = |rows: &[Match], own: bool| order(rows).into_iter().filter(|i| first.contains(i) == own).collect::<Vec<_>>();
        assert_eq!(order(&found[known..]), kept(&plain, false));
        assert!(found[known..].iter().any(|m| m.index == 3 && m.sets == 1 && m.fits == 0));
        assert_eq!(ranked.list(&Ask { heard: &[6], ..ask(&ranked) }).1, 2);
        assert_eq!(ranked.list(&Ask { key: 0, ..ask(&ranked) }).1, 4);
        let many = pool(&all, &[&[6, 7, 8, 9, 10, 0, 11, 12, 13, 14, 15]]);
        let (found, known) = many.list(&ask(&many));
        assert_eq!(known, PAIRS);
        assert_eq!(found[PAIRS..].iter().filter(|m| m.sets > 0).count(), 2);
        let none = pool(&all, &[]);
        assert_eq!(none.list(&ask(&none)), (none.rank(&ask(&none)), 0));
    }

    #[test]
    fn the_pair_you_played_most_stands_first() {
        let pool = pool(&songs(12, |n, s| s.key = if n == 7 { "9A" } else { "8A" }), &[&[1, 0, 7], &[0, 7, 2], &[3, 0, 7], &[0, 4]]);
        assert_eq!(pool.list(&ask(&pool)).0[0].index, 7);
    }

    #[test]
    fn nothing_else_lifts_a_song_out_of_key_over_one_that_fits() {
        let all = songs(40, |n, s| match n {
            0 => (s.artist, s.label, s.rating) = ("one, two".into(), "label", 5),
            1 => (s.key, s.artist, s.label, s.rating) = ("3B", "one, two".into(), "label", 5),
            2 => (s.key, s.bpm, s.sound) = ("9A", 176., Some(Sound { energy: 60, axes: [40; AXES] })),
            _ => s.key = "2A",
        });
        let pool = pool(&all, &[&[0, 1, 5], &[0, 1, 6], &[0, 1, 7]]);
        let (found, known) = pool.list(&ask(&pool));
        assert_eq!((order(&found[..2]), known), (vec![2, 1], 0));
    }

    #[test]
    fn a_song_that_was_played_tonight_goes_down_with_its_copies() {
        let mut all = songs(30, |_, _| {});
        (all[9].name, all[9].artist) = (all[8].name.clone(), all[8].artist.clone());
        let pool = pool(&all, &[]);
        let heard = [8, 0];
        let found = pool.rank(&Ask { heard: &heard, ..ask(&pool) });
        let mut last = order(&found[27..]);
        last.sort_unstable();
        assert_eq!(last, [8, 9]);
        assert_eq!(found.iter().filter(|m| m.heard > 0).count(), 2);
    }

    #[test]
    fn key_lock_and_key_sync_change_what_fits() {
        let pool = pool(&songs(3, |n, s| (s.key, s.bpm) = [("8A", 174.), ("8A", 164.), ("1A", 174.)][n]), &[]);
        let get = |ask: &Ask, i: u32| pool.rank(ask).into_iter().find(|m| m.index == i).unwrap();
        let locked = ask(&pool);
        assert_eq!((get(&locked, 1).relation, get(&locked, 1).shift), (1, 0));
        let free = get(&Ask { free: true, ..locked }, 1);
        assert_eq!((free.shift, free.relation), (1, 6));
        assert_eq!(get(&locked, 2).relation, 6);
        let synced = get(&Ask { synced: true, ..locked }, 2);
        assert!(synced.shift == 1 && matches!(synced.relation, 1 | 3), "{synced:?}");
    }

    #[test]
    fn says_why() {
        let pool = pool(&songs(20, |n, s| {
            if n > 1 { s.bpm = 140.; s.key = "2A"; s.sound = Some(Sound { energy: 20, axes: [60; AXES] }) }
            if n == 1 { s.artist = "artist 0".into() }
        }), &[]);
        let first = pool.rank(&ask(&pool))[0];
        assert_eq!(first.index, 1);
        assert!(first.why.iter().all(|w| [why::TEMPO, why::KEY, why::PEOPLE].contains(w)), "{:?}", first.why);
    }

    #[test]
    fn an_edit_is_the_same_as_a_new_start() {
        let mut all = songs(20, |n, s| s.color = (n % 4) as u8);
        let mut old = pool(&all, &[&[0, 1, 2, 3, 4]]);
        (all[6].bpm, all[6].key, all[6].rating, all[6].words) = (173., "9A", 5, "/* LIQ */");
        assert!(old.update([(6, &entry(&all[6]))].into_iter()));
        assert_eq!(old.rank(&ask(&old)), pool(&all, &[&[0, 1, 2, 3, 4]]).rank(&ask(&old)));
        assert!(!old.update([(99, &entry(&all[6]))].into_iter()));
    }

    #[test]
    fn refuses_bad_input_and_survives_an_unknown_song() {
        assert!(Pool::new(&[], &[], &[3], &[1], WEIGHTS).is_none());
        let pool = pool(&songs(4, |_, _| {}), &[]);
        assert_eq!(pool.rank(&Ask::default()).len(), 4);
        assert_eq!(pool.rank(&Ask { song: Some(99), heard: &[88], bpm: f64::NAN, ..Ask::default() }).len(), 4);
        assert_eq!(pool.energy(99), UNKNOWN);
    }

    #[test]
    fn a_whole_library_ranks_in_a_blink() {
        let genres = ["DNB", "DUB", "HOUSE", "UKG"];
        let keys = ["8A", "9A", "8B", "2A", "", "5B", "11A", "1B"];
        let all = songs(12_400, |n, s| {
            (s.genre, s.key, s.bpm, s.rating) = (genres[n % 4], keys[n % 8], 120. + (n % 600) as f64 / 10., (n % 6) as u8);
            s.sound = Some(Sound { energy: (n % 200) as u8, axes: std::array::from_fn(|i| ((n * (i + 3)) % 120) as i8) });
            s.mixture = Mixture::new(style::parent(s.genre), &[(n % 5) as f32, 1., (n % 3) as f32]);
        });
        let sets: Vec<Vec<u32>> = (0..300).map(|k| (0..45).map(|i| ((k * 37 + i * 101) % 12_400) as u32).collect()).collect();
        let pool = pool(&all, &sets.iter().map(Vec::as_slice).collect::<Vec<_>>());
        let start = std::time::Instant::now();
        (0..20).for_each(|_| { std::hint::black_box(pool.rank(&ask(&pool))); });
        let each = start.elapsed() / 20;
        println!("12,400 songs in {each:?}");
        assert!(cfg!(debug_assertions) || each.as_millis() < 5);
    }
}
