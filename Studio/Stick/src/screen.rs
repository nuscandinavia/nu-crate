use serde::Deserialize;

pub const SCREEN: &str = "DEVSETTING.DAT";
pub const SAVED: [(&str, usize); 3] = [("MYSETTING.DAT", 40), ("MYSETTING2.DAT", 40), ("DJMMYSETTING.DAT", 52)];
const SIZE: usize = 32;
const FIELD: usize = 32;
const START: usize = 104;

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Colors {
    Blue = 1,
    Rgb = 3,
    ThreeBand = 4,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Head {
    Center = 1,
    Left = 2,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Keys {
    Classic = 1,
    Alphanumeric = 2,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Overview {
    Half = 1,
    Full = 2,
}

#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    pub waveform: Colors,
    pub playhead: Head,
    pub key: Keys,
    pub overview: Overview,
}

impl Screen {
    pub fn bytes(&self) -> Vec<u8> {
        let mut body = [0; SIZE];
        body[..5].copy_from_slice(&[0x78, 0x56, 0x34, 0x12, 1]);
        body[8..14].copy_from_slice(&[1, self.overview as u8, self.waveform as u8, 1, self.key as u8, self.playhead as u8]);
        let mut out = 96_u32.to_le_bytes().to_vec();
        for text in ["PIONEER DJ", "rekordbox", "7.2.11"] {
            let start = out.len();
            out.extend(text.as_bytes());
            out.resize(start + FIELD, 0);
        }
        out.extend((SIZE as u32).to_le_bytes());
        out.extend(body);
        out.extend(sum(&body).to_le_bytes());
        out.extend([0, 0]);
        out
    }
}

pub fn sum(bytes: &[u8]) -> u16 {
    let mut sum = 0_u16;
    for byte in bytes {
        sum ^= u16::from(*byte) << 8;
        for _ in 0..8 {
            let carry = sum >> 15;
            sum = sum << 1 ^ carry * 0x1021;
        }
    }
    sum
}

pub fn intact(bytes: &[u8], body: usize) -> bool {
    let word = |at: usize| bytes.get(at..at + 4).map(|part| u32::from_le_bytes([part[0], part[1], part[2], part[3]]) as usize);
    if bytes.len() != START + body + 4 || word(0) != Some(96) || word(100) != Some(body) {
        return false;
    }
    let (before, rest) = bytes.split_at(START + body);
    let own = u16::from_le_bytes([rest[0], rest[1]]);
    own == sum(&before[START..]) || own == sum(before)
}

pub fn fits(name: &str, bytes: &[u8]) -> Option<bool> {
    let size = if name == SCREEN { SIZE } else { SAVED.iter().find(|(known, _)| *known == name)?.1 };
    Some(intact(bytes, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_12_the_known_file() {
        let file = Screen { waveform: Colors::ThreeBand, playhead: Head::Center, key: Keys::Alphanumeric, overview: Overview::Full }.bytes();
        let text: String = file[100..].iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(text, "20000000785634120100000001020401020100000000000000000000000000000000000047eb0000");
        assert_eq!((file.len(), &file[4..14], &file[36..45], &file[68..74]), (140, &b"PIONEER DJ"[..], &b"rekordbox"[..], &b"7.2.11"[..]));
        assert_eq!(fits(SCREEN, &file), Some(true));
        assert_eq!(fits("MYSETTING.DAT", &file), Some(false));
        assert_eq!(fits("OTHER.DAT", &file), None);
    }

    #[test]
    fn se_3_either_reach_of_the_sum_will_do() {
        let file = Screen { waveform: Colors::Blue, playhead: Head::Left, key: Keys::Classic, overview: Overview::Half }.bytes();
        let mut wide = file.clone();
        let whole = sum(&file[..136]).to_le_bytes();
        wide[136..138].copy_from_slice(&whole);
        assert!(intact(&wide, 32) && wide != file);
        for at in [0, 100, 110, 136] {
            let mut bad = file.clone();
            bad[at] ^= 1;
            assert!(!intact(&bad, 32));
        }
        assert!(!intact(&file[..139], 32) && !intact(&[], 32));
        assert_eq!(sum(b"123456789"), 0x31c3);
    }
}
