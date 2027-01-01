use super::*;
use std::sync::{atomic::AtomicBool, Barrier};

fn swapping(float: bool, parts: bool) {
    const N: usize = SLICE;
    let owner = Box::new(Reel::new(N, 44100., float));
    let reel = &*owner as *const Reel;
    let address = reel as usize;
    let start = Barrier::new(2);
    let done = AtomicBool::new(false);
    let put = |sign: f32| unsafe {
        if parts {
            let data = [((sign * 8192.) as i16); N * 2];
            stems::nu_stems_fill(reel, 0, data.as_ptr(), data.as_ptr(), data.as_ptr());
        } else {
            let data = [sign * 0.25; N];
            nu_reel_fill(reel, 0, data.as_ptr(), data.as_ptr(), N);
        }
    };
    put(1.);
    std::thread::scope(|scope| {
        let reader = scope.spawn(|| {
            let reel = unsafe { &*(address as *const Reel) };
            let (mut left, mut right) = ([0.; N], [0.; N]);
            start.wait();
            let mut reads = 0;
            loop {
                if parts {
                    let levels = [1., 0., 1., 1.];
                    left.fill(0.);
                    right.fill(0.);
                    unsafe { stems::nu_stems_bend(reel, 0, N, levels.as_ptr(), left.as_mut_ptr(), right.as_mut_ptr()) };
                } else {
                    reel.take(&Head::default(), 0, &mut left, &mut right);
                }
                let expected = if parts { 0.75 } else { 0.25 };
                assert!(left[0] == 0. || left[0].abs() == expected);
                assert!(left.iter().chain(&right).all(|&x| x == left[0]), "torn block after {reads} reads");
                reads += 1;
                if done.load(Acquire) { break; }
            }
        });
        start.wait();
        for i in 0..2000 {
            if i % 2 == 0 {
                unsafe {
                    if parts {
                        stems::nu_stems_evict(reel, 0);
                    } else {
                        nu_reel_evict(reel, 0);
                    }
                }
            }
            put(if i % 2 == 0 { -1. } else { 1. });
        }
        done.store(true, Release);
        reader.join().unwrap();
    });
}

#[test]
fn float_swaps() { swapping(true, false) }

#[test]
fn short_swaps() { swapping(false, false) }

#[test]
fn stems_swaps() { swapping(false, true) }

#[test]
fn mapped_audio_is_aligned_and_mapping_failure_reports_the_allocation_size() {
    let frames = CHUNK + 1;
    let short = Pages::<i16>::new(frames);
    let float = Pages::<f32>::new(frames);
    assert_eq!(short.data as usize % PAGE, 0);
    assert_eq!(float.data as usize % PAGE, 0);
    assert_eq!(short.bytes, frames * 4);
    assert_eq!(float.bytes, frames * 8);
    let huge = isize::MAX as usize / 16;
    let Err(layout) = Pages::<f32>::try_new(huge) else { panic!() };
    assert_eq!(layout.size(), huge * 8);
}

#[test]
#[should_panic(expected = "capacity overflow")]
fn stereo_sizes_cannot_wrap() {
    let _ = Pages::<i16>::new(usize::MAX / 2 + 1);
}

#[test]
fn refills_keep_float_bits_and_short_rounding() {
    let values = [0., -0., f32::from_bits(1), -0.5 / 32768., 0.5 / 32768., 0.12345,
        1., -1., 1e4, -1e4, f32::INFINITY, f32::NEG_INFINITY, f32::NAN];
    for float in [false, true] {
        let reel = Reel::new(CHUNK, 44100., float);
        let samples: Vec<_> = values.into_iter().cycle().take(CHUNK).collect();
        unsafe {
            reel.fill(0, &samples, &samples);
            reel.evict(0);
            reel.fill(0, &samples, &samples);
        }
        for (i, x) in samples.into_iter().enumerate() {
            let expected = if !float {
                (x * 32768.).round() as i16 as f32 / 32768.
            } else if x.is_finite() {
                x.clamp(-1e3, 1e3)
            } else { 0. };
            assert_eq!(reel.frame(i as i64).map(f32::to_bits), [expected.to_bits(); 2]);
        }
    }
}
