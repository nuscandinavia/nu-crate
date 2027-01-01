use crate::journal::hand;
use serde::Deserialize;
use std::panic::catch_unwind;
use std::ptr::null_mut;

const UNKNOWN: &str = "Unknown track";

pub(crate) fn label(artist: &str, title: &str) -> String {
    let name = match (artist.trim(), title.trim()) {
        ("", title) => title.to_owned(),
        (artist, "") => artist.to_owned(),
        (artist, title) => format!("{artist} - {title}"),
    };
    name.split(['\n', '\r', '\t']).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

fn clock(seconds: f64) -> String {
    let all = seconds.max(0.).round() as u64;
    match all / 3600 {
        0 => format!("{:02}:{:02}", all / 60, all % 60),
        hours => format!("{hours}:{:02}:{:02}", all / 60 % 60, all % 60),
    }
}

pub(crate) fn line(at: f64, artist: &str, title: &str) -> String {
    format!("{} {}\n", clock(at), label(artist, title))
}

#[derive(Deserialize)]
struct Song {
    #[serde(default)]
    artist: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    at: Option<f64>,
    #[serde(default)]
    tapes: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct Request {
    songs: Vec<Song>,
    #[serde(default)]
    tapes: Vec<f64>,
    recording: Option<usize>,
}

fn taped(songs: &[Song], tape: usize, seconds: f64) -> Vec<Option<f64>> {
    let start = |song: &Song| song.tapes.get(tape).copied().flatten().filter(|t| t.is_finite());
    let anchors: Vec<(usize, f64, f64)> = songs.iter().enumerate().filter_map(|(n, s)| Some((n, s.at?, start(s)?))).collect();
    songs.iter().enumerate().map(|(n, song)| {
        start(song).or_else(|| {
            let at = song.at.filter(|_| song.tapes.is_empty())?;
            let near = anchors.iter().min_by_key(|a| a.0.abs_diff(n))?;
            Some(near.2 + at - near.1).filter(|t| (0. ..seconds).contains(t))
        })
    }).collect()
}

fn played(songs: &[Song]) -> Vec<Option<f64>> {
    let times: Vec<f64> = songs.iter().filter_map(|s| s.at).filter(|t| t.is_finite()).collect();
    let from = times.iter().copied().fold(f64::INFINITY, f64::min);
    if !times.iter().any(|t| *t > from) {
        return vec![None; songs.len()];
    }
    let mut last = None;
    songs.iter().map(|song| {
        let at = song.at.filter(|t| t.is_finite() && Some(*t) != last)?;
        last = Some(at);
        Some(at - from)
    }).collect()
}

fn text(request: &Request) -> String {
    let songs = &request.songs;
    if let Some(index) = request.recording {
        let Some(&length) = request.tapes.get(index) else { return String::new() };
        let mut rows: Vec<_> = songs.iter().filter_map(|song| {
            let start = song.tapes.get(index).copied().flatten()?;
            (0.0..length).contains(&start).then_some((start, song))
        }).collect();
        rows.sort_by(|a,b| a.0.total_cmp(&b.0));
        return rows.into_iter().map(|(at, song)| {
            let title = if song.artist.trim().is_empty() && song.title.trim().is_empty() { UNKNOWN } else { &song.title };
            line(at, &song.artist, title)
        }).collect::<String>().trim_end().to_owned();
    }
    let count = |tape: &usize| songs.iter().filter(|s| s.tapes.get(*tape).is_some_and(Option::is_some)).count();
    let tape = (0..request.tapes.len()).rev().max_by_key(count).filter(|tape| count(tape) > 0);
    let times = tape.map_or_else(|| played(songs), |tape| taped(songs, tape, request.tapes[tape]));
    let mut last = f64::NEG_INFINITY;
    let mut rows: Vec<(f64, Option<f64>, &Song)> = songs.iter().zip(times).map(|(song, at)| {
        last = at.unwrap_or(last);
        (last, at, song)
    }).collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let timed = rows.iter().any(|row| row.1.is_some());
    rows.iter().enumerate().map(|(n, (_, at, song))| {
        let title = if song.artist.trim().is_empty() && song.title.trim().is_empty() { UNKNOWN } else { &song.title };
        match at {
            Some(at) => line(*at, &song.artist, title),
            None if timed => label(&song.artist, title) + "\n",
            None => format!("{}. {}\n", n + 1, label(&song.artist, title)),
        }
    }).collect::<String>().trim_end().to_owned()
}

#[no_mangle]
pub unsafe extern "C" fn nu_history_text(input: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    if input.is_null() || size.is_null() {
        return null_mut();
    }
    let Ok(request) = serde_json::from_slice::<Request>(std::slice::from_raw_parts(input, length)) else { return null_mut() };
    catch_unwind(|| text(&request)).map_or(null_mut(), |found| hand(found.into_bytes(), size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn made(value: serde_json::Value) -> String {
        text(&serde_json::from_value(value).unwrap())
    }

    #[test]
    fn times_count_from_the_first_song() {
        let found = made(json!({"songs": [
            {"artist": "One", "title": "First", "at": 1000}, {"artist": "Two", "title": "Second", "at": 1251},
            {"artist": "Three", "title": "Third", "at": 4735}]}));
        assert_eq!(found, "00:00 One - First\n04:11 Two - Second\n1:02:15 Three - Third");
    }

    #[test]
    fn a_time_that_is_only_shared_is_left_out() {
        let found = made(json!({"songs": [
            {"artist": "One", "title": "First", "at": 1000}, {"artist": "Two", "title": "Second", "at": 1000}, {"title": "Third", "at": 1300}]}));
        assert_eq!(found, "00:00 One - First\nTwo - Second\n05:00 Third");
    }

    #[test]
    fn without_times_the_songs_are_numbered() {
        let found = made(json!({"songs": [{"artist": "One", "title": "First"}, {"artist": "", "title": " Second\nLine "}, {"artist": "", "title": ""}]}));
        assert_eq!(found, "1. One - First\n2. Second Line\n3. Unknown track");
        assert_eq!(made(json!({"songs": [{"title": "A", "at": 5}, {"title": "B", "at": 5}]})), "1. A\n2. B");
        assert_eq!(made(json!({"songs": []})), "");
    }

    #[test]
    fn a_recording_gives_its_own_times() {
        let found = made(json!({"tapes": [600., 5000.], "songs": [
            {"title": "A", "at": 1000, "tapes": [null, 0.]}, {"title": "B", "at": 1001, "tapes": [null, 231.4]},
            {"title": "Gone", "at": 1500}, {"title": "C", "at": 1700, "tapes": [12., 930.]}, {"title": "D", "at": 9000, "tapes": [null, null]},
            {"title": "Later", "at": 9900}]}));
        assert_eq!(found, "00:00 A\n03:51 B\n12:10 Gone\n15:30 C\nD\nLater");
    }

    #[test]
    fn the_selected_recording_has_its_own_start_and_end() {
        let mut request = json!({"recording":1, "tapes":[8000.,3700.], "songs":[
            {"title":"Before","tapes":[0.,null]}, {"title":"Repeat","tapes":[40.,3610.]},
            {"title":"Repeat","tapes":[50.,0.]}, {"title":"After","tapes":[4000.,3700.]},
            {"title":"Gone","at":1000}, {"title":"Bad","tapes":[null,-1.]}]});
        assert_eq!(made(request.clone()), "00:00 Repeat\n1:00:10 Repeat");
        request["recording"] = json!(2);
        assert!(made(request).is_empty());
    }

    #[test]
    fn times_go_up() {
        let found = made(json!({"tapes": [900.], "songs": [
            {"title": "A", "at": 10, "tapes": [40.]}, {"title": "B", "at": 11, "tapes": [0.]}, {"title": "C", "at": 300, "tapes": [300.]}]}));
        assert_eq!(found, "00:00 B\n00:40 A\n05:00 C");
    }
}
