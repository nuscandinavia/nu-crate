#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Auto {
    pub on: bool,
    pub ask: bool,
    pub told: bool,
}

pub const TITLE: &str = "Automatic analysis";
pub const SUB: &str = "Tracks without cues.";
pub const TURN: f64 = 2.5;

impl Auto {
    pub fn close(&self, (title, sub): (String, String)) -> (String, String) {
        if self.ask {
            return (TITLE.into(), SUB.into());
        }
        let more = match (self.told, self.on) {
            (false, _) => return (title, sub),
            (_, true) => "Automatic analysis is on.",
            _ => "Automatic analysis is in Settings › Analysis.",
        };
        (title, format!("{sub} {more}").trim_start().into())
    }
}
