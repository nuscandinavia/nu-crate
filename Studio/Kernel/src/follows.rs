use super::{plan, Request};

const NEAR: f64 = 0.012;
const FULL: usize = 10;
const PHRASE: f64 = 16.;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < NEAR
}

fn asked(mut r: Request) -> bool {
    let own = r.roles();
    let close = r.hot.get(&'C').zip(r.hot.get(&'F')).is_some_and(|(c, f)| f - c < PHRASE * 240. / r.bpm + NEAR);
    (own.plain() || !close) && follows(r)
}

pub(super) fn follows(mut r: Request) -> bool {
    if !r.hot.contains_key(&'C') && !r.hot.contains_key(&'E') {
        return false;
    }
    r.memory.sort_by(f64::total_cmp);
    r.locks.clear();
    (r.slot, r.at, r.grid, r.source, r.previous_bpm) = (None, None, None, None, None);
    let (hot, memory) = (r.hot.clone(), r.memory.clone());
    let marked = |t: f64| memory.iter().any(|m| near(*m, t));
    let Some(p) = plan(r) else { return false };
    let kept = hot.iter().all(|(s, t)| marked(*t) && p.hot.get(s).map_or("BDFH".contains(*s) && p.memory.iter().any(|m| near(*m, *t)), |x| near(*x, *t)));
    let added = p.hot.iter().all(|(s, t)| hot.contains_key(s) || *s == 'B' && marked(*t));
    let same = p.memory.len() == memory.len() && p.memory.iter().zip(&memory).all(|(a, b)| near(*a, *b));
    kept && added && (same || memory.len() == FULL)
}

/// # Safety
/// src holds len bytes of a plan request.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_follows(src: *const u8, len: usize) -> i32 {
    if src.is_null() || !(1..=1_048_576).contains(&len) {
        return 0;
    }
    std::panic::catch_unwind(|| serde_json::from_slice(std::slice::from_raw_parts(src, len)).is_ok_and(asked))
        .unwrap_or(false)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(hot: &[(char, f64)], memory: &[f64]) -> Request {
        Request { bpm: 120., duration: 400., hot: hot.iter().copied().collect(), memory: memory.to_vec(), ..Default::default() }
    }
    fn laid(hot: &[(char, f64)]) -> (Vec<(char, f64)>, Vec<f64>) {
        let p = plan(ask(hot, &[])).unwrap();
        (p.hot.into_iter().collect(), p.memory)
    }

    #[test]
    fn a_song_laid_out_by_the_plan_follows_it() {
        let (hot, memory) = laid(&[('C', 80.), ('E', 208.)]);
        assert!(follows(ask(&hot, &memory)));
        let slipped: Vec<_> = hot.iter().map(|&(s, t)| (s, if s == 'C' { t - 0.5 } else { t })).collect();
        assert!(!follows(ask(&slipped, &memory)));
    }

    #[test]
    fn a_full_row_of_memory_cues_may_sit_elsewhere() {
        let (hot, mut memory) = laid(&[('C', 80.), ('E', 208.)]);
        let spare = memory.iter().position(|m| !hot.iter().any(|(_, t)| near(*m, *t))).unwrap();
        assert_eq!(memory.len(), FULL);
        memory[spare] += 4.;
        assert!(follows(ask(&hot, &memory)));
        memory.remove(spare);
        assert!(!follows(ask(&hot, &memory)));
    }

    #[test]
    fn a_missing_b_with_its_memory_cue_still_follows() {
        let (mut hot, memory) = laid(&[('C', 80.), ('E', 208.)]);
        hot.retain(|(s, _)| *s != 'B');
        assert!(follows(ask(&hot, &memory)));
    }

    #[test]
    fn cues_every_sixteen_bars_are_someone_elses() {
        let row = [('A', 0.), ('B', 32.), ('C', 64.), ('D', 96.), ('E', 128.)];
        assert!(!follows(ask(&row, &row.map(|(_, t)| t))));
        assert!(!follows(ask(&row, &[])));
        assert!(!follows(ask(&row[..3], &[0., 32., 64.])));
        assert!(!follows(ask(&[('A', 10.)], &[10.])));
    }
}
