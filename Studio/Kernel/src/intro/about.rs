use super::mark::{letter, spread, wide, Blade, CAP, STEM};
use super::paint::{lerp, seg};

const LINE_GAP: f64 = 108. / 588.;
const TALL: f64 = 560. / 588.;
const GRID: f64 = 147.;
const SHARE: f64 = 0.3;
const MARGIN: f64 = 24.;
const BEND: f64 = 0.552_284_7;

const TRAVEL: usize = 0;
const DARK: usize = 1;
const JOINS: usize = 2;
const FOLDS: usize = 3;
const LINE: usize = 7;
const NOTE: usize = 8;
const COUNT: usize = 9;

type Moves = [(f64, f64, fn(f64) -> f64); COUNT];
const OPENING: Moves = [
    (0., 0.48, settle),
    (0., 0.18, soften),
    (0., 0.10, soften),
    (0.09, 0.30, settle),
    (0.125, 0.30, settle),
    (0.16, 0.30, settle),
    (0.195, 0.30, settle),
    (0.28, 0.16, soften),
    (0.38, 0.06, even),
];
const CLOSING: Moves = [
    (0., 0.34, settle),
    (0.08, 0.20, soften),
    (0.22, 0.10, soften),
    (0.06, 0.16, settle),
    (0.04, 0.16, settle),
    (0.02, 0.16, settle),
    (0., 0.16, settle),
    (0., 0.05, even),
    (0., 0.05, even),
];

fn settle(x: f64) -> f64 {
    1. - (1. - x).powi(6) * (1. + 6. * x)
}
fn soften(x: f64) -> f64 {
    1. - (1. - x) * (1. - x)
}
fn even(x: f64) -> f64 {
    x
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Room {
    pub wide: f64,
    pub high: f64,
    pub scale: f64,
    pub ratio: f64,
    pub home: [f64; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub dark: f64,
    pub note: f64,
    pub shown: f64,
    pub line: [f64; 3],
    pub mark: [f64; 4],
    pub margin: f64,
    pub count: u64,
}

#[derive(Default)]
pub struct About {
    now: [f64; COUNT],
    from: [f64; COUNT],
    clock: f64,
    open: bool,
    path: Vec<[f64; 7]>,
}

impl About {
    pub fn turn(&mut self, open: bool) {
        if self.open != open {
            (self.open, self.from, self.clock) = (open, self.now, 0.);
        }
    }
    pub fn tick(&mut self, seconds: f64) -> bool {
        self.clock += seconds.clamp(0., 10.);
        let (moves, goal) = if self.open { (&OPENING, 1.) } else { (&CLOSING, 0.) };
        let mut moving = false;
        for (n, (wait, long, ease)) in moves.iter().enumerate() {
            let x = seg(self.clock, *wait, *long);
            self.now[n] = if x >= 1. { goal } else { lerp(self.from[n], goal, ease(x)) };
            moving |= self.now[n] != goal;
        }
        moving
    }

    pub fn frame(&mut self, room: &Room) -> Frame {
        let scale = if room.scale > 0. { room.scale } else { 1. };
        let px = |v: f64| (v * scale).round() / scale;
        let fit = (room.high * SHARE).min(room.wide * 0.4) * scale / GRID;
        let side = GRID * fit.round().clamp(scale.ceil(), (440. * scale / GRID).floor().max(scale.ceil())) / scale;
        let (tall, gap) = (side * TALL, side * LINE_GAP);
        let cap = if room.ratio > 0. { side / room.ratio } else { 0. };
        let top = px((room.high - tall - gap - cap) / 2.);
        let left = px((room.wide - side) / 2.);
        let (cx, cy) = (left + side / 2., top + tall / 2.);
        let line = [left, px(top + tall + gap), side];

        let full = side * letter(1.) / wide(1.);
        let home = if room.home[2] > 0. { room.home } else { [cx, cy, full] };
        let go = self.now[TRAVEL];
        let (x, y, unit) = (lerp(home[0], cx, go), lerp(home[1], cy, go), lerp(home[2], full, go));
        let size = lerp(side / full * home[2], side, go);
        let sleeves = spread(x, size);
        let blades: [Blade; 4] = std::array::from_fn(|n| {
            let axis = [-16., -3.5, 3.5, 16.][n] * unit + x;
            let stem = Blade { from: axis - STEM / 2. * unit, to: axis + STEM / 2. * unit, left: CAP / 2. * unit, right: CAP / 2. * unit };
            stem.turn(sleeves[n], self.now[FOLDS + n])
        });
        self.path.clear();
        self.draw(&blades, y, unit);
        let shown = self.now[LINE];
        Frame { dark: self.now[DARK], note: self.now[NOTE], shown, line, mark: [left, top, side, tall], margin: MARGIN, count: self.path.len() as u64 }
    }

    fn poly(&mut self, points: &[[f64; 2]]) {
        for (n, p) in points.iter().enumerate() {
            self.to(if n == 0 { 0. } else { 1. }, *p);
        }
        self.path.push([3., 0., 0., 0., 0., 0., 0.]);
    }
    fn to(&mut self, kind: f64, [x, y]: [f64; 2]) {
        self.path.push([kind, x, y, 0., 0., 0., 0.]);
    }
    fn bend(&mut self, a: [f64; 2], b: [f64; 2], c: [f64; 2]) {
        self.path.push([2., a[0], a[1], b[0], b[1], c[0], c[1]]);
    }

    fn draw(&mut self, blades: &[Blade; 4], cy: f64, unit: f64) {
        let join = 1. - self.now[JOINS];
        let bowl = if self.now[FOLDS + 2] > 0. || self.now[FOLDS + 3] > 0. { 0. } else { join };
        for b in &blades[..if bowl > 0. { 2 } else { 4 }] {
            self.poly(&[[b.from, cy - b.left], [b.to, cy - b.right], [b.to, cy + b.right], [b.from, cy + b.left]]);
        }
        if join > 0. {
            self.strike(blades[0], blades[1], cy, unit, 1. - join);
        }
        if bowl > 0. {
            self.bowl(blades[2], blades[3], cy, unit, bowl);
        }
    }
    fn strike(&mut self, l: Blade, r: Blade, cy: f64, unit: f64, from: f64) {
        let cap = CAP / 2. * unit;
        let step = (r.from - l.to) / 7.;
        if step <= 0. {
            return;
        }
        let slope = 11. * unit / (6.5 * step);
        let (high, low) = (l.to + 0.5 * step, r.from - 0.5 * step);
        let (a, z) = (lerp(l.to, r.from, from), r.from);
        let above = |x: f64| cy - cap + ((x - high) * slope).max(0.);
        let below = |x: f64| cy + cap + ((x - low) * slope).min(0.);
        let mut points = vec![[a, above(a)]];
        if a < high {
            points.push([high, above(high)]);
        }
        points.extend([[z, above(z)], [z, below(z)]]);
        if a < low {
            points.push([low, below(low)]);
        }
        points.push([a, below(a)]);
        self.poly(&points);
    }
    fn bowl(&mut self, l: Blade, r: Blade, cy: f64, unit: f64, k: f64) {
        let (top, foot) = (cy - l.left, cy + l.left + 0.5 * k * unit);
        let floor = foot - 5.25 * k * unit;
        let (across, deep) = ((r.from - l.to) / 2. * k, 3.75 * k * unit);
        let round = (r.to - l.from) / 2. * k;
        self.to(0., [l.from, top]);
        self.to(1., [l.to, top]);
        self.to(1., [l.to, floor - deep]);
        self.bend([l.to, floor - deep + deep * BEND], [l.to + across - across * BEND, floor], [l.to + across, floor]);
        self.to(1., [r.from - across, floor]);
        self.bend([r.from - across + across * BEND, floor], [r.from, floor - deep + deep * BEND], [r.from, floor - deep]);
        self.to(1., [r.from, top]);
        self.to(1., [r.to, top]);
        self.to(1., [r.to, foot - round]);
        self.bend([r.to, foot - round + round * BEND], [r.to - round + round * BEND, foot], [r.to - round, foot]);
        self.to(1., [l.from + round, foot]);
        self.bend([l.from + round - round * BEND, foot], [l.from, foot - round + round * BEND], [l.from, foot - round]);
        self.path.push([3., 0., 0., 0., 0., 0., 0.]);
    }
}

#[no_mangle]
pub extern "C" fn nu_about_open() -> *mut About {
    Box::into_raw(Box::default())
}
#[no_mangle]
pub unsafe extern "C" fn nu_about_close(about: *mut About) {
    if !about.is_null() {
        drop(Box::from_raw(about));
    }
}
#[no_mangle]
pub unsafe extern "C" fn nu_about_turn(about: *mut About, open: bool) {
    if let Some(about) = about.as_mut() {
        about.turn(open);
    }
}
#[no_mangle]
pub unsafe extern "C" fn nu_about_tick(about: *mut About, seconds: f64) -> bool {
    about.as_mut().is_some_and(|about| about.tick(seconds))
}
#[no_mangle]
pub unsafe extern "C" fn nu_about_frame(about: *mut About, room: *const Room, frame: *mut Frame) -> *const f64 {
    let (Some(about), Some(room), Some(frame)) = (about.as_mut(), room.as_ref(), frame.as_mut()) else { return std::ptr::null() };
    *frame = about.frame(room);
    about.path.as_ptr().cast()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: [f64; 3] = [106.75, 29.75, 1.];
    fn room(wide: f64, high: f64, scale: f64) -> Room {
        Room { wide, high, scale, ratio: 15., home: HOME }
    }
    fn stand(open: bool, seconds: f64) -> About {
        let mut about = About::default();
        about.turn(true);
        about.tick(if open { seconds } else { 1. });
        if !open {
            about.turn(false);
            about.tick(seconds);
        }
        about
    }
    fn bounds(path: &[[f64; 7]]) -> [f64; 4] {
        path.iter().filter(|p| p[0] < 3.).fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| {
            let at = if p[0] == 2. { [p[5], p[6]] } else { [p[1], p[2]] };
            [b[0].min(at[0]), b[1].min(at[1]), b[2].max(at[0]), b[3].max(at[1])]
        })
    }
    fn close(a: &[f64], b: &[f64], by: f64) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
    }

    #[test]
    fn it_leaves_from_the_letters_in_the_header() {
        let mut about = About::default();
        let frame = about.frame(&room(1480., 946., 2.));
        assert_eq!((frame.dark, frame.shown, frame.note), (0., 0., 0.));
        assert!(close(&bounds(&about.path), &[88., 20.25, 125.5, 39.75], 1e-9), "{:?}", bounds(&about.path));
        assert!(!about.tick(1.));
    }
    #[test]
    fn it_lands_on_whole_pixels_in_the_middle() {
        for (wide, high) in [(1120., 560.), (1120., 730.), (1480., 946.), (1728., 1117.), (3008., 1632.), (480., 360.)] {
            for scale in [1., 2.] {
                let mut about = stand(true, 1.);
                let frame = about.frame(&room(wide, high, scale));
                let [left, top, side, tall] = frame.mark;
                assert_eq!((frame.dark, frame.shown, frame.note), (1., 1., 1.));
                assert!(close(&bounds(&about.path), &[left, top, left + side, top + tall], 1e-6), "{wide} {high} {scale}");
                for p in about.path.iter().filter(|p| p[0] < 2.) {
                    assert!((p[1] * scale - (p[1] * scale).round()).abs() < 1e-6, "{wide} {high} {scale} {p:?}");
                }
                let foot = frame.line[1] + side / 15.;
                assert!((left + side / 2. - wide / 2.).abs() <= 1. && ((top + foot) / 2. - high / 2.).abs() <= 1., "{frame:?}");
                assert!(side >= 147. && side <= 440. && foot + 2. * MARGIN < high, "{wide} {high} {side}");
            }
        }
    }
    #[test]
    fn it_moves_one_way_and_ends_in_time() {
        let view = room(1480., 946., 2.);
        for open in [true, false] {
            let (mut last, mut about) = (if open { 0. } else { 1. }, stand(open, 0.));
            let mut steps = 0;
            loop {
                let moving = about.tick(1. / 120.);
                let go = about.now[TRAVEL];
                assert!(if open { go >= last } else { go <= last });
                assert!(about.now.iter().all(|v| (0. ..=1.).contains(v)));
                about.frame(&view);
                last = go;
                steps += 1;
                if !moving {
                    break;
                }
            }
            assert!(steps <= if open { 61 } else { 42 }, "{open} {steps}");
        }
    }
    #[test]
    fn a_change_of_mind_never_jumps() {
        let view = room(1480., 946., 2.);
        for at in 0..60 {
            for open in [true, false] {
                let mut about = stand(open, at as f64 / 120.);
                let before = about.frame(&view);
                let path = about.path.clone();
                about.turn(!open);
                about.tick(0.);
                assert_eq!(before, about.frame(&view));
                assert_eq!(path, about.path);
                let mut known = bounds(&path);
                let mut kinds = path.len();
                while about.tick(1. / 240.) {
                    about.frame(&view);
                    let next = bounds(&about.path);
                    assert!(close(&known, &next, 40.), "{at} {open} {known:?} {next:?}");
                    if kinds != about.path.len() {
                        assert!(about.now[JOINS] > 0.9 || about.path.len() > 20, "{at} {open} {:?}", about.now);
                    }
                    (known, kinds) = (next, about.path.len());
                }
                about.frame(&view);
                assert_eq!(about.now, [if open { 0. } else { 1. }; COUNT]);
            }
        }
    }
    #[test]
    fn without_a_header_it_unfolds_where_it_stands() {
        let view = Room { home: [0.; 3], ..room(480., 360., 2.) };
        let mut about = About::default();
        let mark = about.frame(&view).mark;
        let [left, top, right, foot] = bounds(&about.path);
        assert!(((left + right) / 2. - 240.).abs() < 1. && right - left <= mark[2] && right - left > mark[2] * 0.9, "{left} {right} {mark:?}");
        assert!(top > mark[1] && foot < mark[1] + mark[3]);
    }
}
