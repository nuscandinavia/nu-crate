use super::paint::*;
use super::scene::{letter, pink, Now, Stage, ASSIST, TINTS};
use super::song::{BARS, CUES};

pub const SETTLED: f64 = ASSIST + 10.4;
pub const PARTED: f64 = ASSIST + 11.4;
pub const TITLE: &str = "ASSISTED ANALYSIS";
pub const SUB: &str = "Measurements and notes only. No audio.";
pub const SENT: [&str; 5] = ["BPM", "Grid", "Cues", "Key", "Genre"];
pub const MARK: &str = "codex";
const MOVED: char = 'D';
const OFF: f64 = 8.;
const GO: f64 = 3.;
const THERE: f64 = 5.6;
const BACK: f64 = 6.2;
const HERE: f64 = 8.;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Ready,
    Missing,
    SignedOut,
    Signing,
    Old,
    Other,
    Key,
    Credits,
}

impl State {
    pub fn named(name: &str) -> Self {
        match name {
            "missing" => Self::Missing,
            "signedout" => Self::SignedOut,
            "signing" => Self::Signing,
            "old" => Self::Old,
            "other" => Self::Other,
            "key" => Self::Key,
            "credits" => Self::Credits,
            _ => Self::Ready,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Assist {
    pub on: bool,
    pub state: State,
}

impl Assist {
    pub fn sub(&self) -> &'static str {
        match self.state {
            State::Signing => "Continue in browser.",
            State::SignedOut if self.on => "Codex signed out.",
            State::Old if self.on => "Codex outdated.",
            State::Other if self.on => "Codex account not supported.",
            State::Key if self.on => "Billed per check by OpenAI.",
            State::Credits if self.on => "Credits per check.",
            _ => SUB,
        }
    }
    pub fn say(&self) -> String {
        let state = if self.state == State::Missing { " Requires Codex." } else if self.on { " On." } else { " Off." };
        let sub = self.sub();
        let fact = if sub == SUB { String::new() } else { format!(" {SUB}") };
        format!("Assisted Analysis.{state} {sub}{fact}")
    }
}

impl Stage {
    pub fn assist(&mut self, b: f64, now: Now) {
        let t = b - ASSIST;
        let gone = glide(seg(b, PARTED, 1.7));
        if t <= 0. || gone >= 1. || self.look.columns() == 0 {
            return;
        }
        let stay = 1. - glide(seg(now.leave, 0., 1.));
        let (u, cy, left, wide) = (self.look.u, self.look.cy, self.look.left(), self.look.wide());
        let (span, tall, side) = (wide * 0.42, 84. * u, 18. * u);
        let mark = 80. * u;
        let far = left + wide - mark / 2.;
        let (from, to) = (left + span + 20. * u, far - mark / 2. - 20. * u);

        let count = self.look.columns();
        let step = span / count as f64;
        let every = (self.look.pitch / step).ceil().max(1.) as usize;
        for n in (0..count).step_by(every) {
            let along = (n as f64 + 0.5) / count as f64;
            let rise = hit(seg(t, 0.2 + 1.6 * along, 1.4)) * (1. - glide(seg(b, PARTED + 0.5 * along, 1.1)));
            if rise <= 0. {
                continue;
            }
            let value = (n..(n + every).min(count)).map(|at| self.look.sound(at)).fold([0.; 3], |a: [f64; 3], b| std::array::from_fn(|c| a[c].max(b[c])));
            self.tri(left + along * span, cy, value.map(|v| v * rise), tall, self.look.thick, TINTS[pink(along * BARS as f64) as usize], stay);
        }

        let right = glide(seg(t, HERE, 1.1));
        let at = |bar: f64| left + span * bar / BARS as f64;
        for (slot, bar) in CUES {
            let along = bar as f64 / BARS as f64;
            let show = hit(seg(t, 0.9 + 1.4 * along, 1.)) * (1. - glide(seg(b, PARTED, 0.8))) * stay;
            if show <= 0. {
                continue;
            }
            let own = if pink(bar as f64) { PINK } else { BLUE };
            let (x, ink) = if slot == MOVED {
                (at(bar as f64 + OFF * (1. - right)), mix(own, gray(1.), pulse(t, HERE, 0.7) * seg(t, HERE, 0.2)))
            } else {
                (at(bar as f64), own)
            };
            let x = self.pen.px(x);
            let top = cy - tall - side - 6. * u;
            self.pen.stem(x, top + side, 2. * tall + 8. * u, 4.5 * u, fade(BLACK, show));
            self.pen.stem(x, top + side, 2. * tall + 8. * u, 1.6 * u, fade(ink, show));
            self.badge(x, top, side, letter(slot), ink, show);
        }

        let part = (1. - glide(seg(b, PARTED, 0.9))) * stay;
        if part > 0. {
            let label = text((15. * u).max(12.), 500);
            let widths = SENT.map(|word| self.pen.wide(word, label));
            let gap = (to - from - widths.iter().sum::<f64>()) / (SENT.len() + 1) as f64;
            let spread = 11. * u;
            let run = |a: f64, z: f64| glide(seg(t, a, z - a));
            let (out, home) = (lerp(from, to, run(GO, THERE)), lerp(to, from, run(BACK, HERE)));
            let mut x = from + gap;
            for (n, word) in SENT.into_iter().enumerate() {
                let show = glide(seg(t, 1.6 + 0.16 * n as f64, 0.9)) * part;
                let middle = x + widths[n] / 2.;
                let near = |dot: f64, on: bool| if on { (1. - ((dot - middle).abs() / (widths[n] / 2. + 34. * u))).clamp(0., 1.) } else { 0. };
                let lit = near(out, t > GO && t < THERE).max(near(home, t > BACK && t < HERE));
                let kept = seg(t, HERE, 0.6) * if word == "Cues" { 1. } else { 0. };
                self.pen.rect(x - spread, cy - 12. * u, (widths[n] + 2. * spread) * seg(show, 0., 0.08), 24. * u, BLACK);
                self.pen.word(word, label, middle, cy + 0.35 * label.size, 0.5, fade(gray(lerp(0.59, 1., glide(lit.max(kept))) as f32), show));
                x += widths[n] + gap;
            }
            let hidden = |x: f64| {
                let mut start = from + gap;
                widths.iter().any(|w| {
                    let inside = x > start - spread && x < start + w + spread;
                    start += w + gap;
                    inside
                })
            };
            for (dot, on) in [(out, t > GO && t < THERE), (home, t > BACK && t < HERE)] {
                if on && !hidden(dot) {
                    let r = 4. * u;
                    self.pen.rect(dot - r, cy - r, 2. * r, 2. * r, fade(INK, part)).round(r);
                }
            }

            let small = text((13. * u).max(11.5), 400);
            let foot = cy + tall + 34. * u;
            for (word, x, due) in [("This Mac", left + span / 2., 1.2), ("Codex", far, 1.5)] {
                self.pen.word(word, small, x, foot, 0.5, fade(gray(0.75), glide(seg(t, due, 1.)) * part));
            }
        }

        let seen = glide(seg(t, 0.8, 1.2)) * (1. - glide(seg(b, PARTED, 1.1))) * stay;
        if seen > 0. {
            let awake = glide(seg(t, THERE - 0.2, 0.5));
            let cover = mark / 2. + 14. * u;
            self.pen.rect(far - cover, cy - cover, cover + mark / 2. + 2., 2. * cover, fade(BLACK, seen));
            self.pen.icon(MARK, mark, far, cy, fade(gray(lerp(0.42, 0.96, awake) as f32), seen));
        }
    }
}
