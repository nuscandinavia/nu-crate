use super::{models::{self, Model}, run::{settings, Folder, Issue, Talk}};
use serde_json::{json, Value as V};
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

const PLANS: [(&str, &str); 12] = [("free", "Free"), ("go", "Go"), ("plus", "Plus"), ("pro", "Pro"), ("prolite", "Pro Lite"), ("team", "Team"), ("business", "Business"), ("enterprise", "Enterprise"),
    ("edu", "Edu"), ("education", "Edu"), ("self_serve_business_usage_based", "Business"), ("enterprise_cbp_usage_based", "Enterprise")];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    None,
    Plan,
    Key,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub used: f64,
    pub minutes: u64,
    pub resets: u64,
}

impl Window {
    pub fn name(&self) -> String {
        match self.minutes {
            0 => "Limit".into(),
            1440 => "Day".into(),
            10080 => "Week".into(),
            40320..=44640 => "Month".into(),
            minutes if minutes % 1440 == 0 => format!("{} days", minutes / 1440),
            minutes if minutes % 60 == 0 => format!("{} hours", minutes / 60),
            minutes => format!("{minutes} minutes"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub kind: Kind,
    pub plan: &'static str,
    pub windows: Vec<Window>,
    pub reached: bool,
    pub models: Vec<Model>,
}

impl Account {
    pub fn costs(&self) -> bool {
        self.kind == Kind::Key || self.kind == Kind::Plan && self.windows.is_empty()
    }

    pub fn long(&self) -> Option<Window> {
        self.windows.iter().copied().max_by_key(|window| window.minutes)
    }

    pub fn name(&self) -> String {
        match self.kind {
            Kind::Key => "API key".into(),
            Kind::Plan => ["ChatGPT", PLANS.iter().find(|plan| plan.0 == self.plan).map_or("", |plan| plan.1)].join(" ").trim_end().into(),
            _ => String::new(),
        }
    }

    pub fn state(&self) -> &'static str {
        match self.kind {
            Kind::None => "signedout",
            Kind::Plan => "ready",
            Kind::Key => "key",
            Kind::Other => "other",
        }
    }
}

pub fn windows(answer: &V) -> (Vec<Window>, bool) {
    let own = &answer["rateLimitsByLimitId"]["codex"];
    let bucket = if own.is_object() { own } else { &answer["rateLimits"] };
    let list = ["primary", "secondary"].iter().filter_map(|name| {
        let part = &bucket[*name];
        Some(Window { used: part["usedPercent"].as_f64()?.clamp(0., 100.), minutes: part["windowDurationMins"].as_u64().unwrap_or(0), resets: part["resetsAt"].as_u64().unwrap_or(0) })
    }).collect();
    (list, !bucket["rateLimitReachedType"].is_null())
}

pub fn open(path: &Path, folder: &Folder, limit: Duration, cancel: &AtomicBool) -> Result<Talk, Issue> {
    let mut args = vec!["app-server".to_string()];
    let mut list = settings(&folder.0);
    list.push("model_provider=\"openai\"".into());
    list.extend(["apps", "plugins", "hooks", "memories"].map(|name| format!("features.{name}=false")));
    args.extend(list.into_iter().flat_map(|setting| ["-c".into(), setting]));
    let mut talk = Talk::new(path, &args, &folder.0.join("empty"), limit)?;
    let about = json!({"clientInfo": {"name": "nu_crate", "title": "NU CRATE", "version": env!("CARGO_PKG_VERSION")}});
    talk.ask("initialize", about, cancel)?;
    talk.tell("initialized");
    Ok(talk)
}

fn limits(talk: &mut Talk, cancel: &AtomicBool) -> Result<(Vec<Window>, bool), Issue> {
    talk.ask("account/rateLimits/read", V::Null, cancel).map(|answer| windows(&answer))
}

pub fn read(path: &Path, cancel: &AtomicBool) -> Result<Account, Issue> {
    let folder = Folder::new(&[]).map_err(|_| super::run::issue("codex", ""))?;
    let mut talk = open(path, &folder, Duration::from_secs(30), cancel)?;
    let answer = talk.ask("account/read", json!({"refreshToken": false}), cancel)?;
    let own = &answer["account"];
    let kind = match own["type"].as_str() {
        Some("chatgpt") => Kind::Plan,
        Some("apiKey") => Kind::Key,
        Some(_) => Kind::Other,
        None => Kind::None,
    };
    let plan = PLANS.into_iter().map(|plan| plan.0).find(|name| own["planType"] == *name).unwrap_or("");
    let mut account = Account { kind, plan, windows: vec![], reached: false, models: vec![] };
    if kind == Kind::Plan {
        (account.windows, account.reached) = limits(&mut talk, cancel)?;
    }
    if matches!(kind, Kind::Plan | Kind::Key) {
        account.models = talk.ask("model/list", json!({"limit": 100, "includeHidden": false}), cancel).map(|answer| models::list(&answer)).unwrap_or_default();
    }
    Ok(account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codex_window_is_read_and_a_plan_without_one_costs() {
        let part = |used: f64| json!({"primary": {"usedPercent": used, "windowDurationMins": 300, "resetsAt": 9}, "secondary": null, "rateLimitReachedType": null});
        let (list, reached) = windows(&json!({"rateLimits": part(80.), "rateLimitsByLimitId": {"codex": part(12.)}}));
        assert_eq!((list.as_slice(), reached), (&[Window { used: 12., minutes: 300, resets: 9 }][..], false));
        assert_eq!(windows(&json!({"rateLimits": part(80.)})).0[0].used, 80.);
        let account = |kind, windows| Account { kind, plan: "", windows, reached: false, models: vec![] };
        assert_eq!((account(Kind::Key, vec![]).name(), account(Kind::Plan, vec![]).name(), Account { plan: "plus", ..account(Kind::Plan, vec![]) }.name()), ("API key".into(), "ChatGPT".into(), "ChatGPT Plus".into()));
        let named = |minutes| Window { used: 0., minutes, resets: 0 }.name();
        assert_eq!([300, 1440, 10080, 43200, 4320].map(named), ["5 hours", "Day", "Week", "Month", "3 days"]);
        assert!(account(Kind::Key, vec![]).costs() && account(Kind::Plan, vec![]).costs() && !account(Kind::Plan, list).costs());
    }
}
