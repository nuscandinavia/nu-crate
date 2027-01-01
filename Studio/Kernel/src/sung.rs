const WIDTHS: [usize; 4] = [14, 20, 32, 40];

pub fn long(voice: &[u8], bit: u8) -> bool {
    let hit = |i: usize| voice[i] & bit != 0;
    if voice.len() < 10 {
        return false;
    }
    let (mut run, mut sums, mut latest) = (0, [0usize; 4], None);
    let (mut phrase, mut dense) = (false, false);
    for i in 0..voice.len() {
        let bridged = i > 0 && i + 1 < voice.len() && hit(i - 1) && hit(i + 1);
        run = if hit(i) || bridged { run + 1 } else { 0 };
        if run >= 6 {
            latest = Some(i);
        }
        for (sum, width) in sums.iter_mut().zip(WIDTHS) {
            *sum += usize::from(hit(i));
            *sum -= usize::from(i >= width && hit(i - width));
        }
        phrase |= sums[2] >= 18 || sums[1] >= 10 && latest.is_some_and(|end| end + 14 >= i);
        dense |= sums[0] >= 12 || sums[3] >= 18;
        if phrase && dense {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::long;

    fn voice(text: &str) -> Vec<u8> {
        text.bytes().map(|b| b - b'0').collect()
    }

    #[test]
    fn a_phrase_has_to_last_and_fill_its_window() {
        assert!(!long(&voice("111111111"), 1));
        assert!(!long(&voice(&"0".repeat(60)), 1));
        assert!(long(&voice(&"1".repeat(14)), 1));
        assert!(!long(&voice(&"1100".repeat(4)), 1));
        assert!(long(&voice(&"110".repeat(12)), 1));
        assert!(!long(&voice(&("1".repeat(8) + &"0".repeat(40))), 1));
    }

    #[test]
    fn every_bit_is_its_own_voice() {
        let both = voice(&"2".repeat(20));
        assert!(long(&both, 2) && !long(&both, 1));
    }
}
