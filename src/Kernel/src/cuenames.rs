use super::pairs::{self, Spot};

const ACTIVE: u8 = 4;
const ROUND: i64 = 2;
const PLACE: i64 = 10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub kind: u8,
    pub ms: i64,
    pub end: i64,
}

struct Match<'a> {
    now: &'a [Cue],
    next: &'a [Cue],
    used: Vec<bool>,
    out: Vec<Option<usize>>,
}

impl Match<'_> {
    fn take(&mut self, from: usize, to: usize) {
        self.used[from] = true;
        self.out[to] = Some(from);
    }
    fn near(&mut self, reach: i64, far: impl Fn(&Cue, &Cue) -> i64) {
        for to in 0..self.next.len() {
            if self.out[to].is_none() {
                let cue = &self.next[to];
                let found = (0..self.now.len()).filter(|at| !self.used[*at] && self.now[*at].kind == cue.kind)
                    .map(|at| (far(&self.now[at], cue), at)).filter(|(gap, _)| *gap <= reach).min();
                if let Some((_, at)) = found {
                    self.take(at, to);
                }
            }
        }
    }
    fn rest(&mut self) {
        let left: Vec<_> = (0..self.now.len()).filter(|at| !self.used[*at] && self.now[*at].kind != ACTIVE).collect();
        let open: Vec<_> = (0..self.next.len()).filter(|to| self.out[*to].is_none() && self.next[*to].kind != ACTIVE).collect();
        let spots = |cues: &[Cue], list: &[usize]| list.iter().map(|n| Spot { kind: cues[*n].kind, ms: cues[*n].ms, noted: true }).collect::<Vec<_>>();
        for (from, to) in pairs::pair(&spots(self.now, &left), &spots(self.next, &open)).into_iter().zip(open) {
            if let Some(from) = from {
                self.take(left[from], to);
            }
        }
    }
    fn lead(&mut self) {
        let (now, next) = (self.now, self.next);
        let Some(to) = next.iter().position(|cue| cue.kind == ACTIVE).filter(|to| self.out[*to].is_none()) else { return };
        let Some(from) = now.iter().position(|cue| cue.kind == ACTIVE).filter(|from| !self.used[*from]) else { return };
        let (was, cue) = (&now[from], &next[to]);
        let seated = self.out.iter().enumerate().any(|(n, from)| next[n].ms == cue.ms && from.is_some_and(|from| now[from].ms == was.ms));
        if seated || was.ms < cue.end && cue.ms < was.end {
            self.take(from, to);
        }
    }
}

pub fn heirs(now: &[Cue], next: &[Cue], shift: impl Fn(i64) -> i64, replaced: bool) -> Vec<Option<usize>> {
    let mut found = Match { now, next, used: vec![false; now.len()], out: vec![None; next.len()] };
    let stay = |was: &Cue, cue: &Cue| (was.ms - cue.ms).abs();
    let move_ = |was: &Cue, cue: &Cue| (shift(was.ms) - cue.ms).abs();
    let hits = |far: &dyn Fn(&Cue, &Cue) -> i64, reach: i64| next.iter().filter(|cue| now.iter().any(|was| was.kind == cue.kind && far(was, cue) <= reach)).count();
    if hits(&move_, ROUND) > hits(&stay, 0) {
        found.near(ROUND, move_);
        found.near(0, stay);
    } else {
        found.near(0, stay);
        found.near(ROUND, move_);
    }
    if replaced {
        found.near(PLACE, |was, cue| stay(was, cue).min(move_(was, cue)));
    } else {
        found.rest();
        found.lead();
    }
    found.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cues(list: &[(u8, i64)]) -> Vec<Cue> {
        list.iter().map(|(kind, ms)| Cue { kind: *kind, ms: *ms, end: if *kind == ACTIVE { ms + 1000 } else { 0 } }).collect()
    }
    fn edit(now: &[(u8, i64)], next: &[(u8, i64)]) -> Vec<Option<usize>> {
        heirs(&cues(now), &cues(next), |ms| ms, false)
    }
    fn analysis(now: &[(u8, i64)], next: &[(u8, i64)], by: i64) -> Vec<Option<usize>> {
        heirs(&cues(now), &cues(next), |ms| ms + by, true)
    }

    #[test]
    fn a_name_follows_its_own_cue() {
        let now = [(0, 100), (0, 5000), (3, 5000), (5, 9000)];
        assert_eq!(edit(&now, &now), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!(edit(&now, &[(0, 100), (0, 5000), (3, 5040), (5, 9000)]), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!(edit(&now, &[(0, 100), (0, 5000), (5, 9000), (7, 5000)]), [Some(0), Some(1), Some(3), Some(2)]);
        assert_eq!(edit(&now, &[(0, 100), (0, 5600), (3, 5000), (5, 9000)]), [Some(0), Some(1), Some(2), Some(3)]);
        assert_eq!(edit(&now, &[(0, 100), (3, 5000), (5, 9000)]), [Some(0), Some(2), Some(3)]);
        assert_eq!(edit(&now, &[(0, 100), (0, 5000), (0, 7000), (3, 5000), (5, 9000), (9, 100)]), [Some(0), Some(1), None, Some(2), Some(3), None]);
        assert_eq!(edit(&[(3, 5000), (5, 9000)], &[(3, 9000), (5, 5000)]), [Some(1), Some(0)]);
        assert!(edit(&now, &[]).is_empty() && edit(&[], &now).iter().all(Option::is_none));
    }

    #[test]
    fn a_new_grid_takes_every_name_along() {
        let now = cues(&[(0, 1000), (0, 1500), (0, 2000), (3, 1500), (8, 2000)]);
        let next = cues(&[(0, 1500), (0, 2000), (0, 2500), (3, 2000), (8, 2000)]);
        assert_eq!(heirs(&now, &next, |ms| ms + 500, false), [Some(0), Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(heirs(&now, &next[1..], |ms| ms + 499, false), [Some(1), Some(2), Some(3), Some(4)]);
        let half = |ms: i64| 1000 + (ms - 1000) / 2;
        assert_eq!(heirs(&now, &cues(&[(0, 1000), (0, 1250), (0, 1500), (3, 1250), (8, 2000)]), half, false), [Some(0), Some(1), Some(2), Some(3), Some(4)]);
        assert_eq!(heirs(&now, &now, |ms| ms + 500, false), [Some(0), Some(1), Some(2), Some(3), Some(4)]);
    }

    #[test]
    fn analyzed_cues_only_keep_the_name_of_the_same_place() {
        let now = [(0, 1000), (0, 9000), (3, 9000), (5, 20000)];
        assert_eq!(analysis(&now, &[(0, 1000), (0, 9400), (3, 9400), (5, 20000)], 0), [Some(0), None, None, Some(3)]);
        assert_eq!(analysis(&now, &[(0, 1006), (0, 9012), (3, 9010), (6, 20000)], 0), [Some(0), None, Some(2), None]);
        assert_eq!(analysis(&now, &[(0, 1230), (0, 9230), (3, 17230), (5, 20232)], 230), [Some(0), Some(1), None, Some(3)]);
    }

    #[test]
    fn the_active_loop_keeps_its_name_only_on_its_own_place() {
        let lead = |at: i64, end: i64| Cue { kind: ACTIVE, ms: at, end };
        let found = |now: Cue, next: Cue| heirs(&[now], &[next], |ms| ms, false)[0].is_some();
        assert!(found(lead(1000, 3000), lead(1000, 2000)) && found(lead(1000, 3000), lead(2000, 3000)) && found(lead(1000, 3000), lead(500, 1500)));
        assert!(!found(lead(1000, 3000), lead(3000, 5000)) && !found(lead(1000, 3000), lead(9000, 11000)));
        let hot = |ms: i64| Cue { kind: 3, ms, end: 0 };
        assert_eq!(heirs(&[hot(1000), lead(1000, 3000)], &[hot(9000), lead(9000, 11000)], |ms| ms, false), [Some(0), Some(1)]);
        assert_eq!(heirs(&[hot(1000), lead(1000, 3000)], &[hot(1000), lead(9000, 11000)], |ms| ms, false), [Some(0), None]);
    }
}
