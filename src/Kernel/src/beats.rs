use std::{fs, path::Path, ptr::null_mut};

pub const NEAR: f64 = 0.003;
const STEADY: f64 = 0.010;
const BREAK: f64 = 0.2;
const MOST: usize = 65_536;
const LONGEST: usize = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub number: u8,
    pub bpm: f64,
    pub at: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot {
    beat: f64,
    at: f64,
    held: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beats {
    knots: Vec<Knot>,
    bars: Vec<(f64, f64)>,
    varies: bool,
}

pub fn entries(data: &[u8]) -> Option<Vec<Entry>> {
    let word = |at: usize| Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize);
    if data.get(..4)? != b"PMAI" {
        return None;
    }
    let mut at = word(4)?;
    while data.get(at..at + 4)? != b"PQTZ" {
        at = at.checked_add(word(at + 8)?.max(12))?;
    }
    let (head, count) = (word(at + 4)?, word(at + 20)?);
    if head < 24 || count > MOST {
        return None;
    }
    let size = word(at + 8)?;
    let rows = data.get(at..at.checked_add(size)?)?.get(head..)?.get(..count.checked_mul(8)?)?;
    let short = |row: &[u8], n: usize| u16::from_be_bytes([row[n], row[n + 1]]);
    Some(
        rows.chunks_exact(8)
            .map(|row| Entry {
                number: short(row, 0) as u8,
                bpm: short(row, 2) as f64 / 100.,
                at: u32::from_be_bytes([row[4], row[5], row[6], row[7]]) as f64 / 1000.,
            })
            .collect(),
    )
}

fn wrap(value: f64, period: f64) -> f64 {
    value - period * (value / period).round()
}

struct Run {
    points: Vec<(f64, f64)>,
    held: bool,
}

fn runs(entries: &[Entry]) -> Option<(Vec<Run>, Vec<(f64, f64)>)> {
    let good = |e: &Entry| (20.0..=400.).contains(&e.bpm) && e.at.is_finite() && e.at >= 0.;
    if !(2..=MOST).contains(&entries.len()) || !entries.iter().all(good) {
        return None;
    }
    let (mut runs, mut bars) = (vec![Run { points: vec![(0., entries[0].at)], held: false }], vec![]);
    let mut beat = 0.;
    let turn = |entry: &Entry, beat: f64| (entry.number.clamp(1, 4) as f64 - 1. - beat).rem_euclid(4.);
    bars.push((0., turn(&entries[0], 0.)));
    for pair in entries.windows(2) {
        let (gap, period) = (pair[1].at - pair[0].at, 60. / pair[0].bpm);
        if gap <= 0. {
            return None;
        }
        let count = (gap / period).round().max(1.);
        let broken = (gap / (count * period) - 1.).abs() > BREAK || count > 4.;
        let last = (beat, pair[0].at);
        beat += count;
        if broken {
            runs.push(Run { points: vec![last, (beat, pair[1].at)], held: true });
            runs.push(Run { points: vec![(beat, pair[1].at)], held: false });
        } else {
            runs.last_mut()?.points.push((beat, pair[1].at));
        }
        let next = turn(&pair[1], beat);
        if bars.last()?.1 != next {
            bars.push((beat, next));
        }
    }
    Some((runs, bars))
}

fn taut(points: &[(f64, f64)], near: f64) -> Vec<(f64, f64)> {
    let mut path = vec![points[0]];
    let (mut from, mut next) = (points[0], 1);
    while next < points.len() {
        let (mut low, mut high) = ((f64::MIN, next), (f64::MAX, next));
        let mut turn = None;
        for (n, &(beat, at)) in points.iter().enumerate().skip(next) {
            let slack = if n + 1 == points.len() { 0. } else { near };
            let slope = |at: f64| (at - from.1) / (beat - from.0);
            let (under, over) = (slope(at - slack), slope(at + slack));
            if under > high.0 {
                turn = Some((high.1, near));
                break;
            }
            if over < low.0 {
                turn = Some((low.1, -near));
                break;
            }
            if under > low.0 {
                low = (under, n);
            }
            if over < high.0 {
                high = (over, n);
            }
        }
        match turn {
            Some((n, side)) => {
                from = (points[n].0, points[n].1 + side);
                next = n + 1;
            }
            None => {
                from = points[points.len() - 1];
                next = points.len();
            }
        }
        path.push(from);
    }
    path
}

pub fn steady(entries: &[Entry]) -> Option<bool> {
    let (runs, _) = runs(entries)?;
    let [run] = &runs[..] else { return Some(false) };
    let (first, last) = (run.points[0], run.points[run.points.len() - 1]);
    let slope = (last.1 - first.1) / (last.0 - first.0);
    Some(run.points.iter().all(|p| (p.1 - first.1 - (p.0 - first.0) * slope).abs() <= STEADY))
}

impl Beats {
    pub fn read(entries: &[Entry]) -> Option<Beats> {
        let (runs, bars) = runs(entries)?;
        let varies = !steady(entries)?;
        let mut knots = vec![];
        if runs.iter().all(|r| r.held || r.points.len() < 2) {
            return None;
        }
        for run in runs.iter().filter(|run| run.points.len() > 1) {
            let path = if run.held { run.points.clone() } else if !varies {
                vec![run.points[0], *run.points.last()?]
            } else { taut(&run.points, NEAR) };
            for (n, &(beat, at)) in path.iter().enumerate() {
                if n + 1 < path.len() || std::ptr::eq(run, runs.iter().rfind(|run| run.points.len() > 1)?) {
                    knots.push(Knot { beat, at, held: run.held && n + 1 < path.len() });
                }
            }
        }
        (knots.len() > 1).then_some(Beats { knots, bars, varies })
    }

    pub fn open(path: &Path) -> Option<Beats> {
        let about = fs::metadata(path).ok()?;
        if about.len() as usize > LONGEST {
            return None;
        }
        Beats::read(&entries(&fs::read(path).ok()?)?)
    }

    pub fn even(first: f64, bpm: f64) -> Option<Beats> {
        if !(20.0..=400.).contains(&bpm) || !first.is_finite() {
            return None;
        }
        let knot = |beat: f64| Knot { beat, at: first + beat * 60. / bpm, held: false };
        Some(Beats { knots: vec![knot(0.), knot(1024.)], bars: vec![(0., 0.)], varies: false })
    }

    pub fn from_knots(values: &[[f64; 2]]) -> Option<Beats> {
        let near = |pair: &[[f64; 2]]| {
            let (beats, time) = (pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]);
            beats > 0. && time > 0. && (20.0..=400.).contains(&(60. * beats / time))
        };
        if !(2..=MOST).contains(&values.len()) || !values.iter().all(|[beat, time]| beat.abs() <= 1_000_000. && time.abs() <= 86400.) || !values.windows(2).all(near) {
            return None;
        }
        let knots = values.iter().map(|&[beat, at]| Knot { beat, at, held: false }).collect();
        Some(Beats { knots, bars: vec![(0., 0.)], varies: values.len() > 2 })
    }

    pub fn knots(&self) -> Vec<[f64; 2]> {
        self.knots.iter().map(|k| [k.beat, k.at]).collect()
    }

    pub fn varies(&self) -> bool {
        self.varies
    }

    fn part(&self, found: usize) -> usize {
        found.clamp(1, self.knots.len() - 1) - 1
    }

    fn part_at(&self, at: f64) -> usize {
        self.part(self.knots.partition_point(|k| k.at <= at))
    }

    fn period(&self, part: usize) -> f64 {
        let (a, b) = (&self.knots[part], &self.knots[part + 1]);
        (b.at - a.at) / (b.beat - a.beat)
    }

    pub fn beat(&self, at: f64) -> f64 {
        let part = self.part_at(at);
        self.knots[part].beat + (at - self.knots[part].at) / self.period(part)
    }

    pub fn time(&self, beat: f64) -> f64 {
        let part = self.part(self.knots.partition_point(|k| k.beat <= beat));
        self.knots[part].at + (beat - self.knots[part].beat) * self.period(part)
    }

    pub fn sure(&self, at: f64) -> bool {
        !self.knots[self.part_at(at)].held
    }

    pub fn covered(&self, from: f64, to: f64) -> bool {
        let a = self.part_at(from.min(to));
        let b = self.part_at(from.max(to));
        self.knots[a..=b].iter().all(|k| !k.held)
    }

    pub fn length(&self, at: f64) -> f64 {
        let mut part = self.part_at(at);
        while self.knots[part].held && part > 0 {
            part -= 1;
        }
        while self.knots[part].held && part + 2 < self.knots.len() {
            part += 1;
        }
        self.period(part)
    }

    pub fn pace(&self, at: f64, reach: f64) -> f64 {
        let (from, to) = (at - reach, at + reach);
        if !(reach > 0.) || self.knots[self.part_at(from)..=self.part_at(to)].iter().any(|k| k.held) {
            return 1. / self.length(at);
        }
        (self.beat(to) - self.beat(from)) / (to - from)
    }

    fn turn(&self, beat: f64) -> f64 {
        let part = self.bars.partition_point(|(from, _)| *from <= beat + 0.5);
        self.bars[part.max(1) - 1].1
    }

    fn whole(&self, beat: f64, step: f64) -> f64 {
        if step >= 4. { beat + self.turn(beat) } else { beat }
    }

    fn within(&self, mut beat: f64, step: f64, end: f64) -> f64 {
        if !(step > 0. && step.is_finite()) { return 0.; }
        let low = self.beat(0.);
        if beat < low { beat += ((low - beat - 1e-9) / step).ceil() * step; }
        let high = self.beat(end);
        if beat >= high { beat -= (((beat - high) / step).floor() + 1.) * step; }
        self.time(beat).max(0.).min(end.max(0.))
    }

    pub fn snap(&self, at: f64, step: f64, end: f64) -> f64 {
        if !self.sure(at) || step <= 0. { return at; }
        let beat = self.beat(at);
        let turn = self.whole(beat, step) - beat;
        let found = self.within(((beat + turn) / step).round() * step - turn, step, end);
        if self.covered(at, found) && (0.0..end).contains(&found) { found.max(0.) } else { at }
    }

    fn like(&self, model: f64, at: f64, step: f64) -> f64 {
        let (own, wanted) = (self.beat(at), self.beat(model));
        own + wrap(self.whole(wanted, step) - self.whole(own, step), step)
    }

    pub fn land(&self, now: f64, target: f64, step: f64, end: f64) -> f64 {
        if !self.sure(now) || !self.sure(target) || step <= 0. { return target; }
        let found = self.within(self.like(now, target, step), step, end);
        if self.covered(target, found) { found } else { target }
    }

    pub fn hold(&self, now: f64, target: f64, step: f64, slack: f64, end: f64) -> f64 {
        if !self.sure(now) || !self.sure(target) || step <= 0. { return 0.; }
        let near = self.like(target, now, step);
        let last = if self.time(near) > now + 1e-9 { near - step } else { near };
        let (since, next) = (now - self.time(last), self.time(last + step));
        if !self.covered(now, next) || since <= slack.clamp(0., ((next - now + since) / 2.).max(0.)) || next >= end { 0. } else { next - now }
    }

    pub fn step(&self, now: f64, beats: f64, end: f64) -> f64 {
        let found = self.within(self.beat(now) + beats, 1., end);
        if self.covered(now, found) { found } else { now }
    }

    pub fn meet(&self, at: f64, lead: &Beats, led: f64, ratio: f64, step: f64) -> f64 {
        if !self.sure(at) || !lead.sure(led) || step <= 0. { return at; }
        let (own, other) = (self.beat(at), lead.beat(led));
        let found = self.time(own + wrap(lead.whole(other, step) * ratio - self.whole(own, step), step));
        if self.covered(at, found) { found } else { at }
    }

    pub fn tangent(&self, at: f64) -> [f64; 2] {
        let (beat, length) = (self.beat(at), self.length(at));
        let bar = self.whole(beat, 4.).rem_euclid(4.);
        [at - bar * length, length]
    }

    pub fn number(&self, beat: f64) -> f64 {
        self.whole(beat.round(), 4.) - (self.bars[0].1 / 4.).ceil() * 4.
    }

    pub fn grid(&self, until: f64) -> Vec<Entry> {
        let end = self.knots[self.knots.len() - 1].at.max(until);
        let mut out = vec![];
        let mut beat = self.beat(0.).ceil();
        while out.len() < MOST {
            let at = self.time(beat);
            if at > end {
                break;
            }
            out.push(Entry { number: self.number(beat).rem_euclid(4.) as u8 + 1, bpm: 60. / self.length(at + 1e-6), at });
            beat += 1.;
        }
        out
    }
}

unsafe fn given<'a>(map: *const Beats) -> Option<&'a Beats> {
    unsafe { map.as_ref() }
}

fn handed(map: Option<Beats>) -> *mut Beats {
    map.map_or(null_mut(), |map| Box::into_raw(Box::new(map)))
}

/// # Safety
/// path holds count bytes.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_open(path: *const u8, count: usize) -> *mut Beats {
    if path.is_null() || count > 4096 {
        return null_mut();
    }
    let bytes = unsafe { std::slice::from_raw_parts(path, count) };
    let found = std::panic::catch_unwind(|| Beats::open(Path::new(std::str::from_utf8(bytes).ok()?)));
    handed(found.ok().flatten())
}

/// # Safety
/// values holds count pairs.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_knots(values: *const f64, count: usize) -> *mut Beats {
    if values.is_null() || count > MOST {
        return null_mut();
    }
    let flat = unsafe { std::slice::from_raw_parts(values, count * 2) };
    handed(Beats::from_knots(&flat.chunks_exact(2).map(|v| [v[0], v[1]]).collect::<Vec<_>>()))
}

#[no_mangle]
pub extern "C" fn nu_beats_even(first: f64, bpm: f64) -> *mut Beats {
    handed(Beats::even(first, bpm))
}

/// # Safety
/// map comes from one of the functions above and is not used again.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_close(map: *mut Beats) {
    if !map.is_null() {
        drop(unsafe { Box::from_raw(map) });
    }
}

/// # Safety
/// Both maps are alive.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_same(map: *const Beats, other: *const Beats) -> bool {
    unsafe { given(map) == given(other) }
}

/// # Safety
/// map is alive.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_varies(map: *const Beats) -> bool {
    unsafe { given(map) }.is_some_and(Beats::varies)
}

macro_rules! asked {
    ($name:ident, $or:expr, |$map:ident $(, $value:ident)*| $body:expr) => {
        /// # Safety
        /// map is alive.
        #[no_mangle]
        pub unsafe extern "C" fn $name(map: *const Beats $(, $value: f64)*) -> f64 {
            match unsafe { given(map) } {
                Some($map) if [$($value),*].iter().all(|v: &f64| v.is_finite()) => $body,
                _ => $or,
            }
        }
    };
}

asked!(nu_beats_covered, 0., |map, from, to| if map.covered(from, to) { 1. } else { 0. });
asked!(nu_beats_sure, 0., |map, at| if map.sure(at) { 1. } else { 0. });
asked!(nu_beats_beat, 0., |map, at| map.beat(at));
asked!(nu_beats_time, 0., |map, beat| map.time(beat));
asked!(nu_beats_length, 0.5, |map, at| map.length(at));
asked!(nu_beats_pace, 2., |map, at, reach| map.pace(at, reach));
asked!(nu_beats_snap, 0., |map, at, step, end| map.snap(at, step, end));
asked!(nu_beats_land, target, |map, now, target, step, end| map.land(now, target, step, end));
asked!(nu_beats_hold, 0., |map, now, target, step, slack, end| map.hold(now, target, step, slack, end));
asked!(nu_beats_step, now, |map, now, beats, end| map.step(now, beats, end));

/// # Safety
/// Both maps are alive.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_meet(map: *const Beats, at: f64, lead: *const Beats, led: f64, ratio: f64, step: f64) -> f64 {
    match unsafe { (given(map), given(lead)) } {
        (Some(map), Some(lead)) if step > 0. => map.meet(at, lead, led, ratio, step),
        _ => at,
    }
}

/// # Safety
/// map is alive and out holds two values.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_tangent(map: *const Beats, at: f64, out: *mut f64) {
    if let Some(map) = unsafe { given(map) } {
        for (n, value) in map.tangent(at).into_iter().enumerate() {
            unsafe { out.add(n).write(value) };
        }
    }
}

/// # Safety
/// map is alive and out holds count pairs of a time and a number, where 0 is a downbeat.
#[no_mangle]
pub unsafe extern "C" fn nu_beats_lines(map: *const Beats, from: f64, to: f64, step: f64, out: *mut f64, count: usize) -> usize {
    let Some(map) = (unsafe { given(map) }) else { return 0 };
    if !(from.is_finite() && to.is_finite() && step >= 1.) {
        return 0;
    }
    let mut beat = map.beat(from).ceil();
    let mut done = 0;
    while done < count {
        let at = map.time(beat);
        if at > to {
            break;
        }
        let number = map.number(beat);
        if map.sure(at) && number.rem_euclid(step) == 0. {
            unsafe {
                out.add(done * 2).write(at);
                out.add(done * 2 + 1).write(number);
            }
            done += 1;
        }
        beat += 1.;
    }
    done
}

#[cfg(test)]
pub mod tests;
