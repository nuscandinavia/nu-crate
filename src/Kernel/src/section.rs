use serde_json::{json, Value as V};

const NEAR: f64 = 0.002;

pub fn under(memory: &[f64], at: f64) -> Option<usize> {
    memory.iter().enumerate().filter(|(_, start)| **start <= at + NEAR).max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| i)
}

fn times(track: &V, field: &str) -> Vec<f64> {
    track[field].as_array().into_iter().flatten().filter_map(V::as_f64).collect()
}

pub fn pink(track: &V) -> V {
    let old = &track["pinkHot"];
    if track["protected"] == true {
        return old.clone();
    }
    let had = |slot: &str| old.as_array().is_some_and(|list| list.iter().any(|v| v == slot));
    let (memory, lit) = (times(track, "memory"), times(track, "pinkMemory"));
    let sung = |slot: &str, at: f64| {
        track["manualColors"][slot].as_bool().unwrap_or_else(|| match under(&memory, at) {
            Some(i) => lit.iter().any(|t| (t - memory[i]).abs() < NEAR),
            None => had(slot),
        })
    };
    json!(track["hot"].as_object().into_iter().flatten()
        .filter(|(slot, at)| at.as_f64().is_some_and(|at| sung(slot, at)))
        .map(|(slot, _)| slot).collect::<Vec<_>>())
}

pub fn follow(track: &mut V) {
    if track["hot"].is_object() {
        track["pinkHot"] = pink(track);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_cue_under(memory: *const f64, count: usize, at: f64) -> isize {
    if memory.is_null() || count == 0 {
        return -1;
    }
    under(std::slice::from_raw_parts(memory, count), at).map_or(-1, |i| i as isize)
}

#[no_mangle]
pub extern "C" fn nu_studio_cue_match(memory: u8) -> u8 {
    [0, 45, 42, 38, 30, 22, 9, 1, 56].get(usize::from(memory)).copied().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song() -> V {
        json!({"protected": false, "hot": {"A": 0.0, "C": 32.0, "E": 96.0, "G": 41.0}, "memory": [32.0, 0.0, 64.0, 96.001],
               "pinkHot": ["C", "E"], "pinkMemory": [64.0, 0.0]})
    }
    fn with(more: V) -> V {
        let mut track = song();
        track.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        pink(&track)
    }

    #[test]
    fn a_hot_cue_has_the_color_of_its_memory_cue() {
        assert_eq!(pink(&song()), json!(["A"]));
        assert_eq!(with(json!({"pinkMemory": [32.0, 96.001]})), json!(["C", "E", "G"]));
        assert_eq!(with(json!({"hot": {"D": 70.0}})), json!(["D"]));
    }

    #[test]
    fn own_colors_and_protected_tracks_stay() {
        assert_eq!(with(json!({"manualColors": {"C": true, "A": false}})), json!(["C"]));
        assert_eq!(with(json!({"protected": true})), json!(["C", "E"]));
        assert_eq!(with(json!({"memory": [40.0], "pinkMemory": []})), json!(["C"]));
        assert_eq!(with(json!({"memory": [], "pinkMemory": []})), json!(["C", "E"]));
        assert_eq!(pink(&json!({"title": "x"})), json!([]));
        let mut empty = json!({"title": "x"});
        follow(&mut empty);
        assert_eq!(empty, json!({"title": "x"}));
    }

    #[test]
    fn every_memory_color_has_a_hot_color() {
        use crate::tints::name;
        assert_eq!((nu_studio_cue_match(0), nu_studio_cue_match(9)), (0, 0));
        for code in 1..=8 {
            let (from, to) = (name(true, code).unwrap(), name(false, nu_studio_cue_match(code)).unwrap());
            assert!(from == to || [(6, c"Cyan"), (8, c"Violet")].contains(&(code, to)), "{from:?} {to:?}");
        }
        assert_eq!(unsafe { nu_studio_cue_under([5.0, 1.0].as_ptr(), 2, 4.0) }, 1);
        assert_eq!(unsafe { nu_studio_cue_under([5.0, 1.0].as_ptr(), 2, 0.5) }, -1);
    }
}
