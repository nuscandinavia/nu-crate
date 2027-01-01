use super::paint::*;
use super::scene::{Now, Stage, LIST, REAL, STEMS, TINTS};
use super::song::LOOP;

pub const READY: f64 = STEMS + 11.;
pub const JOIN: f64 = STEMS + 12.4;
pub const NAMES: [&str; 4] = ["Vocals", "Inst", "Bass", "Drums"];
pub const BEAT: f64 = 72.;
pub const TITLE: &str = "Stems";
pub const MADE: &str = "Made on this Mac.";
pub const ABSENT: &str = "Not part of this build.";
const NEST: [f32; 4] = [0.4, 0.52, 0.8, 1.];
const ROW: f64 = 118.;
const HALF: f64 = 50.;
const EDGE: f64 = 12.;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stems {
    pub on: bool,
    pub ask: bool,
    pub theirs: bool,
    pub absent: bool,
}

impl Stems {
    pub fn made(&self) -> &'static str {
        if self.absent { ABSENT } else { MADE }
    }
    pub fn say(&self) -> String {
        let state = match (self.ask || self.absent, self.on, self.theirs) {
            (true, _, _) => "Stems.",
            (_, true, true) => "Stems are on, as in Rekordbox.",
            (_, true, _) => "Stems are on.",
            _ => "Stems are off.",
        };
        format!("{state} Vocals, instruments, bass and drums. {}", self.made())
    }
}

pub fn whole(parts: &[Vec<[f32; 3]>; 4]) -> Vec<[f32; 3]> {
    (0..parts[0].len())
        .map(|i| {
            let (mut sum, mut top) = ([0f32; 3], 0f32);
            for (part, nest) in parts.iter().zip(NEST) {
                let bands = part[i].map(|v| v * nest);
                top = top.max(bands.iter().sum());
                sum = std::array::from_fn(|k| sum[k] + bands[k]);
            }
            let fit = top / sum.iter().sum::<f32>().max(1e-6);
            sum.map(|v| v * fit)
        })
        .collect()
}

pub fn level(part: usize, t: f64) -> f64 {
    let out = |from: f64| hit(seg(t, from, 0.9)) * (1. - hit(seg(t, 10., 0.7)));
    match part {
        0 => 1.,
        1 => 1. - out(8.),
        2 => 1. - out(8.).max(0.55 * out(6.6)),
        _ => 1. - out(5.2),
    }
}

impl Stage {
    pub fn stems(&mut self, b: f64, now: Now) {
        if self.song.is_none() || self.look.parts[0].is_empty() {
            return;
        }
        let t = b - STEMS;
        let (u, pitch, thick, cy) = (self.look.u, self.look.pitch, self.look.thick, self.look.cy);
        let grow = glide(seg(t, -0.5, 2.1));
        let (mut left, mut wide, mut mid, mut tall) = (self.look.left(), self.look.wide(), cy, self.look.tall);
        if grow < 1. {
            let board = std::mem::take(&mut self.board);
            let scene = board.scene(now.live);
            self.board = board;
            let four = glide(scene.four * 1.6);
            let ([y, h], _) = self.deck_box(false, four);
            (left, wide) = (lerp(self.look.deck_left(false), left, grow), lerp(self.look.deck_wide(), wide, grow));
            (mid, tall) = (lerp(y + h / 2., mid, grow), lerp(h / 2., tall, grow));
            let deck = &scene.decks[0];
            self.lane(left, wide, mid, tall, deck.at, deck, 1. - glide(seg(t, 0., 1.2)), four);
        }
        let face = text((14. * u).max(12.), 500);
        let inset = (self.names(face) + 12. * u + EDGE - left).max(0.) * grow * (1. - glide(seg(b, JOIN, 1.7)));
        (left, wide) = (left + inset, wide - 2. * inset);
        let shown = glide(seg(t, 0.1, 1.3));
        let apart = glide(seg(t, 1.9, 1.9)) * (1. - glide(seg(b, JOIN + 0.1, 1.7)));
        let still = 1. - glide(seg(b, JOIN + 2., 1.1));
        let center = left + wide / 2.;
        let row = |n: usize| (n as f64 - 1.5) * ROW * u;
        let reach = lerp(tall, 1.5 * ROW * u + HALF * u, apart) + 14. * u;
        let named: [f64; 4] = std::array::from_fn(|n| glide(seg(t, 2.8 + 0.18 * n as f64, 1.)) * (1. - glide(seg(b, JOIN - 0.4, 0.8))));
        for (n, alpha) in named.into_iter().enumerate() {
            self.pen.rule(left, mid + row(n), wide, fade(INK, 0.2 * alpha));
        }
        self.pen.rule(left, mid, wide, fade(INK, 0.55 * (1. - still) * (1. - seg(b, LIST - 0.6, 0.8))));

        let count = self.look.parts[0].len() as i64;
        let each = count as f64 / (LOOP * 4) as f64;
        let at = now.live * each;
        let edge = 26. * u;
        let flash = self.lit.map_or(0., |from| pulse(now.live, from, 1.1));
        let levels: [f64; 4] = std::array::from_fn(|n| level(n, t));
        let far = wide / 2. / pitch;
        for j in ((at - far).floor() as i64)..=((at + far).ceil() as i64) {
            let x = center + (j as f64 - at) * pitch;
            let (a, z) = (x.max(left), (x + thick).min(left + wide));
            if z <= a {
                continue;
            }
            let away = ((x - center).abs() / (wide / 2.)).min(1.);
            let k = glide(seg(t, 1.8 + 0.6 * away, 1.7)) * (1. - glide(seg(b, JOIN + 0.5 * (1. - away), 1.5)));
            let rest = 1. - glide(seg(b, JOIN + 1.7 + 0.3 * away, 1.1));
            let soft = ((a - left).min(left + wide - z) / edge).clamp(0., 1.);
            let past = (center - x) / u;
            let glow = if past >= 0. { (-past / 40.).exp() } else { 0. };
            let (slot, apart) = (j.rem_euclid(count) as usize, glide(k * 3.));
            let shine = (glow * 0.6).max(flash * 0.7);
            let bands = self.look.whole[slot].map(|v| v as f64 * rest);
            self.tri(a, mid, bands, tall, z - a, REAL.map(|ink| mix(ink, gray(1.), shine)), shown * soft * (1. - apart));
            let mut bars: [(f64, usize); 4] = std::array::from_fn(|n| {
                let size = lerp(NEST[n] as f64 * tall, HALF * u, k);
                (self.look.parts[n][slot].iter().sum::<f32>() as f64 * size, n)
            });
            bars.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, n) in bars {
                let bands = self.look.parts[n][slot].map(|v| v as f64 * rest);
                let (y, size) = (mid + row(n) * k, lerp(NEST[n] as f64 * tall, HALF * u, k));
                let (own, alpha, inks) = (levels[n], shown * soft * apart, TINTS[(n == 0) as usize]);
                if own < 0.995 {
                    self.tri(a, y, bands, size, z - a, inks.map(|ink| mix(BLACK, ink, 0.4)), alpha);
                }
                if own > 0.01 {
                    self.tri(a, y, bands.map(|v| v * own), size, z - a, inks.map(|ink| mix(ink, gray(1.), shine)), alpha);
                }
            }
        }

        let beat = pitch * each;
        let first = ((at - far) / each).ceil() as i64;
        for n in first..=((at + far) / each).floor() as i64 {
            let x = center + (n as f64 * each - at) * pitch;
            let down = n.rem_euclid(4) == 0;
            let long = if down { 9. } else { 5. } * u;
            let soft = ((x - left).min(left + wide - x) / beat).clamp(0., 1.);
            for y in [mid - reach, mid + reach - long] {
                self.pen.stem(x, y, long, if down { 1.5 * u } else { 1. }, fade(INK, shown * still * soft * if down { 0.7 } else { 0.35 }));
            }
        }
        self.pen.rect(center - 2.6 * u, mid - reach, 5.2 * u, reach * 2., fade(BLACK, shown * still));
        self.pen.rect(center - 1.2 * u, mid - reach, 2.4 * u, reach * 2., fade(INK, shown * still));

        let at = left - self.names(face) - 12. * u;
        for (n, name) in NAMES.into_iter().enumerate() {
            let base = mid + row(n) + 0.355 * face.size;
            let ink = TINTS[(n == 0) as usize][1];
            self.square(at, base, face, mix(BLACK, ink, lerp(0.45, 1., levels[n])), named[n]);
            self.pen.word(name, face, at + 1.15 * face.size, base, 0., fade(gray(lerp(0.42, 0.96, levels[n]) as f32), named[n]));
        }
    }
    fn names(&mut self, face: Type) -> f64 {
        1.15 * face.size + NAMES.into_iter().map(|name| self.pen.wide(name, face)).fold(0., f64::max)
    }
}
