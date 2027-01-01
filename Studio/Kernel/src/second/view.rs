use super::{
    budget,
    level::{Level, ALL},
    models::nearest,
    usage::{spaced, Limit, Plan, Share, Usage},
};
use serde::Deserialize;
use serde_json::{json, Value as V};
use std::path::PathBuf;

const HUNDRED: f64 = 100.;
const OFF: &str = "local";
const LATER: &str = "Plan share shown after the first checks";

#[derive(Deserialize)]
struct Ask {
    data: PathBuf,
    ship: bool,
    #[serde(default)]
    waiting: usize,
    #[serde(default)]
    plan: Option<Plan>,
}

struct View<'a> {
    ship: bool,
    waiting: f64,
    usage: &'a Usage,
    plan: Option<&'a Plan>,
    long: Option<&'a Limit>,
}

pub fn about(value: f64) -> String {
    let step = 10f64.powf((value.max(10.).log10().floor() - 1.).max(0.));
    spaced((value / step).round() * step)
}

fn below(value: f64) -> String {
    let step = 10f64.powf((value.max(10.).log10().floor() - 1.).max(0.));
    spaced((value / step).floor() * step)
}

fn times(ratio: f64) -> String {
    if ratio < 9.95 { format!("{ratio:.1}×").replace(".0×", "×") } else { format!("{ratio:.0}×") }
}

fn percent(points: f64) -> String {
    if points < 1. { "<1%".into() } else { format!("{points:.0}%") }
}

fn effort(offered: &[String], wanted: &'static str) -> &'static str {
    match nearest(offered, wanted).unwrap_or(wanted) {
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "Very high",
        _ => "Maximum",
    }
}

fn span(limit: &Limit) -> (String, String) {
    let name = limit.name.to_lowercase();
    let one = matches!(limit.minutes, 1440 | 10080 | 40320..=44640);
    if one { (format!("a {name}"), name) } else { (name.clone(), name) }
}

impl View<'_> {
    fn weight(&self, level: Level, tracks: f64) -> f64 {
        self.usage.tokens(self.ship, level, tracks * self.usage.part(level)).weight()
    }

    fn ratio(&self, level: Level) -> f64 {
        self.weight(level, HUNDRED) / self.weight(Level::Unsure, HUNDRED)
    }

    fn share(&self, weight: f64) -> Option<Share> {
        self.usage.share(&self.plan?.plan, self.long?.minutes, weight)
    }

    fn known(&self) -> bool {
        ALL.into_iter().skip(1).all(|level| self.share(self.weight(level, HUNDRED)).is_some())
    }

    fn capacity(&self, level: Level) -> Option<f64> {
        let long = self.long?;
        let days = long.minutes as f64 / 1440.;
        let own = match self.share(self.weight(level, HUNDRED)) {
            Some(Share::About(points)) => Some(HUNDRED * HUNDRED / points.max(0.05)),
            _ => None,
        };
        if !self.ship || days <= 1. {
            return own;
        }
        let (tracks, points) = budget::most(&self.plan?.plan, level, days);
        let asked = tracks / self.usage.part(level);
        Some(own.map_or(asked, |own| asked.min(own * points / HUNDRED)))
    }

    fn detail(&self, level: Level) -> String {
        let how = effort(self.plan.map_or(&[], |plan| &plan.efforts), level.depth().effort);
        match level {
            Level::Manual if self.ship => "Sent notes only".into(),
            Level::Manual => "Sent notes · changes after Check".into(),
            Level::Unsure => format!("Uncertain results, ~{:.0} in 100 · {how} effort", (self.usage.unsure() * HUNDRED).round().max(1.)),
            Level::Always if self.ship => format!("Every track analyzed here · {how} effort"),
            Level::Always => format!("Every edit and analyzed track · {how} effort"),
            Level::Thorough => format!("Every track, twice on disagreement · {how} effort"),
        }
    }

    fn room(&self, level: Level) -> String {
        let (Some(tracks), Some(long)) = (self.capacity(level), self.long) else { return String::new() };
        let (per, _) = span(long);
        let per = if per.starts_with("a ") { per } else { format!("in {per}") };
        format!("Up to {} tracks {per}", below(tracks))
    }

    fn adds(&self, level: Level) -> (f64, String) {
        let (Some(long), true) = (self.long, self.waiting > 0. && level != Level::Manual) else { return (0., String::new()) };
        let named = format!("{} unanalyzed {}", spaced(self.waiting), if self.waiting == 1. { "track" } else { "tracks" });
        let points = self.share(self.weight(level, self.waiting)).filter(|_| self.known()).map(Share::points);
        let turns = self.capacity(level).map_or(0., |tracks| self.waiting / tracks);
        if turns > 1. && matches!(long.minutes, 1440 | 10080 | 40320..=44640) {
            return (points.unwrap_or(0.), format!("About {} {}s for {named}", spaced(turns.ceil()), span(long).1));
        }
        points.map_or((0., String::new()), |points| (points, format!("{} for {named}", percent(points))))
    }

    fn tokens(&self, level: Level) -> String {
        if level == Level::Manual {
            return format!("About {} tokens a note", about(self.usage.noted()));
        }
        format!("About {} tokens for 100 tracks", about(self.usage.tokens(self.ship, level, HUNDRED * self.usage.part(level)).all()))
    }

    fn stop(&self, level: Level, most: f64) -> V {
        let (detail, room, tokens) = (self.detail(level), self.room(level), self.tokens(level));
        if level == Level::Manual {
            return json!({"id": level.word(), "name": level.name(), "detail": detail, "figure": "", "part": 0., "room": "", "adds": 0., "waiting": "", "tokens": tokens, "spoken": detail});
        }
        let weight = self.weight(level, HUNDRED);
        let points = self.share(weight).filter(|_| self.known()).map(Share::points);
        let figure = points.map_or_else(|| times(self.ratio(level)), percent);
        let (adds, waiting) = self.adds(level);
        let said = match (points, self.long) {
            (Some(points), Some(long)) => format!("{} of {} for 100 tracks.", if points < 1. { "Under 1%".into() } else { format!("About {points:.0}%") }, span(long).0),
            _ if level == Level::Unsure => String::new(),
            _ => format!("{} times the use of {}.", times(self.ratio(level)).trim_end_matches('×'), Level::Unsure.name()),
        };
        let spoken = [format!("{detail}."), said, if room.is_empty() { String::new() } else { format!("{room}.") }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
        json!({"id": level.word(), "name": level.name(), "detail": detail, "figure": figure, "part": weight / most, "room": room, "adds": adds, "waiting": waiting, "tokens": tokens, "spoken": spoken})
    }
}

pub fn view(input: &[u8]) -> Option<V> {
    let ask: Ask = serde_json::from_slice(input).ok()?;
    let usage = Usage::load(&ask.data);
    let long = ask.plan.as_ref().and_then(|plan| plan.windows.iter().max_by_key(|window| window.minutes));
    let view = View { ship: ask.ship, waiting: ask.waiting as f64, usage: &usage, plan: ask.plan.as_ref(), long };
    let most = ALL.into_iter().skip(1).map(|level| view.weight(level, HUNDRED)).fold(1., f64::max);
    let known = view.known();
    let title = match (long, &ask.plan) {
        (Some(long), _) if known => format!("Share of {} for 100 tracks", span(long).0),
        (None, Some(_)) => "Relative cost for 100 tracks".into(),
        _ => "Relative use for 100 tracks".into(),
    };
    let hint = match (&ask.plan, long) {
        (Some(plan), None) if plan.plan.is_empty() => "Billed per check by OpenAI",
        (Some(_), None) => "Credits per check",
        (Some(_), Some(_)) if !known => LATER,
        _ => "",
    };
    let hold = long.filter(|long| ask.ship && long.minutes > 1440).map_or(0., |long| budget::line(long.minutes));
    let mut stops = vec![json!({"id": OFF, "name": "Local only", "detail": "No data sent", "figure": "", "part": 0., "room": "", "adds": 0., "waiting": "", "tokens": "", "spoken": "No data sent"})];
    stops.extend(ALL.map(|level| view.stop(level, most)));
    Some(json!({"title": title, "hint": hint, "hold": hold, "stops": stops}))
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_stops(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return std::ptr::null_mut();
    }
    let bytes = std::slice::from_raw_parts(input, length);
    let found = std::panic::catch_unwind(|| view(bytes)).ok().flatten();
    found.map_or(std::ptr::null_mut(), |found| crate::journal::hand(found.to_string().into_bytes(), size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const LONGEST: usize = 64;

    fn told(plan: &str, windows: V) -> V {
        json!({"name": "ChatGPT Plus", "plan": plan, "efforts": ["low", "medium", "high"], "windows": windows})
    }

    fn week(used: f64) -> V {
        json!([{"name": "5 hours", "used": 4., "minutes": 300, "resets": 9}, {"name": "Week", "used": used, "minutes": 10080, "resets": 9}])
    }

    fn say(data: &std::path::Path, ship: bool, waiting: usize, plan: V) -> V {
        view(json!({"data": data, "ship": ship, "waiting": waiting, "plan": plan}).to_string().as_bytes()).unwrap()
    }

    fn words(found: &V, key: &str) -> Vec<String> {
        found["stops"].as_array().unwrap().iter().map(|stop| stop[key].as_str().unwrap().to_string()).collect()
    }

    fn learned(name: &str, moved: [f64; 3]) -> PathBuf {
        let data = std::env::temp_dir().join(format!("nu-view-{name}-{}", std::process::id()));
        fs::create_dir_all(&data).unwrap();
        Usage::change(&data, |usage| (usage.plan, usage.moved) = ("plus 10080".into(), moved)).unwrap();
        data
    }

    #[test]
    fn before_the_first_checks_the_levels_are_compared() {
        let nowhere = std::env::temp_dir().join("nu-view-nowhere");
        for ship in [false, true] {
            for plan in [V::Null, told("plus", week(15.)), told("", json!([])), told("plus", json!([]))] {
                let found = say(&nowhere, ship, 0, plan.clone());
                assert_eq!(words(&found, "name"), ["Local only", "On request", "Uncertain", "Every track", "Thorough"]);
                assert_eq!(words(&found, "figure"), if ship { ["", "", "1×", "3.4×", "8.7×"] } else { ["", "", "1×", "3.8×", "17×"] });
                assert!(found["title"].as_str().unwrap().starts_with("Relative ") && found["stops"][4]["part"] == 1.);
                assert!(words(&found, "waiting").iter().all(String::is_empty));
                for text in words(&found, "detail") {
                    assert!(!text.ends_with('.') && text.chars().count() <= LONGEST && !text.contains("You") && !text.contains("you"), "{text}");
                }
                for text in words(&found, "spoken") {
                    assert!(!text.contains('%') && !text.contains('×'), "{text}");
                }
                let hint = found["hint"].as_str().unwrap();
                assert_eq!(hint, if plan.is_null() { "" } else if plan["windows"] != json!([]) { LATER } else if plan["plan"] == "" { "Billed per check by OpenAI" } else { "Credits per check" });
            }
        }
        assert!(view(b"{").is_none());
    }

    #[test]
    fn a_learned_share_answers_in_parts_of_the_week() {
        let data = learned("share", [400_000., 6., 14.]);
        let found = say(&data, false, 340, told("plus", week(15.)));
        assert_eq!((found["title"].as_str(), found["hint"].as_str(), found["hold"].as_f64()), (Some("Share of a week for 100 tracks"), Some(""), Some(0.)));
        assert_eq!(words(&found, "figure"), ["", "", "<1%", "2%", "8%"]);
        assert_eq!(words(&found, "room")[2..], ["Up to 22\u{a0}000 tracks a week", "Up to 5\u{a0}800 tracks a week", "Up to 1\u{a0}300 tracks a week"]);
        assert_eq!(words(&found, "waiting")[2..], ["2% for 340 unanalyzed tracks", "6% for 340 unanalyzed tracks", "26% for 340 unanalyzed tracks"]);
        assert!(words(&found, "spoken")[3].contains("About 2% of a week for 100 tracks."));
        let many = say(&data, false, 9_000, told("plus", week(15.)));
        assert_eq!(words(&many, "waiting")[4], "About 7 weeks for 9\u{a0}000 unanalyzed tracks");
        let other = say(&data, false, 340, told("pro", week(15.)));
        assert_eq!(words(&other, "figure")[2], "1×");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn the_own_pace_bounds_the_week_in_the_public_edition() {
        let nowhere = std::env::temp_dir().join("nu-view-nowhere");
        let found = say(&nowhere, true, 5_000, told("plus", week(15.)));
        assert_eq!(found["hold"].as_f64(), Some(70.));
        assert_eq!(words(&found, "room")[2..], ["Up to 2\u{a0}300 tracks a week", "Up to 1\u{a0}400 tracks a week", "Up to 400 tracks a week"]);
        assert_eq!(words(&found, "waiting")[3], "About 4 weeks for 5\u{a0}000 unanalyzed tracks");
        let data = learned("pace", [20_000., 6., 14.]);
        let tight = say(&data, true, 0, told("plus", week(15.)));
        let count = |found: &V| words(found, "room")[4].chars().filter(char::is_ascii_digit).collect::<String>().parse::<u64>().unwrap();
        assert!(count(&tight) < count(&found), "{tight}");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn an_early_share_is_only_told_when_every_level_has_one() {
        let data = learned("early", [60_000_000., 0., 2.]);
        let found = say(&data, false, 340, told("plus", week(15.)));
        assert_eq!(words(&found, "figure")[2..], ["<1%", "<1%", "<1%"]);
        assert!(words(&found, "room").iter().all(String::is_empty));
        fs::remove_dir_all(&data).unwrap();
        let data = learned("early", [400_000., 0., 2.]);
        assert_eq!(words(&say(&data, false, 340, told("plus", week(15.))), "figure")[2], "1×");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn figures_are_short() {
        assert_eq!((about(94_320.), about(1_234.), about(87.)), ("94\u{a0}000".into(), "1\u{a0}200".into(), "87".into()));
        assert_eq!((times(1.), times(3.79), times(17.2), percent(0.4), percent(8.2)), ("1×".into(), "3.8×".into(), "17×".into(), "<1%".into(), "8%".into()));
        let limit = |name: &str, minutes| Limit { name: name.into(), used: 0., minutes, resets: 0 };
        assert_eq!((span(&limit("Month", 43200)).0, span(&limit("5 hours", 300)).0), ("a month".into(), "5 hours".into()));
    }
}
