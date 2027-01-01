use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const BAR: i64 = 4;
const PHRASE: i64 = 16;
const EXCEPTIONS: [i64; 3] = [2, 4, 8];
const NEAR: f64 = 0.002;
pub const LOOSE: f64 = 20.;

pub type Hot = BTreeMap<char, f64>;

/// Vocal-only versions routinely need hand alignment. Keep their edits as
/// anchors on that track, but exclude them from automatic timing feedback.
pub fn acapella(title: &str, path: &str) -> bool {
    fn marked(name: &str) -> bool {
        name.split('(').skip(1).filter_map(|part| part.split_once(')')).any(|(label, _)| {
            let label = label.trim();
            ["acapella", "acappella", "accapella", "a capella", "a cappella"]
                .iter().any(|tag| label.eq_ignore_ascii_case(tag))
        })
    }
    marked(title) || marked(path.rsplit(['/', '\\']).next().unwrap_or_default())
}

/// # Safety
/// Each non-null pointer must be readable for its byte count during this call.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_acapella(title: *const u8, len: usize, path: *const u8, size: usize) -> bool {
    let text = |p: *const u8, n: usize| {
        if p.is_null() || n == 0 { "" } else {
            std::str::from_utf8(unsafe { std::slice::from_raw_parts(p, n) }).unwrap_or_default()
        }
    };
    acapella(text(title, len), text(path, size))
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Grid {
    pub bpm: f64,
    pub first: f64,
    #[serde(default)]
    pub hot: Hot,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Step {
    pub action: String,
    pub before: Grid,
    pub after: Grid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    pub slot: char,
    pub at: f64,
    pub live: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guide {
    pub grid: bool,
    pub sets: Vec<Set>,
    pub cleared: BTreeSet<char>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drops {
    pub first: i64,
    pub lead: i64,
    pub second: Option<i64>,
    pub again: i64,
    pub outro: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    pub phase: i64,
    pub drops: Drops,
    pub fixed: BTreeMap<char, i64>,
    pub why: Vec<String>,
}

fn slot(text: &str) -> Option<char> {
    let mut chars = text.chars();
    chars.next().filter(|c| ('A'..='H').contains(c) && chars.next().is_none())
}

fn halved(a: f64, b: f64) -> bool {
    [0.25, 0.5, 2., 4.].iter().any(|scale| (a * scale - b).abs() < 0.02 * b)
}

fn count(n: i64) -> String {
    format!("{n} {}", if n == 1 { "bar" } else { "bars" })
}

impl Guide {
    pub fn read(story: &[Step], now: &Grid) -> Guide {
        let mut sets: Vec<Set> = vec![];
        let mut cleared = BTreeSet::new();
        let mut grid = false;
        for step in story {
            let (old, new) = (&step.before, &step.after);
            let bar = 240. / new.bpm;
            let level = (old.bpm - new.bpm).abs() < 0.005;
            let slid = new.first - old.first;
            let slid = if level { slid - (slid / bar).round() * bar } else { 0. };
            let moved = |s: &Set| match (old.hot.get(&s.slot), new.hot.get(&s.slot)) {
                (Some(a), Some(b)) if s.live && (a - s.at).abs() < NEAR => *b,
                _ if level || halved(old.bpm, new.bpm) => s.at + slid,
                _ => new.first + (s.at - old.first) * old.bpm / new.bpm,
            };
            let (action, held) = match step.action.split_once(" at ") {
                Some((action @ ("Align beat" | "Align bar"), name)) => (action, slot(name)),
                _ => (step.action.as_str(), None),
            };
            let mut place = |to: &str, from: Option<&str>| {
                let Some((to, at)) = slot(to).and_then(|to| Some((to, *new.hot.get(&to)?))) else { return };
                if let Some(from) = from.and_then(slot) {
                    sets.retain(|s| s.slot != from);
                }
                sets.iter_mut().filter(|s| s.slot == to).for_each(|s| s.live = false);
                sets.push(Set { slot: to, at, live: true });
                cleared.remove(&to);
            };
            if let Some(name) = action.strip_prefix("Set ") {
                place(name, None);
            } else if let Some((from, to)) = action.strip_prefix("Reassign ").and_then(|both| both.split_once(" → ")) {
                place(to, Some(from));
            } else if let Some(name) = action.strip_prefix("Clear ").and_then(slot) {
                sets.retain(|s| s.slot != name);
                cleared.insert(name);
            } else {
                let tuned = held.is_some() || matches!(action, "Align beat" | "Change BPM");
                grid |= tuned;
                let still = !tuned && sets.iter().any(|s| s.live && new.hot.get(&s.slot).is_some_and(|at| (at - s.at).abs() < NEAR));
                let slid = if still { 0. } else { slid };
                sets.iter_mut().for_each(|s| s.at = if tuned { moved(s) } else { s.at + slid });
                if !tuned {
                    let stands = |s: &Set| new.hot.get(&s.slot).is_some_and(|at| (at - s.at).abs() < NEAR);
                    let gone: BTreeSet<char> = sets.iter().filter(|s| s.live && !stands(s)).map(|s| s.slot).collect();
                    sets.retain(|s| !(s.live && gone.contains(&s.slot)));
                    for name in gone {
                        if let Some(s) = sets.iter_mut().rfind(|s| s.slot == name).filter(|s| stands(s)) {
                            s.live = true;
                        }
                    }
                }
            }
            let there = held.and_then(|name| Some((name, *new.hot.get(&name)?)));
            if let Some((slot, at)) = there.filter(|(name, _)| !sets.iter().any(|s| s.live && s.slot == *name)) {
                sets.push(Set { slot, at, live: true });
                cleared.remove(&slot);
            }
        }
        let kept = |s: &Set| now.hot.get(&s.slot).is_some_and(|at| (at - s.at).abs() < NEAR);
        let mut held: BTreeSet<char> = BTreeSet::new();
        let mut out = vec![];
        for s in sets.into_iter().rev().filter(|s| s.slot != 'G') {
            if s.live && kept(&s) {
                held.insert(s.slot);
                out.push(s);
            } else if !s.live && held.contains(&s.slot) {
                out.push(s);
            }
        }
        out.reverse();
        cleared.retain(|name| !now.hot.contains_key(name));
        let far = |start: &Grid| {
            let gap = (now.first - start.first) * now.bpm / 240.;
            (now.bpm - start.bpm).abs() >= 0.005 || (gap - gap.round()).abs() * 240. / now.bpm > 0.00005
        };
        grid &= story.first().is_some_and(|step| far(&step.before));
        Guide { grid, sets: out, cleared }
    }

    pub fn any(&self) -> bool {
        self.grid || !self.sets.is_empty()
    }

    pub fn holds(&self, name: char) -> bool {
        self.sets.iter().any(|s| s.live && s.slot == name)
    }

    pub fn names(&self) -> Vec<char> {
        self.sets.iter().filter(|s| s.live).map(|s| s.slot).collect()
    }

    pub fn reason(&self, now: &Grid, marks: &[f64], phase: i64, heard: Option<Drops>, bars: i64) -> Option<Answer> {
        let beat = 60. / now.bpm;
        let at = |t: f64| ((t - now.first) / beat).round() as i64;
        let last = self.sets.iter().rfind(|s| s.live);
        let turn = last.map_or(phase, |s| at(s.at).rem_euclid(BAR));
        let bar = |k: i64| (k - turn).div_euclid(BAR);
        let near = |b: i64| ((phase + BAR * b - turn) as f64 / BAR as f64).round() as i64;
        let told: Vec<(char, i64, bool)> = self.sets.iter()
            .filter(|s| at(s.at).rem_euclid(BAR) == turn)
            .map(|s| (s.slot, bar(at(s.at)), s.live))
            .collect();
        let on = |t: f64| Some(at(t)).filter(|k| k.rem_euclid(BAR) == turn).map(bar);
        let cue = |name: char| now.hot.get(&name).and_then(|t| on(*t)).filter(|_| !self.cleared.contains(&name));
        let marked: BTreeSet<i64> = marks.iter().filter_map(|t| on(*t)).collect();
        let stood = |drop: Option<i64>, build: char| {
            let (drop, build) = (drop?, cue(build)?);
            Some((drop, EXCEPTIONS.into_iter().chain([1]).find(|r| drop - build == PHRASE + r && marked.contains(&(drop - r))).unwrap_or(0)))
        };
        let heard = heard.map(|h| Drops {
            first: near(h.first), second: h.second.map(near), outro: h.outro.map(near), ..h
        });
        let part = |slots: [char; 3]| {
            let mine: Vec<_> = told.iter().copied().filter(|t| slots.contains(&t.0)).collect();
            mine.iter().any(|t| t.2).then_some(mine)
        };
        let mut why = vec![];
        let steady = |x: i64, base: Option<i64>| base.is_some_and(|base| (x - base) % PHRASE == 0);

        let one = part(['C', 'B', 'A']);
        let two = part(['E', 'D', 'F']);
        let firm = |mine: &Option<Vec<(char, i64, bool)>>, name: char| {
            mine.iter().flatten().rfind(|t| t.2 && t.0 == name).map(|t| t.1)
        };
        let later: Vec<i64> = [firm(&two, 'E'), heard.and_then(|h| h.second), cue('E'), heard.and_then(|h| h.outro)].into_iter().flatten().collect();
        let mut fixed = BTreeMap::new();
        let (first, lead) = match &one {
            Some(mine) => settle(mine, ['C', 'B', 'A'], heard.map(|h| (h.first, h.lead)), stood(cue('C'), 'B'), &later, &mut fixed, &mut why)?,
            None => {
                let now = stood(cue('C'), 'B').or(cue('C').map(|c| (c, 0))).filter(|_| two.is_some());
                let other = firm(&two, 'E');
                let ear = heard.map(|h| (h.first, h.lead));
                [now, ear].into_iter().flatten().find(|x| steady(x.0, other)).or(ear).or(now)?
            }
        };
        let second = match &two {
            Some(mine) => {
                let ear = heard.and_then(|h| Some((h.second?, h.again)));
                Some(settle(mine, ['E', 'D', 'F'], ear, stood(cue('E'), 'D'), &heard.and_then(|h| h.outro).into_iter().collect::<Vec<_>>(), &mut fixed, &mut why)?)
            }
            None if self.cleared.contains(&'E') => None,
            None => {
                let now = stood(cue('E'), 'D').or(cue('E').map(|e| (e, 0))).filter(|_| one.is_some());
                let ear = heard.and_then(|h| Some((h.second?, h.again)));
                let slid = |h: &Drops| first - h.first != lead && (first - h.first).abs() <= PHRASE / 2;
                let along = heard.filter(slid).and_then(|h| Some((h.second? + first - h.first, 0))).filter(|x| x.0 < bars);
                let fits = |x: &(i64, i64)| x.0 > first && one.is_some() && [0, lead].iter().any(|r| steady(x.0, Some(first - r)));
                [now, ear, along].into_iter().flatten().find(fits).or(ear).or(now)
            }
        }
        .filter(|x| x.0 > first);
        let end = second.map_or(first, |x| x.0);
        let outro = match self.sets.iter().rfind(|s| s.live && s.slot == 'H') {
            Some(_) => told.iter().rfind(|t| t.0 == 'H' && t.2).map(|t| t.1),
            None if self.cleared.contains(&'H') => None,
            None => {
                let now = cue('H').filter(|_| one.is_some() || two.is_some());
                let ear = heard.and_then(|h| h.outro);
                [now, ear].into_iter().flatten().find(|h| *h > end && (h - end) % (PHRASE / 2) == 0).or(ear).or(now)
            }
        }
        .filter(|h| *h > end && *h <= bars);
        fixed.retain(|name, b| (0..bars).contains(b) && if "AB".contains(*name) { *b < first } else { *b > first });
        (0..bars).contains(&first).then_some(())?;
        let (second, again) = second.filter(|x| x.0 < bars).map_or((None, 0), |x| (Some(x.0), x.1));
        let rest = second.map(|e| e - again - 2 * PHRASE);
        if let Some(f) = firm(&two, 'F').filter(|f| rest == Some(*f) && *f > first) {
            fixed.insert('F', f);
        }
        let half = PHRASE / 2;
        if let Some(d) = firm(&two, 'D').filter(|d| second == Some(d + again + PHRASE) && *d > first && d - first <= half) {
            fixed.insert('D', d);
        }
        if let Some(h) = outro.filter(|h| self.holds('H') && h - second.unwrap_or(first) <= half) {
            fixed.insert('H', h);
        }
        Some(Answer { phase: turn, drops: Drops { first, lead, second, again, outro }, fixed, why })
    }
}

fn settle(
    told: &[(char, i64, bool)],
    slots: [char; 3],
    ear: Option<(i64, i64)>,
    now: Option<(i64, i64)>,
    later: &[i64],
    fixed: &mut BTreeMap<char, i64>,
    why: &mut Vec<String>,
) -> Option<(i64, i64)> {
    let away = |name: char| PHRASE * slots.iter().position(|s| *s == name).unwrap_or(0) as i64;
    let live: Vec<(char, i64)> = told.iter().filter(|t| t.2).map(|t| (t.0, t.1)).collect();
    let (name, bar) = *live.last()?;
    let own = live.iter().rfind(|t| t.0 == slots[0]).map(|t| t.1);
    let drop = if name == slots[0] {
        bar
    } else {
        let plain = bar + away(name);
        let late = |x: i64| EXCEPTIONS.contains(&(x - plain));
        own.filter(|x| late(*x) || *x == plain).or(ear.map(|e| e.0).filter(|x| late(*x))).unwrap_or(plain)
    };
    let mut lead = None;
    let tell = |why: &mut Vec<String>, r: i64, how: String| {
        why.push(format!("{} before {} are a fake-out{how}.", count(r), slots[0]));
        r
    };
    for (other, b) in live.iter().filter(|t| t.0 != slots[0]) {
        let gap = drop - b - away(*other);
        if gap == 0 {
            lead = Some(0);
        } else if EXCEPTIONS.contains(&gap) {
            lead = Some(tell(why, gap, format!(", from your {other}")));
        } else if EXCEPTIONS.contains(&-gap) && *b < drop {
            fixed.insert(*other, *b);
            lead = Some(0);
        } else {
            why.push(format!("{} is newer than {other}, so {other} follows it.", name));
        }
    }
    if let Some(r) = lead {
        return Some((drop, r));
    }
    let apart = ear.map(|e| drop - e.0);
    let grid = |base: i64| later.iter().filter(|x| **x > drop && (**x - base) % PHRASE == 0).count();
    let before = told.iter().any(|t| !t.2 && t.0 == slots[0] && apart.is_some_and(|r| drop - t.1 == r));
    let lead = match (ear, apart) {
        (Some(e), Some(0)) => e.1,
        (_, Some(r)) if r == 2 || r == 4 || r == 8 && (before || grid(drop) > grid(drop - r)) => {
            tell(why, r, ", since the sound already turns there".into())
        }
        _ => now.filter(|n| n.0 == drop).map_or(0, |n| n.1),
    };
    Some((drop, lead))
}

pub fn offset(user: (f64, f64), model: (f64, f64)) -> Option<(i64, f64)> {
    let ((bpm, first), (other, start)) = (user, model);
    if (bpm - other).abs() >= 0.011 && !halved(other, bpm) {
        return None;
    }
    let part = 60. / bpm / 4.;
    let steps = (first - start) / part;
    Some((steps.round().rem_euclid(4.) as i64, (steps - steps.round()) * part * 1000.))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_an_acapella_version_tag_in_the_track_name_excludes_timing() {
        for tag in ["(acapella)", "( AcApElLa )", "(Acappella)", "(A Cappella)", "(Accapella)"] {
            let name = format!("Ä (live) {tag} 2025");
            assert!(acapella(&name, ""));
            assert!(acapella("Track", &format!("/Music/{name}.wav")));
        }
        assert!(!acapella("Acapella (Original Mix)", "/Music/(Acapella)/Track.wav"));
        assert!(!acapella("Track (acapella remix)", ""));
        assert!(!acapella("Track (acapella", ""));
    }

    #[test]
    fn an_analysis_can_turn_the_downbeat_under_a_set_cue() {
        let hot = |c: f64| Hot::from([('C', c)]);
        let step = |action: &str, a: &Grid, b: &Grid| Step { action: action.into(), before: a.clone(), after: b.clone() };
        let a = Grid { bpm: 120., first: 0., hot: hot(64.) };
        let b = Grid { hot: hot(33.), ..a.clone() };
        let c = Grid { first: 1., ..b.clone() };
        let guide = Guide::read(&[step("Set C", &a, &b), step("Analyze, from your C", &b, &c)], &c);
        assert_eq!(guide.sets, [Set { slot: 'C', at: 33., live: true }]);
        let back = Guide::read(&[step("Set C", &a, &b), step("Analyze", &b, &c), step("Undo", &c, &b)], &b);
        assert_eq!(back.sets, guide.sets);
    }

    use super::*;

    const BPM: f64 = 120.;

    fn hot(rows: &[(char, f64)]) -> Hot {
        rows.iter().map(|(name, bar)| (*name, (bar - 1.) * 2.)).collect()
    }

    fn grid(first: f64, rows: &[(char, f64)]) -> Grid {
        Grid { bpm: BPM, first, hot: hot(rows).into_iter().map(|(name, at)| (name, at + first)).collect() }
    }

    fn story(rows: &[(&str, Grid)], start: Grid) -> Vec<Step> {
        let mut before = start;
        rows.iter()
            .map(|(action, after)| Step { action: action.to_string(), before: std::mem::replace(&mut before, after.clone()), after: after.clone() })
            .collect()
    }

    fn heard(first: i64, second: i64, outro: i64) -> Option<Drops> {
        Some(Drops { first: first - 1, lead: 0, second: Some(second - 1), again: 0, outro: Some(outro - 1) })
    }

    fn asked(rows: &[(&str, Grid)], start: Grid, ear: Option<Drops>) -> (Guide, Option<Answer>) {
        let steps = story(rows, start);
        let now = steps.last().unwrap().after.clone();
        let guide = Guide::read(&steps, &now);
        let answer = guide.reason(&now, &[], 0, ear, 200);
        (guide, answer)
    }

    const START: [(char, f64); 7] = [('A', 1.), ('B', 17.), ('C', 33.), ('D', 81.), ('E', 97.), ('F', 65.), ('H', 129.)];

    #[test]
    fn many_nudges_are_one_grid() {
        let start = grid(0., &START);
        let rows: Vec<(&str, Grid)> = [0.09, 0.02, 0.031, 0.030].iter().map(|f| ("Align beat", grid(*f, &START))).collect();
        let (guide, _) = asked(&rows, start.clone(), None);
        assert!(guide.grid && guide.sets.is_empty());
        let mut back = rows.clone();
        back.push(("Align beat", start.clone()));
        assert!(!asked(&back, start, None).0.grid);
    }

    #[test]
    fn a_cue_the_grid_took_along_counts_as_set() {
        let start = grid(0., &START);
        let (guide, answer) = asked(&[("Align beat at C", grid(0.25, &START))], start.clone(), heard(49, 97, 129));
        assert!(guide.grid);
        assert_eq!(guide.names(), ['C']);
        assert_eq!(answer.unwrap().drops.first, 32);
        let (guide, _) = asked(&[("Set C", grid(0., &START)), ("Align bar at C", grid(0.25, &START))], start, None);
        assert_eq!(guide.names(), ['C']);
    }

    #[test]
    fn a_set_cue_keeps_its_place_through_later_nudges() {
        let start = grid(0., &START);
        let set = [('B', 19.), ('C', 35.), ('E', 97.)];
        let (guide, answer) = asked(&[("Set C", grid(0., &set)), ("Align beat", grid(0.25, &set)), ("Align beat", grid(0.24, &set))], start, heard(49, 97, 129));
        assert_eq!(guide.names(), ['C']);
        assert_eq!(answer.unwrap().drops.first, 34);
    }

    #[test]
    fn a_drop_two_bars_after_the_heard_one_is_a_fake_out() {
        for r in [2, 4] {
            let (_, answer) = asked(&[("Set C", grid(0., &[('B', 17. + r as f64), ('C', 33. + r as f64), ('E', 97.)]))], grid(0., &START), heard(33, 97, 129));
            let answer = answer.unwrap();
            assert_eq!((answer.drops.first, answer.drops.lead, answer.drops.second), (32 + r, r, Some(96)));
            assert!(answer.why[0].contains("fake-out"), "{:?}", answer.why);
        }
    }

    #[test]
    fn eight_bars_need_the_rest_of_the_song_to_agree() {
        let run = |second: i64, end: i64| {
            let after = grid(0., &[('B', 25.), ('C', 41.), ('E', second as f64)]);
            asked(&[("Set C", after)], grid(0., &START), heard(33, second, end)).1.unwrap().drops.lead
        };
        assert_eq!(run(105, 137), 8);
        assert_eq!(run(97, 129), 0);
    }

    #[test]
    fn any_other_distance_is_a_correction() {
        for bar in [17., 30., 36., 38., 49.] {
            let (_, answer) = asked(&[("Set C", grid(0., &[('C', bar), ('E', 97.)]))], grid(0., &START), heard(33, 97, 129));
            let answer = answer.unwrap();
            assert_eq!((answer.drops.first, answer.drops.lead), (bar as i64 - 1, 0), "{bar}");
        }
    }

    #[test]
    fn two_own_cues_an_exception_apart_both_stand() {
        let first = grid(0., &[('B', 17.), ('C', 33.), ('E', 97.)]);
        let both = grid(0., &[('B', 17.), ('C', 37.), ('E', 97.)]);
        let answer = asked(&[("Set B", first.clone()), ("Set C", both)], grid(0., &START), heard(49, 97, 129)).1.unwrap();
        assert_eq!((answer.drops.first, answer.drops.lead), (36, 4));
        let near = grid(0., &[('B', 17.), ('C', 31.), ('E', 97.)]);
        let answer = asked(&[("Set B", first.clone()), ("Set C", near)], grid(0., &START), None).1.unwrap();
        assert_eq!((answer.drops.first, answer.drops.lead, answer.fixed.get(&'B')), (30, 0, Some(&16)));
        let odd = grid(0., &[('B', 17.), ('C', 38.), ('E', 97.)]);
        let answer = asked(&[("Set B", first), ("Set C", odd)], grid(0., &START), None).1.unwrap();
        assert_eq!((answer.drops.first, answer.drops.lead), (37, 0));
        assert!(answer.fixed.is_empty() && answer.why[0].contains("newer"));
    }

    #[test]
    fn a_later_set_of_the_same_cue_wins() {
        let rows = [("Set C", grid(0., &[('C', 33.), ('E', 97.)])), ("Set C", grid(0., &[('C', 49.), ('E', 97.)]))];
        let (guide, answer) = asked(&rows, grid(0., &START), heard(33, 97, 129));
        assert_eq!(guide.sets.iter().map(|s| s.live).collect::<Vec<_>>(), [false, true]);
        assert_eq!(answer.unwrap().drops.first, 48);
    }

    #[test]
    fn a_build_set_two_bars_early_keeps_the_heard_drop() {
        let answer = asked(&[("Set B", grid(0., &[('B', 15.), ('C', 31.), ('E', 97.)]))], grid(0., &START), heard(33, 97, 129)).1.unwrap();
        assert_eq!((answer.drops.first, answer.drops.lead), (32, 2));
        let answer = asked(&[("Set B", grid(0., &[('B', 12.), ('C', 28.), ('E', 97.)]))], grid(0., &START), heard(33, 97, 129)).1.unwrap();
        assert_eq!((answer.drops.first, answer.drops.lead), (27, 0));
    }

    #[test]
    fn a_cue_off_the_downbeat_moves_the_downbeat() {
        let after = grid(0., &[('B', 16.5), ('C', 32.5), ('E', 97.)]);
        let answer = asked(&[("Set C", after)], grid(0., &START), heard(33, 97, 129)).1.unwrap();
        assert_eq!((answer.phase, answer.drops.first), (2, 31));
        assert_eq!(answer.drops.second.map(|e| (e - answer.drops.first) % 16), Some(0));
    }

    #[test]
    fn the_second_drop_follows_a_corrected_first_one() {
        let after = grid(0., &[('B', 9.), ('C', 25.), ('E', 89.), ('H', 121.)]);
        let answer = asked(&[("Set C", after)], grid(0., &START), heard(33, 97, 129)).1.unwrap();
        assert_eq!((answer.drops.second, answer.drops.outro), (Some(88), Some(120)));
        let after = grid(0., &[('B', 1.), ('C', 17.), ('D', 49.), ('E', 65.), ('F', 33.)]);
        let rows = [("Set C", grid(0., &[('B', 1.), ('C', 17.), ('D', 55.), ('E', 71.), ('F', 39.)])), ("Set F", after)];
        let answer = asked(&rows, grid(0., &START), heard(25, 71, 129)).1.unwrap();
        assert_eq!((answer.drops.first, answer.drops.second), (16, Some(64)));
    }

    #[test]
    fn cleared_cues_stay_away_and_undone_sets_are_forgotten() {
        let start = grid(0., &START);
        let mut bare = start.clone();
        bare.hot.remove(&'H');
        let (guide, _) = asked(&[("Clear H", bare)], start.clone(), None);
        assert!(guide.cleared.contains(&'H'));
        let set = grid(0., &[('C', 35.), ('E', 97.)]);
        let (guide, _) = asked(&[("Set C", set), ("Undo", start.clone())], start, None);
        assert!(!guide.any());
        let first = grid(0., &[('C', 35.), ('E', 97.)]);
        let second = grid(0., &[('C', 49.), ('E', 97.)]);
        let (guide, _) = asked(&[("Set C", first.clone()), ("Set C", second.clone()), ("Undo", first.clone())], grid(0., &START), None);
        assert_eq!(guide.sets, [Set { slot: 'C', at: 68., live: true }]);
        let (guide, _) = asked(&[("Set C", first), ("Analyse with ZK", second)], grid(0., &START), None);
        assert!(!guide.any());
    }

    #[test]
    fn grids_correspond_by_quarter_beats() {
        assert_eq!(offset((120., 0.250), (120., 0.)).map(|o| (o.0, o.1.round())), Some((2, 0.)));
        assert_eq!(offset((120., 0.128), (120., 0.)).map(|o| (o.0, o.1.round())), Some((1, 3.)));
        assert_eq!(offset((140., 0.010), (70., 0.)).map(|o| (o.0, o.1.round())), Some((0, 10.)));
        assert_eq!(offset((127., 0.), (120., 0.)), None);
    }
}
