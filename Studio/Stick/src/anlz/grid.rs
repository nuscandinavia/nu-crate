use super::file::{u16_at, words, Part};
use crate::model::Beat;

pub fn plain(beats: &[Beat]) -> Part<'static> {
    let body: Vec<u8> = beats.iter().flat_map(|beat| row(beat).into_iter().chain(beat.at.to_be_bytes())).collect();
    Part::new(b"PQTZ", &words(&[0, 0x0008_0000, beats.len() as u32]), &body)
}

fn row(beat: &Beat) -> [u8; 4] {
    let ([a, b], [c, d]) = (beat.count.to_be_bytes(), beat.tempo.to_be_bytes());
    [a, b, c, d]
}

pub fn same(old: &[Beat], wanted: &[Beat]) -> bool {
    let Some(first) = old.first() else { return false };
    let skip = wanted.partition_point(|beat| beat.at < first.at);
    let wanted = &wanted[skip..];
    let near = |(a, b): (&Beat, &Beat)| a.at.abs_diff(b.at) <= 1 && a.count == b.count && a.tempo == b.tempo;
    wanted.first() == Some(first) && old.len().abs_diff(wanted.len()) <= 1 && old.iter().zip(wanted).all(near)
}

fn fields(beats: &[Beat]) -> [u8; 24] {
    let mut out = [0; 24];
    if let (Some(first), Some(last)) = (beats.first(), beats.last()) {
        let sum = beats.iter().fold(0_u32, |sum, beat| sum.wrapping_add(beat.at).wrapping_add(beat.count.into()).wrapping_add(beat.tempo.into()));
        out[..4].copy_from_slice(&row(first));
        out[4..8].copy_from_slice(&first.at.to_be_bytes());
        out[8..12].copy_from_slice(&row(last));
        out[12..].copy_from_slice(&words(&[last.at, beats.len() as u32, sum]));
    }
    out
}

pub fn wide(part: &Part, old: &[Beat], new: &[Beat]) -> Part<'static> {
    let mut head = part.head().to_vec();
    if head.len() < 36 {
        return Part::new(b"PQT2", &words(&[0, 0x0100_0002, 0, 0, 0, 0, 0, 0, 0, 0, 0]), &[]);
    }
    let turned = old.len() == new.len() && old.iter().zip(new).all(|(a, b)| a.at == b.at && a.tempo == b.tempo);
    let fits = u16_at(&head, 8) == 0 && head[12..36] == fields(old) && part.body().len() == 2 * old.len();
    let body = if turned && fits {
        head[12..36].copy_from_slice(&fields(new));
        part.body()
    } else {
        head[8..36].fill(0);
        &[]
    };
    if head.len() >= 40 {
        head[36..40].fill(0);
    }
    Part::new(b"PQT2", &head, body)
}

#[cfg(test)]
mod tests {
    use super::{super::file::u32_at, *};

    fn beats(from: u16, start: u32, count: u32) -> Vec<Beat> {
        (0..count).map(|at| Beat { at: start + at * 500, tempo: 12_000, count: (at as u16 + from - 1) % 4 + 1 }).collect()
    }

    fn held(old: &[Beat], shift: u16) -> Part<'static> {
        let mut head = words(&[0, 0x0100_0002]);
        head.extend(shift.to_be_bytes());
        head.extend([0, 0]);
        head.extend(fields(old));
        head.extend(words(&[3, 0]));
        Part::new(b"PQT2", &head, &vec![7; 2 * old.len()])
    }

    #[test]
    fn an_28_only_a_turned_bar_keeps_the_payload() {
        let old = beats(1, 0, 8);
        let turned = wide(&held(&old, 0), &old, &beats(3, 0, 8));
        assert_eq!((turned.body().len(), u32_at(turned.head(), 36), &turned.head()[12..36]), (16, 0, &fields(&beats(3, 0, 8))[..]));
        for part in [wide(&held(&old, 5), &old, &beats(3, 0, 8)), wide(&held(&old, 0), &old, &beats(1, 9, 8))] {
            assert_eq!((part.body().len(), part.head().len()), (0, 44));
            assert!(part.head()[8..40].iter().all(|byte| *byte == 0));
        }
        let short = wide(&Part::new(b"PQT2", &words(&[0, 1]), &[1, 2]), &old, &old);
        assert_eq!((short.head().len(), short.body().len(), u32_at(short.head(), 4)), (44, 0, 0x0100_0002));
    }

    #[test]
    fn an_29b_what_counts_as_the_same_grid() {
        let old = beats(1, 1000, 8);
        let mut near = beats(3, 0, 10);
        assert!(same(&old, &near));
        near[5].at += 1;
        assert!(same(&old, &near));
        near[5].at += 1;
        assert!(!same(&old, &near));
        assert!(!same(&old, &beats(3, 0, 12)) && !same(&[], &near) && !same(&old, &beats(1, 1001, 8)));
    }
}
