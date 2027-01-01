use super::plan::{Key, Kind, Shape, Steps};
use super::wire::Event;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Finding {
    pub key: Key,
    pub kind: Kind,
    pub steps: Steps,
    pub invert: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Move,
    Right,
    Left,
}

pub struct Session {
    shape: Shape,
    pub stage: Stage,
    runs: BTreeMap<(u8, u8), Vec<u8>>,
    order: Vec<(u8, u8)>,
    picked: Option<((u8, u8), Vec<u8>)>,
    number: [(Option<u8>, Option<u8>); 16],
    since: u64,
}

const RUN: usize = 6;
const PAUSE: f64 = 0.25;

fn moves(run: &[u8]) -> usize {
    run.windows(2).filter(|w| w[0] != w[1]).count()
}

fn wraps(run: &[u8]) -> i32 {
    run.windows(2).map(|w| (i32::from(w[1]) - i32::from(w[0]) + 64).rem_euclid(128) - 64).sum()
}

pub fn sort(right: &[u8], left: &[u8]) -> Option<(Steps, bool)> {
    let one_sided = |run: &[u8], low: bool| run.iter().filter(|v| (**v < 64) == low).count() * 5 >= run.len() * 4;
    let mean = |run: &[u8]| run.iter().map(|v| f64::from(*v)).sum::<f64>() / run.len().max(1) as f64;
    let close = |run: &[u8], to: f64| run.iter().all(|v| (f64::from(*v) - to).abs() <= 24.0) && !run.is_empty();
    let small = |run: &[u8]| run.iter().all(|v| *v > 0 && *v < 64);
    let runs = |run: &[u8]| moves(run) * 2 >= run.len().saturating_sub(1) && wraps(run).unsigned_abs() as usize >= run.len() / 2;
    if close(right, 64.0) && close(left, 64.0) && (one_sided(right, false) != one_sided(left, false)) && !(runs(right) && runs(left)) {
        return Some((Steps::Offset, mean(right) < 64.0));
    }
    for (up, down, invert) in [(right, left, false), (left, right, true)] {
        if small(up) && down.iter().all(|v| *v > 64) && !down.is_empty() {
            return Some((if mean(down) >= 96.0 { Steps::Twos } else { Steps::Sign }, invert));
        }
    }
    (runs(right) && runs(left) && (wraps(right) > 0) != (wraps(left) > 0)).then(|| (Steps::Position, wraps(right) < 0))
}

impl Session {
    pub fn new(shape: Shape) -> Self {
        let stage = if matches!(shape, Shape::Step | Shape::Jog) { Stage::Right } else { Stage::Move };
        Self { shape, stage, runs: BTreeMap::new(), order: vec![], picked: None, number: [(None, None); 16], since: 0 }
    }

    fn pair(&self, at: (u8, u8)) -> Option<(u8, u8)> {
        let run = &self.runs[&at];
        let mates = self.runs.iter().filter(|(key, other)| key.0 == at.0 && key.1 != at.1 && other.len().abs_diff(run.len()) <= 1);
        let mates: Vec<_> = mates.filter(|(key, other)| {
            key.1.abs_diff(at.1) == 32 || {
                let turns = |a: (u8, u8), b: (u8, u8)| self.order.windows(2).filter(|w| w[0] == a && w[1] == b).count();
                other.len() >= RUN - 1 && turns(at, **key) + turns(**key, at) >= self.order.len() * 4 / 5
            }
        }).map(|(key, _)| *key).collect();
        let [mate] = mates[..] else { return None };
        let rough = |key| self.runs[&key].windows(2).map(|w| u32::from(w[0].abs_diff(w[1]))).sum::<u32>();
        let first = self.order.iter().find(|key| **key == at || **key == mate).copied()?;
        let (high, low) = match mate.1.abs_diff(at.1) == 32 && at.1.min(mate.1) < 32 {
            true => (at.1.min(mate.1), at.1.max(mate.1)),
            false if rough(at) == rough(mate) => if first == at { (at.1, mate.1) } else { (mate.1, at.1) },
            false => if rough(at) < rough(mate) { (at.1, mate.1) } else { (mate.1, at.1) },
        };
        Some((high, low))
    }

    pub fn feed(&mut self, event: &Event, skip: impl Fn(Key) -> bool) -> Option<Finding> {
        let channel = event.status & 15;
        let button = |key| Some(Finding { key, kind: Kind::Button, steps: Steps::Twos, invert: false });
        let knob = |key| Some(Finding { key, kind: Kind::Knob, steps: Steps::Twos, invert: false });
        match (event.status & 0xf0, self.shape) {
            (0x90, Shape::Button | Shape::Step) if event.b > 0 => {
                let key = Key::Note(channel, event.a);
                if skip(key) { None } else { button(key) }
            }
            (0xe0, Shape::Knob) => {
                let at = (channel | 0x80, 0);
                let run = self.runs.entry(at).or_default();
                run.push(event.b);
                if run.len() >= RUN { knob(Key::Bend(channel)) } else { None }
            }
            (0xb0, shape) => {
                let at = (channel, event.a);
                let number = &mut self.number[channel as usize];
                match event.a {
                    99 => number.0 = Some(event.b),
                    98 => number.1 = Some(event.b),
                    _ => {}
                }
                if matches!(event.a, 98..=101) {
                    return None;
                }
                if let (6 | 38, (Some(high), Some(low)), Shape::Knob) = (event.a, *number, shape) {
                    let run = self.runs.entry(at).or_default();
                    run.push(event.b);
                    return if run.len() >= RUN { knob(Key::Nrpn(channel, u16::from(high) << 7 | u16::from(low))) } else { None };
                }
                if skip(Key::Cc(at.0, at.1)) {
                    return None;
                }
                match shape {
                    Shape::Button => {
                        let run = self.runs.entry(at).or_default();
                        run.push(event.b);
                        (run.len() >= 2 && run.ends_with(&[127, 0])).then(|| button(Key::Cc(at.0, at.1))).flatten()
                    }
                    Shape::Knob => {
                        self.order.push(at);
                        let run = self.runs.entry(at).or_default();
                        run.push(event.b);
                        if run.len() < RUN {
                            return None;
                        }
                        let still = run.iter().all(|v| *v == run[0]);
                        if let Some((high, low)) = self.pair(at) {
                            return knob(Key::Fine(channel, high, low));
                        }
                        let run = &self.runs[&at];
                        if still || self.runs.iter().any(|(key, other)| *key != at && key.0 == at.0 && other.len() + 1 >= run.len()) && run.len() < RUN * 2 {
                            return None;
                        }
                        knob(Key::Cc(channel, event.a))
                    }
                    Shape::Step | Shape::Jog => self.turn(at, event),
                }
            }
            _ => None,
        }
    }

    fn turn(&mut self, at: (u8, u8), event: &Event) -> Option<Finding> {
        let need = if self.shape == Shape::Jog { RUN * 2 } else { 4 };
        let pause = std::mem::replace(&mut self.since, event.time);
        match &self.picked {
            None => {
                let run = self.runs.entry(at).or_default();
                run.push(event.b);
                if run.len() >= need {
                    self.picked = Some((at, std::mem::take(run)));
                    self.runs.clear();
                    self.stage = Stage::Left;
                }
                None
            }
            Some((key, right)) if *key == at => {
                let run = self.runs.entry(at).or_default();
                let gap = super::port::seconds(event.time.saturating_sub(pause)) >= PAUSE;
                if run.is_empty() && !gap && same_way(right, event.b) {
                    return None;
                }
                run.push(event.b);
                if run.len() < need {
                    return None;
                }
                let tail = run[run.len() - need..].to_vec();
                let (steps, invert) = sort(right, &tail)?;
                let kind = if self.shape == Shape::Jog { Kind::Jog } else { Kind::Encoder };
                Some(Finding { key: Key::Cc(at.0, at.1), kind, steps, invert })
            }
            _ => None,
        }
    }
}

fn same_way(right: &[u8], value: u8) -> bool {
    if moves(right) * 2 >= right.len().saturating_sub(1) && right.len() > 1 && !right.iter().all(|v| (*v < 64) == (right[0] < 64)) {
        return true;
    }
    right.contains(&value) || right.iter().all(|v| (*v < 64) == (value < 64)) && right.iter().any(|v| v.abs_diff(value) < 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn teach(shape: Shape, bytes: &[[u8; 3]]) -> Option<Finding> {
        let mut session = Session::new(shape);
        bytes.iter().enumerate().find_map(|(n, &[status, a, b])| session.feed(&Event { time: n as u64, port: 1, status, a, b }, |_| false))
    }

    fn cc(number: u8, values: impl IntoIterator<Item = u8>) -> Vec<[u8; 3]> {
        values.into_iter().map(|v| [0xb0, number, v]).collect()
    }

    #[test]
    fn buttons() {
        assert_eq!(teach(Shape::Button, &[[0xb0, 7, 3], [0x92, 11, 127]]).unwrap().key, Key::Note(2, 11));
        assert_eq!(teach(Shape::Button, &cc(9, [127, 0])).unwrap().key, Key::Cc(0, 9));
        assert!(teach(Shape::Button, &cc(9, 0..127)).is_none());
        assert_eq!(teach(Shape::Step, &[[0x90, 4, 1]]).unwrap().kind, Kind::Button);
        let mut session = Session::new(Shape::Button);
        let shift = |key| key == Key::Note(0, 63);
        assert!(session.feed(&Event { status: 0x90, a: 63, b: 127, ..Event::default() }, shift).is_none());
        assert!(session.feed(&Event { status: 0x90, a: 11, b: 127, ..Event::default() }, shift).is_some());
    }

    #[test]
    fn knobs_in_every_width() {
        assert_eq!(teach(Shape::Knob, &cc(19, 10..40)).unwrap().key, Key::Cc(0, 19));
        let pair = |high, low| (0..30u16).flat_map(|n| [[0xb0, high, (n * 40 >> 7) as u8 + 60], [0xb0, low, (n * 40 & 127) as u8]]).collect::<Vec<_>>();
        assert_eq!(teach(Shape::Knob, &pair(0, 32)).unwrap().key, Key::Fine(0, 0, 32));
        assert_eq!(teach(Shape::Knob, &pair(31, 75)).unwrap().key, Key::Fine(0, 31, 75));
        let nrpn: Vec<_> = (0..20).flat_map(|n| [[0xb1, 99, 2], [0xb1, 98, 44], [0xb1, 6, n], [0xb1, 38, 0]]).collect();
        assert_eq!(teach(Shape::Knob, &nrpn).unwrap().key, Key::Nrpn(1, 300));
        assert_eq!(teach(Shape::Knob, &(0..20).map(|n| [0xe3, 0, n]).collect::<Vec<_>>()).unwrap().key, Key::Bend(3));
    }

    #[test]
    fn encoders_tell_their_form() {
        let two = |right: &[u8], left: &[u8]| {
            let list = right.iter().chain(left).cycle().take(right.len() + left.len()).copied();
            teach(Shape::Step, &cc(5, list)).map(|f| (f.steps, f.invert))
        };
        assert_eq!(two(&[1, 1, 2, 1], &[127, 126, 127, 127]), Some((Steps::Twos, false)));
        assert_eq!(two(&[127, 127, 126, 127], &[1, 1, 1, 2]), Some((Steps::Twos, true)));
        assert_eq!(two(&[1, 1, 2, 1], &[65, 65, 66, 65]), Some((Steps::Sign, false)));
        assert_eq!(two(&[65, 65, 66, 65], &[63, 62, 63, 63]), Some((Steps::Offset, false)));
        assert_eq!(two(&[1, 1, 1, 1, 1, 1, 1, 1], &[127, 127, 127, 127]), Some((Steps::Twos, false)));
        assert_eq!(sort(&[10, 11, 12, 13], &[12, 11, 10, 9]), Some((Steps::Position, false)));
        assert_eq!(sort(&[125, 126, 127, 0, 1], &[0, 127, 126, 125]), Some((Steps::Position, false)));
        assert_eq!(sort(&[1, 1, 1, 1], &[1, 1, 1, 1]), None);
    }
}
