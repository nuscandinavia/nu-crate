use super::guide::{Grid, Hot, Step};
use std::collections::BTreeMap;

const ROLES: [u8; 8] = *b"ABCDEFGH";
const TIMELINE: [char; 7] = ['A', 'B', 'C', 'F', 'D', 'E', 'H'];
const PHRASE: f64 = 16.;
const EXTRA: [f64; 5] = [0., 1., 2., 4., 8.];
const LOOSE: f64 = 0.02;
const HAND: [&str; 6] = ["Set ", "Reassign ", "Clear ", "Align ", "Nudge grid", "Change BPM"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Letters([u8; 8]);

impl Default for Letters {
    fn default() -> Self {
        Self::ZK
    }
}

impl std::fmt::Display for Letters {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        self.0.iter().try_for_each(|letter| write!(f, "{}", *letter as char))
    }
}

impl Letters {
    pub const ZK: Self = Self(ROLES);
    pub(crate) const ORDERED: Self = Self(*b"ABCEFDGH");

    pub fn of<'a>(rows: impl IntoIterator<Item = (&'a str, Option<&'a str>, Option<&'a str>)>) -> Self {
        let rows: Vec<_> = rows.into_iter().filter(|row| row.0.len() == 1 && ROLES.contains(&row.0.as_bytes()[0])).collect();
        let anchor = |name: &str| rows.iter().find(|row| row.1 == Some(name)).map(|row| row.0);
        let before = |slot: Option<&str>| rows.iter().find(|row| slot.is_some() && row.2 == slot).map(|row| row.0);
        let (Some(one), Some(two), Some(end)) = (anchor("drop1"), anchor("drop2"), anchor("outro")) else { return Self::ZK };
        let (build, second) = (before(Some(one)), before(Some(two)));
        let found = [before(build), build, Some(one), second, Some(two), before(second), anchor("personal"), Some(end)];
        let mut out = found.map(|slot| slot.map_or(0, |slot| slot.as_bytes()[0]));
        for (at, role) in ROLES.iter().enumerate() {
            if out[at] == 0 && !out.contains(role) {
                out[at] = *role;
            }
        }
        for at in 0..out.len() {
            if out[at] == 0 {
                out[at] = ROLES.into_iter().find(|role| !out.contains(role)).unwrap_or(0);
            }
        }
        Self::sound(out).unwrap_or_default()
    }

    pub fn profile(text: &[u8]) -> Option<Self> {
        let rows: Rows = serde_json::from_slice(text).ok()?;
        Some(Self::of(rows.hot.iter().map(|row| (row.slot.as_str(), row.anchor.as_deref(), row.from.as_deref()))))
    }

    fn sound(list: [u8; 8]) -> Option<Self> {
        ROLES.iter().all(|role| list.contains(role)).then_some(Self(list))
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::sound(text.as_bytes().try_into().ok()?)
    }

    pub fn plain(self) -> bool {
        self == Self::ZK
    }

    pub fn letter(self, role: char) -> char {
        ROLES.iter().position(|r| *r as char == role).map_or(role, |at| self.0[at] as char)
    }

    pub fn role(self, letter: char) -> char {
        self.0.iter().position(|l| *l as char == letter).map_or(letter, |at| ROLES[at] as char)
    }

    pub fn turn(self, to: Self) -> impl Fn(char) -> char + Copy {
        move |letter| to.letter(self.role(letter))
    }

    pub fn evidence(hot: &Hot, bpm: f64, other: Self) -> Option<Self> {
        let bar = 240. / bpm;
        let near = |bars: f64, want: f64| (bars - want).abs() < LOOSE;
        let sure = || {
            let [c, d, e, f] = ['C', 'D', 'E', 'F'].map(|slot| hot.get(&slot).map(|at| at / bar));
            let (c, d, e, f) = (c?, d?, e?, f?);
            Some(d - c > PHRASE + LOOSE && near(e - d, PHRASE) && EXTRA.iter().any(|x| near(f - e, PHRASE + x)))
        };
        if sure() == Some(true) {
            return Some(Self::ORDERED);
        }
        if other.plain() {
            return None;
        }
        let doubt = |letters: Self| {
            let at = |role: char| hot.get(&letters.letter(role)).copied();
            let line: Vec<f64> = TIMELINE.into_iter().filter_map(at).collect();
            let turned: usize = line.iter().enumerate().map(|(n, a)| line[n + 1..].iter().filter(|b| *b < a).count()).sum();
            let last = at('E').is_some_and(|e| ['D', 'F'].into_iter().filter_map(at).all(|t| t < e));
            (turned, !last, at('E').is_none())
        };
        let (zk, own) = (doubt(Self::ZK), doubt(other));
        (zk != own).then(|| if zk < own { Self::ZK } else { other })
    }

    pub(crate) fn change(old: (&Hot, f64), new: (&Hot, f64)) -> Option<(Self, Self)> {
        let read = |side: (&Hot, f64)| Self::evidence(side.0, side.1, Self::ORDERED).unwrap_or_default();
        let (from, to) = (read(old), read(new));
        (from != to && (!to.plain() || Self::evidence(old.0, old.1, Self::ZK).is_some())).then_some((from, to))
    }

    pub fn read(hot: &Hot, bpm: f64, chosen: Self) -> Self {
        Self::evidence(hot, bpm, chosen).unwrap_or(chosen)
    }

    pub fn story(steps: &mut [Step], now: &mut Grid, chosen: Self) -> Self {
        let other = |known: Option<Self>| if chosen.plain() { known.unwrap_or(chosen) } else { chosen };
        let mut known: Option<Self> = None;
        let mut last: Option<Hot> = None;
        let look = |grid: &Grid, last: &Option<Hot>, known: Option<Self>| {
            if last.as_ref() == Some(&grid.hot) { known } else { Self::evidence(&grid.hot, grid.bpm, other(known)).or(known) }
        };
        for step in steps {
            let hand = HAND.iter().any(|word| step.action.starts_with(word)) || step.action.contains("Change BPM");
            let before = look(&step.before, &last, known);
            let after = Self::evidence(&step.after.hot, step.after.bpm, other(before));
            let (from, to) = if hand { (before.or(after), before.or(after)) } else { (before, after.or(before)) };
            last = Some(step.after.hot.clone());
            known = to;
            let (from, to) = (from.unwrap_or(chosen), to.unwrap_or(chosen));
            if hand && !from.plain() {
                step.action = spoken(&step.action, from.turn(Self::ZK));
            }
            step.before.hot = turned(std::mem::take(&mut step.before.hot), from, Self::ZK);
            step.after.hot = turned(std::mem::take(&mut step.after.hot), to, Self::ZK);
        }
        let own = look(now, &last, known).unwrap_or(chosen);
        now.hot = turned(std::mem::take(&mut now.hot), own, Self::ZK);
        own
    }
}

pub trait Slot: Ord {
    fn turned(self, turn: impl Fn(char) -> char) -> Self;
}

impl Slot for char {
    fn turned(self, turn: impl Fn(char) -> char) -> Self {
        turn(self)
    }
}

impl Slot for String {
    fn turned(self, turn: impl Fn(char) -> char) -> Self {
        self.chars().map(turn).collect()
    }
}

pub fn turned<K: Slot, V>(slots: BTreeMap<K, V>, from: Letters, to: Letters) -> BTreeMap<K, V> {
    if from == to {
        return slots;
    }
    slots.into_iter().map(|(slot, value)| (slot.turned(from.turn(to)), value)).collect()
}

pub fn listed<K: Slot>(slots: impl IntoIterator<Item = K>, from: Letters, to: Letters) -> Vec<K> {
    let mut list: Vec<K> = slots.into_iter().collect();
    if from != to {
        list = list.into_iter().map(|slot| slot.turned(from.turn(to))).collect();
        list.sort();
    }
    list
}

pub fn spoken(text: &str, turn: impl Fn(char) -> char) -> String {
    let chars: Vec<char> = text.chars().collect();
    let word = |at: Option<&char>| at.is_some_and(|c| c.is_alphanumeric() || *c == '#');
    chars.iter().enumerate()
        .map(|(n, c)| if word(n.checked_sub(1).and_then(|n| chars.get(n))) || word(chars.get(n + 1)) { *c } else { turn(*c) })
        .collect()
}

#[derive(serde::Deserialize)]
struct Row {
    slot: String,
    anchor: Option<String>,
    from: Option<String>,
}

#[derive(serde::Deserialize)]
struct Rows {
    hot: Vec<Row>,
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_profile_letters(src: *const u8, len: usize, out: *mut u8) -> bool {
    if src.is_null() || out.is_null() || !(1..=1_048_576).contains(&len) {
        return false;
    }
    let Some(found) = Letters::profile(std::slice::from_raw_parts(src, len)) else { return false };
    std::slice::from_raw_parts_mut(out, 8).copy_from_slice(&found.0);
    true
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_letters(chosen: *const u8, times: *const f64, bpm: f64, out: *mut u8) -> bool {
    if times.is_null() || out.is_null() || !super::bpm_ok(bpm) {
        return false;
    }
    let chosen = if chosen.is_null() { None } else { std::slice::from_raw_parts(chosen, 8).try_into().ok().and_then(Letters::sound) };
    let times = std::slice::from_raw_parts(times, 8);
    let hot = ROLES.iter().zip(times).filter(|(_, at)| at.is_finite()).map(|(slot, at)| (*slot as char, *at)).collect();
    std::slice::from_raw_parts_mut(out, 8).copy_from_slice(&Letters::read(&hot, bpm, chosen.unwrap_or_default()).0);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ZK: &str = include_str!("../../Profiles/ZK.json");
    const LINEAR: &str = include_str!("../../Profiles/LINEAR.json");

    fn of(text: &str) -> Letters {
        let mut out = [0; 8];
        assert!(unsafe { nu_studio_profile_letters(text.as_ptr(), text.len(), out.as_mut_ptr()) });
        Letters(out)
    }

    fn hot(rows: &[(char, f64)]) -> Hot {
        rows.iter().map(|(slot, bar)| (*slot, bar * 2.)).collect()
    }

    fn read(rows: &[(char, f64)], chosen: Letters) -> Letters {
        Letters::read(&hot(rows), 120., chosen)
    }

    fn step(action: &str, before: &[(char, f64)], after: &[(char, f64)]) -> Step {
        let grid = |rows: &[(char, f64)]| Grid { bpm: 120., first: 0., hot: hot(rows) };
        Step { action: action.into(), before: grid(before), after: grid(after) }
    }

    const OLD: [(char, f64); 7] = [('A', 0.), ('B', 16.), ('C', 32.), ('F', 72.), ('D', 88.), ('E', 104.), ('H', 136.)];
    const NEW: [(char, f64); 7] = [('A', 0.), ('B', 16.), ('C', 32.), ('D', 72.), ('E', 88.), ('F', 104.), ('H', 136.)];

    #[test]
    fn the_order_comes_from_the_profile() {
        assert_eq!((of(ZK), of(LINEAR)), (Letters::ZK, Letters::ORDERED));
        assert_eq!("ABCDEFGH".chars().map(|role| of(LINEAR).letter(role)).collect::<String>(), "ABCEFDGH");
        assert!("ABCDEFGH".chars().all(|role| of(LINEAR).role(of(LINEAR).letter(role)) == role));
        let bare = |gone: &str, text: &str| {
            let mut profile: serde_json::Value = serde_json::from_str(text).unwrap();
            profile["hot"].as_array_mut().unwrap().retain(|row| row["slot"] != gone);
            of(&profile.to_string())
        };
        assert_eq!([bare("F", ZK), bare("H", ZK), bare("G", ZK)], [Letters::ZK; 3]);
        assert_eq!([bare("D", LINEAR), bare("G", LINEAR)], [Letters::ORDERED; 2]);
        assert_eq!(bare("H", LINEAR), Letters::ZK);
        assert_eq!(Letters::parse("ABCEFDGH"), Some(Letters::ORDERED));
        assert!(["", "ABCEFDG", "ABCEFDGG", "abcefdgh"].iter().all(|text| Letters::parse(text).is_none()));
    }

    #[test]
    fn cues_tell_which_letters_they_have() {
        let (zk, linear) = (Letters::ZK, Letters::ORDERED);
        assert_eq!([read(&OLD, zk), read(&OLD, linear), read(&NEW, zk), read(&NEW, linear)], [zk, zk, linear, linear]);
        for (gone, left) in [("F", zk), ("D", zk), ("DF", zk), ("ABH", zk), ("DEF", linear)] {
            let rows: Vec<_> = OLD.into_iter().filter(|row| !gone.contains(row.0)).collect();
            assert_eq!((read(&rows, zk), read(&rows, linear)), (zk, left), "{gone}");
        }
        for gone in ["D", "E", "DE", "ABH", "DEF"] {
            let rows: Vec<_> = NEW.into_iter().filter(|row| !gone.contains(row.0)).collect();
            assert_eq!(read(&rows, linear), linear, "{gone}");
        }
        for by in [1., 2., 4., 8.] {
            let far = |slot: char, rows: [(char, f64); 7]| rows.map(|row| if row.0 == slot { (slot, row.1 + by) } else { row });
            assert_eq!((read(&far('F', NEW), zk), read(&far('E', OLD), linear)), (linear, zk));
        }
        let row = [('A', 0.), ('B', 16.), ('C', 32.), ('D', 48.), ('E', 64.), ('F', 80.)];
        assert_eq!(read(&row, zk), zk);
        assert_eq!((read(&[], zk), read(&[], linear), read(&[('G', 3.)], linear)), (zk, linear, linear));
    }

    #[test]
    fn a_story_keeps_the_letters_it_was_written_in() {
        let moved = |slot: char, bar: f64, rows: &[(char, f64)]| rows.iter().map(|row| if row.0 == slot { (slot, bar) } else { *row }).collect::<Vec<_>>();
        let own = moved('E', 103., &OLD);
        let laid = moved('F', 103., &NEW);
        let mut steps = [step("Set E", &OLD, &own), step("Analyze, from your F", &own, &laid)];
        let mut now = steps[1].after.clone();
        assert_eq!(Letters::story(&mut steps, &mut now, Letters::ORDERED), Letters::ORDERED);
        assert_eq!((steps[0].action.as_str(), steps[1].action.as_str()), ("Set E", "Analyze, from your F"));
        assert_eq!((&steps[0].after.hot, &now.hot), (&hot(&own), &hot(&own)));
        let guide = super::super::guide::Guide::read(&steps, &now);
        assert_eq!(guide.names(), ['E']);

        let next = moved('E', 80., &laid);
        let mut steps = [step("Set E", &laid, &next), step("Clear F", &next, &next[..6])];
        let mut now = Grid { hot: hot(&laid), ..steps[0].before.clone() };
        assert_eq!(Letters::story(&mut steps, &mut now, Letters::ORDERED), Letters::ORDERED);
        assert_eq!((steps[0].action.as_str(), steps[1].action.as_str()), ("Set D", "Clear E"));

        let mut steps = [step("Set C", &[], &OLD[..3]), step("Set E", &OLD[..3], &OLD[..6])];
        let mut now = steps[1].after.clone();
        assert_eq!(Letters::story(&mut steps, &mut now, Letters::ORDERED), Letters::ZK);
        assert_eq!((steps[1].action.as_str(), &now.hot), ("Set E", &hot(&OLD[..6])));
        let mut steps = [step("Set C", &[], &NEW[..3]), step("Set F", &NEW[..3], &NEW[..6])];
        let mut now = steps[1].after.clone();
        assert_eq!(Letters::story(&mut steps, &mut now, Letters::ORDERED), Letters::ORDERED);
        assert_eq!((steps[1].action.as_str(), &now.hot), ("Set E", &hot(&OLD[..6])));
    }

    fn asked(request: &serde_json::Value, bands: Option<&[u8]>) -> Option<serde_json::Value> {
        let (text, mut out) = (request.to_string(), vec![0; 8192]);
        let size = unsafe {
            match bands {
                Some(bands) => super::super::nu_studio_follow(text.as_ptr(), text.len(), bands.as_ptr(), bands.len() / 3, 50., out.as_mut_ptr(), out.len()),
                None => super::super::nu_studio_plan(text.as_ptr(), text.len(), out.as_mut_ptr(), out.len()),
            }
        };
        (size > 0).then(|| serde_json::from_slice(&out[..size]).unwrap())
    }

    fn lettered(value: &serde_json::Value, turn: impl Fn(char) -> char + Copy) -> serde_json::Value {
        let mut next = value.clone();
        let slots: BTreeMap<String, f64> = serde_json::from_value(value["hot"].clone()).unwrap();
        next["hot"] = json!(slots.into_iter().map(|(slot, at)| (spoken(&slot, turn), at)).collect::<BTreeMap<_, _>>());
        for field in ["locks", "settled", "pinkHot", "followed"] {
            if let Some(slots) = value[field].as_array() {
                let mut slots: Vec<String> = slots.iter().map(|slot| spoken(slot.as_str().unwrap(), turn)).collect();
                slots.sort();
                next[field] = json!(slots);
            }
        }
        for field in ["slot", "source"] {
            if let Some(slot) = value[field].as_str() {
                next[field] = json!(spoken(slot, turn));
            }
        }
        next
    }

    #[test]
    fn a_deck_lays_the_same_cues_in_both() {
        let turn = Letters::ZK.turn(Letters::ORDERED);
        let request = |hot: serde_json::Value, memory: serde_json::Value, more: serde_json::Value| {
            let mut all = json!({"bpm": 120., "previous_bpm": null, "first": 0., "duration": 400., "hot": hot, "memory": memory, "slot": null, "at": null,
                "grid": null, "locks": [], "vocals": [[70., 90.], [250., 300.]], "genre": "DNB", "source": null, "settled": []});
            all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            all
        };
        let chosen = |request: &serde_json::Value| {
            let mut next = request.clone();
            next["letters"] = json!("ABCEFDGH");
            next
        };
        let bands: Vec<u8> = (0..60_000u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8 / if (n / 9600) % 2 == 0 { 1 } else { 5 }).collect();
        let (mut laid, mut seen) = (0, 0);
        for (c, e, h) in [(64., 208., 272.), (66., 210., 274.), (32., 176., 240.), (64., 216., 280.), (64., 144., 208.)] {
            let base = asked(&request(json!({"C": c, "E": e, "H": h}), json!([]), json!({})), None).unwrap();
            let (hot, memory) = (&base["hot"], &base["memory"]);
            let mut tries = vec![json!({}), json!({"grid": 0.25}), json!({"bpm": 121., "previous_bpm": 120.})];
            for slot in ["A", "B", "C", "D", "E", "F", "G", "H"] {
                for at in [16., 48., 64.5, 80., 112., 144., 176., 200., 212., 256., 300.] {
                    tries.push(json!({"slot": slot, "at": at}));
                    tries.push(json!({"slot": slot, "at": at, "settled": ["E"]}));
                }
                for source in ["B", "D", "F", "E"] {
                    if hot[source].is_f64() && source != slot {
                        tries.push(json!({"slot": slot, "at": hot[source], "source": source}));
                    }
                }
                tries.extend(["C", "D", "E", "F"].iter().filter(|lock| hot[**lock].is_f64()).map(|lock| json!({"slot": slot, "at": 224., "locks": [lock]})));
            }
            let whole = hot["F"].is_f64() && hot["D"].is_f64();
            for more in tries {
                let zk = request(hot.clone(), memory.clone(), more);
                for sound in [None, Some(&bands[..])] {
                    let want = asked(&zk, sound);
                    assert_eq!(asked(&chosen(&zk), sound), want, "{zk}");
                    let other = want.as_ref().map(|plan| lettered(plan, turn));
                    let linear = lettered(&zk, turn);
                    assert_eq!(asked(&chosen(&linear), sound), other, "{linear}");
                    if whole {
                        assert_eq!(asked(&linear, sound), other, "{linear}");
                    }
                    seen += 1;
                    laid += usize::from(want.is_some());
                }
            }
        }
        assert!(laid > 700 && seen > laid, "{laid} of {seen}");
        let bare = request(json!({"C": 64.}), json!([]), json!({"slot": "F", "at": 208.}));
        assert_eq!(asked(&chosen(&bare), None).unwrap()["hot"], json!({"A": 0., "B": 32., "C": 64., "D": 144., "E": 176., "F": 208.}));
    }

    #[test]
    fn a_library_follows_either_profile() {
        let follows = |hot: &serde_json::Value, memory: &serde_json::Value, letters: Option<&str>| {
            let text = json!({"bpm": 120., "previous_bpm": null, "first": 0., "duration": 400., "hot": hot, "memory": memory, "slot": null, "at": null, "grid": null,
                "locks": [], "vocals": [], "genre": "", "source": null, "letters": letters}).to_string();
            unsafe { super::super::follows::nu_studio_follows(text.as_ptr(), text.len()) == 1 }
        };
        let plan = asked(&json!({"bpm": 120., "first": 0., "duration": 400., "hot": {"C": 80., "E": 224., "H": 288.}, "memory": [], "locks": [], "vocals": [], "genre": ""}), None).unwrap();
        let other = lettered(&plan, Letters::ZK.turn(Letters::ORDERED));
        for letters in [None, Some("ABCDEFGH"), Some("ABCEFDGH")] {
            assert!(follows(&plan["hot"], &plan["memory"], letters) && follows(&other["hot"], &other["memory"], letters));
            for count in 3..=8 {
                let row: BTreeMap<String, f64> = (0..count).map(|n| (((b'A' + n) as char).to_string(), f64::from(n) * 32.)).collect();
                let memory: Vec<f64> = row.values().copied().collect();
                assert!(!follows(&json!(row), &json!(memory), letters), "{letters:?} {row:?}");
            }
        }
    }

    #[test]
    fn the_wave_finds_the_same_roles() {
        let look = |rows: &[(char, f64)], chosen: Option<Letters>| {
            let mut times = [f64::NAN; 8];
            rows.iter().for_each(|(slot, bar)| times[(*slot as u8 - b'A') as usize] = bar * 2.);
            let (chosen, mut out) = (chosen.map(|letters| letters.0), [0; 8]);
            assert!(unsafe { nu_studio_letters(chosen.as_ref().map_or(std::ptr::null(), |list| list.as_ptr()), times.as_ptr(), 120., out.as_mut_ptr()) });
            Letters(out)
        };
        for chosen in [None, Some(Letters::ZK), Some(Letters::ORDERED)] {
            assert_eq!((look(&OLD, chosen), look(&NEW, chosen)), (Letters::ZK, Letters::ORDERED));
        }
        assert_eq!((look(&NEW[..3], None), look(&NEW[..3], Some(Letters::ORDERED))), (Letters::ZK, Letters::ORDERED));
        assert!(!unsafe { nu_studio_letters(std::ptr::null(), [0.; 8].as_ptr(), 0., [0; 8].as_mut_ptr()) });
    }

    #[test]
    fn only_letters_that_stand_alone_change() {
        let turn = Letters::ZK.turn(Letters::ORDERED);
        assert_eq!(spoken("Follows your C, D and E.", turn), "Follows your C, E and F.");
        assert_eq!(spoken("2 bars before E are a fake-out, from your D.", turn), "2 bars before F are a fake-out, from your E.");
        assert_eq!(spoken("Drop F# at 5D, DE (F)", turn), "Drop F# at 5D, DE (D)");
        assert_eq!(listed(vec!['D', 'E', 'F', 'H'], Letters::ZK, Letters::ORDERED), ['D', 'E', 'F', 'H']);
    }
}
