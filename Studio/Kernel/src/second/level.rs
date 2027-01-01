use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Manual,
    #[default]
    Unsure,
    Always,
    Thorough,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Depth {
    pub effort: &'static str,
    pub songs: usize,
    pub keys: usize,
    pub turns: Option<[usize; 2]>,
    pub pace: usize,
}

pub const ALL: [Level; 4] = [Level::Manual, Level::Unsure, Level::Always, Level::Thorough];
const WORD: &str = "level=";

impl Level {
    pub fn word(self) -> &'static str {
        ["manual", "unsure", "always", "thorough"][self as usize]
    }

    pub fn name(self) -> &'static str {
        ["On request", "Uncertain", "Every track", "Thorough"][self as usize]
    }

    pub fn depth(self) -> Depth {
        let usual = Depth { effort: "high", songs: 25, keys: 4, turns: None, pace: 1 };
        match self {
            Self::Manual => usual,
            Self::Unsure => Depth { effort: "medium", ..usual },
            Self::Always => Depth { pace: 2, ..usual },
            Self::Thorough => Depth { effort: "xhigh", songs: 8, keys: 8, turns: Some([24, 12]), pace: 3 },
        }
    }

    pub fn every(self) -> bool {
        matches!(self, Self::Always | Self::Thorough)
    }

    pub fn twice(self) -> bool {
        self == Self::Thorough
    }

    pub fn taken(words: &mut Vec<String>) -> Option<Self> {
        let at = words.iter().position(|word| word.starts_with(WORD))?;
        let word = words.remove(at);
        ALL.into_iter().find(|level| word[WORD.len()..] == *level.word())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_stop_asks_for_more_than_the_one_before() {
        let depth = ALL.map(Level::depth);
        assert_eq!(depth.map(|depth| depth.effort), ["high", "medium", "high", "xhigh"]);
        assert_eq!(depth.map(|depth| depth.songs), [25, 25, 25, 8]);
        assert!(depth.windows(2).all(|pair| pair[0].pace <= pair[1].pace));
        assert_eq!(ALL.map(Level::every), [false, false, true, true]);
        assert_eq!(Level::default(), Level::Unsure);
    }

    #[test]
    fn the_level_is_taken_out_of_the_words() {
        let words = |list: &[&str]| list.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        let mut list = words(&["run", "queued", "level=thorough", "/p.json", "paid"]);
        assert_eq!((Level::taken(&mut list), list), (Some(Level::Thorough), words(&["run", "queued", "/p.json", "paid"])));
        let mut list = words(&["run", "level=everything"]);
        assert_eq!((Level::taken(&mut list), list.len()), (None, 1));
        for level in ALL {
            assert_eq!(serde_json::to_string(&level).unwrap(), format!("\"{}\"", level.word()));
        }
    }
}
