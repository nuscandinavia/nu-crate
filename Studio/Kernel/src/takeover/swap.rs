use serde_json::{json, Map, Value as V};

fn same(a: &V, b: &V) -> bool {
    let number = |value: &V| value.as_f64().or_else(|| value.as_bool().map(|on| on as u8 as f64));
    match (number(a), number(b)) {
        (Some(a), Some(b)) => (a - b).abs() < 1e-9,
        _ => a == b,
    }
}

pub fn take(sets: Map<String, V>, now: &Map<String, V>, usual: &Map<String, V>) -> V {
    let (mut set, mut kept, mut own) = (Map::new(), Map::new(), vec![]);
    for (key, value) in sets {
        let held = now.get(&key).filter(|held| !held.is_null());
        let base = usual.get(&key).filter(|base| !base.is_null());
        match held {
            Some(held) if same(held, &value) => {}
            Some(held) if !base.is_some_and(|base| same(held, base)) => own.push(key),
            None if base.is_some_and(|base| same(base, &value)) => {}
            _ => {
                kept.insert(key.clone(), held.cloned().unwrap_or(V::Null));
                set.insert(key, value);
            }
        }
    }
    json!({"set": set, "kept": kept, "own": own})
}

pub fn undo(set: &Map<String, V>, kept: Map<String, V>, now: &Map<String, V>) -> V {
    let back: Map<String, V> = kept.into_iter().filter(|(key, _)| set.get(key).zip(now.get(key)).is_some_and(|(set, now)| same(set, now))).collect();
    json!({"set": back})
}
