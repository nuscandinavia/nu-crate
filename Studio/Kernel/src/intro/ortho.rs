use super::board::{Board, Key, Scene};
use super::paint::{glide, hit, lerp, seg};
use super::scene::{Stage, SPLIT};

const SLIDE: f64 = 1.;
const COLUMNS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub row: usize,
    pub left: f64,
    pub wide: f64,
}

#[derive(Clone, Default)]
pub struct Past {
    keys: Vec<Key>,
    split: bool,
    at: f64,
}
impl Past {
    pub fn of(board: Board, at: f64) -> Self {
        Past { keys: board.keys, split: board.split, at }
    }
}

fn cell(keys: &[Key], index: usize) -> Option<(usize, usize)> {
    let key = &keys[index];
    let corner = key.wide && key.side == 0;
    if corner {
        return Some((3, 0));
    }
    if key.wide {
        return None;
    }
    let before = keys[..index].iter().filter(|k| k.side == key.side && k.row == key.row && !k.wide).count();
    let shifted = key.side == 0 && key.row == 3 && keys.iter().any(|k| k.wide && k.side == 0);
    let column = before + shifted as usize;
    (column < COLUMNS).then_some((key.row, column))
}

pub fn spots(keys: &[Key], split: bool, whole: f64, gap: f64) -> Vec<Option<Spot>> {
    let five = (whole - gap * (COLUMNS - 1) as f64) / COLUMNS as f64;
    if split {
        return (0..keys.len()).map(|n| cell(keys, n).map(|(row, column)| Spot { row, left: column as f64 * (five + gap), wide: five })).collect();
    }
    let mut spots = vec![None; keys.len()];
    for side in 0..2 {
        for row in 0..5 {
            let own: Vec<usize> = (0..keys.len()).filter(|&n| keys[n].side == side && keys[n].row == row).collect();
            if own.is_empty() {
                continue;
            }
            let thumbs = (own.len() - 1) as f64;
            let space = (thumbs * (2. * five + gap) / (whole - 2. * five - gap - thumbs * gap)).max(0.1);
            let units = |n: usize| if keys[n].name == "spacebar" { space } else if keys[n].wide { 0.62 } else { 1. };
            let unit = (whole - gap * thumbs) / own.iter().map(|&n| units(n)).sum::<f64>();
            let mut left = 0.;
            for n in own {
                let wide = unit * units(n);
                spots[n] = Some(Spot { row, left, wide });
                left += wide + gap;
            }
        }
    }
    spots
}

pub fn moving(board: &Board, live: f64, whole: f64, gap: f64) -> Vec<Option<(Spot, f64)>> {
    let now = spots(&board.keys, board.split, whole, gap);
    let age = board.past.as_ref().map_or(SLIDE, |past| live - past.at);
    let Some(past) = board.past.as_ref().filter(|_| (0. ..SLIDE).contains(&age)) else {
        return now.into_iter().map(|spot| spot.map(|s| (s, 1.))).collect();
    };
    let k = hit(age / SLIDE);
    let old = spots(&past.keys, past.split, whole, gap);
    let known = |n: usize| {
        let (key, spot) = (&board.keys[n], now[n]?);
        let at = past.keys.iter().position(|p| p.name == key.name && p.side == key.side)?;
        old[at].filter(|was| was.row == spot.row)
    };
    let from: Vec<Option<Spot>> = (0..now.len()).map(known).collect();
    let edge = |n: usize, spot: Spot| {
        let row = |m: &usize| board.keys[*m].side == board.keys[n].side && now[*m].is_some_and(|s| s.row == spot.row) && from[*m].is_some();
        let before = (0..now.len()).filter(row).filter(|&m| now[m].unwrap().left < spot.left).filter_map(|m| from[m]).map(|s| s.left + s.wide).fold(0., f64::max);
        Spot { left: before, wide: 0., ..spot }
    };
    (0..now.len())
        .map(|n| {
            let spot = now[n]?;
            let was = from[n].unwrap_or_else(|| edge(n, spot));
            let shown = if from[n].is_some() { 1. } else { seg(k, 0.6, 0.4) };
            Some((Spot { left: lerp(was.left, spot.left, k), wide: lerp(was.wide, spot.wide, k), ..spot }, shown))
        })
        .collect()
}

impl Board {
    pub fn drawn(&self, index: usize) -> bool {
        !self.split || cell(&self.keys, index).is_some()
    }
}

impl Stage {
    pub fn key_tiles(&mut self, b: f64, scene: &Scene, gone: f64) {
        if !self.board.split {
            return;
        }
        let (tile, gap) = (24. * self.look.u, 14. * self.look.u);
        let show = glide(seg(b, SPLIT + 2., 1.2)) * gone;
        for side in 0..2 {
            let [left, top, wide, tall] = self.key_place(side, Spot { row: 0, left: 0., wide: self.look.deck_wide() });
            let x = if side == 1 { left + wide + gap } else { left - gap - tile };
            self.tile(x, top + (tall - tile) / 2., tile, 1 + side + 2 * scene.layer as usize, show);
        }
    }
}
