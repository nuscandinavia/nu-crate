pub mod release;
#[cfg(test)]
mod tests;

use crate::journal::hand;
use release::{number, version, Release};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{panic::catch_unwind, ptr::null_mut};

const DAY: i64 = 86_400;
const DRIFT: i64 = 300;
const HOPS: usize = 5;

#[derive(Deserialize)]
struct Request {
    repository: String,
    version: String,
    build: String,
    system: String,
    now: i64,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    state: String,
    #[serde(flatten)]
    act: Act,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Act {
    Look,
    Begin { asked: bool },
    End { status: Option<u16>, #[serde(default)] body: String, #[serde(default)] offline: bool },
    Skip,
    Unskip,
}

#[derive(Deserialize, Serialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
struct State {
    #[serde(skip_serializing_if = "Option::is_none")]
    asked: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seen: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped: Option<String>,
}

#[derive(Serialize, Default, Debug, PartialEq)]
struct Offer {
    version: String,
    build: u64,
    minimum: String,
    page: String,
    size: u64,
    rebuilt: bool,
}

#[derive(Serialize, Default, Debug, PartialEq)]
struct Answer {
    on: bool,
    state: String,
    kind: &'static str,
    offer: Option<Offer>,
    seen: Option<i64>,
    go: Option<String>,
    result: Option<&'static str>,
}

fn label(release: &Release) -> String {
    format!("{} ({})", release.version, release.build)
}

fn due(state: &State, now: i64) -> bool {
    state.asked.is_none_or(|last| last > now.saturating_add(DRIFT) || now.saturating_sub(last) >= DAY)
}

fn known(state: &State, repository: &str) -> Option<Release> {
    release::read(&serde_json::to_vec(state.file.as_ref()?).ok()?, repository).ok()
}

fn kind(found: Option<&Release>, own: (release::Number, u64), system: release::Number, skipped: Option<&str>) -> &'static str {
    let Some(found) = found else { return "unknown" };
    let (Some(version), Some(minimum)) = (version(&found.version), number(&found.minimum)) else { return "unknown" };
    if (version, found.build) <= own {
        "current"
    } else if minimum > system {
        "needs"
    } else if skipped == Some(label(found).as_str()) {
        "skipped"
    } else {
        "offer"
    }
}

fn ended(state: &mut State, now: i64, repository: &str, status: Option<u16>, body: &str, offline: bool) -> &'static str {
    match status {
        Some(200) => match release::read(body.as_bytes(), repository) {
            Ok(found) => {
                state.file = Some(json!(found));
                state.seen = Some(now);
                "good"
            }
            Err(_) => "broken",
        },
        Some(404 | 410) => {
            state.file = None;
            state.seen = None;
            "nothing"
        }
        None if offline => "offline",
        _ => "failed",
    }
}

fn answer(request: Request) -> Answer {
    let (Some(_), Some(version), Some(build), Some(system)) =
        (release::repository(&request.repository), release::version(&request.version), release::build(&request.build), number(&request.system))
    else {
        return Answer { state: request.state, kind: "unknown", ..Answer::default() };
    };
    let mut state: State = serde_json::from_str(&request.state).unwrap_or_default();
    let (mut go, mut result) = (None, None);
    match &request.act {
        Act::Look => {}
        Act::Begin { asked } => {
            if *asked || request.enabled && due(&state, request.now) {
                state.asked = Some(request.now);
                go = Some(release::source(&request.repository));
            }
        }
        Act::End { status, body, offline } => result = Some(ended(&mut state, request.now, &request.repository, *status, body, *offline)),
        Act::Skip => state.skipped = known(&state, &request.repository).as_ref().map(label),
        Act::Unskip => state.skipped = None,
    }
    let found = known(&state, &request.repository);
    let seen = state.seen.filter(|at| found.is_some() && (0..=request.now.saturating_add(DRIFT)).contains(at));
    let kind = kind(found.as_ref(), (version, build), system, state.skipped.as_deref());
    let offer = found.filter(|_| matches!(kind, "offer" | "skipped" | "needs")).map(|r| Offer {
        rebuilt: release::version(&r.version) == Some(version),
        version: r.version,
        build: r.build,
        minimum: r.minimum,
        page: r.page,
        size: r.size,
    });
    let state = if state == State::default() { String::new() } else { serde_json::to_string(&state).unwrap_or_default() };
    Answer { on: true, state, kind, offer, seen, go, result }
}

fn hop(url: &str, count: usize) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default().to_ascii_lowercase();
    count <= HOPS && (host == "github.com" || count > 0 && matches!(
        host.as_str(), "release-assets.githubusercontent.com" | "objects.githubusercontent.com" | "github-releases.githubusercontent.com"
    ))
}

#[no_mangle]
pub unsafe extern "C" fn nu_updates(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let input = std::slice::from_raw_parts(input, length);
    catch_unwind(|| serde_json::to_vec(&answer(serde_json::from_slice(input).ok()?)).ok()).ok().flatten().map_or(null_mut(), |found| hand(found, size))
}

#[no_mangle]
pub unsafe extern "C" fn nu_updates_hop(input: *const u8, length: usize, count: usize) -> bool {
    !input.is_null() && std::str::from_utf8(std::slice::from_raw_parts(input, length)).is_ok_and(|url| hop(url, count))
}
