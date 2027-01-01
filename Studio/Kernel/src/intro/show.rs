use super::assist::{PARTED, SETTLED};
use super::auto::TURN;
use super::paint::glide;
use super::scene::*;
use super::song::Song;
use super::stems::{JOIN, READY};
use serde_json::Value;
use std::sync::Arc;

const OUT: f64 = 0.12;
const IN: f64 = 0.22;
const LEAVE: f64 = 4.7;

pub struct Show {
    pub stage: Stage,
    pub beat: f64,
    pub live: f64,
    pub still: bool,
    pub tried: bool,
    pub leave: f64,
    pub leaving: bool,
    pub paced: bool,
    pub held: bool,
    dip: Option<(f64, f64)>,
}

impl Default for Show {
    fn default() -> Self {
        Show { stage: Stage::default(), beat: START, live: START, still: false, tried: false, leave: 0., leaving: false, paced: false, held: false, dip: None }
    }
}

pub fn step(beat: f64) -> usize {
    STEPS.iter().rposition(|at| beat >= at - 1e-6).unwrap_or(0)
}

impl Show {
    pub fn tick(&mut self, seconds: f64) {
        let seconds = seconds.clamp(0., 0.1);
        let beats = seconds * TEMPO;
        self.live += beats;
        self.stage.ease(seconds, self.beat < LIST - 1.);
        if self.leaving {
            self.leave = (self.leave + beats).min(LEAVE);
            return;
        }
        if let Some((to, before)) = self.dip {
            let along = before + seconds;
            self.dip = (along < OUT + IN).then_some((to, along));
            if before < OUT && along >= OUT {
                self.beat = to;
                self.forget();
            }
            if before < OUT {
                return;
            }
        }
        if self.still {
            return;
        }
        let now = step(self.beat);
        if self.held && self.beat < JOIN {
            return;
        }
        let hold = if self.tried {
            TRY + 3.
        } else if self.paced && (STEMS..JOIN).contains(&self.beat) {
            READY
        } else if (self.paced || self.held) && (ASSIST..PARTED).contains(&self.beat) {
            SETTLED
        } else if self.paced && self.beat < STEMS {
            STEPS[now + 1] - 0.8
        } else {
            END
        };
        self.beat = (self.beat + beats).min(hold.max(self.beat));
    }
    fn forget(&mut self) {
        self.live = self.beat;
        self.tried = false;
        self.still = false;
        // The outgoing control can disappear without sending a mouse exit.
        self.held = false;
        self.stage.board.clear();
        self.stage.said = None;
        self.stage.lit = None;
        self.stage.turned = None;
    }
    pub fn answer(&mut self, on: bool) {
        if self.leaving || !(STEMS..ASSIST).contains(&self.beat) {
            return;
        }
        self.stage.lit = on.then_some(self.live);
        self.beat = self.beat.max(JOIN);
        (self.still, self.held) = (false, false);
    }
    pub fn turn(&mut self) {
        if self.leaving || self.beat < LIST || !self.stage.facts.auto.ask {
            return;
        }
        let (title, sub) = self.stage.facts.last();
        self.stage.turned = Some((self.live, title, sub));
        self.still = false;
    }
    pub fn veil(&self) -> f64 {
        match self.dip {
            Some((_, along)) if along < OUT => 1. - along / OUT,
            Some((_, along)) => glide((along - OUT) / IN),
            None => 1.,
        }
    }
    pub fn step(&self) -> usize {
        step(self.dip.map_or(self.beat, |d| d.0)).min(STEPS.len() - 2)
    }
    pub fn go(&mut self, to: usize) {
        if !self.leaving {
            self.dip = Some((STEPS[to.min(STEPS.len() - 2)], 0.));
        }
    }
    pub fn back(&mut self) -> bool {
        let now = self.step();
        if now == 0 || self.leaving {
            return false;
        }
        self.go(now - 1);
        true
    }
    pub fn next(&mut self) {
        let now = self.step();
        if now >= STEPS.len() - 2 {
            self.finish();
        } else {
            self.go(now + 1);
        }
    }
    pub fn finish(&mut self) {
        self.leaving = true;
    }
    pub fn over(&self) -> bool {
        self.leave >= LEAVE
    }
    pub fn resting(&self) -> bool {
        self.dip.is_none() && !self.leaving && self.stage.settled() && self.stage.turned.as_ref().is_none_or(|t| self.live >= t.0 + TURN) && (self.still || self.beat >= END)
    }
    pub fn playable(&self) -> bool {
        !self.leaving && self.dip.is_none() && self.beat >= SPLIT + 2.5 && self.beat < STEMS
    }
    fn take_over(&mut self) {
        if !self.tried {
            self.tried = true;
            self.stage.board.cut = Some(self.live);
            // Even the last playable frame must wait on a fully visible keyboard and Continue button.
            self.beat = self.beat.clamp(TRY + 1.5, STEMS - 2.);
            self.still = false;
        }
    }
    pub fn press(&mut self, key: usize, shift: bool, down: bool) {
        if !down {
            self.stage.board.release(self.live, key);
            return;
        }
        if !self.playable() || key >= self.stage.board.keys.len() || !self.stage.board.drawn(key) {
            return;
        }
        self.take_over();
        if self.stage.board.keys[key].held == 1 {
            self.stage.board.shift(self.live, true);
        } else if let Some(said) = self.stage.board.press(self.live, key, shift) {
            self.stage.said = Some((said.0, said.1, self.live));
        }
    }
    pub fn shift(&mut self, down: bool) {
        if down {
            if !self.playable() || !self.stage.board.four() {
                return;
            }
            self.take_over();
        }
        if self.tried {
            self.stage.board.shift(self.live, down);
        }
    }
    pub fn keys(&mut self, v: &Value) {
        self.stage.board = std::mem::take(&mut self.stage.board).turned(v, self.live);
        self.stage.said = None;
        if let (Some(line), true) = (v["said"][0].as_str(), self.beat >= SPLIT && self.beat < STEMS) {
            self.take_over();
            self.stage.said = Some((line.into(), v["said"][1].as_str().unwrap_or_default().into(), self.live));
        }
    }
    pub fn hear(&mut self, song: Arc<Song>) {
        self.stage.song = Some(song);
    }
    pub fn frame(&mut self, view: View) {
        self.stage.frame(view, Now { beat: self.beat, live: self.live, leave: self.leave, tried: self.tried });
        let veil = self.veil();
        if veil < 1. {
            for quad in &mut self.stage.pen.quads {
                quad.fill[3] *= veil as f32;
                quad.line[3] *= veil as f32;
            }
        }
    }
    pub fn say(&self) -> String {
        let f = &self.stage.facts;
        let songs = many(f.songs, "track", "tracks");
        let four = self.stage.board.four() && !f.own;
        match self.step() {
            0 => TAGLINE.into(),
            1 => match f.found {
                Found::Missing => format!("{} {}", spoken(&f.gone().0), f.gone().1),
                Found::Empty => format!("The library is empty. {ADD}"),
                Found::Failed => "The library could not be read. Next try is automatic.".into(),
                Found::Reading if f.whole > 0 => format!("Reading {} of {}.", grouped(f.songs), many(f.whole, "track", "tracks")),
                _ if f.found == Found::Reading || f.songs == 0 => "Reading Rekordbox.".into(),
                _ if f.playlists == 0 => format!("{songs}."),
                _ => format!("{songs} and {}.", many(f.playlists, "playlist", "playlists")),
            },
            2 => "Audio decomposition.".into(),
            3 => "Precise beatgrid. 174 beats per minute.".into(),
            4 => "Phrase analysis. Cue C is the first drop, cue E the second.".into(),
            5 => "16-bar steps back to cues B, A, D and F.".into(),
            6 => "Encoded cue colors. Pink with vocals, blue without.".into(),
            7 => "Structural cue points.".into(),
            8 if four => "ZK SPLIT. Deck 1 on the left half, deck 2 on the right half.".into(),
            9 if four => "Hot cues. 1 to 5 for deck 1, 6 to 0 for deck 2.".into(),
            10 if four => "ZK SPLIT. Shift for decks 3 and 4.".into(),
            11 if four => "Press any key. Return continues.".into(),
            8..=10 => "Rekordbox keyboard layout.".into(),
            11 => "Rekordbox keyboard layout. Press any key. Return continues.".into(),
            12 => f.stems.say(),
            13 => f.assist.say(),
            _ => {
                let (title, sub) = f.last();
                let mut words = vec![spoken(&title)];
                if !sub.is_empty() {
                    words.push(sub.replace(" ›", ","));
                }
                if !f.settings.is_empty() {
                    words.push(format!("{IMPORTED}. {UNTOUCHED}"));
                }
                words.extend(f.settings.iter().map(|(name, value)| format!("{name}, {value}.")));
                words.join(" ")
            }
        }
    }
}
