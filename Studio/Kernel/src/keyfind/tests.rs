use super::*;

#[test]
fn names_follow_the_wheel() {
    let at = |place| Found { place, sure: 1., unsure: false };
    for (place, key, name) in [(0, "8B", "C"), (9, "11B", "A"), (12, "5A", "Cm"), (13, "12A", "Dbm"), (20, "1A", "Abm"), (21, "8A", "Am"), (23, "10A", "Bm")] {
        assert_eq!((at(place).key().as_str(), at(place).name()), (key, name));
    }
    for place in 0..24 {
        let (key, name) = (at(place).key(), at(place).name());
        let code = |text: &str| unsafe { crate::keys::nu_studio_camelot(text.as_ptr(), text.len(), 0) };
        assert_eq!(code(&key), code(name), "{key} {name}");
    }
}
