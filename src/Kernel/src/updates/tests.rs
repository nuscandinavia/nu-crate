use super::*;

const REPO: &str = "someone/nu-crate";
const NOW: i64 = 1_800_000_000;
const HASH: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn file() -> Value {
    json!({"version": "1.1", "build": 12, "minimum": "14.0", "page": "https://github.com/someone/nu-crate/releases/tag/v1.1", "size": 212_000_000, "sha256": HASH})
}

fn with(name: &str, value: Value) -> Value {
    let mut out = file();
    out[name] = value;
    out
}

fn reads(file: &Value) -> bool {
    release::read(file.to_string().as_bytes(), REPO).is_ok()
}

struct Mac {
    version: &'static str,
    build: &'static str,
    system: &'static str,
    repository: &'static str,
    enabled: bool,
    now: i64,
    state: String,
}

impl Mac {
    fn new() -> Self {
        Self { version: "1.0", build: "1", system: "15.2.0", repository: REPO, enabled: true, now: NOW, state: String::new() }
    }
    fn ask(&mut self, mut act: Value) -> Answer {
        for (name, value) in [("repository", json!(self.repository)), ("version", json!(self.version)), ("build", json!(self.build)), ("system", json!(self.system)), ("now", json!(self.now)), ("enabled", json!(self.enabled)), ("state", json!(self.state))] {
            act[name] = value;
        }
        let out = answer(serde_json::from_value(act).unwrap());
        self.state = out.state.clone();
        out
    }
    fn look(&mut self) -> Answer {
        self.ask(json!({"do": "look"}))
    }
    fn goes(&mut self, asked: bool) -> bool {
        self.ask(json!({"do": "begin", "asked": asked})).go.is_some()
    }
    fn gets(&mut self, file: &Value) -> Answer {
        self.ask(json!({"do": "end", "status": 200, "body": file.to_string()}))
    }
    fn ends(&mut self, status: Option<u16>, offline: bool) -> Option<&'static str> {
        self.ask(json!({"do": "end", "status": status, "offline": offline})).result
    }
}

#[test]
fn versions_compare_as_numbers() {
    let newer = |a, b| number(a).unwrap() > number(b).unwrap();
    assert!(newer("1.10", "1.9") && newer("2.0", "1.99.99") && newer("1.0.1", "1.0") && newer("1.1", "1.0.9.9") && newer("10", "9.9"));
    assert_eq!(number("1.0"), number("1.0.0"));
    for bad in ["", ".", "1.", ".1", "1..2", "v1.1", "1.1-beta", "1.1 ", "+1.1", "01.1", "1.01", "1.2.3.4.5", "9999999999", "1,1", "1.١"] {
        assert_eq!(number(bad), None, "{bad}");
    }
}

#[test]
fn dates_are_versions() {
    let newer = |a, b| version(a).unwrap() > version(b).unwrap();
    assert!(newer("2027-01-02", "2027-01-01") && newer("2027-02-01", "2027-01-31") && newer("2028-01-01", "2027-12-31"));
    assert!(newer("2027-01-01.2", "2027-01-01") && newer("2027-01-01.10", "2027-01-01.9") && newer("2027-01-02", "2027-01-01.99"));
    assert!(newer("2027-01-01", "1.0") && newer("2027-01-01", "1.99") && version("2028-02-29").is_some());
    for bad in ["2027-1-1", "2027-13-01", "2027-00-01", "2027-02-29", "2027-04-31", "2027-01-00", "2026-12-31", "27-01-01", "2027/01/01", "2027-01-01 ", "v2027-01-01", "2027-01-01.", "2027-01-01.1", "2027-01-01.02", "2027-01-01.100", "2027-01-01-2", "2027-01-0\u{661}"] {
        assert_eq!(version(bad), None, "{bad}");
    }
    assert!(reads(&with("version", json!("2027-01-01"))) && !reads(&with("minimum", json!("2027-01-01"))));
}

#[test]
fn a_dated_release_follows_the_old_numbers_and_other_dates() {
    let page = "https://github.com/someone/nu-crate/releases/tag/2027-02-14";
    assert_eq!(release::page(REPO, "2027-02-14"), page);
    let mut next = with("version", json!("2027-02-14"));
    next["page"] = json!(page);
    for (own, build, kind) in [("1.0", "30", "offer"), ("2027-01-01", "30", "offer"), ("2027-02-14", "12", "current"), ("2027-02-14", "11", "offer"), ("2027-02-14.2", "1", "current"), ("2027-02-15", "1", "current")] {
        let got = Mac { version: own, build, ..Mac::new() }.gets(&next);
        assert_eq!(got.kind, kind, "{own} {build}");
        assert!(got.offer.is_none_or(|o| o.version == "2027-02-14" && o.page == page && o.rebuilt == (own == "2027-02-14")));
    }
}

#[test]
fn only_a_newer_release_is_offered() {
    for (version, build, own, own_build, kind) in [
        ("1.1", 12, "1.0", "1", "offer"),
        ("1.10", 30, "1.9", "29", "offer"),
        ("1.9", 31, "1.10", "30", "current"),
        ("1.0", 1, "1.0", "1", "current"),
        ("1.0.0", 1, "1.0", "1", "current"),
        ("1.0", 2, "1.0", "1", "offer"),
        ("1.0", 1, "1.0", "2", "current"),
        ("1.0", 99, "1.1", "3", "current"),
        ("1.1", 2, "1.0", "9", "offer"),
    ] {
        let mut mac = Mac { version: own, build: own_build, ..Mac::new() };
        let mut file = with("version", json!(version));
        file["build"] = json!(build);
        let got = mac.gets(&file);
        assert_eq!((got.kind, got.offer.is_some()), (kind, kind == "offer"), "{version} ({build}) on {own} ({own_build})");
    }
    assert!(Mac::new().gets(&with("version", json!("1.0"))).offer.unwrap().rebuilt);
    assert!(!Mac::new().gets(&file()).offer.unwrap().rebuilt);
}

#[test]
fn an_installed_update_ends_the_offer() {
    let mut mac = Mac::new();
    assert_eq!(mac.gets(&file()).kind, "offer");
    (mac.version, mac.build) = ("1.1", "12");
    let now = mac.look();
    assert_eq!((now.kind, now.offer), ("current", None));
}

#[test]
fn an_older_mac_is_told_and_not_offered() {
    let mut mac = Mac { system: "14.6.1", ..Mac::new() };
    assert_eq!(mac.gets(&with("minimum", json!("14.6.1"))).kind, "offer");
    assert_eq!(mac.gets(&with("minimum", json!("14.7"))).kind, "needs");
    assert_eq!(mac.gets(&with("minimum", json!("26.0"))).offer.unwrap().minimum, "26.0");
    mac.system = "26.0.0";
    assert_eq!(mac.look().kind, "offer");
}

#[test]
fn the_file_is_read_strictly() {
    assert!(reads(&file()));
    assert!(reads(&with("notes", json!({"anything": [1, 2, {"more": null}]}))));
    assert!(reads(&with("sha256", json!(HASH.to_uppercase()))));
    for name in ["version", "build", "minimum", "page", "size", "sha256"] {
        let mut less = file();
        less.as_object_mut().unwrap().remove(name);
        assert!(!reads(&less), "{name}");
        for bad in [json!(null), json!(""), json!([]), json!({}), json!(true), json!(-1), json!(0), json!(1.5), json!("x".repeat(500))] {
            assert!(!reads(&with(name, bad.clone())), "{name} {bad}");
        }
    }
    assert!(!reads(&with("version", json!(1.1))) && !reads(&with("build", json!("12"))) && !reads(&with("size", json!(u64::MAX))));
    assert!(!reads(&with("sha256", json!(&HASH[1..]))) && !reads(&with("sha256", json!(format!("{}g", &HASH[1..])))));
    for bad in ["", " ", "null", "[]", "3", "\"x\"", "{", "<!DOCTYPE html><html></html>", "{\"version\":\"1.1\"}{}"] {
        assert!(release::read(bad.as_bytes(), REPO).is_err(), "{bad}");
    }
    let long = with("notes", json!("x".repeat(release::MOST))).to_string();
    assert_eq!(release::read(long.as_bytes(), REPO), Err("The file is too large."));
}

#[test]
fn damaged_files_never_panic() {
    let text = file().to_string().into_bytes();
    for end in 0..text.len() {
        assert!(release::read(&text[..end], REPO).is_err());
    }
    for at in 0..text.len() {
        for byte in [0, b'"', b'{', b'9', 0x7f, 0xff] {
            let mut bad = text.clone();
            bad[at] = byte;
            let _ = release::read(&bad, REPO);
        }
    }
    let deep = [vec![b'['; 40_000], vec![b']'; 20_000]].concat();
    assert!(release::read(&deep, REPO).is_err());
}

#[test]
fn the_page_belongs_to_the_repository() {
    for good in ["https://github.com/someone/nu-crate/releases/tag/v1.1", "https://github.com/Someone/NU-CRATE/releases/tag/1.1_b", "https://github.com/someone/nu-crate/releases/latest"] {
        assert!(release::ours(good, REPO), "{good}");
    }
    for bad in [
        "http://github.com/someone/nu-crate/releases/tag/v1.1",
        "https://github.com.evil.net/someone/nu-crate/releases/tag/v1.1",
        "https://github.com@evil.net/someone/nu-crate/releases/tag/v1.1",
        "https://evil.net/https://github.com/someone/nu-crate/releases/tag/v1.1",
        "https://www.github.com/someone/nu-crate/releases/tag/v1.1",
        "https://github.com:444/someone/nu-crate/releases/tag/v1.1",
        "https://github.com/other/nu-crate/releases/tag/v1.1",
        "https://github.com/someone/nu-crate2/releases/tag/v1.1",
        "https://github.com/someone/nu-crate",
        "https://github.com/someone/nu-crate/issues",
        "https://github.com/someone/nu-crate/releases/tag/",
        "https://github.com/someone/nu-crate/releases/tag/..",
        "https://github.com/someone/nu-crate/releases/tag/../../../other",
        "https://github.com/someone/nu-crate/releases/tag/v1%2e1",
        "https://github.com/someone/nu-crate/releases/tag/v1.1?x=1",
        "https://github.com/someone/nu-crate/releases/tag/v1.1#x",
        "https://github.com/someone/nu-crate/releases/tag/v1.1/x",
        "https://github.com/someone/nu-crate/releases/download/v1.1/x.zip",
        "https://github.com//nu-crate/releases/tag/v1.1",
        "file:///Applications",
        " https://github.com/someone/nu-crate/releases/tag/v1.1",
    ] {
        assert!(!release::ours(bad, REPO), "{bad}");
    }
    let mut mac = Mac::new();
    mac.gets(&file());
    let got = mac.gets(&with("page", json!("https://github.com/other/nu-crate/releases/tag/v9")));
    assert_eq!((got.result, got.kind, got.offer.unwrap().version.as_str()), (Some("broken"), "offer", "1.1"));
}

#[test]
fn no_repository_means_nothing_at_all() {
    for bad in ["", " ", "/", "someone", "someone/", "/nu-crate", "someone/nu/crate", "https://github.com/someone/nu-crate", "some one/nu", "someone/..", "someone/nu-crate?x", "$(OWNER)/nu"] {
        assert_eq!(release::repository(bad), None, "{bad}");
    }
    let mut mac = Mac { repository: "", ..Mac::new() };
    for act in [json!({"do": "look"}), json!({"do": "begin", "asked": true}), json!({"do": "begin", "asked": false}), json!({"do": "end", "status": 200, "body": file().to_string()}), json!({"do": "skip"})] {
        let got = mac.ask(act);
        assert_eq!((got.on, got.go, got.offer, got.kind), (false, None, None, "unknown"));
    }
    for broken in [Mac { version: "", ..Mac::new() }, Mac { build: "1.0", ..Mac::new() }, Mac { build: "", ..Mac::new() }] {
        let mut broken = broken;
        assert!(!broken.look().on && !broken.goes(true));
    }
}

#[test]
fn one_request_a_day() {
    let mut mac = Mac::new();
    let first = mac.ask(json!({"do": "begin", "asked": false}));
    assert_eq!(first.go.as_deref(), Some("https://github.com/someone/nu-crate/releases/latest/download/latest.json"));
    mac.gets(&file());
    assert!(!mac.goes(false));
    mac.now += DAY - 1;
    assert!(!mac.goes(false));
    mac.now += 1;
    assert!(mac.goes(false) && !mac.goes(false));
    mac.now += DAY;
    mac.enabled = false;
    assert!(!mac.goes(false) && mac.goes(true));
    mac.enabled = true;
    assert!(!mac.goes(false), "a check by hand counts for the day");
}

#[test]
fn every_answer_counts_for_the_day() {
    for (status, result) in [(Some(200), "broken"), (Some(302), "failed"), (Some(403), "failed"), (Some(429), "failed"), (Some(500), "failed"), (Some(404), "nothing"), (None, "failed")] {
        let mut mac = Mac::new();
        assert!(mac.goes(false));
        assert_eq!(mac.ends(status, false), Some(result));
        mac.now += DAY - 1;
        assert!(!mac.goes(false), "{status:?}");
        mac.now += 1;
        assert!(mac.goes(false), "{status:?}");
    }
}

#[test]
fn an_offline_attempt_counts_even_if_a_redirect_was_the_only_request() {
    let mut mac = Mac::new();
    assert!(mac.goes(false));
    assert_eq!(mac.ends(None, true), Some("offline"));
    mac.now += DAY - 1;
    assert!(!mac.goes(false));
    assert!(mac.goes(true));
    mac.gets(&file());
    mac.now += DAY - 1;
    assert!(!mac.goes(false));
    mac.now += 1;
    assert!(mac.goes(false));
}

#[test]
fn a_clock_set_back_does_not_stop_the_checks() {
    let mut mac = Mac::new();
    assert!(mac.goes(false));
    mac.gets(&file());
    mac.now -= 60;
    assert!(!mac.goes(false), "a small correction is no new day");
    assert_eq!(mac.look().seen, Some(NOW));
    mac.now = NOW - 400 * DAY;
    assert_eq!(mac.look().seen, None);
    assert!(mac.goes(false) && !mac.goes(false));
    mac.now += DAY;
    assert!(mac.goes(false));
    mac.ends(None, true);
    mac.now -= 30 * DAY;
    assert!(mac.goes(false));
}

#[test]
fn a_skipped_version_stays_away_until_the_next_one() {
    let mut mac = Mac::new();
    mac.gets(&file());
    assert_eq!(mac.ask(json!({"do": "skip"})).kind, "skipped");
    assert_eq!(mac.gets(&file()).kind, "skipped");
    assert_eq!(mac.ask(json!({"do": "unskip"})).kind, "offer");
    mac.ask(json!({"do": "skip"}));
    assert_eq!(mac.gets(&with("build", json!(13))).kind, "offer");
    assert_eq!(mac.gets(&with("version", json!("1.2"))).kind, "offer");
    assert_eq!(Mac::new().ask(json!({"do": "skip"})).kind, "unknown");
}

#[test]
fn a_release_taken_back_is_no_longer_offered() {
    let mut mac = Mac::new();
    mac.gets(&with("version", json!("1.2")));
    assert_eq!(mac.gets(&file()).offer.unwrap().version, "1.1");
    let mut old = with("version", json!("1.0"));
    old["build"] = json!(1);
    assert_eq!(mac.gets(&old).kind, "current");
    mac.gets(&file());
    assert_eq!(mac.ends(Some(404), false), Some("nothing"));
    let now = mac.look();
    assert_eq!((now.kind, now.offer, now.seen), ("unknown", None, None));
    mac.gets(&file());
    assert_eq!(mac.ends(Some(410), false), Some("nothing"));
    assert_eq!(mac.look().seen, None);
}

#[test]
fn a_failed_check_keeps_what_was_known() {
    for (status, offline) in [(Some(500), false), (None, false), (None, true), (Some(200), false)] {
        let mut mac = Mac::new();
        mac.goes(false);
        mac.gets(&file());
        mac.now += DAY;
        assert!(mac.goes(false));
        mac.ends(status, offline);
        let now = mac.look();
        assert_eq!((now.kind, now.seen), ("offer", Some(NOW)));
    }
}

#[test]
fn damaged_notes_start_over() {
    for bad in ["x", "[]", "{\"asked\":\"now\"}", "{\"file\":7,\"skipped\":\"1.1 (12)\"}", "{\"file\":{\"version\":\"9.0\"}}", "null"] {
        let mut mac = Mac { state: bad.into(), ..Mac::new() };
        let now = mac.look();
        assert_eq!((now.on, now.kind, now.offer), (true, "unknown", None), "{bad}");
        assert!(mac.goes(false), "{bad}");
    }
}

#[test]
fn redirects_stay_on_github() {
    for good in ["https://github.com/someone/nu-crate/releases/download/v1.1/latest.json", "https://release-assets.githubusercontent.com/x?sig=a%2Fb&se=1", "https://objects.githubusercontent.com/x", "https://GitHub.com"] {
        assert!(hop(good, 1), "{good}");
    }
    for bad in [
        "http://github.com/x", "https://github.com:443/x", "https://a@github.com/x", "https://github.com@evil.net/x", "https://evil.net/github.com", "https://notgithub.com/x", "https://github.com.evil.net/x",
        "https://evilgithubusercontent.com/x", "https://.githubusercontent.com/x", "https://githubusercontent.com/x", "https://raw.githubusercontent.com.evil.net/x", "https://evil.net\\.githubusercontent.com/x", "https://", "", "ftp://github.com",
    ] {
        assert!(!hop(bad, 1), "{bad}");
    }
    assert!(hop("https://github.com/x", HOPS) && !hop("https://github.com/x", HOPS + 1));
    assert!(!hop("https://objects.githubusercontent.com/x", 0));
    assert!(!hop("https://raw.githubusercontent.com/x", 1));
    assert!(!hop("https://any.github.account.githubusercontent.com/x", 1));
}

#[test]
fn duplicate_fields_and_non_objects_are_refused() {
    for (name, value) in file().as_object().unwrap() {
        let text = format!("{{\"{name}\":{value},{}", &file().to_string()[1..]);
        assert!(release::read(text.as_bytes(), REPO).is_err());
    }
    let positional = json!(["1.1", 12, "14.0", file()["page"], 1000, HASH]);
    assert!(!reads(&positional));
    let mut bad = with("extra", json!("?")).to_string().into_bytes();
    let at = bad.iter().position(|&b| b == b'?').unwrap();
    bad[at] = 0xff;
    assert!(release::read(&bad, REPO).is_err());
}

#[test]
fn extreme_timestamps_never_overflow() {
    let mut mac = Mac { now: i64::MAX, state: json!({"asked": i64::MIN}).to_string(), ..Mac::new() };
    assert!(mac.goes(false));
    assert!(!mac.goes(false));
    mac.now = i64::MIN;
    assert!(mac.goes(false));
    assert!(!mac.goes(false));
}

#[test]
fn the_door_takes_anything() {
    let through = |input: &[u8]| unsafe {
        let mut size = 0;
        let out = nu_updates(input.as_ptr(), input.len(), &mut size);
        (!out.is_null()).then(|| Vec::from_raw_parts(out, size, size))
    };
    for bad in [&b""[..], b"{}", b"\xff\xfe", b"{\"do\":\"look\"}"] {
        assert_eq!(through(bad), None);
    }
    let good = through(json!({"do": "look", "repository": REPO, "version": "1.0", "build": "1", "system": "15.0.0", "now": NOW}).to_string().as_bytes()).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&good).unwrap()["on"], true);
    unsafe {
        assert!(nu_updates(std::ptr::null(), 0, &mut 0).is_null() && nu_updates(good.as_ptr(), good.len(), null_mut()).is_null());
        assert!(!nu_updates_hop(std::ptr::null(), 0, 1) && !nu_updates_hop(b"\xff".as_ptr(), 1, 1));
    }
}
