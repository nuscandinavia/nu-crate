use super::assist::{self, Assist};
use super::auto::Auto;
use super::board::{Board, Call, Deck};
use super::mark::{self, Blade, SWEEP};
use super::ortho;
use super::paint::*;
use super::song::{self, Song, BARS, CUES, LOOP, MEMORY};
use super::stems::{self, Stems};
use std::sync::Arc;

pub const TEMPO: f64 = song::BPM / 60.;
pub const START: f64 = -4.;
pub const IMPORTED: &str = "Rekordbox settings";
pub const UNTOUCHED: &str = "Nothing changed in Rekordbox.";
pub const TAGLINE: &str = "Made in Scandinavia.";
pub const LEGEND: [(Ink, &str); 2] = [(PINK, "Vocals"), (BLUE, "Inst.")];
pub const ADD: &str = "Drop in music files or folders.";
pub const SCAN: f64 = 46.;
pub const NEAR: f64 = 55.;
pub const DROPS: f64 = 68.;
pub const COUNT: f64 = 77.;
pub const COLOR: f64 = 92.;
pub const PADS: f64 = 101.;
pub const SPLIT: f64 = 111.;
pub const JUMPS: f64 = 123.;
pub const SHIFT: f64 = 133.;
pub const TRY: f64 = 143.;
pub const STEMS: f64 = 157.;
pub const ASSIST: f64 = 173.;
pub const LIST: f64 = 187.;
pub const END: f64 = 194.;
pub const STEPS: [f64; 16] = [START, 16., SCAN - 1., NEAR, DROPS, COUNT, COLOR, PADS, SPLIT, JUMPS, SHIFT, TRY, STEMS, ASSIST, LIST, END];
const EDGE: f64 = 16.;
const CLEAR: f64 = 34.;
const PUSH: f64 = 40.;
const WARM: f64 = 6.;
const RIPE: f64 = 40.2;
const DIM: f64 = 0.42;
const REST: f64 = 0.62;
const NEAR_FROM: f64 = 40.;
const NEAR_BARS: f64 = 4.;
const TONES: [Ink; 3] = [gray(0.38), gray(0.68), gray(1.)];
const LANE_BEAT: f64 = 32.;
pub const REAL: [Ink; 3] = [[0.078, 0.42, 0.96, 1.], [1., 0.541, 0.129, 1.], [0.851, 0.882, 0.925, 1.]];
pub const TINTS: [[Ink; 3]; 2] = [
    [[0.09, 0.17, 0.52, 1.], [0.188, 0.353, 1., 1.], [0.78, 0.84, 1., 1.]],
    [[0.50, 0.07, 0.32, 1.], [1., 0.18, 0.66, 1.], [1., 0.84, 0.94, 1.]],
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Found {
    #[default]
    Reading,
    Ready,
    Empty,
    Missing,
    Failed,
}

#[derive(Clone, Default)]
pub struct Facts {
    pub found: Found,
    pub songs: u64,
    pub playlists: u64,
    pub whole: u64,
    pub covers: usize,
    pub waves: Vec<Arc<Vec<[f32; 3]>>>,
    pub settings: Vec<(String, String)>,
    pub rules: Vec<[f64; 4]>,
    pub spare: f64,
    pub title: String,
    pub help: String,
    pub own: bool,
    pub stems: Stems,
    pub assist: Assist,
    pub auto: Auto,
}
impl Facts {
    pub fn last(&self) -> (String, String) {
        self.auto.close(self.done())
    }
    fn done(&self) -> (String, String) {
        let sub = match self.found {
            Found::Failed => "Next try is automatic.",
            Found::Missing if !self.help.is_empty() => &format!("{} {}", spoken(&self.title), self.help),
            Found::Missing | Found::Empty => ADD,
            Found::Reading => "Rekordbox is still loading.",
            _ => "",
        };
        ("Setup complete".into(), sub.into())
    }
    pub fn gone(&self) -> (String, String) {
        let title = if self.title.is_empty() { "No Rekordbox library" } else { &self.title };
        let help = if self.help.is_empty() { ADD } else { &self.help };
        (title.into(), help.into())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct View {
    pub w: f64,
    pub h: f64,
    pub scale: f64,
}

#[derive(Default)]
pub struct Look {
    pub view: View,
    pub u: f64,
    pub cx: f64,
    pub cy: f64,
    pub cap: f64,
    pub pitch: f64,
    pub thick: f64,
    pub side: i32,
    pub reach: i32,
    pub tall: f64,
    over: Vec<[f32; 3]>,
    near: Vec<[f32; 3]>,
    lane: Vec<[f32; 3]>,
    step: f64,
    pub parts: [Vec<[f32; 3]>; 4],
    pub whole: Vec<[f32; 3]>,
    pub gap: f64,
    heard: bool,
}

impl Look {
    fn make(view: View, song: Option<&Song>) -> Self {
        let u = (view.w / 1480.).min(view.h / 946.).clamp(0.74, 2.2);
        let px = |v: f64| (v * view.scale).round() / view.scale;
        let pitch = px((4. * u).max(3.));
        let thick = px(pitch * 0.6);
        let margin = (90. * u).max(view.w * 0.06);
        let side = ((view.w / 2. - margin).min(850. * u) / pitch) as i32;
        let count = (side * 2 + 1) as usize;
        let mut look = Look {
            view, u, pitch, thick, side,
            cx: px(view.w / 2.),
            cy: px(view.h * 0.40),
            cap: view.h * 0.735,
            reach: (view.w / 2. / pitch) as i32 + 2,
            tall: 128. * u,
            gap: 26. * u,
            heard: song.is_some(),
            ..Look::default()
        };
        if let Some(song) = song {
            look.over = song.columns(0., BARS as f64, count);
            look.near = song.columns(NEAR_FROM, NEAR_FROM + NEAR_BARS, count);
            let count = (BARS as f64 * 4. * LANE_BEAT * u / pitch).round();
            look.step = BARS as f64 / count;
            look.lane = song.columns(0., BARS as f64, count as usize);
            let count = (LOOP as f64 * 4. * stems::BEAT * u / pitch).round() as usize;
            look.parts = std::array::from_fn(|n| song.part(n, count));
            look.whole = stems::whole(&look.parts);
        }
        look
    }
    fn half_count(&self) -> usize {
        (((self.side as f64 + 0.5) * self.pitch - self.gap / 2.) / self.pitch) as usize
    }
    pub fn left(&self) -> f64 {
        self.cx - (self.side as f64 + 0.5) * self.pitch
    }
    pub fn wide(&self) -> f64 {
        (self.side * 2 + 1) as f64 * self.pitch
    }
    pub fn at(&self, bar: f64) -> f64 {
        self.left() + self.wide() * bar / BARS as f64
    }
    pub fn deck_wide(&self) -> f64 {
        self.half_count() as f64 * self.pitch
    }
    pub fn deck_left(&self, right: bool) -> f64 {
        if right { self.left() + self.wide() - self.deck_wide() } else { self.left() }
    }
    pub fn deck_at(&self, right: bool, bar: f64) -> f64 {
        self.deck_left(right) + self.deck_wide() * bar / BARS as f64
    }
    pub fn columns(&self) -> usize {
        self.over.len()
    }
    pub fn sound(&self, index: usize) -> [f64; 3] {
        Self::value(&self.over, index)
    }
    fn value(list: &[[f32; 3]], index: usize) -> [f64; 3] {
        list.get(index).map_or([0.; 3], |v| v.map(|x| x as f64))
    }
}

#[derive(Default)]
pub struct Stage {
    pub pen: Pen,
    pub facts: Facts,
    pub board: Board,
    pub song: Option<Arc<Song>>,
    pub look: Look,
    pub said: Option<(String, String, f64)>,
    pub lit: Option<f64>,
    pub turned: Option<(f64, String, String)>,
    pub long: f64,
    pub room: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Now {
    pub beat: f64,
    pub live: f64,
    pub leave: f64,
    pub tried: bool,
}

fn section(bar: f64) -> (usize, usize) {
    let mut from = 0;
    for &at in &MEMORY {
        if (at as f64) <= bar + 1e-6 {
            from = at;
        } else {
            return (from, at);
        }
    }
    (from, BARS)
}
pub fn pink(bar: f64) -> bool {
    song::voiced(section(bar).0)
}
fn memory_ink(bar: usize, lit: f64) -> Ink {
    mix(if pink(bar as f64) { PINK } else { MEMORY_BLUE }, gray(1.), lit)
}
pub fn letter(slot: char) -> &'static str {
    ["A", "B", "C", "D", "E", "F", "G", "H"][(slot as u8 - b'A') as usize]
}
pub fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    out
}
pub fn many(count: u64, one: &str, more: &str) -> String {
    format!("{} {}", grouped(count), if count == 1 { one } else { more })
}

pub fn spoken(name: &str) -> String {
    if name.ends_with('.') { name.into() } else { format!("{name}.") }
}

impl Stage {
    pub fn frame(&mut self, view: View, now: Now) {
        self.pen.quads.clear();
        if view != self.look.view || self.look.heard != self.song.is_some() {
            if view != self.look.view {
                self.pen.clear();
            }
            (self.pen.scale, self.pen.unit) = (view.scale, 1.);
            self.look = Look::make(view, self.song.as_deref());
            self.pen.unit = self.look.u;
            self.measure(now.beat);
        }
        let b = now.beat;
        if now.leave > 0. {
            self.pen.rect(0., 0., view.w, view.h, BLACK);
        }
        if b < 18. {
            self.opening(b);
        }
        if (14. ..46.).contains(&b) {
            self.crates(b);
        }
        if (43. ..SPLIT + 4.).contains(&b) {
            self.song_scene(b);
        }
        if (SPLIT - WARM..SPLIT).contains(&b) {
            self.warm((b - SPLIT) / WARM + 1.);
        }
        if (PADS..STEMS + 3.).contains(&b) {
            self.keys(b, now);
        }
        if (STEMS - 0.5..LIST + 1.).contains(&b) {
            self.stems(b, now);
        }
        if (ASSIST..LIST).contains(&b) {
            self.assist(b, now);
        }
        if b >= LIST - 1. {
            self.list(b, now);
        }
        self.captions(b, now);
        self.timeline(b, now);
        if now.leave > 0. {
            self.leaving(b, now.leave);
        }
    }

    fn warm(&mut self, part: f64) {
        let (keys, faces) = (&self.board.keys, (icon(15. * self.look.u), text((11. * self.look.u).max(9.5), 500)));
        let each = keys.len().div_ceil(40).max(1);
        for use_ in keys.iter().skip((part * 40.) as usize * each).take(each).flat_map(|k| &k.uses).filter(|u| !u.icon.is_empty()) {
            self.pen.glyph(&use_.icon, faces.0);
            if !use_.short.is_empty() {
                self.pen.glyph(&use_.short, faces.1);
            }
        }
    }
    pub fn tri(&mut self, x: f64, cy: f64, value: [f64; 3], tall: f64, thick: f64, inks: [Ink; 3], alpha: f64) {
        let [low, mid, high] = value.map(|v| v * tall);
        let top = low + mid + high;
        let fit = if top > tall { tall / top } else { 1. };
        for (size, ink) in [(top, inks[0]), (mid + high, inks[1]), (high, inks[2])] {
            let half = (size * fit).max(0.);
            if half * self.pen.scale >= 0.35 {
                self.pen.rect(x, cy - half, thick, half * 2., fade(ink, alpha));
            }
        }
    }
    fn head(&mut self, x: f64, cy: f64, half: f64, alpha: f64) {
        let u = self.look.u;
        self.pen.rect(x - 2.4 * u, cy - half, 4.8 * u, half * 2., fade(BLACK, alpha));
        self.pen.rect(x - 1.1 * u, cy - half, 2.2 * u, half * 2., fade(INK, alpha));
        self.pen.rect(x - 4.5 * u, cy + half - 3. * u, 9. * u, 3. * u, fade(INK, alpha));
    }

    fn opening(&mut self, b: f64) {
        let (cx, cy, u, pitch, thick, reach, w) = (self.look.cx, self.look.cy, self.look.u, self.look.pitch, self.look.thick, self.look.reach, self.look.view.w);
        let ahead = w * (b - SWEEP) / 8.;
        let pose = mark::pose(&self.pen, cx, u, b);
        self.sign(&pose, if b < SWEEP { f64::MIN } else { ahead });
        if b < SWEEP {
            return;
        }
        for i in -reach..=reach {
            let x = cx + i as f64 * pitch - thick / 2.;
            let mid = x + thick / 2.;
            let age = b - SWEEP - 8. * mid / w;
            if age <= 0. {
                continue;
            }
            let from = pose.blades.iter().find(|blade| blade.holds(mid));
            let k = from.map_or(hit(age / 2.2), |_| glide(age / 1.7));
            let value = self.crate_value(0, i) * self.look.tall;
            let alpha = if b > 14. { 1. - self.tinted(b, i) } else { 1. };
            if alpha <= 0. {
                continue;
            }
            let least = 0.5 / self.pen.scale;
            let ink = fade(gray((0.62 + 0.34 * (-age / 1.4).exp()) as f32), alpha);
            let (lo, hi) = (x, x + thick);
            let (start, end) = from.map_or((lo, hi), |m| (lo.max(m.from), hi.min(m.to)));
            let half = |x: f64| lerp(from.map_or(0., |m| m.half(x)), value, k).max(least);
            self.pen.blade(Blade { from: lerp(start, lo, k), to: lerp(end, hi, k), left: half(start), right: half(end) }, cy, f64::MIN, ink);
        }
        if ahead < w + 10. {
            self.head(ahead, cy, self.look.tall + 8. * u, seg(b, SWEEP, 0.3));
        }
    }

    fn crate_value(&self, song: usize, i: i32) -> f64 {
        self.crate_bands(song, i).iter().sum()
    }
    fn crate_bands(&self, song: usize, i: i32) -> [f64; 3] {
        let fit = |v: [f32; 3]| {
            let sum = (v[0] + v[1] + v[2]).max(1.);
            v.map(|part| (part / sum) as f64)
        };
        let along = (i + self.look.reach) as f64 / (self.look.reach * 2 + 1) as f64;
        let waves = &self.facts.waves;
        if let Some(wave) = waves.get(song).filter(|w| !w.is_empty()) {
            return fit(wave[((along.clamp(0., 0.9999)) * wave.len() as f64) as usize]);
        }
        let Some(own) = &self.song else { return [0.06, 0.03, 0.01] };
        let from = (song * 37 % 5) as f64 * 11.;
        let bar = from + along * (BARS as f64 - 1. - from - (song * 13 % 4) as f64 * 9.);
        let at = song::start(bar) / song::BIN;
        let loud = |v: &[f32; 3]| v[0] + v[1] + v[2];
        fit(own.bins[at.min(own.bins.len() - 9)..].iter().take(8).fold([0.; 3], |a, v| if loud(v) > loud(&a) { *v } else { a }))
    }
    fn tinted(&self, b: f64, i: i32) -> f64 {
        glide(seg(b, 14.2 + 2.4 * i.abs() as f64 / self.look.reach as f64, 1.4))
    }

    fn turning(b: f64) -> f64 {
        let step = |x: f64, len: f64| x.floor() + hit((x - x.floor()) * len);
        if b < 18. {
            0.
        } else if b < 34. {
            step((b - 18.) / 2., 1.5)
        } else if b < 36. {
            8. + step(b - 34., 1.2)
        } else {
            10. + 12. * glide(seg(b, 36., 5.))
        }
    }

    fn crates(&mut self, b: f64) {
        let (cx, cy, u, pitch, thick, reach, side) = (self.look.cx, self.look.cy, self.look.u, self.look.pitch, self.look.thick, self.look.reach, self.look.side);
        let open = hit(seg(b, 16., 2.5)) * (1. - glide(seg(b, 40., 1.6)));
        let q = Self::turning(b);
        let big = 330. * u;
        let grow = big * open;
        let near = q.round();
        let place = |e: f64| cx + pitch * e + grow * (1.1 * e).tanh();
        let rim = 5. * u;
        let covers = self.facts.covers;
        let stride = (covers as f64 * 0.618).round().max(1.) as i64;
        let stride = (stride..stride + 40).find(|k| covers < 2 || gcd(*k, covers as i64) == 1).unwrap_or(1);
        let song = |j: i64| (j * stride).rem_euclid(covers.max(1) as i64) as usize;
        let (now, was, turn) = (q.floor() as i64, q.floor() as i64, q - q.floor());
        let mut order: Vec<i64> = ((near as i64 - reach as i64)..=(near as i64 + reach as i64)).collect();
        order.sort_by(|a, b| (*b as f64 - q).abs().total_cmp(&(*a as f64 - q).abs()));
        for j in order {
            let d = j as f64 - q;
            let (l, r) = (place(d - 0.5), place(d + 0.5));
            if r < -4. || l > self.look.view.w + 4. {
                continue;
            }
            let i = d.round() as i32;
            let value = lerp(self.crate_value(song(was), i), self.crate_value(song(now + 1), i), turn) * self.look.tall;
            let close = open / (1. + (d.abs() / 2.7).powi(6));
            let edge = d.abs() / reach as f64;
            let inside = i.abs() <= side;
            let fall = if inside { 0. } else { glide(seg(b, RIPE + 2. - edge, 1.)) };
            let half = lerp(value * (1. - fall), big / 2., close).max(0.5 / self.pen.scale);
            let wide = r - l;
            let space = lerp(pitch - thick, 5. * u, ((wide - pitch) / (24. * u)).clamp(0., 1.));
            let (x, w) = if wide < pitch * 1.6 { (self.pen.px(l + space / 2.), thick) } else { (l + space / 2., wide - space) };
            let tint = self.tinted(b, i);
            let fold = ((wide - pitch) / (40. * u)).clamp(0., 1.);
            let turned = RIPE + 1.3 * (1. - edge);
            let ripe = hit(seg(b, turned, 0.5)) * (1. - fold);
            if ripe >= 1. {
            } else if covers > 0 {
                let quad = self.pen.cover(x, cy - half, w, half * 2., song(j), tint, lerp(0.22, 0., fold), 0.);
                quad.round(rim * fold).edge(fade(INK, 0.14 * fold * tint), 1.);
            } else if fold > 0.02 {
                self.pen.rect(x, cy - half, w, half * 2., fade(gray(0.62), tint * (1. - fold)));
                self.pen.rect(x, cy - half, w, half * 2., BLACK).round(rim * fold).edge(fade(INK, tint * (0.25 + 0.35 * close)), 1.);
            } else {
                self.pen.rect(x, cy - half, w, half * 2., fade(gray(0.62), tint));
            }
            if ripe > 0. {
                let settle = glide(seg(b, RIPE + 2.6 + 0.7 * edge, 1.3));
                let (last, next) = (self.crate_bands(song(was), i), self.crate_bands(song(now + 1), i));
                let mut bands: [f64; 3] = std::array::from_fn(|c| lerp(last[c], next[c], turn) * (1. - fall));
                if inside {
                    let next = Look::value(&self.look.over, (i + side) as usize);
                    bands = std::array::from_fn(|c| lerp(bands[c], next[c] * REST, settle));
                }
                let shine = pulse(b, turned, 0.8);
                let inks = TONES.map(|ink| mix(mix(ink, BLACK, (1. - DIM) * settle), gray(1.), shine));
                self.tri(cx + i as f64 * pitch - thick / 2., cy, bands, self.look.tall, thick, inks, ripe);
            }
        }
    }

    fn song_scene(&mut self, b: f64) {
        if b >= SPLIT {
            self.landing(b);
            return;
        }
        let (cx, cy, u, pitch, thick, side) = (self.look.cx, self.look.cy, self.look.u, self.look.pitch, self.look.thick, self.look.side);
        let (left, wide, tall) = (self.look.left(), self.look.wide(), self.look.tall);
        let away = 1. - glide(seg(b, SPLIT, 1.2));
        let shrink = glide(seg(b, 44., 1.6));
        self.pen.rule(left, cy, wide, fade(INK, 0.3 * shrink * away));
        let scan = seg(b, SCAN, 8.);
        let ahead = left + wide * scan;
        let to_near = |i: i32| glide(seg(b, NEAR + 0.9 * i.abs() as f64 / side as f64, 1.1)) * (1. - glide(seg(b, DROPS - 2. + 0.9 * i.abs() as f64 / side as f64, 1.1)));
        let running = (b - (NEAR + 6.)) * 4.;
        let color_to = left + wide * seg(b, COLOR + 1., 6.);
        for i in -side..=side {
            let n = (i + side) as usize;
            let x = cx + i as f64 * pitch - thick / 2.;
            let mid = x + thick / 2.;
            let bar = (n as f64 + 0.5) / (2 * side + 1) as f64 * BARS as f64;
            let age = b - (SCAN + 8. * (n as f64 + 0.5) / (2 * side + 1) as f64);
            if age <= 0. && b < SCAN {
                continue;
            }
            let lit = hit(age / 0.7);
            let k = to_near(i);
            let (far, close) = (Look::value(&self.look.over, n), Look::value(&self.look.near, n));
            let rise = lerp(REST, 1., hit(age / 1.6));
            let value: [f64; 3] = std::array::from_fn(|c| lerp(far[c], close[c] * 1.12, k) * rise);
            let shine = if age > 0. { (-age / 1.3).exp() } else { 0. };
            let mut inks = TONES.map(|ink| mix(mix(BLACK, ink, lerp(DIM, 1., lit)), gray(1.), shine));
            if k > 0.5 && running > 0. {
                let beat = n as f64 / (2 * side + 1) as f64 * 16.;
                let lit = if beat.floor() <= running.floor() { (-(running - beat.floor()) / 1.6).exp() } else { 0. };
                inks = inks.map(|ink| mix(ink, gray(1.), lit * 0.75 * k));
            }
            let mut dim = 1.;
            if b > DROPS && b < PADS {
                let quiet = glide(seg(b, DROPS, 1.5)) * (1. - glide(seg(b, COLOR, 1.5)));
                let mut lit = 0f64;
                for (from, to, when) in [(40., 72., DROPS + 3.), (104., 136., DROPS + 5.)] {
                    let edge = from + (to - from) * hit(seg(b, when, 3.));
                    if bar >= from && bar < edge {
                        lit = 1.;
                        inks = inks.map(|ink| mix(ink, gray(1.), pulse(b, when, 0.9) * 0.8));
                    }
                }
                dim = lerp(1., lerp(0.42, 1., lit), quiet);
            }
            if b > COLOR && mid <= color_to {
                let since = b - (COLOR + 1. + 6. * (mid - left) / wide);
                let tint = TINTS[pink(bar) as usize].map(|ink| mix(ink, gray(1.), (-since / 0.8).exp() * 0.8));
                inks = std::array::from_fn(|c| mix(inks[c], tint[c], since * 2.));
            }
            self.tri(x, cy, value, tall, thick, inks, dim);
        }
        if scan > 0. && scan < 1. {
            self.head(ahead, cy, tall + 8. * u, seg(b, SCAN, 0.3));
            let seconds = (scan * BARS as f64 * 240. / song::BPM) as u64;
            let stamp = format!("{}:{:02}", seconds / 60, seconds % 60);
            self.pen.count(&stamp, text((12.5 * u).max(10.5), 500), ahead.clamp(left + 14. * u, left + wide - 14. * u), cy - tall - 18. * u, 0.5, fade(gray(0.75), seg(b, SCAN, 0.5)));
        }
        self.beats(b);
        if b > DROPS {
            self.landing(b);
        }
    }
    fn beats(&mut self, b: f64) {
        let on = glide(seg(b, NEAR + 1., 1.)) * (1. - seg(b, DROPS - 2., 0.7));
        if on <= 0. && !(b > NEAR - 0.2 && b < DROPS + 1.) {
            return;
        }
        let (cy, u) = (self.look.cy, self.look.u);
        let (left, wide, tall) = (self.look.left(), self.look.wide(), self.look.tall * 1.12);
        let lens = glide(seg(b, NEAR - 0.2, 1.6)) * (1. - glide(seg(b, DROPS - 2., 1.6)));
        let shown = seg(b, NEAR - 0.2, 0.4) * (1. - seg(b, DROPS - 0.6, 1.2));
        let (from, to) = (self.look.at(NEAR_FROM), self.look.at(NEAR_FROM + NEAR_BARS));
        let (l, r) = (lerp(from, left, lens), lerp(to, left + wide, lens));
        let top = cy - tall - 16. * u;
        self.pen.rule(l, top, r - l, fade(INK, 0.9 * shown));
        for x in [l, r] {
            self.pen.stem(x, top, 7. * u, 1., fade(INK, 0.9 * shown));
        }
        if on <= 0. {
            return;
        }
        let hits = [NEAR + 2., NEAR + 3., NEAR + 4., NEAR + 5.];
        let levels = [1., 0.42, 0.14, 0.035, 0.];
        let mut off = levels[0];
        for (n, at) in hits.iter().enumerate() {
            off = lerp(off, levels[n + 1], hit(seg(b, *at, 1.)));
        }
        let lock = hits[3];
        let flash = pulse(b, lock, 1.1);
        let running = (b - (NEAR + 6.)) * 4.;
        for n in 0..=16 {
            let grid = n as f64 / 16.;
            let bent = 0.5 + (grid - 0.5) * (1. + 0.075 * off) + 0.022 * off;
            let x = left + wide * bent;
            if x < left - 1. || x > left + wide + 1. {
                continue;
            }
            let down = n % 4 == 0;
            let grow = if down { hit(seg(b, lock, 1.2)) } else { 0. };
            let tick = lerp(12. * u, tall + 2., grow);
            let lit = if running >= n as f64 && b < DROPS - 2. { (-(running - n as f64) / 1.8).exp() } else { 0. };
            let ink = fade(INK, on * (0.42 + 0.3 * grow + 0.5 * flash + 0.5 * lit));
            let thick = if down { 1.5 * u } else { 1. };
            if down && grow > 0. {
                self.pen.stem(x, cy - tick, tick * 2., thick + 2. * u, fade(BLACK, 0.8 * on * grow));
                self.pen.stem(x, cy - tick, tick * 2., thick, ink);
            }
            for y in [cy - tall - 2. * u, cy + tall + 2. * u - 12. * u] {
                self.pen.stem(x, y, 12. * u, thick, ink);
            }
            if down && n < 16 {
                self.pen.word(["1", "2", "3", "4"][n / 4], text(12.5 * u, 500), x + 7. * u, cy + tall + 20. * u, 0., fade(gray(0.75), on * grow));
            }
        }
        let bpm = 174. - 5.62 * off;
        let bright = lerp(0.62, 0.96, hit(seg(b, lock, 0.8))) as f32;
        let face = brand(46. * u);
        let base = cy - tall - 44. * u;
        let whole = self.pen.count(&format!("{bpm:.2}"), face, self.look.cx, base, 0.5, fade(gray(bright), on));
        self.pen.word("BPM", text(13. * u, 600), self.look.cx + whole / 2. + 10. * u, base, 0., fade(gray(0.59), on));
    }

    fn landed(slot: char) -> f64 {
        match slot {
            'C' => DROPS + 3.,
            'E' => DROPS + 5.,
            'B' => COUNT + 3.,
            'A' => COUNT + 5.,
            'D' => COUNT + 7.,
            'F' => COUNT + 9.,
            _ => COUNT + 11.,
        }
    }

    fn landing(&mut self, b: f64) {
        let (cy, u, tall) = (self.look.cy, self.look.u, self.look.tall);
        let gone = 1. - glide(seg(b, SPLIT, 1.));
        let side = 18. * u;
        let top = cy - tall - side - 8. * u;
        let foot = cy + tall + 4. * u;
        for (base, slot) in [('C', 'B'), ('B', 'A'), ('E', 'D'), ('D', 'F')] {
            let bar = |c: char| CUES.iter().find(|q| q.0 == c).unwrap().1 as f64;
            let (from, to, land) = (bar(base), bar(slot), Self::landed(slot));
            let k = glide(seg(b, land - 2., 1.9));
            if k <= 0. {
                continue;
            }
            let (right, left) = (self.look.at(from), self.look.at(lerp(from, to, k)));
            let fresh = 1. - glide(seg(b, land + 0.4, 2.));
            self.pen.rect(left, cy - tall, right - left, tall * 2., fade(INK, 0.17 * fresh * gone));
            let rest = lerp(0.5, 1., fresh) * gone * (1. - glide(seg(b, COLOR - 0.6, 1.)));
            let ruler = top + side / 2.;
            let middle = (left + right) / 2.;
            let bars = (16. * k).round() as u64;
            let room = 15. * u;
            let ends = side / 2. + 5. * u;
            if right - left > (room + ends) * 2. {
                self.pen.rule(left + if k < 1. { 0. } else { ends }, ruler, middle - room - left - if k < 1. { 0. } else { ends }, fade(gray(0.75), rest));
                self.pen.rule(middle + room, ruler, right - ends - middle - room, fade(gray(0.75), rest));
            }
            self.pen.count(&bars.to_string(), text(13. * u, 600), middle, ruler + 4.6 * u, 0.5, fade(INK, rest * seg(k, 0.2, 0.2)));
            for n in 1..16 {
                if n as f64 / 16. <= k {
                    let x = self.look.at(from - n as f64);
                    self.pen.stem(x, foot, 5. * u, 1., fade(gray(0.75), fresh * gone));
                }
            }
        }
        for (n, &at) in MEMORY.iter().enumerate() {
            let k = hit(seg(b, COUNT + 11. + 0.25 * n as f64, 1.));
            if k <= 0. {
                continue;
            }
            let x = self.look.at(at as f64);
            let tone = self.cue_ink(b, at as f64);
            self.pen.mark(x, foot + (1. - k) * 6. * u + 2. * u, 10. * u, fade(tone, k * gone));
            if CUES.iter().all(|q| q.1 != at) {
                self.pen.stem(x, cy - tall, tall * 2., 1. * u + 2., fade(BLACK, 0.7 * k * gone));
                self.pen.stem(x, cy - tall, tall * 2., 1. * u, fade(tone, 0.75 * k * gone));
            }
        }
        for (slot, bar) in CUES {
            if b >= SPLIT {
                break;
            }
            let land = Self::landed(slot);
            let k = hit(seg(b, land, 1.));
            if k <= 0. {
                continue;
            }
            let x = self.pen.px(self.look.at(bar as f64));
            let tone = self.cue_ink(b, bar as f64);
            let glow = pulse(b, land, 0.8);
            let long = (foot - top - side) * k;
            self.pen.stem(x, top + side, long, 4.5 * u, fade(BLACK, gone));
            self.pen.stem(x, top + side, long, (1.6 + 2. * glow) * u, fade(tone, gone));
            if b < PADS + 1. {
                self.badge(x, top, side, letter(slot), tone, k * gone);
            } else {
                self.badge(x, top, side, letter(slot), tone, gone);
            }
        }
    }
    pub fn badge(&mut self, x: f64, y: f64, side: f64, slot: &str, ink: Ink, alpha: f64) {
        let left = self.pen.px(x - side / 2.);
        self.pen.rect(left, y, side, side, fade(ink, alpha));
        self.pen.word(slot, text(side * 0.76, 700), left + side / 2., y + side * 0.775, 0.5, fade(BLACK, alpha));
    }
    fn cue_ink(&self, b: f64, bar: f64) -> Ink {
        let since = b - (COLOR + 1. + 6. * bar / BARS as f64);
        let own = if pink(bar) { PINK } else { BLUE };
        mix(mix(INK, own, since * 2.), gray(1.), pulse(since, 0., 0.7) * 0.5)
    }

    pub fn deck_box(&self, second: bool, four: f64) -> ([f64; 2], [f64; 2]) {
        let u = self.look.u;
        let top = self.keys_top() - 262. * u;
        let (lane, strip) = (lerp(132., 58., four) * u, lerp(58., 30., four) * u);
        let row = if second { 122. * u } else { 0. };
        let y = top + row;
        ([y, lane], [y + lane + lerp(28., 17., four) * u, strip])
    }
    fn keys_top(&self) -> f64 {
        self.look.view.h * 0.40 - 38. * self.look.u
    }
    pub fn key_place(&self, side: usize, spot: ortho::Spot) -> [f64; 4] {
        let u = self.look.u;
        [self.look.deck_left(side == 1) + spot.left, self.keys_top() + spot.row as f64 * 55. * u, spot.wide, 50. * u]
    }
    pub fn key_area(&self, index: usize) -> [f64; 4] {
        let spots = ortho::spots(&self.board.keys, self.board.split, self.look.deck_wide(), 5. * self.look.u);
        spots[index].map_or([0.; 4], |spot| self.key_place(self.board.keys[index].side, spot))
    }
    fn pad_area(&self, n: usize) -> [f64; 4] {
        let u = self.look.u;
        let (wide, gap, tall) = (84. * u, 8. * u, 50. * u);
        let whole = 8. * wide + 7. * gap;
        [self.look.cx - whole / 2. + n as f64 * (wide + gap), self.look.cy + self.look.tall + 42. * u, wide, tall]
    }

    fn keys(&mut self, b: f64, now: Now) {
        let u = self.look.u;
        let gone = 1. - glide(seg(b, STEMS - 0.5, 1.4));
        let side = 18. * u;
        let slots = ["A", "B", "C", "D", "E", "F", "G", "H"];
        let drop = |n: usize| glide(seg(b, PADS + 0.4 + 0.5 * n as f64, 1.2));
        let turn = glide(seg(b, SPLIT, 1.8));
        let done = b >= SPLIT + 2.4;
        if !done {
            let mut cards: Vec<(bool, [f64; 4], usize, Ink)> = Vec::new();
            for (n, slot) in slots.iter().enumerate() {
                let k = drop(n);
                if k <= 0. {
                    continue;
                }
                let pad = self.pad_area(n);
                let cue = CUES.iter().find(|q| letter(q.0) == *slot);
                let ink = cue.map_or(gray(0.59), |q| if pink(q.1 as f64) { PINK } else { BLUE });
                let from = cue.map_or(pad, |q| [self.look.at(q.1 as f64) - side / 2., self.look.cy + self.look.tall - side, side, side]);
                let at: [f64; 4] = std::array::from_fn(|c| lerp(from[c], pad[c], k));
                let slow = glide(seg(b, SPLIT + 0.7, 1.7));
                let targets: Vec<usize> = (0..self.board.keys.len()).filter(|&i| self.board.keys[i].uses[0].badge == *slot && turn > 0.).collect();
                if targets.is_empty() {
                    self.pad(at, slot, ink, k * (1. - turn * 1.6).max(0.), cue.is_none(), pulse(b, PADS + 1.5 + 0.5 * n as f64, 0.7));
                }
                for i in targets {
                    let to = self.key_area(i);
                    let right = self.board.keys[i].side == 1;
                    let turn = if right { slow } else { turn };
                    let area: [f64; 4] = std::array::from_fn(|c| lerp(at[c], to[c], turn));
                    cards.push((right, area, n, ink));
                }
            }
            cards.sort_by_key(|c| (!c.0, if c.0 { c.2 } else { 9 - c.2 }));
            for (_, area, n, ink) in cards {
                self.pen.rect(area[0] - 2. * u, area[1] - 2. * u, area[2] + 4. * u, area[3] + 4. * u, BLACK).round(9. * u);
                self.pad(area, slots[n], ink, 1., false, 0.);
            }
        }
        if b < SPLIT {
            return;
        }
        let board = std::mem::take(&mut self.board);
        let scene = board.scene(now.live);
        self.board = board;
        for n in 0..4 {
            let dim = if n < 2 { 0.5 * scene.shift * scene.four } else { 0. };
            self.deck(b, n, &scene.decks[n], gone * (1. - dim), scene.four);
        }
        let all = if now.tried { 1. } else { glide(seg(b, TRY + 0.5, 1.5)) };
        self.key_tiles(b, &scene, gone);
        for (index, spot) in ortho::moving(&self.board, now.live, self.look.deck_wide(), 5. * u).into_iter().enumerate() {
            let Some((spot, whole)) = spot.filter(|s| s.0.wide > 14. * u) else { continue };
            let key = self.board.keys[index].clone();
            let area = self.key_place(key.side, spot);
            let mid = area[0] + area[2] / 2.;
            let far = (mid - self.look.cx).abs() / (self.look.wide() / 2.);
            let born = SPLIT + 1.2 + 0.35 * key.row as f64 + 0.8 * far;
            let show = glide(seg(b, born, 1.2)) * gone;
            if show <= 0. {
                continue;
            }
            let layer = scene.layer;
            let use_ = key.uses[layer as usize].clone();
            let shine = pulse(b, if key.side == 0 { SPLIT + 3. } else { SPLIT + 5. } + far * 0.8, 1.2);
            let down = scene.down.get(index).copied().unwrap_or(0.);
            let held = key.held == 1 && layer;
            let known = !use_.code.is_empty() || key.held > 0;
            let cue = !use_.badge.is_empty() && use_.short.is_empty();
            if cue && !done && !layer {
                continue;
            }
            let down = if held { 1. } else { down };
            let ink = if cue {
                CUES.iter().find(|q| letter(q.0) == use_.badge).map_or(gray(0.59), |q| if pink(q.1 as f64) { PINK } else { BLUE })
            } else {
                INK
            };
            let r = 7. * u;
            let edge = if cue { 0.85 } else if known { lerp(0.24, 0.9, shine) } else { 0.09 };
            let fill = if cue { fade(ink, show * down) } else { fade(INK, show * (down + 0.10 * shine * (1. - down))) };
            self.pen.rect(area[0], area[1], area[2], area[3], fill).round(r).edge(fade(ink, show * edge.max(down)), 1.);
            let (dark, show) = (down > 0.5, show * whole);
            let tone = |light: f32| if dark { BLACK } else { gray(light) };
            let pad = 8. * u;
            let trailing = key.side == 1;
            let x = if trailing { area[0] + area[2] - pad } else { area[0] + pad };
            let anchor = if trailing { 1. } else { 0. };
            let cap = if known { 0.62 } else { 0.3 };
            if key.held > 0 {
                self.pen.word(&key.cap, text(16. * u, 500), mid, area[1] + area[3] / 2. + 5.6 * u, 0.5, fade(tone(0.96), show));
                continue;
            }
            self.pen.word(&key.cap, text((11. * u).max(9.5), 600), x, area[1] + 15.5 * u, anchor, fade(tone(cap), show));
            if cue {
                self.pen.word(&use_.badge, text(16. * u, 700), mid, area[1] + area[3] / 2. + 6. * u, 0.5, fade(if dark { BLACK } else { ink }, show));
                continue;
            }
            let lit = (down * 3.).min(1.).max(all).max(scene.named.get(index).copied().unwrap_or(0.));
            if key.home {
                self.pen.rect(mid - 6. * u, area[1] + area[3] - 4. * u, 12. * u, 1.6 * u, fade(tone(cap), show)).round(0.8 * u);
            }
            if !use_.icon.is_empty() {
                self.pen.icon(&use_.icon, 15. * u, mid, area[1] + area[3] / 2., fade(tone(lerp(0.75, 0.96, lit) as f32), show));
            }
            if !use_.short.is_empty() {
                let face = text((11. * u).max(9.5), 500);
                if use_.icon.is_empty() || self.pen.wide(&use_.short, face) <= area[2] - 6. * u {
                    self.pen.word(&use_.short, face, mid, area[1] + area[3] - 6. * u, 0.5, fade(tone(0.96), show * lit));
                }
            }
        }
    }
    fn pad(&mut self, area: [f64; 4], slot: &str, ink: Ink, alpha: f64, free: bool, lit: f64) {
        let u = self.look.u;
        let quad = self.pen.rect(area[0], area[1], area[2], area[3], fade(ink, alpha * lit * 0.9)).round(7. * u).edge(fade(ink, alpha * if free { 0.8 } else { 0.85 }), 1.);
        if free {
            quad.dash(5. * u);
        }
        let ink = if lit > 0.5 { BLACK } else { ink };
        self.pen.word(slot, text(16. * u, 700), area[0] + area[2] / 2., area[1] + area[3] / 2. + 6. * u, 0.5, fade(ink, alpha));
    }

    fn deck(&mut self, b: f64, n: usize, deck: &Deck, gone: f64, four: f64) {
        let (right, second) = (n % 2 == 1, n > 1);
        let u = self.look.u;
        if !self.look.heard || second && four <= 0.5 {
            return;
        }
        let show = if second { glide(four * 2. - 1.) } else { 1. } * gone;
        let four = if second { 1. } else { glide(four * 1.6) };
        let born = if second { 1. } else { glide(seg(b, SPLIT + 1.7 + if right { 0.5 } else { 0. }, 1.5)) };
        let ([lane_y, lane_h], [strip_y, strip_h]) = self.deck_box(second, four);
        let (left, wide, pitch, thick) = (self.look.deck_left(right), self.look.deck_wide(), self.look.pitch, self.look.thick);
        let split = if second { 1. } else { glide(seg(b, SPLIT, 1.8)) };
        let cy = lerp(self.look.cy, strip_y + strip_h / 2., split);
        let tall = strip_h / 2.;
        let count = self.look.over.len();
        let stride = lerp(pitch, wide / count as f64, split);
        let from = lerp(self.look.left(), left, split);
        let high = lerp(self.look.tall, tall, split);
        for i in 0..count {
            let bar = (i as f64 + 0.5) / count as f64 * BARS as f64;
            let inks = if split < 1. { std::array::from_fn(|c| mix(TINTS[pink(bar) as usize][c], REAL[c], split * 1.6 - 0.4)) } else { REAL };
            self.tri(from + i as f64 * stride + (stride - stride * thick / pitch) / 2., cy, Look::value(&self.look.over, i), high, stride * thick / pitch, inks, show);
        }
        self.pen.rule(left, cy, wide, fade(INK, 0.3 * show * born));
        let side = lerp(16., 12., four) * u;
        let old = (self.look.tall + 18. * u + 8. * u, 18. * u, self.look.tall + 4. * u);
        let up = lerp(old.0, tall + side + 3. * u, split);
        let size = lerp(old.1, side, split);
        let foot = lerp(old.2, tall, split);
        let mark = lerp(9., 7.5, four) * u;
        for bar in MEMORY {
            if CUES.iter().all(|q| q.1 != bar) {
                let (x, lit) = (lerp(self.look.at(bar as f64), self.look.deck_at(right, bar as f64), split), deck.glow(Call::Memory(bar)));
                self.pen.stem(x, cy - foot, foot * 2., 3.4 * u, fade(BLACK, show * split));
                self.pen.stem(x, cy - foot, foot * 2., (1.2 + lit) * u, fade(memory_ink(bar, lit), show * split));
            }
        }
        for (slot, bar) in CUES {
            let x = lerp(self.look.at(bar as f64), self.look.deck_at(right, bar as f64), split);
            let ink = if pink(bar as f64) { PINK } else { BLUE };
            let lit = deck.glow(Call::Hot(slot));
            let ink = mix(ink, gray(1.), lit);
            let (top, long) = (cy - up, up + foot - size);
            self.pen.stem(x, top + size, long, 4. * u, fade(BLACK, show));
            self.pen.stem(x, top + size, long, (1.5 + lit) * u, fade(ink, show));
            self.badge(x, top, size, letter(slot), ink, show);
        }
        let flags = |stage: &mut Self, called: bool| {
            for bar in MEMORY {
                let lit = deck.glow(Call::Memory(bar));
                if (lit > 0.02) == called {
                    let x = lerp(stage.look.at(bar as f64), stage.look.deck_at(right, bar as f64), split);
                    stage.pen.flag(x, cy - foot, mark * (1. + 0.5 * lit), 1., u, fade(memory_ink(bar, lit), show * split));
                }
            }
        };
        flags(self, false);
        if let Some((a, z)) = deck.looped {
            let (l, r) = (self.look.deck_at(right, a), self.look.deck_at(right, z));
            let spare = ((8. * u - (r - l)) / 2.).max(0.);
            self.pen.rect(l - spare, cy - tall, r - l + spare * 2., tall * 2., fade(INK, 0.25 * show)).round(2. * u).edge(fade(INK, show), 1.);
        }
        let now = deck.at.clamp(0., BARS as f64);
        if let Some((from, age)) = deck.jump {
            let glow = (1. - age / 0.9).max(0.);
            let (a, z) = (self.look.deck_at(right, from.min(now)), self.look.deck_at(right, from.max(now)));
            self.pen.rect(a, cy - 1. * u, z - a, 2. * u, fade(INK, 0.9 * glow * show));
        }
        self.head(self.look.deck_at(right, now), cy, tall + 2. * u, show * born);
        flags(self, true);
        let tile = 24. * u;
        let mid = lane_y + lane_h / 2.;
        let edge = if right { left + wide + 14. * u } else { left - 14. * u - tile };
        self.tile(edge, mid - tile / 2., tile, n + 1, show * born);
        if n > 0 || b < STEMS - 0.5 {
            self.lane(left, wide, mid, lane_h / 2. * born, now, deck, show * born, four);
        }
    }

    pub fn lane(&mut self, left: f64, wide: f64, mid: f64, half: f64, now: f64, deck: &Deck, show: f64, four: f64) {
        let (u, pitch, thick) = (self.look.u, self.look.pitch, self.look.thick);
        if half < 1. || self.look.lane.is_empty() {
            return;
        }
        let bar = pitch / self.look.step;
        let center = left + wide / 2.;
        let at = |b: f64| center + (b - now) * bar;
        let reach = wide / 2. / bar;
        self.pen.rule(left, mid, wide, fade(INK, 0.2 * show));
        let (from, to) = (((now - reach) / self.look.step).floor() as i64, ((now + reach) / self.look.step).ceil() as i64);
        for i in from.max(0)..to.min(self.look.lane.len() as i64) {
            let x = at(i as f64 * self.look.step);
            let (a, z) = (x.max(left), (x + thick).min(left + wide));
            if z <= a {
                continue;
            }
            let value = Look::value(&self.look.lane, i as usize);
            self.tri(a, mid, value, half - 6. * u, z - a, REAL, show);
        }
        if let Some((a, z)) = deck.looped {
            let (l, r) = (at(a).max(left), at(z).min(left + wide));
            if r > l {
                self.pen.rect(l, mid - half, r - l, half * 2., fade(INK, 0.16 * show));
                for x in [at(a), at(z)] {
                    if x > left && x < left + wide {
                        self.pen.stem(x, mid - half, half * 2., 1.5 * u, fade(INK, show));
                    }
                }
            }
        }
        let first = ((now - reach) * 4.).ceil() as i64;
        for beat in first.max(0)..=((now + reach) * 4.).floor() as i64 {
            let x = at(beat as f64 / 4.);
            let down = beat % 4 == 0;
            let long = if down { 9. } else { 5. } * u;
            for y in [mid - half, mid + half - long] {
                self.pen.stem(x, y, long, if down { 1.5 * u } else { 1. }, fade(INK, show * if down { 0.8 } else { 0.4 }));
            }
        }
        let side = lerp(17., 13., four) * u;
        let mark = lerp(11., 9., four) * u;
        let (high, low) = (mid - half + side + 3. * u, mid + half - 1. * u);
        for bar in MEMORY.into_iter().filter(|bar| CUES.iter().all(|q| q.1 != *bar)) {
            let (x, lit) = (at(bar as f64), deck.glow(Call::Memory(bar)));
            if x > left + mark / 2. && x < left + wide - mark / 2. {
                self.pen.stem(x, high, low - high, 4. * u, fade(BLACK, show));
                self.pen.stem(x, high, low - high, (1.5 + lit) * u, fade(memory_ink(bar, lit), show));
            }
        }
        for (slot, bar) in CUES {
            let x = at(bar as f64);
            if x < left + side / 2. || x > left + wide - side / 2. {
                continue;
            }
            let ink = if pink(bar as f64) { PINK } else { BLUE };
            let lit = deck.glow(Call::Hot(slot));
            let ink = mix(ink, gray(1.), lit);
            self.pen.stem(x, mid - half, half * 2., 4.5 * u, fade(BLACK, show));
            self.pen.stem(x, mid - half, half * 2., (1.8 + lit) * u, fade(ink, show));
            self.badge(x, mid - half, side, letter(slot), ink, show);
        }
        let flags = |pen: &mut Pen, called: bool| {
            for bar in MEMORY {
                let (x, lit) = (at(bar as f64), deck.glow(Call::Memory(bar)));
                let mark = mark * (1. + 0.5 * lit);
                if (lit > 0.02) == called && x > left + mark / 2. && x < left + wide - mark / 2. {
                    for (y, way) in [(high, 1.), (low, -1.)] {
                        pen.flag(x, y, mark, way, u, fade(memory_ink(bar, lit), show));
                    }
                }
            }
        };
        flags(&mut self.pen, false);
        self.pen.rect(center - 2.6 * u, mid - half - 5. * u, 5.2 * u, half * 2. + 10. * u, fade(BLACK, show));
        self.pen.rect(center - 1.2 * u, mid - half - 5. * u, 2.4 * u, half * 2. + 10. * u, fade(INK, show));
        flags(&mut self.pen, true);
    }
    pub fn tile(&mut self, x: f64, y: f64, side: f64, n: usize, alpha: f64) {
        let full = n % 2 == 1;
        let quad = self.pen.rect(x, y, side, side, if full { fade(INK, alpha) } else { fade(INK, 0.) }).round(side * 0.22).edge(fade(INK, alpha), 2. * self.look.u);
        quad.shape[3] = 0.;
        self.pen.word(["1", "2", "3", "4"][n - 1], text(side * 0.61, 700), x + side / 2., y + side * 0.715, 0.5, fade(if full { BLACK } else { INK }, alpha));
    }

    fn list_unit(&self) -> f64 {
        self.look.u.min(1.1)
    }
    pub fn measure(&mut self, beat: f64) {
        if beat >= SWEEP && self.look.view.w > 0. {
            self.long = self.lines().1.last().copied().unwrap_or(0.);
        }
    }
    pub fn settled(&self) -> bool {
        self.room == self.facts.spare
    }
    pub fn ease(&mut self, seconds: f64, at_once: bool) {
        let left = self.facts.spare - self.room;
        self.room = if at_once || left.abs() < 0.25 { self.facts.spare } else { self.room + left * (1. - (-11. * seconds).exp()) };
    }
    fn lines(&mut self) -> (Vec<Vec<(String, f64, f64)>>, Vec<f64>) {
        let u = self.list_unit();
        let (face, wide) = (text((15. * u).max(12.), 500), self.list_wide() - 142. * u);
        let mut rows = Vec::new();
        let mut broken = Vec::new();
        for n in 0..self.rows() {
            let value = self.facts.settings[n].1.clone();
            let parts: Vec<&str> = value.split(", ").collect();
            let (mut row, mut x, mut line) = (Vec::new(), 0., 0.);
            for (i, part) in parts.iter().enumerate() {
                let word = if i + 1 < parts.len() { format!("{part},") } else { part.to_string() };
                let w = self.pen.wide(&word, face);
                if x > 0. && x + w > wide {
                    (x, line) = (0., line + 1.);
                }
                row.push((word, x, line));
                x += w + 0.27 * face.size;
            }
            broken.push(line * 21. * u);
            rows.push(row);
        }
        let row = self.list_row(broken.iter().sum());
        let mut tall = vec![0.];
        for more in broken {
            tall.push(tall[tall.len() - 1] + row + more);
        }
        (rows, tall)
    }
    pub fn list_top(&self) -> f64 {
        if self.rows() == 0 {
            return (self.look.cy + 116. * self.look.u).min(self.look.cap - 56. * self.look.u - self.room);
        }
        let height = self.list_head() + self.long + self.room;
        let centered = self.look.view.h * 0.40 - height / 2.;
        centered.min(self.look.cap - 58. * self.look.u - height).max(EDGE) + self.list_head()
    }
    pub fn list_head(&self) -> f64 {
        if self.rows() > 0 { 69. } else { 0. }
    }
    pub fn list_row(&self, broken: f64) -> f64 {
        let free = self.look.cap - CLEAR - EDGE - self.list_head() - self.room - broken;
        let each = |free: f64| free / self.rows().max(1) as f64;
        (44. * self.list_unit()).min(each(free).max(29.)).min(each(free + PUSH)).max(24.)
    }
    pub fn end_cap(&self) -> f64 {
        let foot = self.list_top() + if self.rows() > 0 { self.long } else { 0. } + self.room;
        self.look.cap + (foot + CLEAR - self.look.cap).clamp(0., PUSH)
    }
    pub fn list_wide(&self) -> f64 {
        (600. * self.list_unit()).max((self.look.view.w * 0.75).min(552.))
    }
    pub fn rows(&self) -> usize {
        self.facts.settings.len().min(8)
    }
    fn list(&mut self, b: f64, now: Now) {
        let rows = self.rows();
        let (words, tall) = self.lines();
        let row_tall = tall.windows(2).map(|t| t[1] - t[0]).fold(f64::INFINITY, f64::min);
        self.long = tall[rows];
        let (wide, top, u) = (self.list_wide(), self.list_top(), self.list_unit());
        let left = self.look.cx - wide / 2.;
        let stay = 1. - glide(seg(now.leave, 0., 1.));
        if rows > 0 {
            let head = top - self.list_head();
            for (words, face, base, tone, due) in [(IMPORTED, brand(16.).native(), 21.5, 0.85, 0.6), (UNTOUCHED, brand(12.).native(), 51., 0.59, 0.9)] {
                self.pen.word(words, face, left + 2., head + base, 0., fade(gray(tone), glide(seg(b, LIST + due, 1.2)) * stay));
            }
            let flat: Vec<[f64; 4]> = self.facts.rules.iter().copied().filter(|a| a[2] > a[3]).collect();
            let last = rows + (self.room > 0.) as usize;
            for n in 0..=last {
                let k = glide(seg(b, LIST - 0.4 + 0.12 * n as f64, 1.8));
                let y = lerp(self.look.cy, top + if n > rows { self.long + self.room } else { tall[n] }, k);
                let half = lerp(self.look.wide() / 2., wide / 2., k);
                let glow = lerp(0.55, 0.16, glide(seg(b, LIST + 1. + 0.12 * n as f64, 2.)));
                let shown = glow * seg(b, LIST - 0.6, 0.8);
                let place = [0, last / 2, last].iter().position(|&m| m == n).and_then(|m| flat.get(m));
                let Some(to) = place.filter(|_| now.leave > 0.) else {
                    self.pen.rule(self.look.cx - half, y, half * 2., fade(INK, shown * stay));
                    continue;
                };
                let go = glide(seg(now.leave, 0.1 + 0.1 * n as f64 / last as f64, 2.));
                let x = lerp(self.look.cx - half, to[0], go);
                let far = lerp(self.look.cx + half, (to[0] + to[2]).min(self.look.view.w), go);
                self.pen.rect(x, lerp(self.pen.px(y), to[1], go), far - x, to[3], fade(INK, lerp(shown, 0.15, go)));
            }
        } else {
            self.closing(b);
            for y in [0., self.room].into_iter().filter(|_| self.room > 0.) {
                self.pen.rule(left, top + y, wide, fade(INK, 0.16 * glide(seg(b, LIST + 1.4, 1.8)) * stay));
            }
        }
        for (n, row) in words.into_iter().enumerate() {
            let name = self.facts.settings[n].0.clone();
            let due = LIST + 0.9 + 0.3 * n as f64;
            let k = glide(seg(b, due, 1.2)) * stay;
            let base = top + tall[n] + row_tall / 2. + 5. * u;
            self.pen.word(&name, text((15. * u).max(12.), 400), left + 2. * u, base, 0., fade(gray(0.75), k));
            let start = left + 142. * u;
            for (word, x, line) in row {
                let edge = lerp(start - 60. * u, left + wide, glide(seg(b, due + 0.6 * line, 1.6)));
                if let Some(quad) = self.pen.word(&word, text((15. * u).max(12.), 500), start + x, base + line * 21. * u, 0., fade(INK, k)) {
                    quad.wipe(edge, edge + 60. * u);
                }
            }
        }
    }

    fn captions(&mut self, b: f64, now: Now) {
        let u = self.look.u;
        let stay = 1. - glide(seg(now.leave, 0., 1.));
        if b < STEPS[1] {
            if (1. ..14.1).contains(&b) {
                let alpha = glide(seg(b, 1., 1.)) * (1. - glide(seg(b, 13.5, 0.6))) * stay;
                self.pen.word(TAGLINE, brand((18. * u).max(14.)), self.look.cx, self.look.cy + 184. * u, 0.5, fade(gray(0.85), alpha));
            }
            return;
        }
        let f = &self.facts;
        let songs = f.songs;
        let ready = f.found == Found::Ready;
        let counted = (songs as f64 * hit(seg(b, 17., 15.) * 0.72) / hit(0.72)).round() as u64;
        let (crate_line, crate_sub) = match f.found {
            Found::Missing => f.gone(),
            Found::Empty => ("Empty library".into(), ADD.into()),
            Found::Failed => ("Library not read".into(), "Next try is automatic.".into()),
            _ if ready => (many(counted.max(1), "track", "tracks"), if f.playlists == 0 { String::new() } else { many(f.playlists, "playlist", "playlists") }),
            _ => ("Reading Rekordbox".into(), if f.whole > 0 { format!("{} of {}", grouped(songs), grouped(f.whole)) } else { String::new() }),
        };
        let last = f.last();
        let end = f64::INFINITY;
        let mut lines = vec![
            (17., 41., &*crate_line, &*crate_sub),
            (SCAN - 0.5, NEAR - 0.4, "Audio decomposition", ""),
            (NEAR + 0.4, DROPS - 0.6, "Precise beatgrid", ""),
            (DROPS + 0.6, COUNT - 0.6, "Phrase analysis", ""),
            (COUNT + 0.4, COLOR - 0.6, "16-bar steps", ""),
            (COLOR + 0.4, PADS - 0.6, "Encoded cue colors", ""),
            (PADS + 0.4, SPLIT - 0.4, "Structural cue points", ""),
            (STEMS + 2.4, ASSIST - 0.6, stems::TITLE, f.stems.made()),
            (ASSIST + 0.6, LIST - 1.2, assist::TITLE, f.assist.sub()),
        ];
        if f.own || !self.board.four() {
            lines.push((SPLIT + 2., STEMS - 0.6, "Rekordbox", ""));
        } else {
            lines.extend([
                (SPLIT + 2., JUMPS - 0.6, "ZK SPLIT", "1 deck. 1 hand."),
                (JUMPS + 0.4, SHIFT - 0.6, "Hot cues", "1 to 5. 6 to 0."),
                (SHIFT + 0.4, TRY - 0.6, "ZK SPLIT", "4 decks. 1 keyboard."),
                (TRY + 0.4, STEMS - 0.6, "Press any key", ""),
            ]);
        }
        lines.push((LIST + 1., end, &last.0, &last.1));
        let mut lines: Vec<(f64, f64, String, String, f64, f64)> = lines.into_iter().map(|l| (l.0, l.1, l.2.to_string(), l.3.to_string(), b, 1.)).collect();
        if let (Some((at, title, sub)), Some(end)) = (self.turned.clone(), lines.last_mut()) {
            (end.0, end.4) = (at + 0.6, now.live);
            lines.push((LIST + 1., f64::INFINITY, title, sub, b, 1. - glide(seg(now.live, at, 0.6))));
        }
        for (from, to, line, sub, b, whole) in lines {
            let stay = stay * whole;
            if b < from || b > to + 0.8 {
                continue;
            }
            let big = from == 17. && ready;
            let free = to == STEMS - 0.6;
            let (line, sub) = match &self.said {
                Some((line, sub, _)) if now.tried && free => (line.clone(), sub.clone()),
                _ => (line, sub),
            };
            let face = brand(if big { 44. * u } else { 30. * u });
            let alpha = glide(seg(b, from, 0.8)) * (1. - glide(seg(b, to, 0.6))) * stay;
            let (cx, base) = (self.look.cx, if to.is_finite() { self.look.cap } else { self.end_cap() });
            if big {
                let (number, word) = line.rsplit_once(' ').unwrap_or((&line, ""));
                let word = format!(" {word}");
                let w = self.pen.wide(&word, face);
                let gap = 12. * u;
                let tight = glide(seg(b, 31., 2.));
                let digits = self.pen.tight(number, face, -10_000., base, 0., fade(INK, 0.), tight);
                let left = cx - (digits + gap + w) / 2.;
                self.pen.tight(number, face, left, base, 0., fade(INK, alpha), tight);
                self.pen.word(word.trim(), face, left + digits + gap, base, 0., fade(INK, alpha));
            } else if !line.is_empty() {
                let wide = self.pen.wide(&line, face);
                let soft = 90. * u;
                let edge = lerp(cx - wide / 2. - soft, cx + wide / 2. + 4., glide(seg(b, from, 1.6)));
                if let Some(quad) = self.pen.word(&line, face, cx, base, 0.5, fade(INK, alpha)) {
                    quad.wipe(edge, edge + soft);
                }
            }
            let base = base + 32. * u;
            let alpha = glide(seg(b, from + 0.5, 1.)) * (1. - glide(seg(b, to, 0.6))) * stay;
            if from == COLOR + 0.4 {
                self.legend(cx, base, alpha);
            } else if !sub.is_empty() {
                self.pen.word(&sub, brand((14. * u).max(12.)), cx, base, 0.5, fade(gray(0.75), alpha));
            }
        }
    }

    fn legend(&mut self, cx: f64, base: f64, alpha: f64) {
        let face = brand((14. * self.look.u).max(12.));
        let (near, far) = (0.5 * face.size, 1.75 * face.size);
        let side = self.pen.px(0.62 * face.size);
        let wide = LEGEND.map(|(_, name)| side + near + self.pen.wide(name, face));
        let mut x = cx - (wide[0] + far + wide[1]) / 2.;
        for ((ink, name), wide) in LEGEND.into_iter().zip(wide) {
            self.square(x, base, face, ink, alpha);
            self.pen.word(name, face, x + side + near, base, 0., fade(INK, alpha));
            x += wide + far;
        }
    }
    pub fn square(&mut self, x: f64, base: f64, face: Type, ink: Ink, alpha: f64) {
        let side = self.pen.px(0.62 * face.size);
        let (x, y) = (self.pen.px(x), self.pen.px(base - 0.355 * face.size - side / 2.));
        self.pen.rect(x, y, side, side, fade(ink, alpha));
    }

    pub fn timeline_y(&self) -> f64 {
        self.look.view.h - 34. * self.look.u
    }
    fn timeline(&mut self, b: f64, now: Now) {
        let u = self.look.u;
        let show = glide(seg(b, 5., 3.)) * (1. - glide(seg(now.leave, 0., 1.)));
        let y = self.timeline_y();
        let (left, wide) = (self.look.left(), self.look.wide());
        self.pen.rule(left, y, wide, fade(INK, 0.2 * show));
        self.pen.rule(left, y, wide * (b / END).clamp(0., 1.), fade(INK, 0.8 * show));
        for at in [16., SCAN - 1., SPLIT, STEMS, ASSIST, LIST] {
            let past = b >= at;
            self.pen.mark(left + wide * at / END, y - 9. * u, 8. * u, fade(gray(if past { 0.96 } else { 0.4 }), show));
        }
        let f = &self.facts;
        if f.found == Found::Reading && f.whole > 0 && b > 42. {
            let line = format!("Reading {} of {}", grouped(f.songs), many(f.whole, "track", "tracks"));
            self.pen.word(&line, text((12.5 * u).max(11.), 400), left, y - 24. * u, 0., fade(gray(0.59), show * glide(seg(b, 42., 1.))));
        }
    }

    pub fn curtain(&self, leave: f64) -> f64 {
        self.look.view.w * 1.07 * glide(seg(leave, 0.9, 3.8))
    }
    fn leaving(&mut self, b: f64, leave: f64) {
        let (w, h) = (self.look.view.w, self.look.view.h);
        let listed = self.rows() > 0;
        for (n, area) in self.facts.rules.clone().into_iter().enumerate() {
            let [x, y, long, tall] = [area[0], area[1], area[2].min(w - area[0]), area[3].min(h - area[1])];
            let k = glide(seg(leave, 0.3 + 0.18 * n as f64, 1.4));
            if b < LIST - 1. || k <= 0. {
                continue;
            }
            if long < tall {
                self.pen.rect(x, y, long, tall * k, gray(0.15));
            } else if !listed {
                self.pen.rect(x + long / 2. * (1. - k), y, long * k, tall, gray(0.15));
            }
        }
        let x = self.curtain(leave);
        let u = self.look.u;
        self.pen.rect(x - 2.4 * u, 0., 4.8 * u, h, BLACK);
        self.pen.rect(x - 1.1 * u, 0., 2.2 * u, h, fade(INK, seg(leave, 0.9, 0.3)));
    }
}

fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a.abs() } else { gcd(b, a % b) }
}
