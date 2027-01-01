use std::f32::consts::TAU;

const TUNE: [(f32, f32, f32); 6] = [(0.5, 1.6, 392.), (2., 3.7, 440.), (4.5, 6., 523.), (8.5, 9.4, 392.), (10., 11.8, 587.), (12.5, 15.4, 440.)];
const ROOT: [(f32, f32, f32); 7] = [(0., 1.5, 55.), (1.75, 2.4, 55.), (2.75, 4.6, 65.4), (6., 7.8, 49.), (8., 9.5, 55.), (9.75, 12.6, 73.4), (13., 15.8, 49.)];

pub fn part(which: usize, out: &mut [f32], rate: f32, beat: f32) {
    let mut seed = 0x9e37_79b9u32;
    let mut last = 0.;
    let edge = |from: f32, to: f32| (from * 9.).min(1.) * (to * 4.).min(1.);
    for (i, value) in out.iter_mut().enumerate() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = seed as f32 / u32::MAX as f32 * 2. - 1.;
        let hiss = noise - last;
        last = noise;
        let at = i as f32 / rate;
        let beats = at / beat;
        let note = |list: &[(f32, f32, f32)]| list.iter().find(|(from, to, _)| (*from..*to).contains(&beats)).map(|(from, to, hertz)| (edge(beats - from, to - beats), *hertz));
        *value = match which {
            0 => note(&TUNE).map_or(0., |(level, hertz)| {
                let shake = hertz * (1. + 0.006 * (TAU * 5.5 * at).sin());
                let word = 0.62 + 0.38 * (TAU * beats * 1.5).sin().abs();
                level * word * (0.4 * (TAU * shake * at).sin() + 0.2 * (TAU * 2. * shake * at).sin() + 0.1 * (TAU * 3. * shake * at).sin() + 0.05 * hiss)
            }),
            1 => {
                let swell = 0.35 + 0.65 * (beats.rem_euclid(8.) / 8.);
                let chord = if beats.rem_euclid(8.) < 4. { [220., 277., 330.] } else { [196., 247., 294.] };
                swell * chord.iter().map(|hertz| 0.12 * (TAU * hertz * at).sin() + 0.07 * (TAU * hertz * 2.01 * at).sin()).sum::<f32>()
            }
            2 => note(&ROOT).map_or(0., |(level, hertz)| {
                let growl = 0.25 + 0.75 * (TAU * beats * 0.75).sin().abs();
                level * (0.6 * (TAU * hertz * at).sin() + 0.14 * (TAU * hertz * 2. * at).sin() + growl * (0.26 * (TAU * hertz * 5. * at).sin() + 0.12 * (TAU * hertz * 8. * at).sin()))
            }),
            _ => {
                let hit = |every: f32, from: f32| {
                    let phase = (beats - from).rem_euclid(every);
                    if beats < from { f32::MAX } else { phase * beat }
                };
                let kick = [0., 2.5].map(|from| {
                    let t = hit(4., from);
                    if t > 1. { 0. } else { (TAU * (48. * t + 5. * (1. - (-t * 34.).exp()))).sin() * (-t * 11.).exp() }
                });
                let snare = hit(2., 1.);
                let crack = if snare > 1. { 0. } else { (noise * 0.75 + (TAU * 190. * snare).sin() * 0.6) * (-snare * 17.).exp() };
                0.9 * (kick[0] + kick[1]) + 0.7 * crack + 0.14 * hiss * (-(hit(0.5, 0.)) * 38.).exp()
            }
        };
    }
}

/// # Safety
/// Out holds count writable floats.
#[no_mangle]
pub unsafe extern "C" fn nu_stems_scene(which: usize, out: *mut f32, count: usize, rate: f64, beat: f64) {
    if out.is_null() || count > 4_000_000 || !(8000.0..=192000.0).contains(&rate) || beat <= 0. {
        return;
    }
    part(which, std::slice::from_raw_parts_mut(out, count), rate as f32, beat as f32);
}

#[cfg(test)]
mod tests {
    #[test]
    fn four_different_parts_that_never_clip_alone() {
        let parts = [0, 1, 2, 3].map(|which| {
            let mut out = vec![0.; 60_000];
            super::part(which, &mut out, 11_025., 60. / 174.);
            out
        });
        for part in &parts {
            let loud = part.iter().fold(0f32, |a, b| a.max(b.abs()));
            assert!((0.2..1.6).contains(&loud), "{loud}");
        }
        assert!(parts[0] != parts[1] && parts[2] != parts[3]);
    }
}
