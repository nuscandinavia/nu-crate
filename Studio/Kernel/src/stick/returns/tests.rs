use super::*;
use serde_json::json;

fn point(kind: i64, ms: i64) -> Value {
    json!({"kind": kind, "time_ms": ms, "loop_time_ms": null, "color_id": 0, "color_code": 0, "comment": "", "active_loop": false, "loop_numerator": 0, "loop_denominator": 0})
}

fn with(mut point: Value, more: Value) -> Value {
    for (key, value) in more.as_object().unwrap() {
        point[key] = value.clone();
    }
    point
}

fn song() -> Value {
    json!({"path": "/Music/One.aiff", "rating": 3, "color": 2, "duration": 200.0, "hot": {"A": 1.0004, "C": 60.0}, "memory": [1.0004, 60.0], "pinkHot": ["C"], "pinkMemory": [60.0],
           "manualColors": {"C": true}, "cueColors": {"hot": {}, "memory": []}, "loops": {"hot": {}, "memory": [], "active": null}})
}

fn known() -> Value {
    json!([point(1, 1000), with(point(3, 60_000), json!({"color_code": 45})), point(0, 1000), with(point(0, 60_000), json!({"color_id": 1}))])
}

fn run(rows: Value, songs: Value, kinds: [bool; 3], library: u64) -> Value {
    let ask: Ask = serde_json::from_value(json!({"file": "/none", "rows": rows, "songs": songs, "kinds": {"rating": kinds[0], "color": kinds[1], "cues": kinds[2]}})).unwrap();
    serde_json::to_value(home(&ask, library)).unwrap()
}

fn one(row: Value) -> Value {
    let mut full = json!({"content": "7", "owner": 77, "path": "/music/one.AIFF"});
    for (key, value) in row.as_object().unwrap() {
        full[key] = value.clone();
    }
    run(json!([full]), json!({"7": song()}), [true; 3], 77)
}

#[test]
fn a_change_comes_home_only_when_the_library_did_not_move() {
    let made = one(json!({"rating": [3, 5], "color": [2, 0]}));
    assert_eq!((&made["songs"][0]["rating"], &made["songs"][0]["color"], &made["left"]), (&json!(5), &json!(0), &json!([])));
    let both = one(json!({"rating": [1, 5], "color": [2, 4]}));
    assert_eq!((&both["songs"][0]["rating"], &both["songs"][0]["color"]), (&json!(null), &json!(4)));
    assert_eq!(both["left"], json!([{"id": "7", "kinds": ["rating"]}]));
    let same = one(json!({"rating": [1, 3], "color": [0, 2]}));
    assert_eq!((&same["songs"], &same["left"], &same["known"]), (&json!([]), &json!([]), &json!(["7"])));
    assert_eq!(one(json!({"rating": [3, 9]}))["left"][0]["kinds"], json!(["rating"]));
}

#[test]
fn a_stick_nobody_knows_only_fills_what_is_empty() {
    let made = one(json!({"rating": [null, 5], "cues": {"was": null, "now": [point(1, 9000)]}}));
    assert_eq!((&made["songs"], &made["left"][0]["kinds"]), (&json!([]), &json!(["rating", "cues"])));
    let mut empty = song();
    for (key, value) in [("rating", json!(0)), ("color", json!(0)), ("hot", json!({})), ("memory", json!([])), ("pinkHot", json!([])), ("pinkMemory", json!([])), ("manualColors", json!({}))] {
        empty[key] = value;
    }
    let row = json!([{"content": "7", "owner": 77, "path": "", "rating": [null, 4], "color": [null, 3], "cues": {"was": null, "now": [point(1, 9000), with(point(0, 9000), json!({"color_id": 1}))]}}]);
    let made = run(row.clone(), json!({"7": empty}), [true; 3], 77);
    assert_eq!((&made["songs"][0]["rating"], &made["songs"][0]["color"], &made["songs"][0]["cues"]["hot"]), (&json!(4), &json!(3), &json!({"A": 9.0})));
    assert_eq!(made["songs"][0]["cues"]["pinkMemory"], json!([9.0]));
    for library in [0, 78] {
        assert_eq!(run(row.clone(), json!({"7": empty}), [true; 3], library), json!({"songs": [], "left": [], "known": []}));
    }
}

#[test]
fn another_song_with_the_same_number_stays_out() {
    let row = |path: &str| json!({"content": "7", "owner": 77, "path": path, "rating": [3, 5]});
    assert_eq!(run(json!([row("/Music/Two.aiff")]), json!({"7": song()}), [true; 3], 77)["songs"], json!([]));
    assert_eq!(run(json!([row("/Music/One.aiff"), row("/Music/One.aiff")]), json!({"7": song()}), [true; 3], 77)["songs"], json!([]));
    assert_eq!(run(json!([row("/Music/One.aiff")]), json!({}), [true; 3], 77)["songs"], json!([]));
    assert_eq!(run(json!([row("/Music/One.aiff")]), json!({"7": song()}), [false, true, true], 77)["songs"], json!([]));
}

#[test]
fn a_moved_cue_changes_nothing_else() {
    let mut now = known();
    now[0]["time_ms"] = json!(2500);
    let made = &one(json!({"cues": {"was": known(), "now": now}}))["songs"][0]["cues"];
    assert_eq!(made["hot"], json!({"A": 2.5, "C": 60.0}));
    assert_eq!(made["memory"], json!([1.0004, 60.0]));
    assert_eq!((&made["pinkHot"], &made["manualColors"], &made["pinkMemory"]), (&json!(["C"]), &json!({"C": true}), &json!([60.0])));
}

#[test]
fn new_and_deleted_cues_colors_and_loops_come_along() {
    let now = json!([
        with(point(1, 1000), json!({"color_code": 45})),
        with(point(5, 90_000), json!({"loop_time_ms": 92_000, "loop_numerator": 4, "loop_denominator": 1})),
        point(0, 1000),
        with(point(0, 90_000), json!({"color_id": 3, "loop_time_ms": 92_000, "loop_numerator": 4, "loop_denominator": 1, "active_loop": true})),
    ]);
    let made = &one(json!({"cues": {"was": known(), "now": now}}))["songs"][0]["cues"];
    assert_eq!((&made["hot"], &made["memory"]), (&json!({"A": 1.0004, "D": 90.0}), &json!([1.0004, 90.0])));
    assert_eq!((&made["pinkHot"], &made["manualColors"], &made["pinkMemory"]), (&json!(["A"]), &json!({"A": true}), &json!([])));
    assert_eq!(made["cueColors"], json!({"hot": {}, "memory": [{"at": 90.0, "color": 3}]}));
    let mark = json!({"at": 90.0, "end": 92.0, "beats": 4.0});
    assert_eq!(made["loops"], json!({"hot": {"D": {"end": 92.0, "beats": 4.0}}, "memory": [mark], "active": mark}));
    let none = one(json!({"cues": {"was": known(), "now": []}}));
    assert_eq!((&none["songs"][0]["cues"]["hot"], &none["songs"][0]["cues"]["memory"]), (&json!({}), &json!([])));
}

#[test]
fn cues_that_changed_on_both_sides_or_do_not_fit_stay() {
    let mut was = known();
    was[0]["time_ms"] = json!(5000);
    let left = json!([{"id": "7", "kinds": ["cues"]}]);
    assert_eq!(one(json!({"cues": {"was": was, "now": [point(1, 7000)]}}))["left"], left);
    assert_eq!(one(json!({"cues": {"was": was, "now": known()}}))["left"], json!([]));
    assert_eq!(one(json!({"cues": {"was": known(), "now": [point(1, 201_500)]}}))["left"], left);
    let many: Vec<Value> = (0..11).map(|n| point(0, n * 1000)).collect();
    assert_eq!(one(json!({"cues": {"was": known(), "now": many}}))["left"], left);
}

#[test]
fn a_loop_changed_here_counts_as_a_change() {
    let mut looped = song();
    looped["loops"]["hot"]["A"] = json!({"end": 3.0, "beats": 4.0});
    let mut now = known();
    now[0]["time_ms"] = json!(2500);
    let row = json!([{"content": "7", "path": "/Music/One.aiff", "cues": {"was": known(), "now": now}}]);
    assert_eq!(run(row, json!({"7": looped}), [true; 3], 0)["left"][0]["kinds"], json!(["cues"]));
}

#[test]
fn twelve_thousand_songs_take_no_time() {
    let songs: serde_json::Map<String, Value> = (0..12_000).map(|n| (n.to_string(), song())).collect();
    let rows: Vec<Value> = (0..12_000).map(|n| json!({"content": n.to_string(), "path": "/Music/One.aiff", "rating": [3, 4], "cues": {"was": known(), "now": [point(1, 7000)]}})).collect();
    let ask = serde_json::to_vec(&json!({"file": "/none", "rows": rows, "songs": songs, "kinds": {"rating": true, "color": true, "cues": true}})).unwrap();
    let start = std::time::Instant::now();
    let made: Value = serde_json::from_slice(&answer(&ask).unwrap()).unwrap();
    assert_eq!(made["songs"].as_array().unwrap().len(), 12_000);
    assert!(start.elapsed().as_secs_f64() < 3., "{:?}", start.elapsed());
}
