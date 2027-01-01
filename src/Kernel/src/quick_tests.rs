use super::*;

const RING: u32 = 0x1ffe;

struct Shelf {
    bpm: Vec<u16>,
    key: Vec<u8>,
    rating: Vec<u8>,
    color: Vec<u8>,
    genre: Vec<u16>,
}

impl Shelf {
    fn new(songs: &[(f64, &str, u8, u8, u16)]) -> Self {
        Self {
            bpm: songs.iter().map(|s| (s.0 * 100.0).round() as u16).collect(),
            key: songs.iter().map(|s| code(s.1)).collect(),
            rating: songs.iter().map(|s| s.2).collect(),
            color: songs.iter().map(|s| s.3).collect(),
            genre: songs.iter().map(|s| s.4).collect(),
        }
    }
    fn songs(&self) -> Songs<'_> {
        Songs { bpm: &self.bpm, key: &self.key, rating: &self.rating, color: &self.color, genre: &self.genre }
    }
    fn ask(&self, quick: Quick, genres: &[u8]) -> (Vec<u32>, Vec<u32>) {
        let rows: Vec<u32> = (0..self.bpm.len() as u32).collect();
        self.rows(&rows, quick, genres)
    }
    fn rows(&self, rows: &[u32], quick: Quick, genres: &[u8]) -> (Vec<u32>, Vec<u32>) {
        let (mut hits, mut counts) = (Vec::new(), vec![7; PLACES + genres.len()]);
        sift(&self.songs(), rows, &quick, genres, &mut counts, |row| hits.push(row));
        (hits, counts)
    }
}

fn code(name: &str) -> u8 {
    unsafe { nu_studio_camelot(name.as_ptr(), name.len(), 0) }
}

fn mask(names: &[&str]) -> u32 {
    names.iter().fold(0, |keys, n| keys | 1 << code(n))
}

fn shelf() -> Shelf {
    Shelf::new(&[(174.0, "8A", 4, 2, 1), (173.5, "9A", 5, 0, 1), (87.0, "8B", 0, 7, 2), (140.0, "2A", 3, 2, 0), (0.0, "8A", 4, 0, 1), (174.0, "", 4, 2, 1),
                 (70.02, "2B", 0, 1, 2), (175.51, "Am", 0, 0, 0)])
}

const KEY: usize = TEMPOS;
const RATING: usize = KEY + KEYS;
const COLOR: usize = RATING + RATINGS;

#[test]
fn nothing_chosen_keeps_all_and_counts_all() {
    let (hits, counts) = shelf().ask(Quick::default(), &[0, 0, 0]);
    assert_eq!(hits, (0..8).collect::<Vec<_>>());
    assert_eq!((counts[0], counts[174], counts[87], counts[70], counts[176], counts[140]), (1, 3, 1, 1, 1, 1));
    assert_eq!((counts[KEY], counts[KEY + 8], counts[KEY + 9], counts[KEY + 20]), (1, 3, 1, 1));
    assert_eq!(counts[RATING..COLOR], [3, 0, 0, 1, 3, 1]);
    assert_eq!(counts[COLOR..PLACES], [3, 1, 3, 0, 0, 0, 0, 1, 0]);
    assert_eq!(counts[PLACES..], [2, 4, 2]);
}

#[test]
fn a_tempo_range_takes_half_and_double_time_when_asked() {
    let shelf = shelf();
    let mut quick = Quick { low: 172, high: 176, ..Default::default() };
    assert_eq!(shelf.ask(quick, &[]).0, [0, 1, 5, 7]);
    quick.halves = 1;
    assert_eq!(shelf.ask(quick, &[]).0, [0, 1, 2, 5, 7]);
    (quick.low, quick.high) = (87, 87);
    assert_eq!(shelf.ask(quick, &[]).0, [0, 1, 2, 5]);
    (quick.low, quick.high) = (140, 140);
    assert_eq!(shelf.ask(quick, &[]).0, [3, 6]);
    quick.halves = 0;
    assert_eq!(shelf.ask(quick, &[]).0, [3]);
    (quick.low, quick.high) = (1, 511);
    assert_eq!(shelf.ask(quick, &[]).0, [0, 1, 2, 3, 5, 6, 7], "a song without a BPM never passes a range");
}

#[test]
fn every_part_counts_what_the_others_leave() {
    let shelf = shelf();
    let quick = Quick { low: 170, high: 176, keys: mask(&["8A", "8B", "7A", "9A"]), ratings: upward(4), ..Default::default() };
    let (hits, counts) = shelf.ask(quick, &[0, 1, 0]);
    assert_eq!(hits, [0, 1]);
    assert_eq!((counts[0], counts[174]), (1, 2), "tempo: key, rating and genre only");
    assert_eq!((counts[KEY], counts[KEY + 8], counts[KEY + 9]), (1, 1, 1), "key: a song without a key shows in its own place");
    assert_eq!(counts[RATING..COLOR].iter().sum::<u32>(), 2);
    assert_eq!(counts[COLOR..PLACES], [1, 0, 1, 0, 0, 0, 0, 0, 0]);
    assert_eq!(counts[PLACES..], [0, 2, 0]);
    let genre = shelf.ask(Quick::default(), &[1, 0, 1]).0;
    assert_eq!(genre, [2, 3, 6, 7], "no genre is a genre too");
}

#[test]
fn every_combination_agrees_with_a_plain_look_at_each_song() {
    let mut seed = 7u32;
    let mut dice = |n: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 9) % n
    };
    let n = 600;
    let shelf = Shelf {
        bpm: (0..n).map(|_| if dice(20) == 0 { 0 } else { (6000 + dice(12_000)) as u16 }).collect(),
        key: (0..n).map(|_| dice(25) as u8).collect(),
        rating: (0..n).map(|_| dice(6) as u8).collect(),
        color: (0..n).map(|_| dice(9) as u8).collect(),
        genre: (0..n).map(|_| dice(4) as u16).collect(),
    };
    for _ in 0..400 {
        let low = if dice(3) == 0 { 0 } else { 60 + dice(100) as u16 };
        let quick = Quick { low, high: if low > 0 { low + dice(30) as u16 } else { 0 }, keys: if dice(2) == 0 { 0 } else { (dice(1 << 13) | dice(1 << 12) << 13) & 0x1ff_fffe },
                            colors: if dice(2) == 0 { 0 } else { dice(512) as u16 }, ratings: if dice(2) == 0 { 0 } else { dice(64) as u8 }, halves: dice(2) as u8 };
        let genres = [dice(2) as u8, dice(2) as u8, 0, 0];
        let passes = |i: usize, but: usize| {
            let bpm = f64::from(shelf.bpm[i]) / 100.0;
            let inside = |bpm: f64| (f64::from(quick.low)..=f64::from(quick.high)).contains(&(bpm + 1e-9).round());
            let tempo = quick.low == 0 || bpm > 0.0 && (inside(bpm) || quick.halves == 1 && (inside(bpm * 2.0) || inside((f64::from(shelf.bpm[i] / 2)) / 100.0)));
            (but == 0 || tempo) && (but == 1 || quick.keys == 0 || quick.keys >> shelf.key[i] & 1 == 1)
                && (but == 2 || quick.ratings == 0 || quick.ratings >> shelf.rating[i] & 1 == 1) && (but == 3 || quick.colors == 0 || quick.colors >> shelf.color[i] & 1 == 1)
                && (but == 4 || genres == [0; 4] || genres[usize::from(shelf.genre[i])] == 1)
        };
        let (hits, counts) = shelf.ask(quick, &genres);
        assert_eq!(hits, (0..n as usize).filter(|&i| passes(i, 9)).map(|i| i as u32).collect::<Vec<_>>());
        let parts = [&counts[..KEY], &counts[KEY..RATING], &counts[RATING..COLOR], &counts[COLOR..PLACES], &counts[PLACES..]];
        for (part, list) in parts.iter().enumerate() {
            assert_eq!(list.iter().sum::<u32>() as usize, (0..n as usize).filter(|&i| passes(i, part)).count(), "part {part} of {quick:?}");
        }
        let key = dice(25) as usize;
        assert_eq!(counts[KEY + key] as usize, (0..n as usize).filter(|&i| passes(i, 1) && usize::from(shelf.key[i]) == key).count());
    }
}

#[test]
fn rows_repeat_and_unknown_rows_only_pass_an_empty_filter() {
    let shelf = shelf();
    assert_eq!(shelf.rows(&[3, 3, u32::MAX, 0], Quick::default(), &[]).0, [0, 1, 2, 3]);
    assert_eq!(shelf.rows(&[3, 3, u32::MAX, 0], Quick { ratings: 1 << 3, ..Default::default() }, &[]).0, [0, 1]);
}

fn bars(list: &[(usize, u32)]) -> Vec<u32> {
    let mut songs = vec![0; TEMPOS];
    list.iter().for_each(|&(bpm, n)| songs[bpm] = n);
    songs
}

#[test]
fn a_hill_is_the_whole_hill_and_never_its_neighbor() {
    let songs = bars(&[(128, 220), (130, 260), (135, 90), (138, 6), (139, 20), (140, 1272), (141, 30), (142, 9), (170, 480), (171, 60), (172, 1494), (173, 200), (174, 2742),
                       (175, 1163), (176, 300), (177, 40), (178, 12)]);
    assert_eq!(hill(&songs, 140), (138, 142));
    assert_eq!(hill(&songs, 141), (138, 142), "a press beside the peak takes the same hill");
    assert_eq!(hill(&songs, 174), hill(&songs, 172));
    let (low, high) = hill(&songs, 174);
    assert!((170..=172).contains(&low) && (176..=177).contains(&high), "{low} to {high}");
    assert_eq!(hill(&songs, 100), (98, 102), "an empty place still gives two either way");
    assert_eq!(hill(&bars(&[(90, 1)]), 90), (88, 92));
    assert_eq!(hill(&[], 90), (88, 92));
    let flat = bars(&(110..150).map(|n| (n, 10)).collect::<Vec<_>>());
    assert_eq!(hill(&flat, 130), (125, 135), "a plain without hills stops at five");
    for at in 1..500 {
        let (low, high) = hill(&songs, at);
        assert!(low >= 1 && low <= at && at <= high);
    }
}

#[test]
fn press_is_wide_then_only_this_then_off() {
    let songs = bars(&[(172, 50), (174, 80), (176, 10)]);
    let nothing = Quick::default();
    for (part, value) in [(0, 174), (0, 172), (1, u16::from(code("8A"))), (1, u16::from(code("12B"))), (2, 3), (2, 4)] {
        let one = press(nothing, part, value, false, &songs);
        let two = press(one, part, value, false, &songs);
        let three = press(two, part, value, false, &songs);
        assert!(one != nothing && two != nothing && one != two, "{part} {value}");
        assert_eq!(three, nothing, "{part} {value}");
    }
    let wide = press(nothing, 1, 8, false, &songs);
    assert_eq!(wide.keys, mask(&["8A", "8B", "7A", "9A"]));
    assert_eq!((center(wide.keys), center(1 << 8), center(0)), (8, 0, 0));
    assert_eq!(press(wide, 1, 9, false, &songs).keys, mask(&["9A", "9B", "8A", "10A"]), "a press elsewhere goes there");
    assert_eq!(press(nothing, 1, 1, false, &songs).keys, mask(&["1A", "1B", "12A", "2A"]));
    assert_eq!(press(wide, 1, 3, true, &songs).keys, wide.keys | 1 << 3);
    assert_eq!(press(wide, 1, 9, true, &songs).keys, mask(&["8A", "8B", "7A"]));
    assert_eq!(press(nothing, 2, 3, false, &songs).ratings, 0b11_1000);
    assert_eq!(press(press(nothing, 2, 3, false, &songs), 2, 3, false, &songs).ratings, 0b1000);
    let five = press(nothing, 2, 5, false, &songs);
    assert_eq!((five.ratings, press(five, 2, 5, false, &songs).ratings), (0b10_0000, 0), "nothing is above five");
    assert_eq!(press(nothing, 2, 0, false, &songs).ratings, 1, "not rated");
    let red = press(nothing, 3, 2, false, &songs);
    assert_eq!((red.colors, press(red, 3, 7, false, &songs).colors, press(red, 3, 2, false, &songs).colors), (4, 0x84, 0));
    for (part, value) in [(0, 0), (1, 0), (1, 25), (2, 6), (3, 9), (4, 1)] {
        assert_eq!(press(red, part, value, false, &songs), red);
    }
}

#[test]
fn a_drag_takes_all_it_passes() {
    let nothing = Quick::default();
    let tempo = span(nothing, 0, 176, 171);
    assert_eq!((tempo.low, tempo.high), (171, 176));
    assert_eq!(span(nothing, 1, 6, 9).keys, mask(&["6A", "7A", "8A", "9A"]));
    assert_eq!(span(nothing, 1, 9, 18).keys, mask(&["6A", "7A", "8A", "9A", "6B", "7B", "8B", "9B"]), "over the middle takes both rings");
    assert_eq!(span(nothing, 1, 13, 24).keys, RING << 12);
    assert_eq!(span(nothing, 2, 5, 3).ratings, 0b11_1000);
    assert_eq!(span(nothing, 3, 2, 4).colors, 0b1_1100);
    assert_eq!(span(nothing, 3, 8, 1).colors, 0b1_0000_0010, "pink stands last");
    assert_eq!(span(Quick { colors: 4, ..nothing }, 3, 5, 5).colors, 0b10_0100);
    assert_eq!(span(nothing, 1, 0, 9), nothing);
}

#[test]
fn the_deck_gives_a_range_and_its_keys() {
    let quick = fit(174.0, 6.0, code("8A"));
    assert_eq!((quick.low, quick.high, quick.keys), (164, 184, mask(&["8A", "8B", "7A", "9A"])));
    assert_eq!(fit(174.0, 6.0, 0).keys, 0);
    for bad in [0.0, f64::NAN, f64::INFINITY, -3.0] {
        assert_eq!((fit(bad, 6.0, 8).low, fit(bad, 6.0, 8).high), (0, 0));
    }
}

#[test]
fn the_axis_gives_room_to_the_tempos_that_have_songs() {
    let songs = bars(&[(0, 9000), (87, 100), (128, 4), (140, 1200), (174, 2700)]);
    let cells = axis(&songs);
    assert_eq!(cells.iter().map(|c| c.bpm).collect::<Vec<_>>(), [87, 128, 140, 174]);
    assert!(cells[0].from == 0.0 && (cells[3].to - 1.0).abs() < 1e-5);
    assert!(cells.windows(2).all(|c| c[0].to == c[1].from && c[0].to > c[0].from));
    let wide = |n: usize| cells[n].to - cells[n].from;
    assert!(wide(3) > wide(2) && wide(2) > wide(0) && wide(0) > wide(1));
    assert!(axis(&bars(&[])).is_empty() && axis(&[]).is_empty());
}

#[test]
fn typed_words_become_filters() {
    let genres = ["", "DNB", "UKG"];
    let read = |text: &str, enter: bool| understand(text, enter, &genres);
    let full = read("172-176 8A 4* blue", true).unwrap();
    assert_eq!(full, (Quick { low: 172, high: 176, keys: 1 << 8, colors: 1 << 7, ratings: 1 << 4, halves: 0 }, vec![0; 3], String::new()));
    let live = read("172–176 8A 4*+ liquid", false).unwrap();
    assert_eq!((live.0.low, live.0.high, live.0.keys, live.0.ratings, live.2.as_str()), (172, 176, 0, 0b11_0000, "8A liquid"));
    let some = read("dnb 174bpm 8a+ 9b roller", true).unwrap();
    assert_eq!((some.0.low, some.0.high, some.0.keys, &some.1[..], some.2.as_str()), (174, 174, mask(&["8A", "8B", "7A", "9A", "9B"]), &[0, 0, 0][..], "dnb roller"));
    let all = read("174 dnb ukg F#m red 5*", true).unwrap();
    assert_eq!((all.0.low, all.0.keys, all.0.colors, all.0.ratings, &all.1[..]), (174, mask(&["11A"]), 4, 32, &[0, 1, 1][..]));
    for (text, enter) in [("blue monday", true), ("blue", true), ("174", true), ("dnb", true), ("Am", true), ("8a", false), ("blue monday", false), ("2-step", false), ("50-50", false),
                          ("176-172", false), ("808-909", true), ("", true), ("6*", false), ("13a", true), ("*", true), ("4", true), ("99-00", false), ("a-b", false), ("172-9", false), ("174-01", false)] {
        assert!(read(text, enter).is_none(), "{text} {enter}");
    }
    for part in ["172-", "172-1", "172-17", "172–", "172-2", "90-1", "90-9"] {
        let open = read(part, false).unwrap();
        assert_eq!((open.0, open.2.as_str()), (Quick::default(), ""), "{part} waits for the rest");
    }
    assert_eq!(read("0*", true).unwrap().0.ratings, 1);
}

const SPELLED: [&str; 26] = ["Fm", "Ebm", "Em", "Dm", "F#m", "Dbm", "Gm", "Bbm", "Am", "E", "D", "F", "Cm", "Abm", "Bm", "Eb", "Db", "A", "C", "F#", "C#m", "1m", "Bb", "G", "8A", ""];

fn library() -> (Vec<String>, Vec<u8>) {
    SPELLED.iter().map(|text| ((*text).to_owned(), unsafe { nu_studio_camelot(text.as_ptr(), text.len(), 0) })).unzip()
}

#[test]
fn key_rules_leave_exactly_the_chosen_keys() {
    let (names, codes) = library();
    let mut most = 0;
    for (names, codes) in [(&names, &codes), (&Vec::new(), &Vec::new())] {
        for keys in (1..KEYS as u8).flat_map(|k| [kin(k), 1 << k, 1 << k | 2]).chain([RING, RING << 12, RING | RING << 12, mask(&["1A", "10B", "12A"])]) {
            let all = spellings(names, codes);
            assert_eq!(all.iter().filter(|(text, _)| text == "8A").count(), 1);
            let split = |on: bool| all.iter().filter(|(_, key)| (keys >> key & 1 == 1) == on).map(|(text, _)| text.clone()).collect::<Vec<_>>();
            let rules = without(&split(true), &split(false));
            for (text, key) in &all {
                let fits = rules.iter().all(|(operator, part)| if *operator == 9 { !text.to_lowercase().contains(&part.to_lowercase()) } else { !text.eq_ignore_ascii_case(part) });
                assert_eq!(fits, keys >> key & 1 == 1, "{text} {keys:b} {rules:?}");
            }
            assert!(rules.iter().all(|(operator, part)| *operator == 2 || !part.is_empty()));
            most = most.max(rules.len());
        }
    }
    assert!(most < 32, "{most}");
}

#[test]
fn a_filter_becomes_the_rules_of_an_intelligent_playlist() {
    let words = |text: &[&str]| text.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let ask = |low, high, keys, colors, ratings, genres: &[&str], tags: &[&str], every| {
        draft(&Ask { low, high, keys, colors, ratings, names: words(&["8A", "Am"]), codes: vec![8, 8], genres: words(genres), others: words(&["", "POP", "UKG", "dub"]), tags: words(tags), every })
    };
    let rows = |reply: &Value| -> Vec<String> {
        reply["draft"]["rows"].as_array().unwrap().iter()
            .map(|r| format!("{} {} {} {}", r["property"].as_str().unwrap(), r["operator"], r["left"].as_str().unwrap(), r["right"].as_str().unwrap()).trim_end().to_owned()).collect()
    };
    let one = ask(172, 176, 1 << 8, 4, upward(4), &["DNB"], &["12"], true);
    assert_eq!(rows(&one), ["bpm 5 171.5 176.5", "rating 5 4 5", "myTag 8 12", "key 1 8A", "grouping 1 2", "genre 1 DNB"]);
    assert_eq!((&one["draft"]["all"], &one["left"], &one["spelled"]), (&json!(true), &json!(false), &json!(["Am"])));
    let plain = ask(0, 0, 1 << 8, 0, 0, &[], &[], true);
    assert_eq!((rows(&plain), &plain["draft"]["all"], &plain["spelled"]), (words(&["key 1 8A", "key 1 Am"]), &json!(false), &json!([])));
    let keys = ask(0, 0, kin(8), 0, 0, &[], &[], false);
    assert_eq!((rows(&keys), &keys["draft"]["all"]), (words(&["key 1 7A", "key 1 8A", "key 1 9A", "key 1 8B", "key 1 Am"]), &json!(false)));
    let both = ask(174, 174, 0, 0b1100, 0, &["DNB", "DUB"], &["12", "13"], false);
    assert_eq!(rows(&both)[..2], ["bpm 5 173.5 174.5", "grouping 2 0"]);
    assert!(rows(&both).ends_with(&words(&["genre 2", "genre 2 POP", "genre 2 UKG"])) && both["left"] == json!(true) && both["draft"]["all"] == json!(true));
    assert_eq!(rows(&ask(0, 0, 0, 0, 0, &[], &["12", "13"], false)), ["myTag 8 12", "myTag 8 13"]);
}

#[test]
fn the_bridge_refuses_what_does_not_fit() {
    let shelf = shelf();
    let columns = Columns { bpm: shelf.bpm.as_ptr(), key: shelf.key.as_ptr(), rating: shelf.rating.as_ptr(), color: shelf.color.as_ptr(), genre: shelf.genre.as_ptr(), count: 8 };
    let (rows, quick, mut hits, mut counts) = ([0u32, 1, 2], Quick::default(), [9u32; 3], vec![0u32; PLACES + 2]);
    unsafe {
        let mut run = |size: usize, kinds: usize| nu_quick_sift(&columns, rows.as_ptr(), 3, &quick, [0u8, 0].as_ptr(), kinds, hits.as_mut_ptr(), counts.as_mut_ptr(), size);
        assert_eq!((run(PLACES + 2, 2), run(PLACES, 2), run(PLACES + 1, 2)), (3, -1, -1));
        assert_eq!(hits, [0, 1, 2]);
        let empty = Columns { bpm: std::ptr::null(), count: 3, ..columns };
        assert_eq!(nu_quick_sift(&empty, rows.as_ptr(), 3, &quick, std::ptr::null(), 0, std::ptr::null_mut(), counts.as_mut_ptr(), PLACES), -1);
        let (mut quick, mut chosen, mut rest) = (Quick::default(), [0u8; 2], [0u8; 32]);
        let text = "172-176 rollers";
        let n = nu_quick_read(text.as_ptr(), text.len(), true, "A\0B".as_ptr(), 3, &mut quick, chosen.as_mut_ptr(), 2, rest.as_mut_ptr());
        assert_eq!((n, &rest[..7], quick.low), (7, &b"rollers"[..], 172));
        assert_eq!(nu_quick_read(text.as_ptr(), text.len(), true, "A\0B".as_ptr(), 3, &mut quick, chosen.as_mut_ptr(), 1, rest.as_mut_ptr()), -1);
        let ask = br#"{"low":174,"high":174,"keys":0,"colors":0,"ratings":0,"names":[],"codes":[],"genres":[],"others":[],"tags":[],"every":true}"#;
        let need = nu_quick_draft(ask.as_ptr(), ask.len(), std::ptr::null_mut(), 0);
        let mut out = vec![0u8; need];
        assert_eq!(nu_quick_draft(ask.as_ptr(), ask.len(), out.as_mut_ptr(), need), need);
        assert!(std::str::from_utf8(&out).unwrap().contains("\"bpm\""));
        assert_eq!(nu_quick_draft(b"no".as_ptr(), 2, out.as_mut_ptr(), need), 0);
    }
}

#[test]
#[ignore]
fn speed_with_the_whole_library() {
    let n = 12_388u32;
    let bpm: Vec<u16> = (0..n).map(|i| 6000 + (i.wrapping_mul(7919) % 12_000) as u16).collect();
    let key: Vec<u8> = (0..n).map(|i| (i % 25) as u8).collect();
    let small: Vec<u8> = (0..n).map(|i| (i % 6) as u8).collect();
    let genre: Vec<u16> = (0..n).map(|i| (i % 23) as u16).collect();
    let songs = Songs { bpm: &bpm, key: &key, rating: &small, color: &small, genre: &genre };
    let rows: Vec<u32> = (0..n).collect();
    let mut counts = vec![0; PLACES + 23];
    let mut times: Vec<f64> = (0..400u16).map(|i| {
        let quick = Quick { low: 100, high: 101 + i % 90, keys: kin(8), ratings: 0, colors: 0, halves: 1 };
        let (start, mut hits) = (std::time::Instant::now(), 0u32);
        sift(&songs, &rows, &quick, &[0; 23], &mut counts, |row| hits = hits.wrapping_add(row));
        std::hint::black_box(hits);
        start.elapsed().as_secs_f64() * 1000.0
    }).collect();
    times.sort_by(f64::total_cmp);
    println!("sift {n} songs: {:.3} ms middle, {:.3} ms worst", times[200], times[399]);
    assert!(times[200] < 2.0);
}
