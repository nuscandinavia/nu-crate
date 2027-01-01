use super::*;
use serde::Deserialize;
use std::{collections::BTreeMap, env, fs};

#[derive(Deserialize)]
struct Song {
    genre: String,
    #[serde(rename = "C")]
    c: usize,
    #[serde(rename = "E")]
    e: usize,
    #[serde(rename = "H")]
    h: Option<f64>,
    bars: usize,
    low: Vec<f32>,
    mid: Vec<f32>,
    high: Vec<f32>,
    blocks: Vec<(usize, usize, bool)>,
}

#[test]
#[ignore = "needs NU_VECTORS with anonymous per-bar measurements"]
fn compare() {
    let songs: Vec<Song> = serde_json::from_slice(&fs::read(env::var("NU_VECTORS").unwrap()).unwrap()).unwrap();
    let mut shifts = BTreeMap::new();
    let (mut moves, mut flat) = ([0; 4], [0; 4]);
    for (i, song) in songs.iter().enumerate() {
        let (c, e, n) = (song.c, song.e, song.bars);
        let low = &song.low;
        let loud: Vec<_> = (0..n).map(|k| low[k] + song.mid[k] + song.high[k]).collect();
        let h = song.h.map(|bar| (bar * 4.).round() as usize);
        let found = scan(&low[c..], &loud[c..], c * 4, e * 4, h);
        let last = found.last.map(|beat| beat / 4);
        if let Some(k) = last {
            *shifts.entry(k as i64 - e as i64).or_insert(0) += 1;
        }
        let full = median::<16>(&low[c..]);
        let total = median::<16>(&loud[c..]);
        let sharp = |k: usize| {
            mean(&low[k - 4..k]) < 0.6 * full && mean(&low[k..k + 4]) > 0.85 * full
                && mean(&loud[k..k + 4]) - mean(&loud[k - 4..k]) > 0.12 * total
        };
        let expected = song.blocks.iter().rev().find_map(|&(k, z, on)| {
            (on && k >= c + 16 && z >= k + 8 && n >= k + 16).then_some(k)
        }).filter(|&k| k != e && sharp(k));
        let through = song.blocks.iter().any(|&(k, z, on)| k == c && on && z >= e);
        moves[match (last, expected) {
            (None, None) => 0,
            (None, _) => 1,
            _ if last == expected => 2,
            _ => 3,
        }] += 1;
        flat[2 * usize::from(found.flat) + usize::from(through)] += 1;
        if last.is_some() || found.flat && !through {
            println!("{i} {} C{c} E{e} H{:?} {n} {last:?} expected {expected:?} {:?}", song.genre, song.h, song.blocks);
        }
    }
    println!("{} songs, bar shifts {shifts:?}", songs.len());
    println!("E (neither, reference only, same move, other move) {moves:?}");
    println!("flat (neither, reference only, found only, both) {flat:?}");
}
