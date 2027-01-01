use super::*;
use crate::kin::{rank::Entry, shelf, weights::WEIGHTS, Sound, AXES};

struct Draft {
    name: String,
    artist: String,
    key: &'static str,
    bpm: f64,
    energy: Option<u8>,
}

fn drafts(count: usize) -> Vec<Draft> {
    let keys = ["8A", "9A", "8B", "2A", "", "5B", "11A", "1B"];
    (0..count)
        .map(|n| Draft {
            name: format!("song {n}"),
            artist: format!("artist {}", n % 40),
            key: keys[n * 7 % 8],
            bpm: if n % 23 == 11 { 0. } else { 120. + (n * 13 % 60) as f64 },
            energy: (n % 9 != 4).then_some((n * 37 % 200) as u8),
        })
        .collect()
}

fn pool(songs: &[Draft], plays: &[u32], ends: &[u32]) -> Pool {
    let entries: Vec<Entry> = songs.iter().map(|s| Entry { uuid: &s.name, title: &s.name, artist: &s.artist, genre: "DNB", key: s.key, bpm: s.bpm, ..Entry::default() }).collect();
    let rows: Vec<shelf::Row> = songs.iter().map(|s| shelf::Row { sound: s.energy.map(|energy| Sound { energy, axes: [0; AXES] }), ..shelf::Row::new(&s.name, "") }).collect();
    Pool::new(&entries, &rows, plays, ends, WEIGHTS).unwrap()
}

fn items(songs: &[Draft]) -> Vec<Item<'_>> {
    songs.iter().enumerate().map(|(n, s)| Item { song: Some(n), bpm: s.bpm, artist: &s.artist, title: &s.name }).collect()
}

fn run(pool: &Pool, items: &[Item], first: Option<usize>, chosen: &[usize]) -> Vec<u32> {
    order(pool, items, first, chosen, &TASTE, &AtomicBool::new(false)).unwrap()
}

fn whole(found: &[u32]) -> bool {
    let mut all = found.to_vec();
    all.sort_unstable();
    all.iter().enumerate().all(|(n, s)| n as u32 == *s)
}

#[test]
fn nothing_is_lost_or_added() {
    let songs = drafts(130);
    let pool = pool(&songs, &[], &[]);
    let list = items(&songs);
    for count in [0, 1, 2, 3, 4, 5, 8, 9, 30, 130] {
        let found = run(&pool, &list[..count], None, &[]);
        assert!(found.len() == count && whole(&found), "{count}");
    }
}

#[test]
fn a_song_that_is_there_twice_stays_twice_and_apart() {
    let songs = drafts(20);
    let pool = pool(&songs, &[], &[]);
    let mut list = items(&songs);
    list.extend([list[3], list[3], list[8]]);
    let found = run(&pool, &list, None, &[]);
    assert!(found.len() == 23 && whole(&found));
    let songs: Vec<_> = found.iter().map(|f| list[*f as usize].song).collect();
    assert!(songs.windows(2).all(|w| w[0] != w[1]), "{songs:?}");
    assert_eq!(run(&pool, &[list[3]; 4], None, &[]).len(), 4);
}

#[test]
fn the_order_does_not_depend_on_where_the_songs_were() {
    let songs = drafts(60);
    let pool = pool(&songs, &[], &[]);
    let list = items(&songs);
    let turned: Vec<Item> = list.iter().rev().copied().collect();
    let names = |list: &[Item], found: Vec<u32>| found.iter().map(|f| list[*f as usize].song).collect::<Vec<_>>();
    let first = names(&list, run(&pool, &list, None, &[]));
    assert_eq!(first, names(&list, run(&pool, &list, None, &[])));
    assert_eq!(first, names(&turned, run(&pool, &turned, None, &[])));
}

#[test]
fn starts_with_the_chosen_song() {
    let songs = drafts(50);
    let pool = pool(&songs, &[], &[]);
    let list = items(&songs);
    for first in [0, 17, 49] {
        let found = run(&pool, &list, Some(first), &[]);
        assert!(found[0] == first as u32 && whole(&found));
    }
    assert_eq!(run(&pool, &list[..2], Some(1), &[]), [1, 0]);
    assert!(whole(&run(&pool, &list, Some(99), &[])));
}

#[test]
fn songs_without_any_data_stay_in_the_list() {
    let mut songs = drafts(24);
    songs.iter_mut().take(12).for_each(|s| (s.key, s.bpm, s.energy) = ("", 0., None));
    let known = pool(&songs, &[], &[]);
    let mut list = items(&songs);
    list[20].song = None;
    list[21] = Item { song: Some(9_999), bpm: f64::NAN, ..Item::default() };
    assert!(whole(&run(&known, &list, None, &[])));
    assert!(whole(&run(&pool(&[], &[], &[]), &list, None, &[])));
    songs.iter_mut().for_each(|s| (s.key, s.bpm, s.energy) = ("", 0., None));
    assert!(whole(&run(&pool(&songs, &[], &[]), &items(&songs), None, &[])));
}

#[test]
fn only_the_selected_songs_change_places() {
    let songs = drafts(80);
    let pool = pool(&songs, &[], &[]);
    let list = items(&songs);
    for chosen in [vec![3, 4], vec![10, 11, 12, 13, 14, 15], vec![0, 7, 33, 34, 35, 60, 79], (0..80).step_by(2).collect(), vec![5], vec![9, 9, 500]] {
        let found = run(&pool, &list, None, &chosen);
        assert!(whole(&found));
        assert!((0..80).filter(|n| !chosen.contains(n)).all(|n| found[n] == n as u32), "{chosen:?}");
    }
    let block: Vec<usize> = (20..60).collect();
    let found = run(&pool, &list, None, &block);
    assert!((20..60).any(|n| found[n] != n as u32));
}

#[test]
fn stops_when_asked() {
    let songs = drafts(200);
    let pool = pool(&songs, &[], &[]);
    let list = items(&songs);
    assert_eq!(order(&pool, &list, None, &[], &TASTE, &AtomicBool::new(true)), None);
    assert_eq!(order(&pool, &list, None, &[1, 2, 3], &TASTE, &AtomicBool::new(true)), None);
    let stop = AtomicBool::new(false);
    let long = Taste { kicks: usize::MAX, ..TASTE };
    std::thread::scope(|scope| {
        let work = scope.spawn(|| order(&pool, &vec![list.clone(); 5].concat(), None, &[], &long, &stop));
        std::thread::sleep(std::time::Duration::from_millis(5));
        stop.store(true, Ordering::Relaxed);
        assert_eq!(work.join().unwrap(), None);
    });
}

#[test]
fn walks_through_tempo_and_never_repeats_an_artist() {
    let mut songs = drafts(48);
    songs.iter_mut().enumerate().for_each(|(n, s)| (s.key, s.bpm, s.energy, s.artist) = ("8A", 120. + (n * 29 % 48) as f64, Some(100), format!("artist {}", n % 6)));
    let pool = pool(&songs, &[], &[]);
    let found = run(&pool, &items(&songs), None, &[]);
    let steps: Vec<f64> = found.windows(2).map(|w| songs[w[1] as usize].bpm - songs[w[0] as usize].bpm).collect();
    assert!(steps.iter().map(|s| s.abs()).sum::<f64>() < 47. * 2.5, "{steps:?}");
    assert!(found.windows(2).all(|w| songs[w[0] as usize].artist != songs[w[1] as usize].artist));
}

#[test]
fn starts_lower_and_builds() {
    let mut songs = drafts(60);
    songs.iter_mut().enumerate().for_each(|(n, s)| (s.key, s.bpm, s.energy) = ("8A", 174., Some(60 + (n * 17 % 60) as u8)));
    let pool = pool(&songs, &[], &[]);
    let found = run(&pool, &items(&songs), None, &[]);
    let mean = |from: usize, to: usize| found[from..to].iter().map(|f| f64::from(songs[*f as usize].energy.unwrap())).sum::<f64>() / (to - from) as f64;
    assert!(mean(0, 8) < mean(24, 40), "{} {}", mean(0, 8), mean(24, 40));
}

#[test]
fn a_new_score_changes_the_order_without_a_change_here() {
    let songs = drafts(40);
    let mut pool = pool(&songs, &[], &[]);
    let before = run(&pool, &items(&songs), None, &[]);
    pool.weights.key = [0.; 7];
    assert_ne!(before, run(&pool, &items(&songs), None, &[]));
}

#[test]
fn a_list_beyond_the_limit_is_put_in_order_in_parts() {
    let songs = drafts(MOST + 40);
    let pool = pool(&songs, &[], &[]);
    let found = order(&pool, &items(&songs), Some(5), &[], &Taste { kicks: 0, ..TASTE }, &AtomicBool::new(false)).unwrap();
    assert!(found[0] == 5 && whole(&found));
}

#[test]
fn the_search_finds_the_best_order_of_a_short_list() {
    let mut dice = path::Dice(7);
    for count in 2..8 {
        let mut value = || (0..count * count).map(|_| dice.below(1000) as f32 / 100.).collect::<Vec<_>>();
        let board = Board {
            count, near: value(), wide: value(), fade: TASTE.fade,
            pull: value()[..count].iter().map(|v| f64::from(*v)).collect(),
            opens: value()[..count].iter().map(|v| f64::from(*v)).collect(),
            place: (0..count).map(|n| n as f64 / count as f64).collect(),
            curve: [0., 1.1, -1.],
            runs: vec![(0, count)],
        };
        let worth = |order: &[u32]| {
            let mut sum = board.opens[order[0] as usize];
            for (a, song) in order.iter().enumerate() {
                let t = board.place[a];
                sum += board.pull[*song as usize] * (1.1 * t - t * t);
                for (by, other) in order[a + 1..].iter().take(REACH).enumerate() {
                    let at = *song as usize * count + *other as usize;
                    sum += if by == 0 { f64::from(board.near[at]) } else { board.fade[by - 1] * f64::from(board.wide[at]) };
                }
            }
            sum
        };
        fn best(order: &mut Vec<u32>, from: usize, worth: &dyn Fn(&[u32]) -> f64) -> f64 {
            if from == order.len() {
                return worth(order);
            }
            (from..order.len()).map(|n| { order.swap(from, n); let v = best(order, from + 1, worth); order.swap(from, n); v }).fold(f64::NEG_INFINITY, f64::max)
        }
        let found = path::solve(&board, (0..count as u32).collect(), 300, &AtomicBool::new(false)).unwrap();
        let most = best(&mut (0..count as u32).collect(), 0, &worth);
        assert!(whole(&found) && (worth(&found) - most).abs() < 0.001, "{count}: {} {most}", worth(&found));
    }
}

#[test]
fn a_hundred_songs_take_a_blink() {
    let songs = drafts(12_400);
    let pool = pool(&songs, &[], &[]);
    let list = items(&songs);
    for (count, limit) in [(100, 100), (500, 500), (3_000, 6_000)] {
        let start = std::time::Instant::now();
        assert!(whole(&run(&pool, &list[..count], None, &[])));
        let took = start.elapsed();
        println!("{count} songs in order in {took:?}");
        assert!(cfg!(debug_assertions) || took.as_millis() < 3 * limit);
    }
}

#[test]
fn selected_scores_match_full_scan_in_library_order() {
    let songs = drafts(400);
    let pool = pool(&songs, &[8, 11, 7, 13, 8, 7, 9], &[4, 7]);
    for song in [None, Some(8), Some(11), Some(23)] {
        let ask = song.map_or_else(Ask::default, |i| Ask {
            song: Some(i), bpm: songs[i].bpm, key: pool.key(i), ..Ask::default()
        });
        for ids in [vec![], vec![8], vec![1, 4, 7, 8, 11, 13, 37, 98, 269], (0..400).collect()] {
            let (found, scores) = pool.scored(&ask, |at, _| ids.contains(&at));
            let expected = found.iter().zip(scores).map(|(m, score)| (m.index as usize, score.to_bits())).collect::<Vec<_>>();
            let actual = pool.scores_for(&ask, &ids).map(|(id, score)| (id, score.to_bits())).collect::<Vec<_>>();
            assert_eq!(actual, expected);
        }
    }
}
