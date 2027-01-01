use super::{account::Account, cost, level::Level};

const DAY: u64 = 86400;
const SPAN: u64 = 5 * 3600;
const SHORT: f64 = 50.;
const LONG: f64 = 70.;
const SHARE: f64 = 2.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub day: usize,
    pub span: usize,
}

pub fn pace(plan: &str) -> Pace {
    match plan {
        "pro" => Pace { day: 12, span: 4 },
        "free" | "go" => Pace { day: 1, span: 1 },
        _ => Pace { day: 4, span: 2 },
    }
}

pub fn long(account: &Account) -> Option<f64> {
    account.windows.iter().filter(|window| window.minutes > 1440).map(|window| window.used).reduce(f64::max)
}

pub fn line(minutes: u64) -> f64 {
    if minutes > 1440 { LONG } else { SHORT }
}

pub fn most(plan: &str, level: Level, days: f64) -> (f64, f64) {
    let depth = level.depth();
    let asked = (pace(plan).day * depth.pace * depth.songs) as f64 * days / (1. + cost::of(true, level).again[0]);
    (asked, (SHARE * depth.pace as f64 * days).min(LONG))
}

pub fn full(account: &Account, now: u64) -> Option<u64> {
    let until = |resets: u64| if resets > now { resets } else { now + 3600 };
    let over = account.windows.iter().filter(|window| window.used >= line(window.minutes)).map(|window| until(window.resets)).max();
    over.or(account.reached.then_some(now + 3600))
}

pub fn pause(account: &Account) -> Option<String> {
    let window = account.windows.iter().filter(|window| window.used >= line(window.minutes)).max_by_key(|window| window.resets)?;
    Some(format!("Automatic checks paused at {}% of the {}.", line(window.minutes), window.name().to_lowercase()))
}

pub fn wait(account: &Account, level: Level, spent: &[[f64; 2]], rest: u64, now: u64) -> Option<u64> {
    if rest > now {
        return Some(rest);
    }
    let mut until: Vec<u64> = full(account, now).into_iter().collect();
    let (usual, times) = (pace(account.plan), level.depth().pace);
    let pace = Pace { day: usual.day * times, span: usual.span * times };
    let recent = |span: u64| spent.iter().filter(move |row| row[0] as u64 + span > now);
    for (span, most) in [(DAY, pace.day), (SPAN, pace.span)] {
        let asked: Vec<u64> = recent(span).map(|row| row[0] as u64).collect();
        if asked.len() >= most {
            until.push(asked[asked.len() - most] + span);
        }
    }
    if recent(DAY).map(|row| row[1]).sum::<f64>() >= SHARE * times as f64 {
        until.extend(recent(DAY).find(|row| row[1] > 0.).map(|row| row[0] as u64 + DAY));
    }
    until.into_iter().max()
}

pub fn trim(spent: &mut Vec<[f64; 2]>, now: u64) {
    spent.retain(|row| row[0] as u64 + DAY > now && row[0] as u64 <= now);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::second::account::{Kind, Window};

    fn account(plan: &'static str, windows: &[(f64, u64, u64)], reached: bool) -> Account {
        Account { kind: Kind::Plan, plan, windows: windows.iter().map(|w| Window { used: w.0, minutes: w.1, resets: w.2 }).collect(), reached, models: vec![] }
    }

    #[test]
    fn a_question_waits_for_room_in_the_plan() {
        let now = 1_000_000;
        let wait = |account: &Account, spent: &[[f64; 2]], rest: u64, now: u64| wait(account, Level::Unsure, spent, rest, now);
        let calm = account("plus", &[(10., 300, now + 60), (20., 10080, now + 600)], false);
        assert_eq!(wait(&calm, &[], 0, now), None);
        assert_eq!(wait(&calm, &[], now + 5, now), Some(now + 5));
        assert_eq!(wait(&account("plus", &[(50., 300, now + 60), (20., 10080, now + 600)], false), &[], 0, now), Some(now + 60));
        assert_eq!(wait(&account("plus", &[(10., 300, now + 60), (70., 10080, now + 600)], false), &[], 0, now), Some(now + 600));
        assert_eq!(wait(&account("plus", &[(10., 300, now + 60)], true), &[], 0, now), Some(now + 3600));
        let at = |ago: u64, moved: f64| [(now - ago) as f64, moved];
        assert_eq!(wait(&calm, &[at(100, 0.)], 0, now), None);
        assert_eq!(wait(&calm, &[at(200, 0.), at(100, 0.)], 0, now), Some(now - 200 + SPAN));
        assert_eq!(wait(&calm, &[at(80000, 0.), at(60000, 0.), at(40000, 0.), at(30000, 0.)], 0, now), Some(now - 80000 + DAY));
        assert_eq!(wait(&calm, &[at(40000, 2.)], 0, now), Some(now - 40000 + DAY));
        assert_eq!(wait(&account("pro", &[(10., 10080, 0)], false), &[at(200, 0.), at(100, 0.)], 0, now), None);
    }

    #[test]
    fn a_week_holds_what_the_pace_allows() {
        let most = |level| most("plus", level, 7.);
        assert_eq!((most(Level::Unsure), most(Level::Always)), ((700., 14.), (1400., 28.)));
        assert_eq!((most(Level::Thorough).0.round(), most(Level::Thorough).1), (407., 42.));
        assert_eq!(super::most("free", Level::Thorough, 30.).1, LONG);
    }

    #[test]
    fn a_higher_stop_asks_more_often_but_never_past_the_lines() {
        let now = 1_000_000;
        let calm = account("plus", &[(10., 300, now + 60), (20., 10080, now + 600)], false);
        let at = |ago: u64, moved: f64| [(now - ago) as f64, moved];
        let two = [at(200, 0.), at(100, 0.)];
        let next = |level: Level| wait(&calm, level, &two, 0, now);
        assert_eq!((next(Level::Unsure), next(Level::Always), next(Level::Thorough)), (Some(now - 200 + SPAN), None, None));
        let four = [at(400, 0.), at(300, 0.), at(200, 0.), at(100, 0.)];
        assert_eq!((wait(&calm, Level::Always, &four, 0, now), wait(&calm, Level::Thorough, &four, 0, now)), (Some(now - 400 + SPAN), None));
        assert_eq!((wait(&calm, Level::Always, &[at(40000, 3.)], 0, now), wait(&calm, Level::Always, &[at(40000, 4.)], 0, now)), (None, Some(now - 40000 + DAY)));
        for level in crate::second::level::ALL {
            assert_eq!(wait(&account("pro", &[(50., 300, now + 60), (20., 10080, now + 600)], false), level, &[], 0, now), Some(now + 60));
            assert_eq!(wait(&account("pro", &[(10., 300, now + 60), (70., 10080, now + 600)], false), level, &[], 0, now), Some(now + 600));
        }
        assert_eq!((pause(&calm), full(&calm, now)), (None, None));
        assert_eq!(pause(&account("plus", &[(55., 300, now + 60), (71., 10080, now + 600)], false)).unwrap(), "Automatic checks paused at 70% of the week.");
        assert_eq!(pause(&account("plus", &[(55., 300, now + 60), (20., 10080, now + 600)], false)).unwrap(), "Automatic checks paused at 50% of the 5 hours.");
    }
}
