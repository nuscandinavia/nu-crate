use super::assist::{self, Assist, PARTED, SENT, SETTLED};
use super::auto::{self, Auto, TURN};
use super::board::{Board, Call, MEMORY_WORD};
use super::mark::{pose, sleeves, stems, wide, Blade, SWEEP};
use super::paint::{text, Glyph, Pen, Quad, BOWL, BOX, MARK, SLANT, TEXT};
use super::scene::{spoken, Found, View, ASSIST, END, IMPORTED, JUMPS, LIST, SHIFT, SPLIT, START, STEMS, STEPS, TAGLINE, TEMPO, TRY, UNTOUCHED};
use super::show::{step, Show};
use super::song::{Song, BARS, BIN, CUES, MEMORY};
use super::stems::{level, Stems, ABSENT, JOIN, MADE, NAMES, READY};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

fn song() -> Arc<Song> {
    static ONE: OnceLock<Arc<Song>> = OnceLock::new();
    ONE.get_or_init(|| Arc::new(Song::make())).clone()
}
fn keys(four: bool) -> Value {
    let act = |code: &str, deck: usize, badge: &str| json!({"code": code, "deck": deck, "short": if badge.is_empty() { "Does it" } else { "" }, "long": format!("Act {code}"), "badge": badge, "icon": match code { "39" => "memory.next", "3a" => "memory.previous", "06" => "play", _ => "" }});
    let mut list = Vec::new();
    for side in 0..2 {
        for (n, (code, badge)) in [("1e", "A"), ("1f", "B"), ("20", "C"), ("54", "D"), ("56", "E")].iter().enumerate() {
            list.push(json!({"name": format!("{n}{side}"), "side": side, "row": 0, "cap": "1", "held": 0, "uses": [act(code, side + 1, badge), if four { act(code, side + 3, badge) } else { json!({}) }]}));
        }
        for (row, code) in [(1, "9d"), (1, "39"), (2, "0c"), (2, "3a"), (3, "a4"), (4, "06")] {
            list.push(json!({"name": if row == 4 { "spacebar" } else { code }, "side": side, "row": row, "cap": "Q", "held": 0, "uses": [act(code, side + 1, ""), if four { act(code, side + 3, "") } else { json!({}) }]}));
        }
        list.push(json!({"name": "⇧", "side": side, "row": 4, "cap": "⇧", "held": 1, "uses": []}));
        list.push(json!({"name": "⌃", "side": side, "row": 4, "cap": "⌃", "held": 4, "uses": []}));
    }
    json!({ "keys": list })
}
fn show(four: bool) -> Show {
    let mut show = Show::default();
    show.keys(&keys(four));
    show.hear(song());
    let facts = &mut show.stage.facts;
    (facts.found, facts.songs, facts.playlists, facts.covers) = (Found::Ready, 12_376, 84, 24);
    facts.settings = (0..7).map(|n| (format!("Setting {n}"), "Value".into())).collect();
    facts.stems = Stems { ask: true, ..Stems::default() };
    show
}
fn stand(show: &mut Show, beat: f64) {
    (show.beat, show.live) = (beat, beat);
    show.stage.ease(0., true);
}
const ICON: f32 = 0.5;
const SIZES: [(f64, f64); 3] = [(1120., 730.), (1480., 946.), (3008., 1632.)];
fn draw(show: &mut Show, view: View) {
    asked(show, view);
}
fn asked(show: &mut Show, view: View) -> Vec<String> {
    let mut words = Vec::new();
    for _ in 0..4 {
        show.frame(view);
        let pen = &mut show.stage.pen;
        if pen.missing.is_empty() {
            return words;
        }
        for word in std::mem::take(&mut pen.missing) {
            words.push(word.text.clone());
            let wide = if word.face.icon { word.face.size } else { word.text.chars().count() as f64 * word.face.size * if word.face.brand { 0.62 } else { 0.56 } };
            let one = Glyph { id: word.id, cut: [0., 0., if word.face.icon { ICON } else { 1. }, 1.], size: [wide as f32, word.face.size as f32], left: 0., base: word.face.size as f32 * 0.8, advance: wide as f32, spare: 0. };
            pen.glyphs.insert(word.id, one);
        }
    }
    panic!("words kept missing");
}
fn run(show: &mut Show, beats: f64) {
    for _ in 0..(beats / TEMPO * 60.).round() as usize {
        show.tick(1. / 60.);
    }
}

#[test]
fn the_song_has_two_drops_and_quiet_parts() {
    let song = song();
    assert_eq!(song.bins.len(), (BARS as f64 * 240. / 174. * 44_100. / BIN as f64).ceil() as usize);
    assert!(song.bins.iter().flatten().all(|v| (0. ..=1.).contains(v)));
    let loud = |from: f64, to: f64| song.columns(from, to, 64).iter().map(|v| v.iter().sum::<f32>()).sum::<f32>() / 64.;
    assert!(loud(40., 72.) > loud(24., 40.) * 1.6 && loud(104., 136.) > loud(88., 104.) * 1.6);
    assert!(CUES.windows(2).all(|c| c[1].1 - c[0].1 >= 16) && CUES.iter().all(|c| MEMORY.contains(&c.1)));
}

#[test]
fn every_moment_can_be_drawn_at_every_size() {
    for (w, h, scale) in [(1120., 730., 1.), (1120., 730., 2.), (1480., 946., 2.), (3008., 1632., 2.), (1200., 1600., 2.), (3440., 800., 1.)] {
        let mut show = show(true);
        let view = View { w, h, scale };
        for n in 0..((END - START) * 2.) as usize + 2 {
            stand(&mut show, START + n as f64 / 2. + 0.13);
            draw(&mut show, view);
            let quads = &show.stage.pen.quads;
            assert!(quads.len() < 12_000, "{} quads at {}", quads.len(), show.beat);
            for q in quads {
                assert!(q.area.iter().chain(&q.fill).chain(&q.line).chain(&q.cut).all(|v| v.is_finite()) && q.area[2] >= -0.01 && q.area[3] >= -0.01, "{q:?} at {}", show.beat);
                if q.shape[2] == TEXT && q.fill[3] > 0.02 && show.beat > 16. {
                    assert!(q.area[0] >= -0.5 && (q.area[0] + q.area[2]) as f64 <= w + 0.5 && q.area[1] >= -0.5 && (q.area[1] + q.area[3]) as f64 <= h + 0.5, "words leave a {w} × {h} window at {}: {q:?}", show.beat);
                }
            }
        }
    }
}

#[test]
fn it_runs_to_the_end_in_about_a_minute_and_rests() {
    let mut show = show(true);
    let mut frames = 0;
    let mut seen = vec![0];
    while !show.resting() {
        show.tick(1. / 60.);
        frames += 1;
        if *seen.last().unwrap() != show.step() {
            seen.push(show.step());
        }
        assert!(frames < 4_160);
    }
    assert_eq!(seen, (0..STEPS.len() - 1).collect::<Vec<_>>());
    show.next();
    run(&mut show, 6.);
    assert!(show.over());
}

#[test]
fn back_is_one_step_and_next_ends_it() {
    let mut show = show(true);
    assert!(!show.back());
    stand(&mut show, END);
    for expected in (0..STEPS.len() - 2).rev() {
        assert!(show.back());
        assert_eq!(show.step(), expected);
        run(&mut show, 1.5);
    }
    assert!(!show.back());
    for expected in 1..STEPS.len() - 1 {
        show.next();
        assert_eq!(show.step(), expected);
        run(&mut show, 1.5);
        assert_eq!(step(show.beat), expected);
    }
    show.next();
    assert!(show.leaving && !show.back());
}

#[test]
fn keys_move_the_decks_at_once() {
    let mut show = show(true);
    stand(&mut show, SPLIT + 3.);
    let find = |board: &Board, code: &str, deck: usize| board.keys.iter().position(|k| k.uses.iter().any(|u| u.code == code && u.deck == deck)).unwrap();
    let at = |show: &Show| show.stage.board.scene(show.live);
    let hot = find(&show.stage.board, "56", 1);
    show.press(hot, false, true);
    assert!(show.tried && show.step() == 11);
    let now = at(&show);
    assert_eq!((now.decks[0].at, now.decks[0].playing, now.down[hot]), (104., true, 1.));
    assert_eq!((now.decks[1].at, now.decks[1].playing), (104., false));
    run(&mut show, 8.);
    assert!((at(&show).decks[0].at - 106.).abs() < 0.02);
    show.press(hot, false, false);
    run(&mut show, 4.);
    assert!(at(&show).down[hot] < 0.01);
    show.press(find(&show.stage.board, "9d", 1), false, true);
    assert!((at(&show).decks[0].at - 115.).abs() < 0.02);
    show.press(find(&show.stage.board, "0c", 1), false, true);
    let looped = at(&show).decks[0].looped.unwrap();
    assert_eq!(looped.1 - looped.0, 4.);
    run(&mut show, 60.);
    assert!((looped.0..looped.1).contains(&at(&show).decks[0].at));
    show.shift(true);
    show.press(find(&show.stage.board, "20", 3), true, true);
    run(&mut show, 2.);
    let now = at(&show);
    assert!(now.layer && now.decks[2].playing && now.four == 1. && now.decks[1].at == 104.);
    show.shift(false);
    run(&mut show, 2.);
    assert!(!at(&show).layer && at(&show).four == 1.);
    run(&mut show, 200.);
    assert!(show.beat < LIST && !show.resting());
}

#[test]
fn the_script_plays_and_a_taken_over_deck_goes_on() {
    let mut show = show(true);
    let at = |show: &mut Show, beat: f64| {
        stand(show, beat);
        show.stage.board.scene(beat)
    };
    assert!(!at(&mut show, SPLIT + 3.9).decks[0].playing);
    assert!(at(&mut show, SPLIT + 4.1).decks[0].playing && !at(&mut show, SPLIT + 4.1).decks[1].playing);
    assert_eq!(at(&mut show, JUMPS + 3.).decks.each_ref().map(|d| d.at)[..2], [40., 40.]);
    assert!(at(&mut show, SHIFT + 5.5).decks[2..].iter().all(|d| d.playing) && at(&mut show, SHIFT + 2.5).four == 1.);
    let before = at(&mut show, SHIFT + 5.5).decks[0].at;
    show.press(0, false, true);
    show.press(0, false, false);
    let other = show.stage.board.scene(show.live).decks[1].at;
    run(&mut show, 4.);
    assert!((show.stage.board.scene(show.live).decks[1].at - other - 1.).abs() < 0.02 && before > 40.);
}

#[test]
fn a_layout_without_decks_3_and_4_never_mentions_them() {
    let mut show = show(false);
    for n in 0..STEPS.len() {
        stand(&mut show, STEPS[n]);
        assert!(!show.say().contains("decks 3"), "{}", show.say());
    }
    show.shift(true);
    stand(&mut show, SHIFT + 5.);
    let now = show.stage.board.scene(show.live);
    assert!(!now.layer && now.four == 0. && !show.tried);
}

#[test]
fn changing_the_layout_holds_the_story() {
    let mut show = show(true);
    stand(&mut show, SPLIT + 5.);
    let mut next = keys(false);
    next["said"] = json!(["The keys you know.", "Press one."]);
    show.keys(&next);
    assert!(show.tried && show.beat >= TRY);
    run(&mut show, 60.);
    assert!(show.beat < LIST);
    stand(&mut show, 20.);
    show.tried = false;
    show.keys(&next);
    assert!(!show.tried);
}

#[test]
fn continue_leaves_the_hovered_shortcuts_and_reaches_the_library() {
    let mut show = show(true);
    stand(&mut show, SPLIT + 5.);
    show.press(0, false, true);
    show.press(0, false, false);
    run(&mut show, 6.);
    assert!(show.tried && show.beat < STEMS);
    // Continue disappears while the pointer is still over it. No mouse exit follows.
    show.held = true;
    show.next();
    run(&mut show, 7.);
    assert!(show.beat > STEMS + 5., "stuck at beat {}", show.beat);
    assert!(!show.tried && !show.held);
    run(&mut show, 34.);
    assert_eq!(show.beat, END);
}

#[test]
fn a_last_moment_shortcut_waits_with_continue_visible() {
    let mut show = show(true);
    stand(&mut show, STEMS - 0.02);
    show.press(0, false, true);
    run(&mut show, 12.);
    assert!(show.tried && show.playable());
    assert!(show.beat <= STEMS - 1., "controls faded at beat {}", show.beat);
    show.next();
    run(&mut show, 38.);
    assert_eq!(show.beat, END);
}

#[test]
fn changing_chapters_releases_hover_but_keeps_paced_navigation() {
    let mut show = show(true);
    stand(&mut show, STEMS + 6.);
    show.held = true;
    assert!(show.back());
    run(&mut show, 3.);
    assert!(show.beat > TRY + 1. && show.beat < STEMS);
    (show.held, show.paced) = (true, true);
    show.go(step(STEMS));
    run(&mut show, 24.);
    assert_eq!(show.beat, READY);
    show.held = true;
    show.finish();
    run(&mut show, 6.);
    assert!(show.over());
}

#[test]
fn a_pause_and_a_held_story() {
    let mut show = show(true);
    stand(&mut show, 60.);
    show.still = true;
    run(&mut show, 4.);
    assert!(show.beat == 60. && show.resting());
    (show.still, show.held) = (false, true);
    run(&mut show, 4.);
    assert!(show.beat == 60. && show.live > 63. && !show.resting());
    (show.held, show.paced) = (false, true);
    run(&mut show, 60.);
    assert_eq!(show.step(), 3);
}

fn marks(show: &Show) -> Vec<[f64; 4]> {
    show.stage.pen.quads.iter().filter(|q| q.shape[2] != TEXT && q.fill[3] > 0.02).map(|q| q.area.map(|v| v as f64)).collect()
}

#[test]
fn the_song_has_four_parts_with_their_own_rhythm() {
    let song = song();
    for (n, part) in song.parts.iter().enumerate() {
        assert_eq!(part.len(), song.parts[0].len());
        let part: Vec<f32> = part.iter().map(|v| v.iter().sum()).collect();
        assert!(part.iter().all(|v| (0. ..=1.0001).contains(v)) && part.iter().copied().fold(0., f32::max) > 0.9, "{}", NAMES[n]);
    }
    let columns: [Vec<f32>; 4] = std::array::from_fn(|n| song.part(n, 512).iter().map(|v| v.iter().sum()).collect());
    let gap = |a: usize, b: usize| columns[a].iter().zip(&columns[b]).map(|(a, b)| (a - b).abs()).sum::<f32>() / 512.;
    for a in 0..4 {
        for b in 0..a {
            assert!(gap(a, b) > 0.1, "{} and {} look alike: {}", NAMES[a], NAMES[b], gap(a, b));
        }
    }
    let quiet = |n: usize| columns[n].iter().filter(|v| **v < 0.12).count();
    assert!(quiet(0) > 60 && quiet(3) > 60 && quiet(1) < 60);
}

#[test]
fn the_song_comes_apart_and_together_again() {
    for (w, h) in [(1120., 730.), (1280., 800.), (1480., 946.), (2560., 1440.), (3440., 800.)] {
        let mut show = show(true);
        let view = View { w, h, scale: 2. };
        stand(&mut show, STEMS + 11.);
        draw(&mut show, view);
        let (u, cy, cap) = (show.stage.look.u, show.stage.look.cy, show.stage.look.cap);
        let all = marks(&show);
        let bars: Vec<_> = all.iter().filter(|q| q[2] <= show.stage.look.thick + 0.01 && q[3] > 2. && q[3] <= 101. * u && q[1] > 60. * u && q[1] + q[3] < cap - 30. * u).collect();
        for n in 0..4 {
            let y = cy + (n as f64 - 1.5) * 118. * u;
            assert!(bars.iter().filter(|q| (q[1] + q[3] / 2. - y).abs() < 1.).count() > 40, "{} at {w}", NAMES[n]);
        }
        let foot = all.iter().filter(|q| q[1] < cap - 40. * u).map(|q| q[1] + q[3]).fold(0., f64::max);
        assert!(foot < cap - 30. * u, "{w} {h}: {foot} {cap}");
        let words: Vec<_> = show.stage.pen.quads.iter().filter(|q| q.shape[2] == TEXT && q.fill[3] > 0.02).map(|q| q.area).collect();
        assert!(words.len() >= 6 && words.iter().all(|a| a[0] >= 8. && (a[0] + a[2]) as f64 <= w - 8.), "{w}");
        stand(&mut show, ASSIST - 1.2);
        draw(&mut show, view);
        let high = marks(&show).iter().filter(|q| q[1] + q[3] < cap - 40. * u && q[2] < 20.).map(|q| (q[1] + q[3] / 2. - cy).abs()).fold(0., f64::max);
        assert!(high < 160. * u, "{high}");
        stand(&mut show, LIST - 0.1);
        draw(&mut show, view);
        assert!(marks(&show).iter().all(|q| q[1] > cap || q[3] < 6.));
    }
    assert!((0..4).all(|n| level(n, READY - STEMS) == 1. && level(n, JOIN - STEMS) == 1. && level(n, 4.) == 1.));
    assert!(level(3, 7.) < 0.05 && level(1, 9.) < 0.05 && level(0, 9.) == 1.);
}

#[test]
fn an_answer_goes_on_and_no_answer_blocks_nothing() {
    for on in [true, false] {
        let mut show = show(true);
        stand(&mut show, STEMS + 5.);
        (show.still, show.held) = (true, true);
        show.answer(on);
        assert!(show.beat == JOIN && show.stage.lit.is_some() == on && !show.still);
        show.held = true;
        run(&mut show, 4.);
        assert_eq!(show.step(), 13);
        assert!(show.back());
        run(&mut show, 1.5);
        assert!(show.step() == 12 && show.stage.lit.is_none());
    }
    let mut show = show(true);
    show.answer(true);
    assert!(show.beat == START && show.stage.lit.is_none());
    stand(&mut show, STEMS);
    run(&mut show, 16.2);
    assert_eq!(show.step(), 13);
    stand(&mut show, STEMS);
    show.paced = true;
    run(&mut show, 40.);
    assert!(show.beat == READY && !show.playable());
    show.answer(false);
    run(&mut show, 40.);
    assert!(show.beat == SETTLED && !show.resting());
    show.next();
    run(&mut show, 40.);
    assert!(show.beat == END && show.resting());
    stand(&mut show, STEMS + 6.);
    (show.paced, show.held) = (false, true);
    run(&mut show, 40.);
    assert!(show.beat == STEMS + 6. && !show.resting());
}

#[test]
fn the_last_step_asks_for_automatic_analysis() {
    let plain = ("Setup complete".to_string(), "Drop in music files.".to_string());
    assert_eq!(Auto::default().close(plain.clone()), plain);
    assert_eq!(Auto { on: true, ..Auto::default() }.close(plain.clone()), plain);
    let ask = Auto { ask: true, ..Auto::default() };
    assert_eq!(ask.close(plain.clone()), (auto::TITLE.into(), auto::SUB.into()));
    assert!(auto::SUB.contains("without cues"));
    assert_eq!(Auto { on: true, told: true, ..Auto::default() }.close(plain.clone()).1, "Drop in music files. Automatic analysis is on.");
    assert_eq!(Auto { told: true, ..Auto::default() }.close((plain.0, String::new())).1, "Automatic analysis is in Settings › Analysis.");

    let frames = |ask: bool| {
        let mut show = show(true);
        show.stage.facts.auto.ask = ask;
        let mut frames = 0;
        while !show.resting() {
            show.tick(1. / 60.);
            frames += 1;
        }
        frames
    };
    assert_eq!(frames(true), frames(false));

    for (rows, on) in [(5, true), (0, true), (5, false), (0, false)] {
        let mut show = show(true);
        show.stage.facts.settings.truncate(rows);
        show.stage.facts.auto.ask = true;
        show.turn();
        assert!(show.stage.turned.is_none());
        stand(&mut show, END);
        for (w, h) in [(1120., 730.), (1480., 946.), (3008., 1632.)] {
            draw(&mut show, View { w, h, scale: 2. });
        }
        assert!(show.say().starts_with(&spoken(auto::TITLE)) && show.say().contains(auto::SUB), "{}", show.say());
        assert_eq!(show.say().contains("Setting 0"), rows > 0);
        assert!(show.resting());
        show.turn();
        show.stage.facts.auto = Auto { on, ask: false, told: true };
        assert!(!show.resting());
        run(&mut show, TURN / 2.);
        draw(&mut show, View { w: 1120., h: 730., scale: 2. });
        run(&mut show, TURN);
        assert!(show.resting() && show.step() == 14);
        assert_eq!(show.say().contains("Automatic analysis is on."), on, "{}", show.say());
        assert_eq!(show.say().contains("Automatic analysis is in Settings, Analysis."), !on);
        assert!(!show.say().contains('›') && show.say().matches(IMPORTED).count() == (rows > 0) as usize, "{}", show.say());
        assert!(show.back());
        assert_eq!(show.step(), 13);
        run(&mut show, 1.5);
        assert!(show.stage.turned.is_none());
    }
}

#[test]
fn the_words_say_the_state_of_the_stems() {
    let ask = Stems { ask: true, ..Stems::default() };
    let on = Stems { on: true, ..Stems::default() };
    assert_eq!((ask.made(), on.made()), (MADE, "Made on this Mac."));
    assert_eq!(ask.say(), "Stems. Vocals, instruments, bass and drums. Made on this Mac.");
    assert!(on.say().starts_with("Stems are on. ") && Stems::default().say().starts_with("Stems are off. "));
    assert!(Stems { theirs: true, ..on.clone() }.say().starts_with("Stems are on, as in Rekordbox. "));
    assert_eq!(NAMES, ["Vocals", "Inst", "Bass", "Drums"]);
    let bare = Stems { absent: true, theirs: true, ..on };
    assert_eq!((bare.made(), bare.say().as_str()), (ABSENT, "Stems. Vocals, instruments, bass and drums. Not part of this build."));
    for stems in [ask, Stems::default(), bare] {
        let mut show = show(true);
        let made = stems.made().to_uppercase();
        show.stage.facts.stems = stems;
        stand(&mut show, STEMS + 6.);
        let words = asked(&mut show, View { w: 1480., h: 946., scale: 2. });
        assert!(words.iter().any(|w| w == "STEMS") && words.contains(&made), "{words:?}");
        assert!(!words.iter().any(|w| w.contains("Demucs") || w.contains("solo") || w.contains("are o")), "{words:?}");
    }
}

#[test]
fn everything_in_montserrat_is_in_capitals_and_fits_on_one_line() {
    for (w, h) in SIZES {
        for (four, own) in [(true, false), (false, false), (false, true)] {
            for (found, songs, whole) in [(Found::Ready, 1_234_567, 0), (Found::Reading, 400_000, 1_234_567), (Found::Reading, 0, 0), (Found::Empty, 0, 0), (Found::Missing, 0, 0), (Found::Failed, 0, 0)] {
                let mut show = show(four);
                let facts = &mut show.stage.facts;
                (facts.found, facts.songs, facts.whole, facts.own) = (found, songs, whole, own);
                (facts.title, facts.help) = ("Rekordbox is on a drive with a long name".into(), "Connect the drive.".into());
                for n in 0..((END - START) * 2.) as usize + 2 {
                    stand(&mut show, START + n as f64 / 2.);
                    for _ in 0..4 {
                        show.frame(View { w, h, scale: 2. });
                        for word in std::mem::take(&mut show.stage.pen.missing) {
                            let wide = word.text.chars().count() as f64 * word.face.size * if word.face.brand { 0.76 } else { 0.56 };
                            if word.face.brand {
                                assert_eq!(word.text, word.text.to_uppercase());
                                assert!(wide < w - 32., "{} is {wide} wide in {w}", word.text);
                            }
                            if !word.text.to_lowercase().starts_with("does it") {
                                let low = word.text.to_lowercase();
                                assert!(!low.split([' ', '.']).any(|w| ["you", "your", "it"].contains(&w)), "{}", word.text);
                            }
                            show.stage.pen.glyphs.insert(word.id, Glyph { id: word.id, advance: wide as f32, size: [wide as f32, 10.], ..Glyph::default() });
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_titles_are_the_ones_of_the_user() {
    let view = View { w: 1480., h: 946., scale: 2. };
    let at = |four: bool, beat: f64| {
        let mut show = show(four);
        stand(&mut show, beat);
        asked(&mut show, view)
    };
    for (beat, title) in [(2., "MADE IN SCANDINAVIA."), (50., "AUDIO DECOMPOSITION"), (60., "PRECISE BEATGRID"), (72., "PHRASE ANALYSIS"), (84., "16-BAR STEPS"), (96., "ENCODED CUE COLORS"),
        (106., "STRUCTURAL CUE POINTS"), (116., "ZK SPLIT"), (127., "HOT CUES"), (137., "ZK SPLIT"), (147., "PRESS ANY KEY"), (165., "STEMS")] {
        assert!(at(true, beat).iter().any(|w| w == title), "{title}");
    }
    for beat in [116., 127., 137., 147.] {
        assert!(at(false, beat).iter().any(|w| w == "REKORDBOX"));
    }
}

#[test]
fn odd_libraries_have_their_own_words() {
    let mut show = show(true);
    stand(&mut show, 30.);
    let mut say = |found, songs, playlists| {
        let facts = &mut show.stage.facts;
        (facts.found, facts.songs, facts.playlists, facts.covers) = (found, songs, playlists, 0);
        draw(&mut show, View { w: 1480., h: 946., scale: 2. });
        show.say()
    };
    assert_eq!(say(Found::Ready, 1, 1), "1 track and 1 playlist.");
    assert_eq!(say(Found::Ready, 60_000, 0), "60 000 tracks.");
    assert!(say(Found::Missing, 0, 0).starts_with("No Rekordbox library. Drop in"));
    assert!(say(Found::Empty, 0, 0).starts_with("The library is empty."));
    assert!(say(Found::Failed, 0, 0).starts_with("The library could not be read."));
    assert_eq!(say(Found::Reading, 0, 0), "Reading Rekordbox.");
    show.stage.facts.whole = 12;
    show.stage.facts.songs = 5;
    assert_eq!(show.say(), "Reading 5 of 12 tracks.");
    show.stage.facts.settings.clear();
    stand(&mut show, END);
    for (found, words) in [(Found::Missing, "Drop in music files"), (Found::Failed, "Next try is automatic"), (Found::Reading, "still loading"), (Found::Ready, "Setup complete.")] {
        for spare in [0., 104.] {
            (show.stage.facts.found, show.stage.facts.spare) = (found, spare);
            stand(&mut show, END);
            draw(&mut show, View { w: 1120., h: 730., scale: 2. });
            assert!(show.say().ends_with('.') && show.say().contains(words));
        }
    }
    let facts = &mut show.stage.facts;
    (facts.found, facts.title, facts.help) = (Found::Missing, "Rekordbox is on BLUE".into(), "Connect the drive.".into());
    assert_eq!(show.say(), "Setup complete. Rekordbox is on BLUE. Connect the drive.");
    stand(&mut show, 30.);
    assert_eq!(show.say(), "Rekordbox is on BLUE. Connect the drive.");
}

#[test]
fn the_playhead_uncovers_the_app_from_any_moment() {
    let view = View { w: 1480., h: 946., scale: 2. };
    for at in [1., 30., 60., 137., 165., 178.] {
        let mut show = show(true);
        stand(&mut show, at);
        show.frame(view);
        assert_eq!(show.stage.curtain(show.leave), 0.);
        show.finish();
        let mut before = 0.;
        while !show.over() {
            show.tick(1. / 60.);
            show.frame(view);
            let now = show.stage.curtain(show.leave);
            assert!(now >= before);
            assert_eq!(show.stage.pen.quads[0].area, [0., 0., 1480., 946.]);
            before = now;
        }
        assert!(before >= 1480. * 1.07 - 1e-6);
    }
}

#[test]
fn long_settings_wrap_inside_the_list() {
    let mut show = show(true);
    let long = "±6% tempo, master tempo off, 4-bar jumps, EQ knobs, playing decks locked, half waveforms";
    show.stage.facts.settings = vec![("Decks".into(), long.into()), ("Mixer".into(), "EQ, softer crossfader".into())];
    show.stage.facts.spare = 104.;
    for (w, h) in [(1120., 730.), (1480., 946.), (3008., 1632.)] {
        stand(&mut show, END);
        draw(&mut show, View { w, h, scale: 2. });
        let stage = &show.stage;
        let row = stage.list_row(0.);
        assert!(stage.long > row * 2.2 && stage.long < row * 3.4, "{}", stage.long / row);
        let right = stage.look.cx + stage.list_wide() / 2.;
        let words: Vec<_> = stage.pen.quads.iter().filter(|q| q.shape[2] == TEXT && (q.area[1] as f64) > stage.list_top() && ((q.area[1] + q.area[3]) as f64) < stage.list_top() + stage.long).collect();
        assert!(words.len() >= 10 && words.iter().all(|q| (q.area[0] + q.area[2]) as f64 <= right + 1.));
    }
}

#[test]
fn the_last_row_makes_room_for_what_it_holds() {
    let mut show = show(true);
    let view = View { w: 1120., h: 730., scale: 2. };
    stand(&mut show, END);
    draw(&mut show, view);
    let foot = |show: &Show| show.stage.list_top() + show.stage.long;
    show.stage.facts.settings = vec![("Decks".into(), "±6% tempo, master tempo off, 4-bar jumps, playing decks locked".into())];
    show.stage.facts.spare = 104.;
    draw(&mut show, view);
    let drawn = foot(&show);
    show.stage.long = 0.;
    show.stage.measure(show.beat);
    assert_eq!(drawn, foot(&show));
    let (mut before, mut frames) = (show.stage.room, 0);
    while !show.resting() {
        show.tick(1. / 60.);
        assert!(show.stage.room >= before && show.stage.room <= 104.);
        (before, frames) = (show.stage.room, frames + 1);
    }
    assert!(show.stage.room == 104. && (10..60).contains(&frames), "{frames}");
    for (w, h) in [(1120., 730.), (1480., 946.), (3008., 1632.)] {
        for (rows, spare) in [(0, 104.), (0, 150.), (0, 260.), (1, 104.), (5, 104.), (5, 150.), (5, 196.), (4, 236.), (5, 260.), (5, 308.)] {
            show.stage.facts.settings = (0..rows).map(|n| (format!("Row {n}"), "±6% tempo, master tempo off, 4-bar jumps, playing decks locked".into())).collect();
            show.stage.facts.spare = spare;
            stand(&mut show, END);
            draw(&mut show, View { w, h, scale: 2. });
            let stage = &show.stage;
            let foot = stage.list_top() + if rows > 0 { stage.long } else { 0. } + stage.room;
            if rows == 0 {
                let mut mark = stage.pen.quads.iter().filter(|q| q.shape[2] == SLANT);
                assert_eq!(mark.clone().count(), 4);
                assert!(mark.all(|q| q.cut[3] as f64 <= stage.list_top() - 36. * stage.look.u + 0.001));
                assert!(stage.pen.quads.iter().all(|q| q.shape[2] != TEXT || q.area[1] as f64 >= foot || (q.area[1] + q.area[3]) as f64 <= stage.list_top()));
            }
            assert!(foot <= stage.end_cap() - 26. * stage.look.u, "{w} {rows} {spare}: {foot} {}", stage.end_cap());
        }
    }
}

#[test]
fn the_first_frame_does_not_rasterize_the_settings() {
    let mut show = show(true);
    let view = View { w: 1120., h: 730., scale: 2. };
    assert!(asked(&mut show, view).is_empty());
    show.stage.measure(show.beat);
    assert!(show.stage.pen.missing.is_empty());
    stand(&mut show, 1.);
    assert_eq!(asked(&mut show, view), [TAGLINE.to_uppercase()]);
    stand(&mut show, SWEEP);
    show.stage.measure(show.beat);
    assert_eq!(asked(&mut show, view), ["Value"]);
    stand(&mut show, END);
    draw(&mut show, view);
    assert!((show.stage.long - 7. * show.stage.list_row(0.)).abs() < 1e-6);
}

#[test]
fn the_strokes_start_on_black_and_the_sweep_has_no_center_line() {
    for (w, h, scale) in [(1120., 730., 1.), (1800., 1130., 2.), (3008., 1632., 2.)] {
        let view = View { w, h, scale };
        let mut show = show(true);
        draw(&mut show, view);
        assert!(show.stage.pen.quads.iter().all(|q| q.fill[3] == 0.));
        for n in 0..4 {
            stand(&mut show, START + n as f64 / 2. + TEMPO / 60.);
            draw(&mut show, view);
            assert_eq!(show.stage.pen.quads.iter().filter(|q| q.shape[2] == SLANT).count(), n + 1);
        }
        for n in 0..=((18. - START) * 60. / TEMPO).ceil() as usize {
            let b = START + n as f64 * TEMPO / 60.;
            stand(&mut show, b);
            draw(&mut show, view);
            let cy = show.stage.look.cy as f32;
            for q in show.stage.pen.quads.iter().filter(|q| q.shape[2] == BOX && q.area[1] <= cy && q.area[1] + q.area[3] >= cy) {
                assert!(q.area[2] < q.area[3], "horizontal line at beat {b}");
            }
        }
        show.stage.facts.settings.clear();
        stand(&mut show, LIST + 0.5);
        draw(&mut show, view);
        assert!(show.stage.pen.quads.iter().any(|q| q.shape[2] == BOX && q.fill[3] > 0. && q.area[2] > 100. && q.area[1] < h as f32 / 2.));
    }
}

#[test]
fn the_tagline_stays_under_both_marks_and_matches_voiceover() {
    let words = "MADE IN SCANDINAVIA.";
    for found in [Found::Reading, Found::Ready, Found::Empty, Found::Missing, Found::Failed] {
        let mut show = show(true);
        show.stage.facts.found = found;
        assert_eq!(show.say(), TAGLINE);
        let view = View { w: 1800., h: 1130., scale: 2. };
        stand(&mut show, 2.);
        assert_eq!(asked(&mut show, view), [words]);
        let mut anchor = None;
        for n in 0..=46 {
            stand(&mut show, 2. + n as f64 / 4.);
            draw(&mut show, view);
            let mut lines = show.stage.pen.quads.iter().filter(|q| q.shape[2] == TEXT);
            let tag = lines.next().unwrap();
            assert!(lines.next().is_none());
            assert!(tag.fill[0] > 0.75 && tag.fill[0] < 0.96 && tag.fill[3] == 1.);
            let [x, y, w, h] = tag.area;
            assert!(h >= 21. && (x + w / 2. - 900.).abs() <= 0.26);
            assert!(y as f64 > show.stage.look.cy + show.stage.look.tall);
            assert_eq!(tag.area, *anchor.get_or_insert(tag.area));
            assert_eq!(show.say(), TAGLINE);
        }
        stand(&mut show, 14.25);
        draw(&mut show, view);
        assert!(show.stage.pen.quads.iter().all(|q| q.shape[2] != TEXT));
    }
}

#[test]
fn the_mark_is_the_mark() {
    let pen = Pen { scale: 1e6, ..Pen::default() };
    let u = 1024. / wide(1.) * 588. / 1024.;
    let drawn = [[218., 326., 101., 173.], [378., 486., 208., 280.], [538., 646., 104., 176.], [698., 806., 124., 196.]];
    for (blade, exact) in sleeves(&pen, 512., u).iter().zip(drawn) {
        for (a, b) in [blade.from, blade.to, blade.left, blade.right].iter().zip(exact) {
            assert!((a - b).abs() < 1e-5, "{blade:?} {exact:?}");
        }
    }
    let middle = |b: &Blade| (b.from + b.to) / 2.;
    let (letters, mark) = (stems(&pen, 512., u), sleeves(&pen, 512., u));
    assert!((middle(&letters[0]) - middle(&mark[0])).abs() < 1e-5 && (middle(&letters[3]) - middle(&mark[3])).abs() < 1e-5);
    let s = (letters[0].to - letters[0].from) / 5.5;
    for (stem, at) in letters.iter().zip([0., 12.5, 19.5, 32.]) {
        assert!((stem.from - letters[0].from - at * s).abs() < 1e-5 && (stem.left * 2. - 19. * s).abs() < 1e-5 && stem.left == stem.right);
    }
}

#[test]
fn the_letters_become_the_mark_without_a_jump() {
    let pen = Pen { scale: 2., ..Pen::default() };
    let flat = |b: f64| {
        let p = pose(&pen, 740., 1., b);
        p.blades.iter().flat_map(|q| [q.from, q.to, q.left, q.right]).chain([p.strike[0] * 40., p.strike[1] * 40., p.bowl * 40.]).collect::<Vec<_>>()
    };
    let mut before = flat(START);
    for n in 1..=(14. * 480.) as usize {
        let now = flat(START + n as f64 / 480.);
        assert!(before.iter().zip(&now).all(|(a, b)| (a - b).abs() < 1.2), "beat {}", START + n as f64 / 480.);
        before = now;
    }
    let at = |b: f64| pose(&pen, 740., 1., b);
    assert_eq!(at(1.9).blades, stems(&pen, 740., 1.));
    assert_eq!((at(1.9).strike, at(1.9).bowl), ([0., 1.], 1.));
    for b in [SWEEP, SWEEP + 3., SWEEP + 8.] {
        assert_eq!((at(b).blades, at(b).bowl), (sleeves(&pen, 740., 1.), 0.));
    }
    let shut = |b: f64| at(b).blades[2..].iter().all(|q| q.left == q.right && q.left == at(1.9).blades[0].left);
    for n in 0..4_000 {
        let b = START + n as f64 / 300.;
        assert!(at(b).bowl == 0. || shut(b), "the bowl hangs on moving stems at {b}");
        assert!(at(b).strike[1] == 0. || at(b).blades[1].left == at(1.9).blades[0].left || at(b).strike[0] == 1., "the diagonal hangs on a moving stem at {b}");
    }
}

#[test]
fn the_joins_meet_the_snapped_stems() {
    let mut show = show(true);
    for scale in [1., 1.5, 2., 3.] {
        for (w, h) in [(1120., 730.), (1357., 861.), (1480., 946.), (1800., 1130.), (3008., 1632.), (3440., 800.)] {
            let view = View { w, h, scale };
            for b in [-1.5 + 1e-7, 0.5, 3., 5.5 - 1e-4] {
                stand(&mut show, b);
                draw(&mut show, view);
                let (pen, look) = (&show.stage.pen, &show.stage.look);
                let [a, b1, c, d] = stems(pen, look.cx, look.u);
                let close = |x: f64, y: f64| assert!((x - y).abs() < 0.001, "{w} at {scale}× beat {b}: {x} and {y}");
                close(a.from + d.to, look.cx * 2.);
                close(b1.to + c.from, look.cx * 2.);
                let bowl = pen.quads.iter().find(|q| q.shape[2] == BOWL).unwrap();
                close(bowl.area[0] as f64, c.from);
                close((bowl.area[0] + bowl.area[2]) as f64, d.to);
                close(bowl.cut[0] as f64, d.to - d.from);
                if (0.5..=3.).contains(&b) {
                    let diagonal = pen.quads.iter().filter(|q| q.shape[2] == SLANT).last().unwrap();
                    close(diagonal.area[0] as f64, a.to);
                    close((diagonal.area[0] + diagonal.area[2]) as f64, b1.from);
                    close(diagonal.cut[1] as f64 + diagonal.cut[2] as f64, 2. * look.cy);
                    close(bowl.shape[0] as f64, (d.to - c.from) / 2.);
                    close(bowl.cut[2] as f64, (d.from - c.to) / 2.);
                } else {
                    close(bowl.area[3] as f64, bowl.cut[1] as f64);
                }
            }
            for (n, mark) in sleeves(&show.stage.pen, show.stage.look.cx, show.stage.look.u).iter().enumerate() {
                let at = |b| pose(&show.stage.pen, show.stage.look.cx, show.stage.look.u, b).blades[n];
                assert_ne!(at(4.95 + n as f64), *mark);
                assert_eq!(at(5. + n as f64), *mark);
            }
        }
    }
}

#[test]
fn the_closing_mark_clears_the_offers() {
    let mut show = show(true);
    show.stage.facts.settings.clear();
    for (w, h) in [(1120., 730.), (1480., 946.), (3008., 1632.)] {
        for height in [0., 104., 150., 196., 236., 300., 400.] {
            show.stage.facts.spare = height;
            stand(&mut show, END);
            draw(&mut show, View { w, h, scale: 2. });
            let stage = &show.stage;
            let bottom = stage.list_top() - 36. * stage.look.u;
            let mark: Vec<_> = stage.pen.quads.iter().filter(|q| q.shape[2] == SLANT).collect();
            assert_eq!(mark.len(), 4);
            for q in mark {
                assert!(q.cut[2] >= -0.001 && q.cut[3] as f64 <= bottom + 0.001, "{w} {h} {height}: {q:?}");
            }
        }
    }
}

#[test]
fn the_playhead_cuts_the_mark_where_it_stands() {
    for (w, h) in [(1120., 730.), (1800., 1130.), (3008., 1632.)] {
        let mut show = show(true);
        let view = View { w, h, scale: 2. };
        for n in 0..=96 {
            let b = START + n as f64 / 4.;
            stand(&mut show, b);
            draw(&mut show, view);
            if b >= 18. {
                break;
            }
            let (pen, look) = (&show.stage.pen, &show.stage.look);
            let of = |kind: f32| pen.quads.iter().filter(|q| q.shape[2] == kind).collect::<Vec<_>>();
            if b < SWEEP {
                assert!(of(SLANT).len() <= 5 && of(BOWL).len() <= 1 && pen.quads.iter().filter(|q| q.shape[2] != TEXT).count() < 20);
                continue;
            }
            let ahead = w * (b - SWEEP) / 8.;
            let mark = sleeves(pen, look.cx, look.u);
            let left: Vec<_> = of(SLANT).into_iter().filter(|q| q.area[2] as f64 > look.thick * 1.5).collect();
            assert!(left.iter().all(|q| q.area[0] as f64 >= ahead - 1e-3), "a sleeve behind the playhead at {b}");
            assert_eq!(left.len(), mark.iter().filter(|m| m.to - ahead.max(m.from) > look.thick * 1.5).count(), "{b}");
            let fresh = of(SLANT).into_iter().filter(|q| (ahead - q.area[0] as f64) < look.pitch && (q.area[0] as f64) < ahead && q.area[2] as f64 <= look.thick + 0.01);
            for q in fresh {
                let mid = (q.area[0] + q.area[2] / 2.) as f64;
                if let Some(m) = mark.iter().find(|m| m.holds(mid)) {
                    assert!(q.area[0] as f64 >= m.from - 0.001 && (q.area[0] + q.area[2]) as f64 <= m.to + 0.001);
                    let tall = (q.cut[1] - q.cut[0]) as f64 / 2.;
                    assert!((tall - m.half(q.area[0] as f64)).abs() < 0.12 * look.tall, "{b}");
                }
            }
        }
    }
}

#[test]
fn the_introduction_never_names_the_app() {
    let view = View { w: 1800., h: 1130., scale: 2. };
    for four in [true, false] {
        for found in [Found::Reading, Found::Ready, Found::Empty, Found::Missing, Found::Failed] {
            for (songs, rows, own) in [(0, 0, false), (7_857, 7, true)] {
                let mut show = show(four);
                let facts = &mut show.stage.facts;
                (facts.found, facts.songs, facts.own) = (found, songs, own);
                facts.settings.truncate(rows);
                let mut seen = 0;
                for n in 0..=((END - START) * 2.) as usize {
                    stand(&mut show, START + n as f64 / 2.);
                    let words = asked(&mut show, view);
                    seen += words.len();
                    for word in words.into_iter().chain([show.say()]) {
                        assert!(!word.to_uppercase().contains("CRATE") && word != "NU", "{word}");
                    }
                }
                assert!(seen > 30, "{seen}");
            }
        }
    }
}

#[test]
fn a_running_counter_asks_for_digits_not_for_new_words() {
    for (w, h) in [(1800., 1130.), (3008., 1632.)] {
        for songs in [857, 7_857, 100_000, 1_234_567] {
            let mut show = show(true);
            show.stage.facts.songs = songs;
            let mut all = BTreeSet::new();
            for n in 0..(24. / TEMPO * 60.) as usize {
                stand(&mut show, 17. + n as f64 / 60. * TEMPO);
                all.extend(asked(&mut show, View { w, h, scale: 2. }));
            }
            let loose: Vec<_> = all.iter().filter(|word| word.chars().count() > 1 && word.chars().any(|c| c.is_ascii_digit()) && !word.contains("PLAYLISTS")).collect();
            assert!(loose.is_empty(), "{loose:?}");
            assert!(all.len() < 24, "{all:?}");
        }
    }
}

fn find(board: &Board, code: &str, deck: usize) -> usize {
    board.keys.iter().position(|k| k.uses.iter().any(|u| u.code == code && u.deck == deck)).unwrap()
}
fn called(show: &Show, deck: usize) -> Vec<usize> {
    let scene = show.stage.board.scene(show.live);
    MEMORY.into_iter().filter(|bar| scene.decks[deck].glow(Call::Memory(*bar)) > 0.5).collect()
}
fn flags(show: &Show, white: bool) -> Vec<Quad> {
    show.stage.pen.quads.iter().filter(|q| q.shape[2] == MARK && (q.area[1] as f64) < show.stage.look.cap && q.fill[3] > 0.5 && q.fill[2] > 0.5 && (q.fill[0] > 0.95 && q.fill[1] > 0.95) == white).copied().collect()
}

#[test]
fn the_demo_calls_memory_cues_that_are_no_hot_cues() {
    let mut show = show(true);
    let mut seen = Vec::new();
    for n in 0..((TRY - SPLIT) * 8.) as usize {
        stand(&mut show, SPLIT + n as f64 / 8. + 0.01);
        for deck in 0..4 {
            for bar in called(&show, deck) {
                if !seen.contains(&(deck, bar)) {
                    let at = show.stage.board.scene(show.live).decks[deck].at;
                    assert!((at - bar as f64).abs() < 0.3, "deck {deck} is at {at}, not at {bar}");
                    assert!(CUES.iter().all(|c| c.1 != bar) && (show.live - 0.01).fract() == 0.);
                    seen.push((deck, bar));
                }
            }
        }
    }
    assert_eq!(seen, [(0, 56), (1, 120), (3, 128)]);
}

#[test]
fn a_memory_key_lights_the_marker_it_lands_on() {
    let mut show = show(true);
    stand(&mut show, SPLIT + 3.);
    let (next, back) = (find(&show.stage.board, "39", 1), find(&show.stage.board, "3a", 1));
    let tap = |show: &mut Show, key: usize, layer: bool| {
        show.press(key, layer, true);
        show.press(key, layer, false);
        run(show, 0.1);
    };
    for bar in [56, 72, 88, 104, 120, 128, 136] {
        tap(&mut show, next, false);
        assert_eq!((called(&show, 0).last(), called(&show, 1).len()), (Some(&bar), 0));
        run(&mut show, 4.);
        assert!(called(&show, 0).is_empty());
    }
    tap(&mut show, next, false);
    assert!(called(&show, 0).is_empty() && (show.stage.board.scene(show.live).decks[0].at - 136.).abs() < 0.01);
    for bar in [128, 120, 104, 88, 72, 56, 40, 24, 8] {
        tap(&mut show, back, false);
        assert!(called(&show, 0).contains(&bar));
        run(&mut show, 4.);
    }
    tap(&mut show, back, false);
    assert!(called(&show, 0).is_empty() && show.stage.board.scene(show.live).decks[0].at == 0.);
    tap(&mut show, next, false);
    assert_eq!(called(&show, 0), [8]);
    show.shift(true);
    let other = find(&show.stage.board, "39", 3);
    tap(&mut show, other, true);
    assert_eq!(called(&show, 2), [72]);
}

#[test]
fn a_cue_called_again_lights_again() {
    let mut show = show(true);
    stand(&mut show, SPLIT + 3.);
    for (code, call) in [("20", Call::Hot('C')), ("3a", Call::Memory(24))] {
        for _ in 0..3 {
            let key = find(&show.stage.board, code, 1);
            if code == "3a" {
                show.press(find(&show.stage.board, "20", 1), false, true);
            }
            show.press(key, false, true);
            assert_eq!(show.stage.board.scene(show.live).decks[0].glow(call), 1.);
            show.press(key, false, false);
            run(&mut show, 6.);
            assert!(show.stage.board.scene(show.live).decks[0].glow(call) < 0.01);
        }
    }
}

#[test]
fn memory_markers_stand_on_every_deck_and_turn_white_when_called() {
    for (w, h) in SIZES {
        let mut show = show(true);
        let view = View { w, h, scale: 2. };
        stand(&mut show, SPLIT + 8.95);
        draw(&mut show, view);
        assert!(flags(&show, true).is_empty());
        let rest = flags(&show, false);
        for right in [false, true] {
            for bar in MEMORY {
                let x = show.stage.look.deck_at(right, bar as f64);
                assert!(rest.iter().any(|q| (q.area[0] as f64 + q.area[2] as f64 / 2. - x).abs() < 0.1), "{bar} at {w}");
            }
        }
        stand(&mut show, SPLIT + 9.05);
        draw(&mut show, view);
        let lit = flags(&show, true);
        assert_eq!(lit.len(), 3, "{w}");
        assert_eq!(lit.iter().filter(|q| q.shape[3] > 0.).count(), 1);
        let x = show.stage.look.deck_at(false, 56.);
        assert!(lit.iter().any(|q| (q.area[0] as f64 + q.area[2] as f64 / 2. - x).abs() < 0.1));
        assert!(lit.iter().all(|q| q.area[2] > rest[0].area[2] * 1.3));
        stand(&mut show, SPLIT + 12.9);
        draw(&mut show, view);
        assert!(flags(&show, true).is_empty());
    }
}

#[test]
fn icons_sit_centered_on_their_keys_clear_of_the_letters() {
    for (w, h) in SIZES {
        for scale in [1., 2.] {
            let mut show = show(true);
            stand(&mut show, TRY + 3.);
            let asks = asked(&mut show, View { w, h, scale });
            assert!(asks.iter().any(|a| a == "memory.next") && asks.iter().any(|a| a == MEMORY_WORD));
            let stage = &mut show.stage;
            let u = stage.look.u;
            let icons: Vec<Quad> = stage.pen.quads.iter().filter(|q| q.shape[2] == TEXT && q.cut[2] == ICON).copied().collect();
            let mut seen = 0;
            for n in 0..stage.board.keys.len() {
                let area = stage.key_area(n);
                let own: Vec<_> = icons.iter().filter(|q| q.area[0] as f64 >= area[0] && ((q.area[0] + q.area[2]) as f64) <= area[0] + area[2] && q.area[1] as f64 >= area[1] && ((q.area[1] + q.area[3]) as f64) <= area[1] + area[3]).collect();
                assert_eq!(own.len(), !stage.board.keys[n].uses[0].icon.is_empty() as usize);
                seen += own.len();
                for q in own {
                    assert!((q.area[0] as f64 + q.area[2] as f64 / 2. - area[0] - area[2] / 2.).abs() <= 0.51 / scale);
                    assert!((q.area[1] as f64 + q.area[3] as f64 / 2. - area[1] - area[3] / 2.).abs() <= 0.51 / scale);
                    assert!(q.area[1] as f64 + q.area[3] as f64 <= area[1] + area[3] - 14.5 * u);
                }
            }
            assert!(seen == 6 && seen == icons.len());
            let face = text((11. * u).max(9.5), 500);
            let room = stage.key_area(find(&stage.board, "39", 1))[2] - 6. * u;
            assert!(stage.pen.wide(MEMORY_WORD, face) <= room);
        }
    }
}

#[test]
fn both_layers_show_the_same_keyboard() {
    let mut list = keys(true);
    let all = list["keys"].as_array_mut().unwrap();
    let load = json!({"code": "b12b", "deck": 0, "short": "Load 3", "long": "Load on deck 3", "badge": "", "icon": "load"});
    all.push(json!({"name": "cursor left", "side": 1, "row": 4, "cap": "", "held": 0, "uses": [json!({}), load]}));
    let mut show = show(true);
    show.keys(&list);
    for key in &show.stage.board.keys {
        let [plain, shift] = &key.uses;
        assert_eq!((&plain.code, &plain.short, &plain.badge, &plain.icon), (&shift.code, &shift.short, &shift.badge, &shift.icon), "{}", key.name);
        assert_eq!(shift.deck, if plain.deck == 0 { 0 } else { plain.deck + 2 }, "{}", key.name);
    }
}

#[test]
fn a_word_that_does_not_fit_leaves_the_icon_alone() {
    let mut list = keys(true);
    for key in list["keys"].as_array_mut().unwrap() {
        if key["name"] == "9d" {
            key["uses"][0]["short"] = json!("A word that is far too long for any one key of this layout");
            key["uses"][0]["icon"] = json!("jump.forward");
        }
    }
    let count = |icon: bool| {
        let mut show = show(true);
        let mut list = list.clone();
        for key in list["keys"].as_array_mut().unwrap().iter_mut().filter(|k| k["name"] == "9d" && !icon) {
            key["uses"][0]["icon"] = json!("");
        }
        show.keys(&list);
        stand(&mut show, TRY + 3.);
        draw(&mut show, View { w: 1480., h: 946., scale: 2. });
        let long = 40. * 0.56 * 11. * show.stage.look.u;
        show.stage.pen.quads.iter().filter(|q| q.shape[2] == TEXT && q.area[2] as f64 > long && q.fill[3] > 0.02 && q.area[1] as f64 > show.stage.key_area(0)[1] && (q.area[1] as f64) < show.stage.look.cap - 60. * show.stage.look.u).count()
    };
    assert_eq!((count(true), count(false)), (0, 2));
}

#[test]
fn the_space_bar_ends_under_the_keys_above_it() {
    for (w, h) in SIZES {
        let mut show = show(true);
        draw(&mut show, View { w, h, scale: 2. });
        let stage = &show.stage;
        for side in 0..2 {
            let row = |row: usize| (0..stage.board.keys.len()).filter(|&n| stage.board.keys[n].side == side && stage.board.keys[n].row == row).map(|n| stage.key_area(n)).collect::<Vec<_>>();
            let (top, foot) = (row(0), row(4));
            assert_eq!((top.len(), foot.len()), (5, 3));
            let bar = &foot[0];
            assert!((bar[2] - (top[1][0] + top[1][2] - top[0][0])).abs() < 0.01, "{bar:?} {top:?}");
            assert!((foot[2][0] + foot[2][2] - top[4][0] - top[4][2]).abs() < 0.01);
        }
    }
}

#[test]
fn settings_from_rekordbox_are_a_section_of_their_own() {
    assert_eq!((IMPORTED, UNTOUCHED), ("Rekordbox settings", "Nothing changed in Rekordbox."));
    let long = "±6% tempo, master tempo off, 4-bar jumps, EQ knobs, playing decks locked, half waveforms";
    for (w, h) in SIZES {
        for rows in 0..=6 {
            for spare in [0., 114., 119., 234., 274.] {
                for ask in [false, true] {
                    let mut show = show(true);
                    let facts = &mut show.stage.facts;
                    facts.settings = (0..rows).map(|n| (format!("Row {n}"), if n == 0 { long.into() } else { "EQ, softer crossfader".into() })).collect();
                    (facts.spare, facts.auto.ask) = (spare, ask);
                    stand(&mut show, END);
                    let asks = asked(&mut show, View { w, h, scale: 2. });
                    let case = format!("{w} × {h}, {rows} rows, {spare} offers, {ask}");
                    let title = if ask { auto::TITLE } else { "Setup complete" };
                    assert!(show.say().starts_with(&spoken(title)) && asks.contains(&title.to_uppercase()), "{case}");
                    for words in [IMPORTED, UNTOUCHED] {
                        assert_eq!(asks.iter().filter(|a| a.eq_ignore_ascii_case(words)).count(), (rows > 0) as usize, "{case}");
                        assert_eq!(show.say().matches(words).count(), (rows > 0) as usize, "{case}");
                    }
                    if rows == 0 {
                        continue;
                    }
                    assert!(show.say().find(UNTOUCHED).unwrap() < show.say().find("Row 0").unwrap());
                    let stage = &show.stage;
                    let head = stage.list_top() - stage.list_head();
                    assert!(head >= 15.9, "{case}: {head}");
                    let above: Vec<_> = stage.pen.quads.iter().filter(|q| q.shape[2] == TEXT && q.fill[3] > 0.9 && (q.area[1] + q.area[3]) as f64 <= stage.list_top()).collect();
                    assert_eq!(above.len(), 2, "{case}");
                    assert!(above.iter().all(|q| q.area[0] as f64 >= stage.look.cx - stage.list_wide() / 2.) && above[0].area[1] + above[0].area[3] <= above[1].area[1], "{case}");
                    let foot = stage.list_top() + stage.long + stage.room;
                    assert!(foot + 33.9 <= stage.end_cap() && stage.end_cap() <= stage.look.cap + 40., "{case}: {foot} {}", stage.end_cap());
                    assert!(stage.end_cap() + 56. * stage.look.u + 24. + 17. * stage.look.u.max(1.) < stage.timeline_y() - 8., "{case}");
                }
            }
        }
    }
}

#[test]
fn icons_are_ready_before_the_keyboard_needs_them() {
    let mut show = show(true);
    let view = View { w: 1480., h: 946., scale: 2. };
    let mut before = BTreeSet::new();
    for n in 0..(24. / TEMPO * 60.) as usize {
        let b = SPLIT - 12. + n as f64 / 60. * TEMPO;
        stand(&mut show, b);
        let asks: Vec<_> = asked(&mut show, view).into_iter().filter(|a| a.contains('.') && !a.contains(' ') && a != "INST." || a == "play").collect();
        assert!(asks.is_empty() || b < SPLIT, "{asks:?} at {b}");
        assert!(asks.len() <= 2, "{asks:?} at {b}");
        before.extend(asks);
    }
    assert_eq!(before.len(), 3);
}

fn plan(iso: bool, split: bool) -> Value {
    let mut list = Vec::new();
    let mut add = |name: &str, side: usize, row: usize, held: usize, code: &str, badge: &str| {
        let act = |deck: usize| if code.is_empty() { json!({}) } else { json!({"code": code, "deck": deck, "short": "Does it", "long": "Does it", "badge": badge, "icon": ""}) };
        let slim = ["`", "backspace", "["].contains(&name);
        list.push(json!({"name": name, "side": side, "row": row, "wide": slim, "cap": name, "held": held, "uses": if held > 0 { json!([]) } else { json!([act(side + 1), if split { act(side + 3) } else { json!({}) }]) }}));
    };
    let rows = [["12345", "67890"], ["qwert", "yuiop"], ["asdfg", "hjkl;"], ["zxcvb", "nm,./"]];
    for (row, sides) in rows.iter().enumerate() {
        for (side, names) in sides.iter().enumerate() {
            if side == 0 && row == if iso { 3 } else { 0 } {
                add("`", 0, row, 0, "e1", "");
            }
            for name in names.chars() {
                let code = match name { 'v' | 'n' => "06", 'x' | ',' => "hotcue.panel.c", 'z' | '.' => "3f", '/' => "e1", 's' | 'j' => "a4", 'f' | 'l' => "9d", _ => "" };
                add(&name.to_string(), side, row, 0, code, "");
            }
        }
        if row == 0 {
            add("backspace", 1, 0, 0, "", "");
        }
    }
    for name in ["⇧", "⌃", "⌥", "⌘"] {
        add(name, 0, 4, if name == "⇧" { 1 } else { 4 }, "", "");
    }
    add("spacebar", 0, 4, 0, "06", "");
    for name in ["cursor left", "cursor right"] {
        add(name, 1, 4, 0, "", "");
    }
    for name in ["⌘", "⌥", "⇧"] {
        add(name, 1, 4, if name == "⇧" { 1 } else { 4 }, "", "");
    }
    json!({ "keys": list, "split": split })
}
fn named(show: &Show, name: &str, side: usize) -> usize {
    show.stage.board.keys.iter().position(|k| k.name == name && k.side == side).unwrap()
}

#[test]
fn the_split_board_is_five_straight_columns_on_every_keyboard() {
    for iso in [true, false] {
        for (w, h) in SIZES {
            let mut show = show(true);
            show.keys(&plan(iso, true));
            stand(&mut show, TRY + 3.);
            draw(&mut show, View { w, h, scale: 2. });
            let stage = &show.stage;
            let area = |name: &str, side: usize| stage.key_area(named(&show, name, side));
            let grid = [["12345", "67890"], ["qwert", "yuiop"], ["asdfg", "hjkl;"], ["`zxcv", "nm,./"]];
            for side in 0..2 {
                let thumbs = [["⇧", "⌃", "⌥", "⌘", "spacebar"], ["cursor left", "cursor right", "⌘", "⌥", "⇧"]][side];
                for column in 0..5 {
                    let top = area(&grid[0][side].chars().nth(column).unwrap().to_string(), side);
                    for row in 1..4 {
                        let own = area(&grid[row][side].chars().nth(column).unwrap().to_string(), side);
                        assert_eq!((own[0], own[2], own[3]), (top[0], top[2], top[3]));
                        assert!((own[1] - top[1] - row as f64 * 55. * stage.look.u).abs() < 1e-6);
                    }
                    let own = area(thumbs[column], side);
                    assert_eq!((own[0], own[2]), (top[0], top[2]));
                }
            }
            let hidden: Vec<&str> = (0..stage.board.keys.len()).filter(|&n| !stage.board.drawn(n)).map(|n| stage.board.keys[n].name.as_str()).collect();
            assert_eq!(hidden, ["backspace", "b"]);
            assert_eq!(area("b", 0), [0.; 4]);
        }
    }
}

#[test]
fn a_key_the_split_board_leaves_out_does_nothing() {
    let mut show = show(true);
    show.keys(&plan(true, true));
    stand(&mut show, SPLIT + 3.);
    let (b, v) = (named(&show, "b", 0), named(&show, "v", 0));
    show.press(b, false, true);
    show.press(b, false, false);
    assert!(!show.tried && show.stage.board.taps.is_empty() && show.stage.said.is_none());
    show.press(v, false, true);
    assert!(show.tried && show.stage.board.scene(show.live).decks[0].playing);
    show.keys(&plan(true, false));
    show.press(named(&show, "b", 0), false, true);
    assert_eq!(show.stage.board.taps.len(), 1);
}

#[test]
fn the_boards_change_places_in_one_short_move_without_overlaps() {
    for iso in [true, false] {
        for to in [true, false] {
            let mut show = show(true);
            show.keys(&plan(iso, !to));
            stand(&mut show, TRY + 3.);
            show.keys(&plan(iso, to));
            let view = View { w: 1480., h: 946., scale: 2. };
            draw(&mut show, view);
            let (whole, gap) = (show.stage.look.deck_wide(), 5. * show.stage.look.u);
            let mut last: Option<Vec<Option<f64>>> = None;
            let mut signs = vec![0f64; show.stage.board.keys.len()];
            for frame in 0..=40 {
                let spots = super::ortho::moving(&show.stage.board, show.live, whole, gap);
                let keys = &show.stage.board.keys;
                for (n, a) in spots.iter().enumerate() {
                    let Some((a, _)) = a else { continue };
                    assert!(a.left >= -1e-6 && a.left + a.wide <= whole + 1e-6, "{} at {frame}", keys[n].name);
                    for (m, b) in spots.iter().enumerate().skip(n + 1) {
                        let Some((b, _)) = b else { continue };
                        let clear = keys[n].side != keys[m].side || a.row != b.row || a.left + a.wide <= b.left + 1e-6 || b.left + b.wide <= a.left + 1e-6;
                        assert!(clear, "{} and {} at {frame}", keys[n].name, keys[m].name);
                    }
                }
                let now: Vec<Option<f64>> = spots.iter().map(|s| s.map(|s| s.0.left)).collect();
                if let Some(last) = &last {
                    for (n, (a, b)) in last.iter().zip(&now).enumerate() {
                        let step = b.zip(*a).map_or(0., |(b, a)| b - a);
                        assert!(step * signs[n] >= -1e-9, "{} turns around", keys[n].name);
                        signs[n] = if step.abs() > 1e-9 { step.signum() } else { signs[n] };
                    }
                }
                last = Some(now);
                if frame == 30 {
                    assert!((0..keys.len()).all(|n| spots[n].map(|s| s.0) == super::ortho::spots(keys, to, whole, gap)[n]), "it lands in half a second");
                }
                show.tick(1. / 60.);
            }
        }
    }
}

#[test]
fn shift_changes_only_the_numbers_beside_the_split_board() {
    let mut show = show(true);
    show.keys(&plan(true, true));
    let view = View { w: 1480., h: 946., scale: 2. };
    let mut boards = Vec::new();
    stand(&mut show, TRY + 3.);
    show.press(named(&show, "v", 0), false, true);
    show.press(named(&show, "v", 0), false, false);
    run(&mut show, 9.);
    for held in [false, true] {
        show.shift(held);
        run(&mut show, 3.);
        draw(&mut show, view);
        let stage = &show.stage;
        let (top, left, right) = (stage.key_area(0)[1], stage.look.deck_left(false), stage.look.deck_left(true) + stage.look.deck_wide());
        let below: Vec<Quad> = stage.pen.quads.iter().filter(|q| q.area[1] as f64 > top - 1. && (q.area[1] as f64) < stage.look.cap - 60. * stage.look.u).copied().collect();
        let beside: Vec<Quad> = below.iter().filter(|q| (q.area[0] as f64) < left - 1. || q.area[0] as f64 > right + 1.).copied().collect();
        assert_eq!(beside.len(), 4);
        let shift: Vec<[f64; 4]> = [0, 1].map(|side| stage.key_area(named(&show, "⇧", side))).to_vec();
        let keys: Vec<_> = below.iter().filter(|q| (left - 1. ..right + 1.).contains(&(q.area[0] as f64)) && shift.iter().all(|s| (q.area[0] as f64) < s[0] - 0.1 || q.area[0] as f64 > s[0] + s[2] || (q.area[1] as f64) < s[1] - 0.1)).map(|q| (q.area, q.cut)).collect();
        boards.push(keys);
    }
    assert!(boards[0].len() > 60 && boards[0] == boards[1]);
}

#[test]
fn one_answer_comes_back_and_corrects_one_cue() {
    for (w, h) in [(1120., 730.), (1280., 800.), (1480., 946.), (2560., 1440.), (3440., 800.)] {
        let view = View { w, h, scale: 2. };
        let mut show = show(true);
        let mut lines = |beat: f64| {
            stand(&mut show, beat);
            draw(&mut show, view);
            let look = &show.stage.look;
            let (u, left, wide, cap) = (look.u, look.left(), look.wide(), look.cap);
            let quads: Vec<_> = show.stage.pen.quads.iter().filter(|q| q.fill[3] > 0.02).copied().collect();
            let stems: Vec<f64> = quads.iter().filter(|q| q.shape[2] == BOX && (q.area[2] as f64 - 1.6 * u).abs() < 0.01 && q.area[3] as f64 > 150. * u).map(|q| ((q.area[0] + q.area[2] / 2.) as f64 - left) / (wide * 0.42) * BARS as f64).collect();
            let foot = quads.iter().filter(|q| (q.area[1] as f64) < cap - 60. * u).map(|q| (q.area[1] + q.area[3]) as f64).fold(0., f64::max);
            assert!(foot < cap - 30. * u, "{w} {h}: {foot} {cap}");
            (stems, quads.iter().filter(|q| q.shape[2] == TEXT).count())
        };
        let near = |stems: &[f64], bar: f64| stems.iter().any(|at| (at - bar).abs() < 0.6);
        let (before, _) = lines(ASSIST + 5.);
        assert!(before.len() == CUES.len() && near(&before, 96.) && !near(&before, 88.), "{before:?}");
        let (after, words) = lines(SETTLED);
        assert!(after.len() == CUES.len() && CUES.iter().all(|cue| near(&after, cue.1 as f64)), "{after:?}");
        assert!(words >= SENT.len() + CUES.len() + 5, "{words}");
        stand(&mut show, LIST - 0.1);
        draw(&mut show, view);
        let cap = show.stage.look.cap;
        assert!(marks(&show).iter().all(|q| q[1] > cap || q[3] < 6.));
    }
}

#[test]
fn the_choice_waits_under_the_pointer_and_blocks_nothing() {
    let mut show = show(true);
    stand(&mut show, ASSIST);
    run(&mut show, 14.2);
    assert_eq!(show.step(), 14);
    for (held, paced) in [(true, false), (false, true)] {
        stand(&mut show, ASSIST + 4.);
        (show.held, show.paced) = (held, paced);
        run(&mut show, 60.);
        assert!(show.beat == SETTLED && show.step() == 13 && !show.resting() && SETTLED < PARTED);
        show.next();
        run(&mut show, 24.);
        assert!(show.step() == 14 && !show.held);
        show.paced = false;
    }
}

#[test]
fn the_page_says_what_is_sent_in_every_state() {
    let names = ["", "missing", "signedout", "signing", "old", "other", "key", "credits"];
    for name in names {
        for on in [false, true] {
            let assist = Assist { on, state: assist::State::named(name) };
            let said = assist.say();
            assert!(said.starts_with("Assisted Analysis.") && said.contains("easurements and notes") && said.contains("No audio"), "{said}");
            assert!(assist.sub().ends_with('.') && assist.sub().len() < 68, "{}", assist.sub());
            assert_eq!(said.contains(" On."), on && name != "missing", "{said}");
        }
    }
    assert_eq!(Assist::default().sub(), assist::SUB);
    assert!(!assist::TITLE.ends_with('.') && assist::TITLE == assist::TITLE.to_uppercase());
}
