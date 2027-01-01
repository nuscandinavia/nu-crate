use super::{genres::SHARE, sheet::{Facts, Spots, Timing}};
use serde::Deserialize;
use std::collections::BTreeMap;

const RISE: f32 = 0.8;
const PART: f32 = 0.4;
const GAP: usize = 32;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
struct Row {
    n: usize,
    first: f64,
    lead: i64,
    second: f64,
    again: i64,
    outro: f64,
    bpm: f64,
    key: String,
    genre: String,
    sure: bool,
}

#[derive(Deserialize)]
struct Rows {
    tracks: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub agreed: bool,
    pub bpm: Option<f64>,
    pub spots: Option<Spots>,
    pub key: Option<&'static str>,
    pub genre: Option<&'static str>,
}

fn beat(bar: f64) -> Option<usize> {
    let beat = (bar - 1.) * 4.;
    ((0. ..1e6).contains(&beat) && (beat - beat.round()).abs() < 0.05).then_some(beat.round() as usize)
}

fn place(bar: f64) -> Option<Option<usize>> {
    if bar == 0. { Some(None) } else { beat(bar).map(Some) }
}

impl Timing {
    fn rise(&self, at: usize) -> f32 {
        self.shape.turn(at.clamp(1, self.shape.beats() - 1)).change
    }
    fn offered(&self, at: usize) -> bool {
        let now = [Some(self.now.first), self.now.second, self.now.outro];
        at > 0 && at < self.shape.beats() && (now.contains(&Some(at)) || self.shape.turns.iter().any(|turn| turn.beat == at))
    }

    fn extra(&self, wanted: i64, drop: usize, old: Option<usize>, own: i64, allowed: &[i64]) -> i64 {
        let start = drop as i64 - wanted * 4;
        if old == Some(drop) && wanted == own || wanted == 0 {
            wanted
        } else if allowed.contains(&wanted) && self.shape.turns.iter().any(|turn| (turn.beat as i64 - start).abs() <= 1) {
            wanted
        } else if old == Some(drop) {
            own
        } else {
            0
        }
    }

    fn spots(&self, row: &Row, allowed: &[i64], part: f32) -> Option<Spots> {
        let now = &self.now;
        let (first, second, outro) = (beat(row.first)?, place(row.second)?, place(row.outro).flatten().filter(|at| self.offered(*at)));
        if ![Some(first), second].into_iter().flatten().all(|at| self.offered(at)) {
            return None;
        }
        let strong = self.rise(now.first).max(now.second.map_or(0., |at| self.rise(at)));
        let drop = |at: usize| self.rise(at) >= RISE.max(part * strong);
        if first != now.first && !drop(first) || (first + 4 - now.first % 4) % 4 != 0 && !self.loose_bar() {
            return None;
        }
        match second {
            Some(at) if at < first + GAP || at % 4 != first % 4 || Some(at) != now.second && !drop(at) => return None,
            None if now.second.is_some_and(|at| at >= first + GAP && drop(at)) => return None,
            _ => {}
        }
        let last = second.unwrap_or(first);
        let ends = |at: usize| at >= last + GAP && at % 4 == first % 4;
        let falls = |at: usize| Some(at) == now.outro || self.rise(at) < 0.;
        let outro = outro.filter(|at| ends(*at) && falls(*at)).or(now.outro.filter(|at| ends(*at)));
        Some(Spots {
            first,
            lead: self.extra(row.lead, first, Some(now.first), now.lead, allowed),
            second,
            again: second.map_or(0, |at| self.extra(row.again, at, now.second, now.again, allowed)),
            outro,
        })
    }

    fn tempo(&self, bpm: f64) -> Option<f64> {
        let (at, share) = *self.tempos.iter().find(|(at, _)| (at - bpm).abs() < 0.011)?;
        let top = self.tempos.iter().map(|tempo| tempo.1).fold(0., f64::max);
        (self.loose_tempo() && share >= 0.4 * top && (at - self.bpm).abs() >= 0.011).then_some(at)
    }
}

fn judge(facts: &Facts, row: &Row, allowed: &[i64], part: f32) -> Choice {
    let mut choice = Choice::default();
    if !row.sure {
        return choice;
    }
    choice.agreed = facts.timing.is_none();
    if let Some(timing) = &facts.timing {
        let spots = timing.spots(row, allowed, part);
        let same = (row.bpm - timing.bpm).abs() < 0.011 || row.bpm == 0.;
        match spots {
            Some(spots) if spots == timing.now && same => choice.agreed = true,
            Some(spots) if spots == timing.now => choice.bpm = timing.tempo(row.bpm),
            Some(spots) if same => choice.spots = Some(spots),
            _ => {}
        }
        choice.agreed |= choice.bpm.is_some() || choice.spots.is_some();
    }
    let top = facts.key.first().map_or(1., |key| key.1);
    choice.key = facts.key.iter().find(|(key, share)| *key == row.key && *share >= 0.3 * top).map(|key| key.0);
    choice.genre = facts.genres.iter().find(|(name, share)| *name == row.genre && *share >= SHARE).map(|genre| genre.0);
    choice
}

pub fn read(text: &str, facts: &[Facts], allowed: &[i64]) -> BTreeMap<usize, Choice> {
    weigh(text, facts, allowed, PART)
}

pub fn weigh(text: &str, facts: &[Facts], allowed: &[i64], part: f32) -> BTreeMap<usize, Choice> {
    let mut found = BTreeMap::new();
    let Ok(rows) = serde_json::from_str::<Rows>(text) else { return found };
    for row in rows.tracks.into_iter().filter_map(|row| serde_json::from_value::<Row>(row).ok()) {
        if let Some(facts) = row.n.checked_sub(1).and_then(|n| facts.get(n)) {
            found.entry(row.n - 1).or_insert_with(|| judge(facts, &row, allowed, part));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::second::shape::{Shape, RATE};
    use serde_json::{json, Value as V};

    fn facts(doubts: &[&'static str]) -> Facts {
        let loud = |beat: usize| (64..128).contains(&beat) || (192..256).contains(&beat);
        let sound: Vec<f32> = (0..(160. * RATE) as usize).map(|n| {
            let t = n as f64 / RATE;
            (t * 55. * std::f64::consts::TAU).sin() as f32 * if loud((t * 2.) as usize) { 0.6 } else { 0.03 }
        }).collect();
        let shape = Shape::new(&sound, 120., 0., "", false).unwrap();
        assert_eq!(shape.turns.iter().map(|turn| turn.beat).collect::<Vec<_>>(), [64, 128, 192, 256]);
        let now = Spots { first: 32, lead: 0, second: Some(192), again: 0, outro: Some(256) };
        Facts { timing: Some(Timing { bpm: 120., tempos: vec![(120., 0.6), (60., 0.4), (90., 0.01)], doubts: doubts.to_vec(), now, shape, ..Timing::default() }),
            key: vec![("7A", 0.4), ("8A", 0.35), ("1B", 0.01)], genres: vec![("House", 0.6), ("Techno", 0.07)] }
    }
    fn row(changes: V) -> V {
        let mut row = json!({"n": 1, "first": 17., "lead": 0, "second": 49., "again": 0, "outro": 65., "bpm": 120., "key": "", "genre": "", "sure": true});
        row.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
        row
    }
    fn one(doubts: &[&'static str], changes: V) -> Choice {
        read(&json!({"tracks": [row(changes)]}).to_string(), &[facts(doubts)], &[1, 2, 4, 8]).remove(&0).unwrap()
    }

    #[test]
    fn a_choice_counts_only_where_the_local_numbers_allow_it() {
        let moved = Some(Spots { first: 64, lead: 0, second: Some(192), again: 0, outro: Some(256) });
        assert_eq!(one(&[], json!({})), Choice { agreed: true, spots: moved.clone(), ..Choice::default() });
        assert_eq!(one(&[], json!({"first": 9.})), Choice { agreed: true, ..Choice::default() });
        for bad in [json!({"first": 21.}), json!({"first": 33.}), json!({"second": 17.}), json!({"first": 1e9}), json!({"second": -3.}), json!({"second": 0.}), json!({"sure": false}), json!({"bpm": 60.})] {
            assert_eq!(one(&[], bad), Choice::default());
        }
        assert_eq!(one(&[], json!({"lead": 8})).spots, moved);
        assert_eq!(one(&["tempo"], json!({"first": 9., "bpm": 60.})).bpm, Some(60.));
        assert_eq!(one(&["tempo"], json!({"first": 9., "bpm": 90.})).bpm, None);
        assert_eq!(one(&["tempo"], json!({"first": 9., "bpm": 133.})).bpm, None);
        assert_eq!((one(&[], json!({"key": "8A"})).key, one(&[], json!({"key": "1B"})).key, one(&[], json!({"key": "5A"})).key), (Some("8A"), None, None));
        assert_eq!((one(&[], json!({"genre": "House"})).genre, one(&[], json!({"genre": "Techno"})).genre, one(&[], json!({"genre": "Polka"})).genre), (Some("House"), None, None));
    }

    #[test]
    fn nonsense_and_doubles_change_nothing() {
        let facts = [facts(&[])];
        for text in ["", "sure!", "{}", "[]", "{\"tracks\":3}", "{\"tracks\":[{\"n\":1}]}", "{\"tracks\":[{\"n\":\"1\"},null,7]}"] {
            assert!(read(text, &facts, &[]).is_empty(), "{text}");
        }
        let text = json!({"tracks": [row(json!({"n": 0})), row(json!({"n": 9})), row(json!({"first": 9.})), row(json!({}))]}).to_string();
        let found = read(&text, &facts, &[]);
        assert_eq!((found.len(), found[&0].spots.clone()), (1, None));
        let extra = json!({"tracks": [row(json!({"run": "rm"}))]}).to_string();
        assert!(read(&extra, &facts, &[]).is_empty());
    }
}
