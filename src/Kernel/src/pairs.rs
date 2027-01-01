#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub kind: u8,
    pub ms: i64,
    pub noted: bool,
}

impl Spot {
    fn memory(&self) -> bool {
        self.kind == 0
    }
    fn hot(&self) -> bool {
        self.kind != 0 && self.kind != 4
    }
}

fn nearest(old: &[(usize, i64)], new: &[(usize, i64)]) -> Vec<(usize, usize)> {
    if old.len() > new.len() {
        return nearest(new, old).into_iter().map(|(a, b)| (b, a)).collect();
    }
    let mut best = vec![vec![i64::MAX / 2; new.len() + 1]; old.len() + 1];
    best[0].fill(0);
    for (i, a) in old.iter().enumerate() {
        for (j, b) in new.iter().enumerate().skip(i) {
            best[i + 1][j + 1] = best[i + 1][j].min(best[i][j] + (a.1 - b.1).abs());
        }
    }
    let (mut out, mut j) = (vec![], new.len());
    for i in (0..old.len()).rev() {
        while j > i + 1 && best[i + 1][j] == best[i + 1][j - 1] {
            j -= 1;
        }
        j -= 1;
        out.push((old[i].0, new[j].0));
    }
    out
}

pub fn pair(now: &[Spot], next: &[Spot]) -> Vec<Option<usize>> {
    let (mut used, mut out) = (vec![false; now.len()], vec![None; next.len()]);
    let rules: [fn(&Spot, &Spot) -> bool; 3] = [
        |was, cue| (was.kind, was.ms) == (cue.kind, cue.ms),
        |was, cue| was.ms == cue.ms && was.hot() && cue.hot() && was.noted,
        |was, cue| was.kind == cue.kind && !cue.memory(),
    ];
    for rule in rules {
        for (n, cue) in next.iter().enumerate() {
            if out[n].is_none() {
                out[n] = (0..now.len()).find(|at| !used[*at] && rule(&now[*at], cue));
                if let Some(at) = out[n] {
                    used[at] = true;
                }
            }
        }
    }
    let mut old: Vec<_> = (0..now.len()).filter(|n| now[*n].memory() && !used[*n]).map(|n| (n, now[n].ms)).collect();
    let mut new: Vec<_> = (0..next.len()).filter(|n| next[*n].memory() && out[*n].is_none()).map(|n| (n, next[n].ms)).collect();
    old.sort_by_key(|spot| spot.1);
    new.sort_by_key(|spot| spot.1);
    for (from, to) in nearest(&old, &new) {
        out[to] = Some(from);
    }
    out
}

pub fn beats(up: u16, down: u16) -> f64 {
    if up > 0 && down > 0 { f64::from(up) / f64::from(down) } else { 0. }
}

pub fn sized(beats: f64) -> (u16, u16) {
    (0..7).map(|n| (1u16 << n, beats * f64::from(1u16 << n)))
        .find(|(_, up)| (1. ..=65535.).contains(&up.round()) && (up - up.round()).abs() <= up * 0.002)
        .map_or((0, 0), |(down, up)| (up.round() as u16, down))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cue_finds_its_old_place() {
        assert_eq!(nearest(&[(0, 10), (1, 20), (2, 30)], &[(5, 21), (6, 31)]), [(2, 6), (1, 5)]);
        assert_eq!(nearest(&[(0, 100)], &[(1, 0), (2, 90), (3, 300)]), [(0, 2)]);
        assert!(nearest(&[], &[(1, 0)]).is_empty());
        let spots = |list: &[(u8, i64, bool)]| list.iter().map(|(kind, ms, noted)| Spot { kind: *kind, ms: *ms, noted: *noted }).collect::<Vec<_>>();
        let old = spots(&[(1, 5, false), (2, 9, true), (4, 5, false), (0, 5, false), (0, 40, true), (0, 80, false)]);
        let new = spots(&[(0, 45, false), (0, 5, false), (0, 85, false), (0, 200, false), (1, 7, false), (3, 9, false), (4, 60, false)]);
        assert_eq!(pair(&old, &new), [Some(4), Some(3), Some(5), None, Some(0), Some(1), Some(2)]);
        assert_eq!(pair(&spots(&[(2, 9, false)]), &spots(&[(3, 9, false)])), [None]);
    }

    #[test]
    fn beats_become_the_fraction_of_rekordbox() {
        assert_eq!([0.125, 0.75, 4., 512., 3.001, 16.0018, 0.77, 0., 70000.].map(sized), [(1, 8), (3, 4), (4, 1), (512, 1), (3, 1), (16, 1), (0, 0), (0, 0), (0, 0)]);
        assert_eq!((beats(3, 4), beats(3, 0), beats(0, 1)), (0.75, 0., 0.));
    }
}
