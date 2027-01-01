const ROOM: usize = 10;

pub fn fill(mut keep: Vec<i64>, c: i64, e: i64, n: i64, spans: &[i64]) -> Option<Vec<i64>> {
    let inside = |k: &i64| (0..n).contains(k);
    if !(1..=ROOM).contains(&keep.len()) || !(1..=10_000_000).contains(&n) || !inside(&c) || e < -1 || e >= n || spans.len() > 2048 || !keep.iter().all(inside) {
        return None;
    }
    keep.sort_unstable();
    for step in [64, 32, 16, 8, 4] {
        while keep.len() < ROOM {
            let offers = keep.iter().flat_map(|&p| [p - step, p + step]).filter(|&k| {
                k >= 0 && k <= n - step.min(16) && k % 4 == c % 4
                    && keep.iter().all(|x| (x - k).abs() >= step)
                    && !spans.chunks_exact(2).any(|s| s[0] < k && k < s[1])
            });
            let best = offers.max_by_key(|&k| {
                let at = keep.partition_point(|&v| v < k);
                let gap = keep.get(at).copied().unwrap_or(n) - if at == 0 { 0 } else { keep[at - 1] };
                let middle = step == 32 && keep.contains(&(k - step)) && keep.contains(&(k + step));
                let warning = if c - k == 32 { 2 } else { u8::from(e - k == 32) };
                (middle, warning, gap, -k)
            });
            let Some(k) = best else { break };
            keep.insert(keep.partition_point(|&v| v < k), k);
        }
    }
    Some(keep)
}

#[cfg(test)]
mod tests {
    use super::fill;

    #[test]
    fn free_places_are_filled_from_wide_to_narrow_and_spans_stay_empty() {
        let spans = [65, 81, 337, 401];
        let filled = fill(vec![1, 65, 81, 209, 273, 337], 81, 273, 410, &spans).unwrap();
        assert_eq!(filled, [1, 33, 65, 81, 113, 145, 209, 241, 273, 337]);
        assert_eq!(fill(vec![64], 64, -1, 80, &[]).unwrap(), [0, 8, 16, 24, 32, 40, 48, 56, 64, 72]);
    }

    #[test]
    fn a_broken_question_has_no_answer() {
        assert!(fill(vec![], 0, -1, 100, &[]).is_none());
        assert!(fill(vec![0; 11], 0, -1, 100, &[]).is_none());
        assert!(fill(vec![100], 0, -1, 100, &[]).is_none());
        assert!(fill(vec![0], 100, -1, 100, &[]).is_none());
        assert!(fill(vec![0], 0, 100, 100, &[]).is_none());
    }
}
