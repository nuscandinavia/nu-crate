use super::paint::*;
use super::scene::{Stage, LIST, START};

pub const SWEEP: f64 = 8.;
const JOIN: f64 = START + 2.;
const TURN: f64 = 1.25;
const FOLD: f64 = SWEEP - 3. - TURN;
const SIZE: f64 = 128. / 280.;
const SLEEVES: [[f64; 3]; 4] = [[-294., 101., 173.], [-134., 208., 280.], [26., 104., 176.], [186., 124., 196.]];
const SLEEVE: f64 = 108.;
pub const STEM: f64 = 5.5;
pub const CAP: f64 = 19.;
const AXIS: f64 = 240. * SIZE;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blade {
    pub from: f64,
    pub to: f64,
    pub left: f64,
    pub right: f64,
}
impl Blade {
    pub fn holds(&self, x: f64) -> bool {
        x >= self.from && x < self.to
    }
    pub fn half(&self, x: f64) -> f64 {
        lerp(self.left, self.right, (x - self.from) / (self.to - self.from).max(1e-9))
    }
    pub fn turn(self, to: Blade, k: f64) -> Blade {
        if k > 1. - 1e-9 {
            return to;
        }
        Blade { from: lerp(self.from, to.from, k), to: lerp(self.to, to.to, k), left: lerp(self.left, to.left, k), right: lerp(self.right, to.right, k) }
    }
    fn tall(self, k: f64) -> Blade {
        Blade { left: self.left * k, right: self.right * k, ..self }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub blades: [Blade; 4],
    pub strike: [f64; 2],
    pub bowl: f64,
}

pub fn wide(u: f64) -> f64 {
    (SLEEVES[3][0] + SLEEVE - SLEEVES[0][0]) * SIZE * u
}
pub fn letter(u: f64) -> f64 {
    AXIS * u / 16.
}
pub fn spread(cx: f64, side: f64) -> [Blade; 4] {
    let s = side / wide(1. / SIZE);
    SLEEVES.map(|[x, left, right]| Blade { from: cx + x * s, to: cx + (x + SLEEVE) * s, left: left * s, right: right * s })
}
pub fn sleeves(pen: &Pen, cx: f64, u: f64) -> [Blade; 4] {
    let s = SIZE * u;
    SLEEVES.map(|[x, left, right]| Blade { from: pen.px(cx + x * s), to: pen.px(cx + (x + SLEEVE) * s), left: left * s, right: right * s })
}
pub fn stems(pen: &Pen, cx: f64, u: f64) -> [Blade; 4] {
    let s = letter(u);
    let half = pen.px(CAP / 2. * s);
    let width = pen.px(STEM * s);
    [-16., -3.5, 3.5, 16.].map(|axis: f64| {
        let edge = pen.px(axis.abs() * s + width / 2.);
        let from = if axis < 0. { cx - edge } else { cx + edge - width };
        Blade { from, to: from + width, left: half, right: half }
    })
}
pub fn pose(pen: &Pen, cx: f64, u: f64, b: f64) -> Pose {
    let (stems, sleeves) = (stems(pen, cx, u), sleeves(pen, cx, u));
    let blades = std::array::from_fn(|n| {
        let at = n as f64;
        stems[n].tall(hit(seg(b, START + at / 2., 1.))).turn(sleeves[n], glide(seg(b, FOLD + at, TURN)))
    });
    Pose {
        blades,
        strike: [glide(seg(b, 3., 1.)), hit(seg(b, JOIN, 1.))],
        bowl: hit(seg(b, JOIN + 0.5, 1.)) * (1. - glide(seg(b, 4.5, 1.))),
    }
}

impl Pen {
    pub fn slant(&mut self, x: f64, y: f64, w: f64, h: f64, left: [f64; 2], right: [f64; 2], fill: Ink) -> &mut Quad {
        let quad = self.add(SLANT, x, y, w, h, fill);
        quad.cut = [left[0], left[1], right[0], right[1]].map(|v| v as f32);
        quad
    }
    pub fn blade(&mut self, blade: Blade, cy: f64, from: f64, fill: Ink) {
        let x = blade.from.max(from);
        let (l, r) = (blade.half(x), blade.right);
        let tall = l.max(r);
        if blade.to > x && tall * self.scale >= 0.1 {
            self.slant(x, cy - tall - 1., blade.to - x, tall * 2. + 2., [cy - l, cy + l], [cy - r, cy + r], fill);
        }
    }
    fn strike(&mut self, blades: &[Blade; 4], cy: f64, [from, to]: [f64; 2], fill: Ink) {
        let (l, r) = (blades[0], blades[1]);
        let cap = r.left;
        let (sx, sy) = ((r.from - l.to) / 7., 2. * cap / CAP);
        let (a, z) = (lerp(l.to, r.from, from), lerp(l.to, r.from, to));
        let slope = 11. * sy / (6.5 * sx);
        let top = |x: f64| cy - cap + (x - l.to - 0.5 * sx) * slope;
        let low = |x: f64| cy + cap + (x - r.from + 0.5 * sx) * slope;
        if z > a {
            self.slant(a, cy - cap, z - a, cap * 2., [top(a), low(a)], [top(z), low(z)], fill);
        }
    }
    fn bowl(&mut self, blades: &[Blade; 4], cy: f64, k: f64, fill: Ink) {
        let (l, r) = (blades[2], blades[3]);
        let s = 2. * l.left / CAP;
        let (top, foot) = (cy - l.left, cy + l.left + 0.5 * k * s);
        let (radius, inner) = ((r.to - l.from) / 2., (r.from - l.to) / 2.);
        let quad = self.add(BOWL, l.from, top, r.to - l.from, foot - top, fill);
        quad.shape[0] = (radius * k) as f32;
        quad.cut = [l.to - l.from, foot - top - 5.25 * k * s, inner * k, 3.75 * k * s].map(|v| v as f32);
    }
}

impl Stage {
    pub fn sign(&mut self, pose: &Pose, from: f64) {
        let cy = self.look.cy;
        let joined = pose.bowl > 0.;
        for blade in &pose.blades[..if joined { 2 } else { 4 }] {
            self.pen.blade(*blade, cy, from, INK);
        }
        if joined {
            self.pen.bowl(&pose.blades, cy, pose.bowl, INK);
        }
        if pose.strike[1] > 0. && pose.strike[0] < 1. {
            self.pen.strike(&pose.blades, cy, pose.strike, INK);
        }
    }
    pub fn closing(&mut self, b: f64) {
        let (cx, cy, u) = (self.look.cx, self.look.cy, self.look.u);
        let bottom = self.list_top() - 36. * u;
        let height = 280. * SIZE;
        let u = ((bottom - cy) / height).clamp(0.3 * u, 0.62 * u).min(bottom / (2. * height));
        if u <= 0. {
            return;
        }
        let fold = glide(seg(b, LIST - 0.2, 2.));
        let cy = lerp(cy, cy.min(bottom - height * u), fold);
        let half = lerp(self.look.wide(), wide(u), fold) / 2.;
        let shown = seg(b, LIST - 0.6, 0.8) * (1. - glide(seg(b, LIST + 2.6, 1.4)));
        let rule = self.pen.rule(cx - half, cy, half * 2., fade(INK, 0.5 * shown));
        rule.area[1] -= rule.area[3] / 2.;
        for (n, blade) in sleeves(&self.pen, cx, u).into_iter().enumerate() {
            self.pen.blade(blade.tall(hit(seg(b, LIST + 1.8 + n as f64 / 2., 1.4))), cy, f64::MIN, INK);
        }
    }
}
