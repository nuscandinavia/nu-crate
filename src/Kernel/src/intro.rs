mod about;
mod assist;
mod auto;
mod board;
mod mark;
mod ortho;
mod paint;
mod scene;
mod show;
mod song;
mod stems;
#[cfg(test)]
mod tests;

use assist::Assist;
use auto::Auto;
use paint::{Glyph, Quad};
pub(crate) use scene::many;
use scene::{Found, View, ASSIST, END, LIST, SPLIT, STEMS};
use serde_json::Value;
use show::Show;
use song::Song;
use stems::Stems;
use std::ffi::{c_char, CStr};
use std::sync::{mpsc, Arc};

pub struct Intro {
    show: Show,
    song: Option<mpsc::Receiver<Arc<Song>>>,
    said: Vec<u8>,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Ask {
    pub id: u64,
    pub text: *const u8,
    pub count: u64,
    pub size: f64,
    pub track: f64,
    pub weight: u32,
    pub kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct State {
    pub beat: f64,
    pub end: f64,
    pub leave: f64,
    pub unit: f64,
    pub veil: f64,
    pub list: f64,
    pub split: f64,
    pub caption: f64,
    pub curtain: f64,
    pub stems: f64,
    pub assist: f64,
    pub step: u32,
    pub flags: u32,
    pub rows: [f64; 4],
    pub line: [f64; 4],
}

unsafe fn json(text: *const c_char) -> Value {
    if text.is_null() {
        return Value::Null;
    }
    CStr::from_ptr(text).to_str().ok().and_then(|t| serde_json::from_str(t).ok()).unwrap_or(Value::Null)
}

#[no_mangle]
pub extern "C" fn nu_intro_open() -> *mut Intro {
    let (send, song) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = send.send(Arc::new(Song::make()));
    });
    Box::into_raw(Box::new(Intro { show: Show::default(), song: Some(song), said: Vec::new() }))
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_close(intro: *mut Intro) {
    if !intro.is_null() {
        drop(Box::from_raw(intro));
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_facts(intro: *mut Intro, text: *const c_char) {
    let (Some(intro), v) = (intro.as_mut(), json(text)) else { return };
    let facts = &mut intro.show.stage.facts;
    let number = |key: &str| v[key].as_u64().unwrap_or(0);
    facts.found = match v["found"].as_str() {
        Some("ready") => Found::Ready,
        Some("empty") => Found::Empty,
        Some("missing") => Found::Missing,
        Some("failed") => Found::Failed,
        _ => Found::Reading,
    };
    (facts.songs, facts.playlists, facts.whole, facts.covers) = (number("songs"), number("playlists"), number("whole"), number("covers") as usize);
    let word = |v: &Value| v.as_str().unwrap_or_default().to_string();
    facts.settings = v["settings"].as_array().into_iter().flatten().map(|s| (word(&s[0]), word(&s[1]))).collect();
    facts.spare = v["spare"].as_f64().unwrap_or(0.).clamp(0., 400.);
    (facts.title, facts.help, facts.own) = (word(&v["title"]), word(&v["help"]), v["own"].as_bool().unwrap_or(false));
    let auto = |key: &str| v["auto"][key].as_bool().unwrap_or(false);
    facts.auto = Auto { on: auto("on"), ask: auto("ask"), told: auto("told") };
    let assist = &v["assist"];
    facts.assist = Assist { on: assist["on"].as_bool().unwrap_or(false), state: assist::State::named(assist["state"].as_str().unwrap_or_default()) };
    let stems = &v["stems"];
    let flag = |key: &str| stems[key].as_bool().unwrap_or(false);
    facts.stems = Stems {
        on: flag("on"),
        ask: flag("ask"),
        theirs: flag("theirs"),
        absent: stems["model"] == "absent",
    };
    facts.rules = v["rules"].as_array().into_iter().flatten().map(|r| std::array::from_fn(|n| r[n].as_f64().unwrap_or(0.))).collect();
    intro.show.stage.measure(intro.show.beat);
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_keys(intro: *mut Intro, keys: *const c_char) {
    if let Some(intro) = intro.as_mut() {
        intro.show.keys(&json(keys));
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_wave(intro: *mut Intro, data: *const f32, count: u64) {
    let Some(intro) = intro.as_mut() else { return };
    if count > 20_000 || data.is_null() && count > 0 || intro.show.stage.facts.waves.len() >= 64 {
        return;
    }
    if count == 0 {
        intro.show.stage.facts.waves.push(Arc::default());
        return;
    }
    let clean = |v: f32| if v.is_finite() { v.max(0.) } else { 0. };
    let mut wave: Vec<[f32; 3]> = std::slice::from_raw_parts(data, count as usize * 3).chunks(3).map(|v| [v[0], v[1], v[2]].map(clean)).collect();
    let top = wave.iter().map(|v| v.iter().sum::<f32>()).fold(0., f32::max);
    if top > 0. {
        wave.iter_mut().for_each(|v| *v = v.map(|x| x / top));
    }
    intro.show.stage.facts.waves.push(Arc::new(wave));
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_tick(intro: *mut Intro, seconds: f64) {
    let Some(intro) = intro.as_mut() else { return };
    if let Some(Ok(song)) = intro.song.as_ref().map(|s| s.try_recv()) {
        intro.show.hear(song);
        intro.song = None;
    }
    if seconds.is_finite() {
        intro.show.tick(seconds);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_ready(intro: *mut Intro) {
    let Some(intro) = intro.as_mut() else { return };
    if let Some(song) = intro.song.take().and_then(|s| s.recv().ok()) {
        intro.show.hear(song);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_frame(intro: *mut Intro, w: f64, h: f64, scale: f64, count: *mut u64) -> *const Quad {
    let Some(intro) = intro.as_mut() else { return std::ptr::null() };
    if !(w >= 1. && h >= 1. && scale > 0.) {
        return std::ptr::null();
    }
    intro.show.frame(View { w, h, scale });
    let quads = &intro.show.stage.pen.quads;
    if let Some(count) = count.as_mut() {
        *count = quads.len() as u64;
    }
    quads.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_ask(intro: *mut Intro, index: u64, ask: *mut Ask) -> bool {
    let (Some(intro), Some(ask)) = (intro.as_mut(), ask.as_mut()) else { return false };
    let Some(word) = intro.show.stage.pen.missing.get(index as usize) else { return false };
    *ask = Ask { id: word.id, text: word.text.as_ptr(), count: word.text.len() as u64, size: word.face.size, track: word.face.track, weight: word.face.weight, kind: word.face.kind() };
    true
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_glyphs(intro: *mut Intro, list: *const Glyph, count: u64) {
    let Some(intro) = intro.as_mut() else { return };
    let pen = &mut intro.show.stage.pen;
    if !list.is_null() {
        for glyph in std::slice::from_raw_parts(list, count as usize) {
            pen.glyphs.insert(glyph.id, *glyph);
        }
    }
    pen.missing.clear();
    intro.show.stage.measure(intro.show.beat);
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_fresh(intro: *mut Intro) {
    if let Some(intro) = intro.as_mut() {
        intro.show.stage.pen.clear();
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_press(intro: *mut Intro, key: u64, shift: bool, down: bool) {
    if let Some(intro) = intro.as_mut() {
        intro.show.press(key as usize, shift, down);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_shift(intro: *mut Intro, down: bool) {
    if let Some(intro) = intro.as_mut() {
        intro.show.shift(down);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_move(intro: *mut Intro, what: u32, value: f64) -> bool {
    let Some(intro) = intro.as_mut() else { return false };
    let show = &mut intro.show;
    match what {
        0 => return show.back(),
        1 => show.next(),
        2 => show.finish(),
        3 => show.still = !show.still,
        4 => show.stage.board.lift(show.live),
        5 => show.go(value.max(0.) as usize),
        6 => {
            (show.beat, show.live) = (value, value);
            show.stage.ease(0., true);
        }
        7 => show.paced = value > 0.,
        8 => show.held = value > 0.,
        9 => show.answer(value > 0.),
        10 => show.turn(),
        _ => return false,
    }
    true
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_state(intro: *const Intro, state: *mut State) {
    let (Some(intro), Some(state)) = (intro.as_ref(), state.as_mut()) else { return };
    let (show, stage) = (&intro.show, &intro.show.stage);
    let flags = show.still as u32 | (show.tried as u32) << 1 | (show.leaving as u32) << 2 | (show.over() as u32) << 3 | (show.playable() as u32) << 4 | (stage.song.is_some() as u32) << 5 | (show.resting() as u32) << 6;
    let look = &stage.look;
    let left = look.left();
    *state = State {
        beat: show.beat,
        end: END,
        leave: show.leave,
        unit: look.u,
        veil: show.veil(),
        list: LIST,
        split: SPLIT,
        caption: if show.beat < LIST { look.cap } else { stage.end_cap() },
        curtain: stage.curtain(show.leave),
        stems: STEMS,
        assist: ASSIST,
        step: show.step() as u32,
        flags,
        rows: [look.cx - stage.list_wide() / 2., stage.list_top() + if stage.rows() > 0 { stage.long } else { 0. }, stage.list_wide(), stage.room],
        line: [left, stage.timeline_y(), look.wide(), 0.],
    };
}

#[no_mangle]
pub extern "C" fn nu_intro_step(index: u64) -> f64 {
    scene::STEPS.get(index as usize).copied().unwrap_or(END)
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_say(intro: *mut Intro, count: *mut u64) -> *const u8 {
    let (Some(intro), Some(count)) = (intro.as_mut(), count.as_mut()) else { return std::ptr::null() };
    intro.said = intro.show.say().into_bytes();
    *count = intro.said.len() as u64;
    intro.said.as_ptr()
}

#[no_mangle]
pub unsafe extern "C" fn nu_intro_key(intro: *const Intro, index: u64, area: *mut f64) -> bool {
    let Some(intro) = intro.as_ref() else { return false };
    if area.is_null() || index as usize >= intro.show.stage.board.keys.len() {
        return false;
    }
    let found = intro.show.stage.key_area(index as usize);
    std::slice::from_raw_parts_mut(area, 4).copy_from_slice(&found);
    true
}
