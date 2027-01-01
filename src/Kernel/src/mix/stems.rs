mod shade;

use super::*;

pub(super) use shade::Shade;

pub(super) const PARTS: usize = 4;
pub(super) const RAMP: usize = 768;
const MELODY: usize = 1;
const KEPT: [usize; 3] = [0, 2, 3];
const FULL: [f32; PARTS] = [1.; PARTS];
const LOUDEST: f64 = 2.;

pub(super) type Levels = [f32; PARTS];

pub(super) struct Stems {
    data: [Pages<i16>; 3],
    ready: Vec<Chunk>,
    frames: usize,
}

#[derive(Default)]
pub(super) struct Shelf(OnceLock<Stems>);

impl Shelf {
    pub(super) fn get(&self) -> Option<&Stems> {
        self.0.get()
    }

    fn open(&self, frames: usize) -> &Stems {
        self.0.get_or_init(|| Stems {
            data: std::array::from_fn(|_| Pages::new(frames)),
            ready: (0..frames.div_ceil(CHUNK)).map(|_| Chunk::default()).collect(),
            frames,
        })
    }
}

impl Stems {
    fn size(&self, chunk: usize) -> usize {
        self.frames.saturating_sub(chunk * CHUNK).min(CHUNK)
    }

    unsafe fn fill(&self, chunk: usize, parts: [*const i16; 3]) {
        self.ready[chunk].write(true, || self.copy(chunk, parts));
    }

    unsafe fn copy(&self, chunk: usize, parts: [*const i16; 3]) {
        let count = self.size(chunk) * 2;
        for (data, part) in self.data.iter().zip(parts) {
            data.advise(chunk, MADV_FREE_REUSE);
            data.add(chunk * CHUNK * 2).copy_from_nonoverlapping(part, count);
        }
    }

    unsafe fn evict(&self, chunk: usize) {
        self.ready[chunk].write(false, || {
            for data in &self.data {
                data.advise(chunk, MADV_FREE_REUSABLE);
            }
        });
    }

    unsafe fn wake(&self, chunk: usize) {
        if let Some(_read) = self.ready[chunk].read() {
            for data in &self.data {
                super::wake(data.add(chunk * CHUNK * 2).cast(), self.size(chunk) * 4);
            }
        }
    }

    fn has(&self, chunk: usize) -> bool {
        self.ready[chunk].ready()
    }

    pub(super) fn drums(&self, head: &Head, range: std::ops::Range<i64>) -> f64 {
        let count = range.end - range.start;
        let plain = !head.back && head.span.is_none_or(|(a, b)| range.end <= b.round() as i64 && !(head.wrapped && range.start < a.round() as i64));
        let last = self.frames as i64;
        let one = |at: i64| unsafe { *self.data[2].add(at as usize * 2) as i64 + *self.data[2].add(at as usize * 2 + 1) as i64 };
        let direct = plain && range.start >= 0 && range.end <= last && count > 0;
        let read = direct.then(|| Chunk::pin(&self.ready[range.start as usize / CHUNK..=(range.end - 1) as usize / CHUNK])).flatten();
        let sum: i64 = if let Some(_read) = read {
            range.map(one).sum()
        } else {
            range.map(|at| head.map(at)).filter(|at| (0..last).contains(at)).filter_map(|at| {
                let _read = self.ready[at as usize / CHUNK].read()?;
                Some(one(at))
            }).sum()
        };
        sum as f64 / (count * 65536) as f64
    }

    fn holds(&self, from: f64, to: f64) -> bool {
        let last = self.frames.saturating_sub(1) as f64;
        if to < 0. || from > last {
            return true;
        }
        let chunk = |at: f64| at.clamp(0., last) as usize / CHUNK;
        (chunk(from)..=chunk(to)).all(|chunk| self.has(chunk))
    }

    fn covers(&self, head: &Head, from: f64, to: f64) -> bool {
        if head.back {
            return head.covers(from, to, |from, to| self.holds(from, to));
        }
        match head.span {
            Some((a, b)) if head.wrapped && from < a => {
                self.holds(a, to.min(b)) && self.holds((b - (a - from)).max(a), b)
            }
            Some((a, b)) if to > b => self.holds(from, b) && self.holds(a, (a + to - b).min(b)),
            _ => self.holds(from, to),
        }
    }

    fn mix(&self, head: &Head, start: i64, left: &mut [f32], right: &mut [f32], [from, to]: [Levels; 2], silent: bool, seam: i64) {
        let end = start + left.len() as i64;
        let plain = head.span.is_none_or(|(a, b)| end <= b.round() as i64 && !(head.wrapped && start < a.round() as i64 + seam));
        let inside = start >= 0 && end <= self.frames as i64;
        let steady = from == to;
        if head.back && plain && steady {
            left.reverse();
            right.reverse();
            self.mix(&Head::default(), 1 - end, left, right, [from, to], silent, 0);
            left.reverse();
            right.reverse();
            return;
        }
        if left.is_empty() { return; }
        let read = if !head.back && plain && inside {
            let chunks = &self.ready[start as usize / CHUNK..=(end - 1) as usize / CHUNK];
            let read = Chunk::pin(chunks);
            if read.is_none() && chunks.len() == 1 {
                if silent {
                    left.fill(0.);
                    right.fill(0.);
                }
                return;
            }
            read
        } else {
            None
        };
        let Some(_read) = read else {
            let scale = 1. / left.len() as f32;
            for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
                let at = head.map(start + i as i64);
                if at < 0 || at >= self.frames as i64 {
                    continue;
                }
                let Some(_read) = self.ready[at as usize / CHUNK].read() else {
                    if silent {
                        (*l, *r) = (0., 0.);
                    }
                    continue;
                };
                let t = if steady { 1. } else { (i + 1) as f32 * scale };
                let level = |k: usize| from[k] + (to[k] - from[k]) * t;
                let rest = level(MELODY);
                let (mut a, mut b) = (*l * rest, *r * rest);
                let tail = head.tail(start + i as i64, seam).filter(|&(at, _)| (0..self.frames as i64).contains(&at))
                    .and_then(|(at, level)| Some((at, level, self.ready[at as usize / CHUNK].read()?)));
                for (data, k) in self.data.iter().zip(KEPT) {
                    let read = |at: i64| unsafe { *data.add(at as usize * 2).cast::<[i16; 2]>() }.map(f32::from);
                    let [mut x, mut y] = read(at);
                    if let Some(&(at, level, _)) = tail.as_ref() {
                        let old = read(at);
                        (x, y) = (old[0] + (x - old[0]) * level, old[1] + (y - old[1]) * level);
                    }
                    let weight = (level(k) - rest) / 32768.;
                    a += x * weight;
                    b += y * weight;
                }
                (*l, *r) = (a, b);
            }
            return;
        };
        let count = left.len();
        let part = |k: usize| unsafe { from_raw_parts(self.data[k].add(start as usize * 2).cast::<[i16; 2]>(), count) };
        let bend = |levels: Levels| KEPT.map(|k| (levels[k] - levels[MELODY]) / 32768.);
        let ([one, two, three], [a, b, c]) = ([part(0), part(1), part(2)], bend(to));
        let sides = left.iter_mut().zip(right).zip(one).zip(two).zip(three);
        if steady {
            let rest = to[MELODY];
            for ((((l, r), x), y), z) in sides {
                *l = *l * rest + x[0] as f32 * a + y[0] as f32 * b + z[0] as f32 * c;
                *r = *r * rest + x[1] as f32 * a + y[1] as f32 * b + z[1] as f32 * c;
            }
            return;
        }
        let ([d, e, f], scale) = (bend(from), 1. / count as f32);
        let ([g, h, k], rest, more) = ([a - d, b - e, c - f], from[MELODY], to[MELODY] - from[MELODY]);
        for (i, ((((l, r), x), y), z)) in sides.enumerate() {
            let t = (i + 1) as f32 * scale;
            let (rest, a, b, c) = (rest + more * t, d + g * t, e + h * t, f + k * t);
            *l = *l * rest + x[0] as f32 * a + y[0] as f32 * b + z[0] as f32 * c;
            *r = *r * rest + x[1] as f32 * a + y[1] as f32 * b + z[1] as f32 * c;
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Blend {
    now: Levels,
    goal: Levels,
    left: usize,
    fresh: bool,
    silent: bool,
    pub want: Levels,
}

impl Default for Blend {
    fn default() -> Self {
        Blend { now: FULL, goal: FULL, left: 0, fresh: false, silent: false, want: FULL }
    }
}

impl Blend {
    fn nothing() -> Self {
        Blend { now: [0.; PARTS], goal: [0.; PARTS], left: 0, fresh: false, silent: true, want: [0.; PARTS] }
    }

    pub(super) fn again(&mut self, want: Levels) {
        *self = Blend { want, fresh: want != FULL, silent: self.silent, ..Blend::default() };
    }

    pub(super) fn idle(&self) -> bool {
        !self.silent && self.want == FULL && self.now == FULL && self.goal == FULL
    }

    #[inline]
    pub(super) fn turn(&mut self, reel: &Reel, head: &Head, low: f64, high: f64, count: usize) -> Option<[Levels; 2]> {
        if self.idle() {
            return None;
        }
        let ready = self.want == FULL && !self.silent || reel.stems.get().is_some_and(|stems| stems.covers(head, low, high));
        let goal = if ready { self.want } else if self.silent { [0.; PARTS] } else { FULL };
        if std::mem::take(&mut self.fresh) {
            (self.now, self.goal, self.left) = (goal, goal, 0);
        } else if goal != self.goal {
            (self.goal, self.left) = (goal, RAMP);
        }
        let from = self.now;
        if self.left > count {
            let part = count as f32 / self.left as f32;
            for (now, goal) in self.now.iter_mut().zip(self.goal) {
                *now += (goal - *now) * part;
            }
            self.left -= count;
        } else {
            (self.now, self.left) = (self.goal, 0);
        }
        (from != FULL || self.now != FULL).then_some([from, self.now])
    }

    #[inline]
    pub(super) fn mix(&self, reel: &Reel, head: &Head, start: i64, left: &mut [f32], right: &mut [f32], levels: [Levels; 2]) {
        if self.silent && levels == [[0.; PARTS]; 2] {
            left.fill(0.);
            right.fill(0.);
        } else if let Some(stems) = reel.stems.get() {
            stems.mix(head, start, left, right, levels, self.silent, reel.sewn());
        }
    }
}

pub(super) fn cross(from: [f32; 2], to: [f32; 2], index: usize, count: usize) -> [f32; 2] {
    let t = (index + 1) as f32 / count as f32;
    [from[0] + (to[0] - from[0]) * t, from[1] + (to[1] - from[1]) * t]
}

impl Deck {
    pub(super) unsafe fn part(&mut self, index: usize, level: f64, quick: bool) {
        let level = if level.is_finite() { level.clamp(0., LOUDEST) as f32 } else { 1. };
        let index = index % PARTS;
        if self.tape.blend.want[index] == level {
            return;
        }
        let there = self.tape.reel.as_ref().is_some_and(|reel| reel.stems.get().is_some());
        if quick && there && self.playing && self.stretching && !self.waiting {
            self.touch(false);
        }
        self.tape.blend.want[index] = level;
        self.pitch.blend().want[index] = level;
    }

    pub(super) fn anew(&mut self) {
        let Blend { want, silent, .. } = self.tape.blend;
        self.tape.blend.again(want);
        *self.pitch.blend() = Blend { silent, ..Blend::default() };
        self.pitch.blend().again(want);
    }
}

#[no_mangle]
unsafe extern "C" fn nu_stems_open(reel: *const Reel) {
    (*reel).stems.open((*reel).frames);
}

/// # Safety
/// The three parts hold a full chunk of stereo samples, or what is left of the song.
#[no_mangle]
pub(super) unsafe extern "C" fn nu_stems_fill(reel: *const Reel, chunk: usize, vocals: *const i16, bass: *const i16, drums: *const i16) {
    (*reel).stems.open((*reel).frames).fill(chunk, [vocals, bass, drums]);
}

#[no_mangle]
unsafe extern "C" fn nu_stems_ready(reel: *const Reel, chunk: usize) -> bool {
    (*reel).stems.get().is_some_and(|stems| stems.has(chunk))
}

#[no_mangle]
pub(super) unsafe extern "C" fn nu_stems_evict(reel: *const Reel, chunk: usize) {
    if let Some(stems) = (*reel).stems.get() {
        stems.evict(chunk);
    }
}

#[no_mangle]
unsafe extern "C" fn nu_stems_wake(reel: *const Reel, chunk: usize) {
    if let Some(stems) = (*reel).stems.get() {
        stems.wake(chunk);
    }
}

#[no_mangle]
unsafe extern "C" fn nu_stems_copy(from: *const Reel, to: *const Reel, chunk: usize) -> bool {
    let (from, to) = (&*from, &*to);
    let Some(stems) = from.stems.get().filter(|_| from.frames == to.frames) else { return false };
    if std::ptr::eq(from, to) { return stems.has(chunk); }
    let Some(_read) = stems.ready[chunk].read() else { return false };
    let target = to.stems.open(to.frames);
    target.ready[chunk].fill_empty(|| target.copy(chunk, stems.data.each_ref().map(|data| data.add(chunk * CHUNK * 2).cast_const())))
}

/// # Safety
/// The four levels and both sides are there, count samples each. Not on the audio thread.
#[no_mangle]
pub(super) unsafe extern "C" fn nu_stems_bend(reel: *const Reel, start: usize, count: usize, levels: *const f32, left: *mut f32, right: *mut f32) {
    let Some(stems) = (*reel).stems.get() else { return };
    let (levels, head) = (*levels.cast::<Levels>(), Head::default());
    let (left, right) = (std::slice::from_raw_parts_mut(left, count), std::slice::from_raw_parts_mut(right, count));
    for (n, (left, right)) in left.chunks_mut(SLICE).zip(right.chunks_mut(SLICE)).enumerate() {
        stems.mix(&head, (start + n * SLICE) as i64, left, right, [levels; 2], false, 0);
    }
}

#[cfg(test)]
mod tests;
