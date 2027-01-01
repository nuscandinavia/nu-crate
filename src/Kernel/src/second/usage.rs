use super::{
    account::{Account, Window},
    cost::{self, WEIGHTS},
    level::{Level, ALL},
    run::Count,
};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const FILE: &str = "usage.json";
const VERSION: u32 = 1;
const NOTE: u64 = 4;
const KEPT: usize = 16;
const PRIOR: f64 = 2.;
const LIMIT: f64 = 64.;
const LEAST: [f64; 2] = [3., 5.];

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Usage {
    pub version: u32,
    pub rows: Vec<[u64; 5]>,
    pub seen: [u64; 2],
    pub plan: String,
    pub moved: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub read: f64,
    pub cached: f64,
    pub wrote: f64,
}

impl Tokens {
    pub fn all(&self) -> f64 {
        self.read + self.wrote
    }

    pub fn weight(&self) -> f64 {
        (self.read - self.cached) * WEIGHTS[0] + self.cached * WEIGHTS[1] + self.wrote * WEIGHTS[2]
    }
}

impl From<Count> for Tokens {
    fn from(count: Count) -> Self {
        Self { read: count.read as f64, cached: count.cached as f64, wrote: count.wrote as f64 }
    }
}

fn planned(ship: bool, level: Level, tracks: f64) -> Tokens {
    let cost = cost::of(ship, level);
    let questions = (tracks / level.depth().songs as f64).max(1.) * (1. + cost.again[0]);
    let asked = tracks * (1. + cost.again[1]);
    Tokens { read: questions * cost.question + asked * cost.track, cached: 0., wrote: asked * cost.answer }
}

impl Usage {
    pub fn load(data: &Path) -> Self {
        fs::read(data.join(FILE)).ok().and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|usage| usage.version == VERSION).unwrap_or(Self { version: VERSION, ..Self::default() })
    }

    pub fn change(data: &Path, with: impl FnOnce(&mut Self)) -> std::io::Result<()> {
        let lock = File::open(data)?;
        lock.lock()?;
        let mut usage = Self::load(data);
        let before = usage.clone();
        with(&mut usage);
        if usage == before {
            return Ok(());
        }
        let draft = data.join(format!(".{FILE}.{}", std::process::id()));
        let done = OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&draft)
            .and_then(|mut file| file.write_all(&serde_json::to_vec(&usage)?))
            .and_then(|()| fs::rename(&draft, data.join(FILE)));
        if done.is_err() {
            let _ = fs::remove_file(draft);
        }
        done
    }

    pub fn add(&mut self, level: Level, songs: usize, count: Count) {
        self.push(level as u64, songs, count);
    }

    pub fn note(&mut self, songs: usize, count: Count) {
        self.push(NOTE, songs, count);
    }

    fn push(&mut self, kind: u64, songs: usize, count: Count) {
        let counts = [count.read, count.cached, count.wrote];
        if songs == 0 {
            if let Some(row) = self.rows.iter_mut().rfind(|row| row[0] == kind) {
                row[2..].iter_mut().zip(counts).for_each(|(sum, more)| *sum += more);
            }
            return;
        }
        if count.read + count.wrote == 0 {
            return;
        }
        self.rows.push([kind, songs as u64, counts[0], counts[1], counts[2]]);
        if self.rows.iter().filter(|row| row[0] == kind).count() > KEPT {
            let first = self.rows.iter().position(|row| row[0] == kind);
            first.map(|at| self.rows.remove(at));
        }
    }

    pub fn saw(&mut self, tracks: usize, unsure: usize) {
        if tracks >= 8 {
            self.seen = [tracks as u64, unsure.min(tracks) as u64];
        }
    }

    pub fn follow(&mut self, old: &Account, new: &Account, count: Count) {
        let weight = Tokens::from(count).weight();
        let Some((from, to)) = old.long().zip(new.long()).filter(|(from, to)| weight > 0. && from.minutes == to.minutes && from.resets.abs_diff(to.resets) < 3600) else { return };
        let plan = format!("{} {}", new.plan, to.minutes);
        if self.plan != plan {
            (self.plan, self.moved) = (plan, [0.; 3]);
        }
        for (sum, more) in self.moved.iter_mut().zip([weight, (to.used - from.used).max(0.), 1.]) {
            *sum += more;
        }
        if self.moved[2] > LIMIT {
            self.moved = self.moved.map(|sum| (sum / 2.).round());
        }
    }

    pub fn unsure(&self) -> f64 {
        (cost::UNSURE * 20. + self.seen[1] as f64) / (20. + self.seen[0] as f64)
    }

    pub fn part(&self, level: Level) -> f64 {
        if level.every() { 1. } else { self.unsure() }
    }

    fn ratios(&self, ship: bool, level: Level) -> [f64; 2] {
        let mut sums = [[0f64; 2]; 2];
        let mut counts = [0f64; 2];
        for row in &self.rows {
            let Some(kind) = ALL.into_iter().find(|kind| *kind as u64 == row[0]) else { continue };
            let plan = planned(ship, kind, row[1] as f64);
            let own = usize::from(kind == level);
            counts[own] += 1.;
            for (at, (real, plan)) in [(row[2] as f64, plan.read), (row[4] as f64, plan.wrote)].into_iter().enumerate() {
                sums[own][at] += (real / plan).clamp(0.1, 10.);
            }
        }
        [0, 1].map(|at| {
            let usual = (PRIOR + sums[0][at]) / (PRIOR + counts[0]);
            (PRIOR * usual + sums[1][at]) / (PRIOR + counts[1])
        })
    }

    pub fn tokens(&self, ship: bool, level: Level, tracks: f64) -> Tokens {
        let (plan, ratios) = (planned(ship, level, tracks), self.ratios(ship, level));
        let read = plan.read * ratios[0];
        let (cached, all) = self.rows.iter().filter(|row| row[0] != NOTE).fold((0, 0), |sum, row| (sum.0 + row[3], sum.1 + row[2]));
        let cached = if all > 0 { cached as f64 / all as f64 } else { cost::CACHED };
        Tokens { read, cached: read * cached, wrote: plan.wrote * ratios[1] }
    }

    pub fn noted(&self) -> f64 {
        let usual = |songs: f64| cost::NOTE.question + songs * (cost::NOTE.track + cost::NOTE.answer);
        let rows = self.rows.iter().filter(|row| row[0] == NOTE);
        let (sum, count) = rows.fold((PRIOR, PRIOR), |sum, row| (sum.0 + ((row[2] + row[4]) as f64 / usual(row[1] as f64)).clamp(0.1, 10.), sum.1 + 1.));
        usual(1.) * sum / count
    }

    pub fn share(&self, account: &str, window: u64, weight: f64) -> Option<Share> {
        let [spent, points, asked] = self.moved;
        if self.plan != format!("{account} {window}") || spent <= 0. {
            return None;
        }
        let part = weight / spent;
        if points >= LEAST[0] && asked >= LEAST[1] {
            return Some(Share::About(points * part));
        }
        let most = (points + 2.) * part;
        (most < 1.).then_some(Share::Little(most))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Share {
    Little(f64),
    About(f64),
}

impl Share {
    pub fn points(self) -> f64 {
        match self {
            Self::Little(points) | Self::About(points) => points,
        }
    }
}

pub fn spaced(value: f64) -> String {
    let digits = format!("{:.0}", value.max(0.));
    let mut out = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(digit);
    }
    out
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Plan {
    pub name: String,
    pub plan: String,
    pub windows: Vec<Limit>,
    pub efforts: Vec<String>,
    pub pause: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Limit {
    pub name: String,
    pub used: f64,
    pub minutes: u64,
    pub resets: u64,
}

impl Plan {
    pub fn of(account: &Account, efforts: Vec<String>, pause: Option<String>) -> Self {
        let mut windows: Vec<Window> = account.windows.clone();
        windows.sort_by_key(|window| window.minutes);
        Self {
            name: account.name(),
            plan: account.plan.into(),
            windows: windows.iter().map(|window| Limit { name: window.name(), used: window.used, minutes: window.minutes, resets: window.resets }).collect(),
            efforts,
            pause,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::second::{account::Kind, view::about};

    fn account(plan: &'static str, used: f64, resets: u64) -> Account {
        let windows = vec![Window { used: 4., minutes: 300, resets: 9 }, Window { used, minutes: 10080, resets }];
        Account { kind: Kind::Plan, plan, windows, reached: false, models: vec![] }
    }

    fn count(read: u64, cached: u64, wrote: u64) -> Count {
        Count { read, cached, wrote }
    }

    #[test]
    fn an_estimate_starts_from_measured_costs_and_follows_the_own_ones() {
        let mut usage = Usage::default();
        for ship in [false, true] {
            let all = ALL.map(|level| usage.tokens(ship, level, 100.).all());
            assert!(all[2] < all[3] && usage.tokens(ship, Level::Unsure, 30.).all() < all[2], "{all:?}");
        }
        let plain = usage.tokens(false, Level::Always, 100.);
        let one = planned(false, Level::Always, 25.);
        for _ in 0..40 {
            usage.add(Level::Always, 25, count(one.read as u64 * 2, one.read as u64, one.wrote as u64 * 3));
        }
        assert_eq!(usage.rows.len(), KEPT);
        let own = usage.tokens(false, Level::Always, 100.);
        assert!((own.read / plain.read - 1.89).abs() < 0.02 && (own.wrote / plain.wrote - 2.78).abs() < 0.03 && (own.cached / own.read - 0.5).abs() < 0.01);
        let other = usage.tokens(false, Level::Thorough, 100.).wrote / planned(false, Level::Thorough, 100.).wrote;
        assert!((2. ..2.9).contains(&other));
        usage.add(Level::Always, 0, count(10, 5, 1));
        usage.add(Level::Manual, 0, count(10, 5, 1));
        assert_eq!((usage.rows.len(), usage.rows[KEPT - 1][2]), (KEPT, one.read as u64 * 2 + 10));
    }

    #[test]
    fn a_note_has_its_own_figure() {
        let mut usage = Usage::default();
        assert_eq!(about(usage.noted()), "3\u{a0}400");
        for _ in 0..KEPT {
            usage.add(Level::Always, 25, count(90_000, 0, 9_000));
        }
        assert_eq!(about(usage.noted()), "3\u{a0}400");
        let before = usage.tokens(false, Level::Always, 100.);
        for _ in 0..40 {
            usage.note(1, count(6_600, 6_000, 120));
        }
        assert_eq!((usage.rows.len(), about(usage.noted()).as_str()), (2 * KEPT, "6\u{a0}400"));
        assert_eq!(usage.tokens(false, Level::Always, 100.), before);
        usage.note(0, count(9, 9, 9));
        assert_eq!(usage.rows.last(), Some(&[NOTE, 1, 6_609, 6_009, 129]));
    }

    #[test]
    fn the_share_waits_for_enough_questions() {
        let mut usage = Usage::default();
        let weight = 100_000.;
        assert_eq!(usage.share("plus", 10080, weight), None);
        usage.follow(&account("plus", 10., 1000), &account("plus", 10., 1030), count(50_000, 0, 0));
        assert_eq!(usage.share("plus", 10080, weight), None);
        for used in 0..6 {
            usage.follow(&account("plus", f64::from(used), 1000), &account("plus", f64::from(used + used % 2), 1000), count(50_000, 0, 0));
        }
        assert_eq!((usage.moved, usage.share("plus", 10080, weight)), ([350_000., 3., 7.], Some(Share::About(6. / 7.))));
        assert_eq!(usage.share("plus", 10080, 1000.).map(Share::points), Some(3. / 350.));
        assert_eq!((usage.share("pro", 10080, weight), usage.share("plus", 300, weight)), (None, None));
        let before = usage.moved;
        usage.follow(&account("plus", 80., 1000), &account("plus", 1., 700_000), count(50_000, 0, 0));
        usage.follow(&account("plus", 80., 1000), &account("plus", 80., 1000), Count::default());
        assert_eq!(usage.moved, before);
        usage.follow(&account("pro", 1., 1000), &account("pro", 2., 1000), count(9, 0, 0));
        assert_eq!((usage.plan.as_str(), usage.moved), ("pro 10080", [9., 1., 1.]));
        for _ in 0..200 {
            usage.follow(&account("pro", 1., 1000), &account("pro", 1., 1000), count(9, 0, 0));
        }
        assert!(usage.moved[2] <= LIMIT);
    }

    #[test]
    fn only_counts_are_kept_and_a_damaged_file_starts_over() {
        let data = std::env::temp_dir().join(format!("nu-usage-{}", std::process::id()));
        fs::create_dir_all(&data).unwrap();
        Usage::change(&data, |usage| usage.add(Level::Unsure, 25, count(9000, 4000, 700))).unwrap();
        Usage::change(&data, |usage| usage.saw(40, 10)).unwrap();
        let text = fs::read_to_string(data.join(FILE)).unwrap();
        assert_eq!(text, "{\"version\":1,\"rows\":[[1,25,9000,4000,700]],\"seen\":[40,10],\"plan\":\"\",\"moved\":[0.0,0.0,0.0]}");
        assert!((Usage::load(&data).unsure() - 16. / 60.).abs() < 1e-9);
        fs::write(data.join(FILE), "{broken").unwrap();
        assert_eq!(Usage::load(&data).rows.len(), 0);
        assert_eq!(fs::read_dir(&data).unwrap().count(), 1);
        fs::remove_dir_all(data).unwrap();
    }
}
