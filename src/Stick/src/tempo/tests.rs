use super::*;

fn beat(bpm: f64, lead: f64, seconds: f64, rate: u32) -> Vec<f32> {
    let step = 60. / bpm;
    let mut seed = 1_u32;
    (0..(seconds * f64::from(rate)) as usize).map(|n| {
        let at = n as f64 / f64::from(rate) - lead;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let hiss = f64::from(seed >> 16) / 32_768. - 1.;
        if at < 0. {
            return 0.;
        }
        let since = at.rem_euclid(step);
        let half = (at + step / 2.).rem_euclid(step);
        let bar = (at / step / 4.).floor() as i64;
        let kick = (since * 55. * std::f64::consts::TAU).sin() * (-since * 18.).exp() * 0.7 + hiss * (-since * 900.).exp() * 0.3;
        let hat = if bar % 16 >= 8 { hiss * (-half * 60.).exp() * 0.25 } else { 0. };
        let bass = if bar % 32 >= 16 { (at * 110. * std::f64::consts::TAU).sin() * 0.15 } else { 0. };
        (kick + hat + bass) as f32
    }).collect()
}

fn hear(samples: &[f32], rate: u32, block: usize) -> Option<Found> {
    let mut tempo = Tempo::new(rate);
    samples.chunks(block).for_each(|part| tempo.push(part));
    tempo.finish(0.)
}

#[test]
fn t_65_steady_songs_give_their_tempo_and_first_beat() {
    for (bpm, lead, rate) in [(128., 0.3, 44_100), (120., 0., 48_000), (139.5, 0.45, 44_100), (100., 0.21, 22_050)] {
        let found = hear(&beat(bpm, lead, 100., rate), rate, 4096).unwrap();
        assert_eq!(found.bpm, bpm);
        let step = 60. / bpm;
        let off = (found.first - lead).rem_euclid(step);
        assert!(off.min(step - off) < 0.003, "{bpm} {lead} {found:?}");
        assert!(found.first >= 0. && found.first < 4. * step, "{found:?}");
    }
}

#[test]
fn t_20_the_size_of_the_blocks_changes_nothing() {
    let samples = beat(126., 0.1, 40., 44_100);
    let whole = hear(&samples, 44_100, samples.len());
    assert!(whole.is_some());
    assert_eq!(whole, hear(&samples, 44_100, 1153));
    assert_eq!(whole, hear(&samples, 44_100, 7));
}

#[test]
fn t_6_silence_and_very_short_sounds_have_no_tempo() {
    assert_eq!(hear(&vec![0.; 441_000], 44_100, 4096), None);
    assert_eq!(hear(&beat(128., 0., 1.2, 44_100), 44_100, 4096), None);
    assert_eq!(hear(&[], 44_100, 4096), None);
}

#[test]
fn t_4_a_tempo_close_to_a_whole_number_is_that_number() {
    assert_eq!([neat(127.985), neat(127.97), neat(174.004), neat(99.996)], [128., 127.97, 174., 100.]);
}

#[test]
fn t_52_a_short_song_opens_on_its_first_beat() {
    let found = hear(&beat(125., 0.05, 10., 44_100), 44_100, 4096).unwrap();
    assert_eq!(found.bpm, 125.);
    assert!((found.first - 0.05).abs() < 0.003, "{found:?}");
}

#[test]
fn t_55_a_song_that_starts_on_its_beat_starts_at_zero() {
    let mut samples = beat(130., 0., 60., 44_100);
    let whole = hear(&samples, 44_100, 4096).unwrap();
    assert_eq!((whole.bpm, whole.first % (60. / 130.)), (130., 0.));
    samples.drain(..130);
    let cut = hear(&samples, 44_100, 4096).unwrap();
    assert_eq!((cut.bpm, cut.first % (60. / 130.)), (130., 0.));
}

#[test]
fn t_6_hiss_is_not_sure() {
    let mut seed = 7_u32;
    let hiss: Vec<f32> = (0..44_100 * 40).map(|_| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (f64::from(seed >> 16) / 32_768. - 1.) as f32 * 0.3
    }).collect();
    assert!(hear(&hiss, 44_100, 4096).is_none_or(|found| !found.sure));
}

#[test]
fn t_8_one_choice_out_of_many() {
    assert_eq!(likely(&[]), None);
    assert_eq!(likely(&[1., 1.]), Some((0, 0.5)));
    let (at, chance) = likely(&[0., 50., 1.]).unwrap();
    assert!(at == 1 && chance > 0.999);
}
