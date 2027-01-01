use cue_kernel::letters::{listed, Letters};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
pub struct Hot {
    pub slot: String,
    pub anchor: Option<String>,
    pub from: Option<String>,
    pub after: Option<String>,
    pub apart: Option<i64>,
    pub bars: Option<i64>,
    pub short: Option<i64>,
    pub tail: Option<i64>,
    pub needs: Option<String>,
    #[serde(default)]
    pub marker: bool,
    #[serde(default)]
    pub extended: bool,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub limit: usize,
    pub on_hot_cues: bool,
    pub on_extensions: bool,
    pub fill: Vec<i64>,
    #[serde(default)]
    pub learned: Vec<String>,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Profile {
    schema: u32,
    pub id: String,
    pub phrase: i64,
    pub extensions: Vec<i64>,
    pub hot: Vec<Hot>,
    pub memory: Memory,
    colors: BTreeMap<String, String>,
    #[serde(skip)]
    pub letters: Letters,
}

impl Profile {
    pub fn read(text: &str) -> Result<Profile, String> {
        let p: Profile = serde_json::from_str(text).map_err(|e| format!("The cue profile is damaged. {e}"))?;
        match p.fault() {
            Some(why) => Err(format!("The cue profile {} is damaged. {why}", p.id)),
            None => Ok(p),
        }
    }

    pub fn roles(mut self) -> Profile {
        let own = Letters::of(self.hot.iter().map(|h| (h.slot.as_str(), h.anchor.as_deref(), h.from.as_deref())));
        if !own.plain() {
            let turn = |slot: &mut String| *slot = slot.chars().map(|letter| own.role(letter)).collect();
            for h in &mut self.hot {
                turn(&mut h.slot);
                h.from.iter_mut().chain(&mut h.after).for_each(turn);
            }
            self.hot.sort_by(|a, b| a.slot.cmp(&b.slot));
        }
        self.letters = own;
        self
    }

    fn fault(&self) -> Option<String> {
        if self.schema != 1 {
            return Some("It needs a newer NU CRATE.".into());
        }
        if ![4, 8, 16, 32].contains(&self.phrase) {
            return Some("A phrase is 4, 8, 16 or 32 bars.".into());
        }
        if self.extensions.iter().any(|n| !(1..self.phrase).contains(n)) {
            return Some("An extension is shorter than a phrase.".into());
        }
        let m = &self.memory;
        if !(1..=10).contains(&m.limit) {
            return Some("A track holds 1 to 10 memory cues.".into());
        }
        if m.fill.iter().any(|n| !(1..=64).contains(n)) || m.fill.windows(2).any(|w| w[0] <= w[1]) {
            return Some("The memory steps go from long to short.".into());
        }
        for (i, h) in self.hot.iter().enumerate() {
            if !matches!(h.slot.as_str(), "A" | "B" | "C" | "D" | "E" | "F" | "G" | "H") {
                return Some(format!("{} is not a hot cue.", h.slot));
            }
            if self.hot[..i].iter().any(|x| x.slot == h.slot) {
                return Some(format!("{} is there twice.", h.slot));
            }
            match (h.anchor.as_deref(), &h.from) {
                (Some("drop1" | "drop2" | "outro" | "personal"), None) => {}
                (None, Some(_)) => {}
                _ => return Some(format!("{} has no clear position.", h.slot)),
            }
            if h.bars.is_some_and(|n| n == 0 || n.abs() > 256) {
                return Some(format!("{} has no clear position.", h.slot));
            }
            let nearer = h.bars.unwrap_or(-self.phrase)..0;
            if h.short.is_some_and(|n| h.from.is_none() || !nearer.contains(&n)) {
                return Some(format!("{} has no clear place for a short intro.", h.slot));
            }
            if h.apart.is_some_and(|n| h.after.is_none() || !(1..=256).contains(&n)) {
                return Some(format!("{} has no clear distance.", h.slot));
            }
            if h.marker && h.short.is_none() {
                return Some(format!("{} has no clear place for a short intro.", h.slot));
            }
            if h.tail.is_some_and(|n| h.anchor.as_deref() != Some("outro") || !(1..=256).contains(&n)) {
                return Some(format!("{} has no clear distance to the end.", h.slot));
            }
            if h.needs.as_deref().is_some_and(|n| n != "break") {
                return Some(format!("{} needs something unknown.", h.slot));
            }
            for other in h.from.iter().chain(&h.after) {
                if !self.hot.iter().any(|x| &x.slot == other) {
                    return Some(format!("{} needs {other}, which is missing.", h.slot));
                }
            }
            let mut at = h;
            for _ in 0..self.hot.len() {
                match at.from.as_ref().and_then(|s| self.slot(s)) {
                    Some(next) => at = next,
                    None => break,
                }
            }
            if at.from.is_some() {
                return Some(format!("{} counts from itself.", h.slot));
            }
        }
        if !self.hot.iter().any(|h| h.anchor.as_deref() == Some("drop1")) {
            return Some("No hot cue marks the first drop.".into());
        }
        for key in ["vocal", "instrumental"] {
            if !matches!(self.colors.get(key).map(String::as_str), Some("pink" | "blue")) {
                return Some(format!("The {key} color is pink or blue."));
            }
        }
        None
    }

    pub fn slot(&self, name: &str) -> Option<&Hot> {
        self.hot.iter().find(|h| h.slot == name)
    }

    pub fn pink(&self, vocal: bool) -> bool {
        self.colors[if vocal { "vocal" } else { "instrumental" }] == "pink"
    }

    pub fn personal(&self) -> Vec<String> {
        let own = |h: &&Hot| h.anchor.as_deref() == Some("personal");
        listed(self.hot.iter().filter(own).map(|h| h.slot.clone()), Letters::ZK, self.letters)
    }
}
