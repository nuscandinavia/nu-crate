use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};

pub const REACH: usize = 3;
const NEIGHBORS: usize = 10;
const LONGEST: usize = 3;
const STRIDE: usize = 40;
const LEAST: f64 = 1e-6;
const NONE: u32 = u32::MAX;

pub struct Board {
    pub count: usize,
    pub near: Vec<f32>,
    pub wide: Vec<f32>,
    pub fade: [f64; REACH - 1],
    pub pull: Vec<f64>,
    pub opens: Vec<f64>,
    pub place: Vec<f64>,
    pub curve: [f64; 3],
    pub runs: Vec<(usize, usize)>,
}

type Piece = (usize, usize, bool);

struct Path<'a> {
    board: &'a Board,
    order: Vec<u32>,
    slot: Vec<u32>,
    run: Vec<u32>,
    links: Vec<u32>,
    sums: [Vec<f64>; 7],
    total: f64,
    queue: VecDeque<u32>,
    waits: Vec<bool>,
}

pub struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((u128::from(self.0) * limit as u128) >> 64) as usize
    }
}

impl Board {
    fn near(&self, a: u32, b: u32) -> f64 {
        f64::from(self.near[a as usize * self.count + b as usize])
    }

    fn wide(&self, a: u32, b: u32) -> f64 {
        f64::from(self.wide[a as usize * self.count + b as usize])
    }

    fn pair(&self, a: u32, b: u32, apart: usize) -> f64 {
        if apart == 1 { self.near(a, b) } else { self.fade[apart - 2] * self.wide(a, b) }
    }

    fn links(&self) -> Vec<u32> {
        let mut links = vec![NONE; self.count * NEIGHBORS];
        let mut best: Vec<(f32, u32)> = Vec::with_capacity(self.count);
        for (a, out) in links.chunks_exact_mut(NEIGHBORS).enumerate() {
            best.clear();
            best.extend((0..self.count).filter(|b| *b != a).map(|b| (-self.near[a * self.count + b] - self.near[b * self.count + a], b as u32)));
            let least = |x: &(f32, u32), y: &(f32, u32)| x.0.total_cmp(&y.0).then(x.1.cmp(&y.1));
            if best.len() > NEIGHBORS {
                best.select_nth_unstable_by(NEIGHBORS, least);
                best.truncate(NEIGHBORS);
            }
            best.sort_unstable_by(least);
            out.iter_mut().zip(&best).for_each(|(o, b)| *o = b.1);
        }
        links
    }
}

impl<'a> Path<'a> {
    fn new(board: &'a Board, order: Vec<u32>) -> Self {
        let slots = order.len();
        let mut run = vec![NONE; slots];
        for (n, (from, to)) in board.runs.iter().enumerate() {
            run[*from..*to].fill(n as u32);
        }
        let mut path = Self {
            board, order, run,
            slot: vec![0; board.count],
            links: board.links(),
            sums: std::array::from_fn(|_| vec![0.; slots + 1]),
            total: 0.,
            queue: VecDeque::new(),
            waits: vec![false; board.count],
        };
        path.sum();
        path
    }

    fn sum(&mut self) {
        let (b, p, n) = (self.board, &self.order, self.order.len());
        let [ahead, back, two, three, zero, one, square] = &mut self.sums;
        for i in 0..n {
            let song = p[i];
            self.slot[song as usize] = i as u32;
            let next = |by: usize| p.get(i + by).copied();
            ahead[i + 1] = ahead[i] + next(1).map_or(0., |o| b.near(song, o));
            back[i + 1] = back[i] + next(1).map_or(0., |o| b.near(o, song));
            two[i + 1] = two[i] + next(2).map_or(0., |o| b.pair(song, o, 2));
            three[i + 1] = three[i] + next(3).map_or(0., |o| b.pair(song, o, 3));
            let (pull, at) = (b.pull[song as usize], b.place[i]);
            zero[i + 1] = zero[i] + pull;
            one[i + 1] = one[i] + pull * at;
            square[i + 1] = square[i] + pull * at * at;
        }
        self.total = self.value(&[(0, n, false)]);
    }

    fn value(&self, pieces: &[Piece]) -> f64 {
        let (b, p) = (self.board, &self.order);
        let [ahead, back, two, three, zero, one, square] = &self.sums;
        let song = |(from, to, turned): Piece, at: usize| p[if turned { to - 1 - at } else { from + at }];
        let (mut value, mut start) = (0., 0);
        for (n, piece) in pieces.iter().enumerate() {
            let (from, to, turned) = *piece;
            let long = to - from;
            let inside = |sums: &[f64], by: usize| if long > by { sums[to - by] - sums[from] } else { 0. };
            value += inside(if turned { back } else { ahead }, 1) + inside(two, 2) + inside(three, 3);
            let (m0, m1, m2) = (zero[to] - zero[from], one[to] - one[from], square[to] - square[from]);
            let (sign, by) = if turned { (-1., b.place[start] + b.place[to - 1]) } else { (1., b.place[start] - b.place[from]) };
            value += b.curve[0] * m0 + b.curve[1] * (sign * m1 + by * m0) + b.curve[2] * (m2 + 2. * sign * by * m1 + by * by * m0);
            start += long;
            let (mut other, mut at) = (n + 1, 0);
            for right in 0..REACH {
                while other < pieces.len() && at == pieces[other].1 - pieces[other].0 {
                    (other, at) = (other + 1, 0);
                }
                let Some(after) = pieces.get(other) else { break };
                let after = song(*after, at);
                at += 1;
                for left in 0..(REACH - right).min(long) {
                    value += b.pair(song(*piece, long - 1 - left), after, left + right + 1);
                }
            }
        }
        value + b.opens[song(pieces[0], 0) as usize]
    }

    fn free(&self, from: usize, to: usize) -> bool {
        from < to && self.run[from] != NONE && self.run[from] == self.run[to - 1]
    }

    fn weigh(&self, best: &mut (f64, [Piece; 5]), pieces: [Piece; 5]) {
        let mut used = [(0, 0, false); 5];
        let mut count = 0;
        for piece in pieces.into_iter().filter(|p| p.0 < p.1) {
            used[count] = piece;
            count += 1;
        }
        let value = self.value(&used[..count]);
        if value > best.0 + LEAST {
            *best = (value, used);
        }
    }

    fn turn(&self, best: &mut (f64, [Piece; 5]), from: usize, to: usize) {
        if to > from + 1 && self.free(from, to) {
            self.weigh(best, [(0, from, false), (from, to, true), (to, self.order.len(), false), (0, 0, false), (0, 0, false)]);
        }
    }

    fn shift(&self, best: &mut (f64, [Piece; 5]), from: usize, to: usize, gap: usize, turned: bool) {
        let n = self.order.len();
        if to > n || gap >= from && gap <= to || !self.free(from.min(gap), to.max(gap)) {
            return;
        }
        self.weigh(best, if gap < from {
            [(0, gap, false), (from, to, turned), (gap, from, false), (to, n, false), (0, 0, false)]
        } else {
            [(0, from, false), (to, gap, false), (from, to, turned), (gap, n, false), (0, 0, false)]
        });
    }

    fn swap(&self, best: &mut (f64, [Piece; 5]), a: usize, b: usize) {
        let (a, b) = (a.min(b), a.max(b));
        if a < b && b < self.order.len() && self.run[a] != NONE && self.run[b] != NONE {
            self.weigh(best, [(0, a, false), (b, b + 1, false), (a + 1, b, false), (a, a + 1, false), (b + 1, self.order.len(), false)]);
        }
    }

    fn join(&self, best: &mut (f64, [Piece; 5]), i: usize, j: usize) {
        if i < j {
            self.turn(best, i + 1, j + 1);
            self.turn(best, i, j);
        }
        for long in 1..=LONGEST {
            self.shift(best, i, i + long, j + 1, false);
            self.shift(best, i, i + long, j, true);
            if i + 1 >= long {
                self.shift(best, i + 1 - long, i + 1, j + 1, true);
                self.shift(best, i + 1 - long, i + 1, j, false);
            }
        }
        if self.board.runs.len() > 1 {
            if j > 0 { self.swap(best, i, j - 1) }
            self.swap(best, i, j + 1);
        }
    }

    fn wake(&mut self, song: u32) {
        if !std::mem::replace(&mut self.waits[song as usize], true) {
            self.queue.push_back(song);
        }
    }

    fn take(&mut self, pieces: &[Piece]) {
        let (mut next, mut edges) = (Vec::with_capacity(self.order.len()), Vec::with_capacity(pieces.len()));
        for (from, to, turned) in pieces.iter().copied().filter(|p| p.0 < p.1) {
            let at = next.len();
            next.extend_from_slice(&self.order[from..to]);
            if turned {
                next[at..].reverse();
            }
            edges.push(next.len());
        }
        self.order = next;
        self.sum();
        for edge in edges {
            for near in edge.saturating_sub(2)..(edge + 2).min(self.order.len()) {
                self.wake(self.order[near]);
            }
        }
    }

    fn settle(&mut self, stop: &AtomicBool) {
        while let Some(song) = self.queue.pop_front() {
            self.waits[song as usize] = false;
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let i = self.slot[song as usize] as usize;
            let mut best = (self.total, [(0, 0, false); 5]);
            for link in &self.links[song as usize * NEIGHBORS..][..NEIGHBORS] {
                if *link == NONE {
                    break;
                }
                let j = self.slot[*link as usize] as usize;
                self.join(&mut best, i, j);
                self.join(&mut best, j, i);
            }
            if best.0 > self.total + LEAST {
                self.take(&best.1);
                self.wake(song);
            }
        }
    }

    fn kick(&mut self, dice: &mut Dice, open: &[u32]) {
        let n = self.order.len();
        let (from, to) = self.board.runs[self.run[open[dice.below(open.len())] as usize] as usize];
        if self.board.runs.len() == 1 && to - from >= 8 {
            let long = (to - from).min(STRIDE);
            let start = from + dice.below(to - from - long + 1);
            let mut cuts = [dice.below(long - 1), dice.below(long - 1), dice.below(long - 1)];
            cuts.sort_unstable();
            let [a, b, c] = [start + cuts[0], start + cuts[1] + 1, start + cuts[2] + 2];
            self.take(&[(0, a, false), (b, c, false), (a, b, false), (c, n, false)]);
        } else {
            let mut best = (f64::NEG_INFINITY, [(0, 0, false); 5]);
            self.swap(&mut best, open[dice.below(open.len())] as usize, open[dice.below(open.len())] as usize);
            if best.0 > f64::NEG_INFINITY {
                self.take(&best.1);
            }
        }
    }
}

pub fn solve(board: &Board, order: Vec<u32>, kicks: usize, stop: &AtomicBool) -> Option<Vec<u32>> {
    let open: Vec<u32> = board.runs.iter().flat_map(|(a, b)| *a as u32..*b as u32).collect();
    if open.len() < 2 {
        return Some(order);
    }
    let mut path = Path::new(board, order);
    for at in 0..path.order.len() {
        path.wake(path.order[at]);
    }
    path.settle(stop);
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let (mut kept, mut held) = (path.order.clone(), path.total);
    for _ in 0..kicks {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        path.kick(&mut dice, &open);
        path.settle(stop);
        if path.total >= held - LEAST {
            if path.total > held {
                held = path.total;
            }
            kept.clone_from(&path.order);
        } else {
            path.order.clone_from(&kept);
            path.sum();
        }
    }
    (!stop.load(Ordering::Relaxed)).then_some(kept)
}
