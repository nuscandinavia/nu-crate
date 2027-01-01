//! Post-EQ stereo metering. One audio producer per transport. All ballistics
//! use rendered sample counts, independent of the display refresh rate.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

#[derive(Default)]
pub(crate) struct Lane {
    rms: AtomicU32,
    peak: AtomicU32,
    recent: [AtomicU32; 9],
    at: AtomicU32,
    clip: AtomicU32,
}

struct Meter {
    rate: f32,
    enabled: AtomicBool,
    reset: AtomicBool,
    lanes: [Lane; 2],
}

impl Lane {
    pub(crate) fn read(&self) -> (f32, f32, bool) {
        (f32::from_bits(self.rms.load(Relaxed)), f32::from_bits(self.peak.load(Relaxed)), self.clip.load(Relaxed) > 0)
    }

    pub(crate) fn render(&self, samples: Option<&[f32]>, frames: u32, rate: f32, reset: bool) {
        let (power, high) = samples.map(levels).unwrap_or_default();
        let seconds = frames as f32 / rate;
        // True RMS: the power is smoothed, so the reading does not depend on the block
        // size. It settles to 99% of a steady tone in 300 ms.
        let load = |value: &AtomicU32| if reset { 0. } else { f32::from_bits(value.load(Relaxed)) };
        let level = load(&self.rms);
        let level = (power + (level * level - power) * (-13.06 * seconds).exp()).sqrt();

        // Sample peak: the highest of the last 400 to 450 ms, then falling 24 dB per
        // second. Keep a separate full-scale latch so even a single over survives a
        // slow repaint.
        let part = (0.05 * rate) as u32;
        let from = if reset { 0 } else { self.at.load(Relaxed) };
        let to = from + frames;
        let slots = self.recent.len() as u32;
        let gone = if reset { 0..=slots } else { from / part + 1..=to / part };
        for n in gone.take(self.recent.len()) {
            self.recent[(n % slots) as usize].store(0, Relaxed);
        }
        let now = &self.recent[(to / part % slots) as usize];
        now.store(load(now).max(high).to_bits(), Relaxed);
        let top = self.recent.iter().map(load).fold(high, f32::max);
        let peak = top.max(load(&self.peak) * (-2.7631 * seconds).exp());
        let clip = if high >= 1.0 {
            (1.5 * rate) as u32
        } else if reset {
            0
        } else {
            self.clip.load(Relaxed).saturating_sub(frames)
        };
        self.at.store(to % (part * slots), Relaxed);
        self.clip.store(clip, Relaxed);
        self.rms.store(level.to_bits(), Relaxed);
        self.peak.store(peak.to_bits(), Relaxed);
    }
}

// Independent accumulators shorten the dependency chain of the two reductions.
// No allocations, locks, ARC or dispatch on the render path.
fn levels(samples: &[f32]) -> (f32, f32) {
    let mut sum = [0f32; 4];
    let mut high = [0f32; 4];
    let mut chunks = samples.chunks_exact(4);
    for chunk in &mut chunks {
        for i in 0..4 {
            sum[i] += chunk[i] * chunk[i];
            high[i] = high[i].max(chunk[i].abs());
        }
    }
    for &sample in chunks.remainder() {
        sum[0] += sample * sample;
        high[0] = high[0].max(sample.abs());
    }
    let power = sum.iter().sum::<f32>() / samples.len() as f32;
    let peak = high.into_iter().fold(0.0, f32::max);
    if power.is_finite() {
        (power, peak)
    } else {
        (0.0, 1.0)
    }
}

#[no_mangle]
extern "C" fn nu_meter_new(rate: f64) -> *mut Meter {
    Box::into_raw(Box::new(Meter {
        rate: rate as f32,
        enabled: AtomicBool::new(false),
        reset: AtomicBool::new(true),
        lanes: Default::default(),
    }))
}

// All calls require a live pointer from nu_meter_new. Release only after the
// graph has stopped and its render callback has been unregistered.
#[no_mangle]
unsafe extern "C" fn nu_meter_release(meter: *mut Meter) {
    drop(Box::from_raw(meter))
}

#[no_mangle]
unsafe extern "C" fn nu_meter_enable(meter: *const Meter, enabled: bool) {
    let meter = &*meter;
    meter.reset.store(true, Relaxed);
    meter.enabled.store(enabled, Relaxed);
}

// Each non-null input must point to 'frames' planar Float32 samples.
// A null left input means silence. A null right input mirrors mono.
#[no_mangle]
unsafe extern "C" fn nu_meter_render(
    meter: *const Meter,
    left: *const f32,
    right: *const f32,
    frames: u32,
) {
    let meter = &*meter;
    if frames == 0 || !meter.enabled.load(Relaxed) {
        return;
    }
    let reset = meter.reset.swap(false, Relaxed);
    let channel = |ptr: *const f32| {
        (!ptr.is_null()).then(|| std::slice::from_raw_parts(ptr, frames as usize))
    };
    let left = channel(left);
    let right = channel(right).or(left);
    meter.lanes[0].render(left, frames, meter.rate, reset);
    meter.lanes[1].render(right, frames, meter.rate, reset);
}

// The UI samples independent indicators. Only the audio thread mutates them.
#[no_mangle]
unsafe extern "C" fn nu_meter_read(
    meter: *const Meter,
    right: bool,
    level: *mut f32,
    peak: *mut f32,
) -> bool {
    let meter = &*meter;
    let lane = &meter.lanes[right as usize];
    if meter.reset.load(Relaxed) || !meter.enabled.load(Relaxed) {
        level.write(0.);
        peak.write(0.);
        return false;
    }
    level.write(f32::from_bits(lane.rms.load(Relaxed)));
    peak.write(f32::from_bits(lane.peak.load(Relaxed)));
    lane.clip.load(Relaxed) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ballistics_are_clocked_by_audio() {
        for (rate, block) in [(48_000, 480), (44_100, 441), (96_000, 960)] {
            let lane = Lane::default();
            let buffer = vec![0.5; block];
            let tick = |samples| lane.render(samples, block as u32, rate as f32, false);
            for _ in 0..30 {
                tick(Some(&buffer))
            }
            assert!((f32::from_bits(lane.rms.load(Relaxed)) - 0.495).abs() < 1e-4);
            for _ in 0..40 {
                tick(None)
            }
            assert_eq!(f32::from_bits(lane.peak.load(Relaxed)), 0.5);
            for _ in 0..100 {
                tick(None)
            }
            let rest = f32::from_bits(lane.peak.load(Relaxed));
            assert!((0.031..0.038).contains(&rest), "{rest}");
        }
    }

    #[test]
    fn the_average_is_the_same_for_every_block_size() {
        for hz in [45., 997.] {
            for block in [64usize, 512, 2048] {
                let lane = Lane::default();
                let mut worst = 0f32;
                for n in 0..96_000 / block {
                    let tone: Vec<f32> = (0..block)
                        .map(|i| (((n * block + i) as f64 * hz / 48_000.).fract() * std::f64::consts::TAU).sin() as f32)
                        .collect();
                    lane.render(Some(&tone), block as u32, 48_000., false);
                    if n * block > 48_000 {
                        worst = worst.max((20. * f32::from_bits(lane.rms.load(Relaxed)).log10() + 3.0103).abs());
                    }
                }
                assert!(worst < 0.25, "{hz} Hz, {block} frames: {worst} dB off");
            }
        }
    }

    #[test]
    fn every_peak_is_held_for_its_own_time() {
        let lane = Lane::default();
        let hits = [(0, 1.), (20, 0.9), (50, 0.8), (55, 0.5), (130, 0.7)];
        let mut recent = std::collections::VecDeque::from(vec![0f32; 40]);
        for n in 0..300 {
            let high = hits.iter().find(|hit| hit.0 == n).map_or(0., |hit| hit.1);
            let mut block = [0f32; 480];
            block[100] = high;
            lane.render(Some(&block), 480, 48_000., false);
            recent.pop_front();
            recent.push_back(high);
            let top = recent.iter().copied().fold(0., f32::max);
            let peak = f32::from_bits(lane.peak.load(Relaxed));
            assert!(peak >= top * 0.999, "{n}: {peak} under {top}");
        }
        assert!(f32::from_bits(lane.peak.load(Relaxed)) < 0.05);
    }

    #[test]
    fn mono_stereo_clipping_and_hiding() {
        unsafe {
            let m = nu_meter_new(48_000.);
            let mut l = [0.25; 481];
            let r = [-0.9; 481];
            l[480] = -1.;
            let run = |right| nu_meter_render(m, l.as_ptr(), right, 481);
            let read = |right| {
                let (mut rms, mut peak) = (0., 0.);
                let clip = nu_meter_read(m, right, &mut rms, &mut peak);
                (rms, peak, clip)
            };
            let silent = std::ptr::null();
            run(silent);
            assert_eq!(read(false), (0., 0., false));
            nu_meter_enable(m, true);
            run(r.as_ptr());
            assert!(read(false).2 && !read(true).2);
            assert_eq!(read(true).1, 0.9);
            assert!(read(false).0 < read(true).0);
            for _ in 0..149 {
                nu_meter_render(m, silent, silent, 480)
            }
            assert!(read(false).2);
            nu_meter_render(m, silent, silent, 480);
            assert!(!read(false).2);
            run(silent);
            assert!(read(false).2 && read(true).2);
            nu_meter_enable(m, false);
            assert_eq!(read(false), (0., 0., false));
            nu_meter_enable(m, true);
            nu_meter_render(m, silent, silent, 480);
            assert_eq!(read(true), (0., 0., false));
            nu_meter_release(m);
        }
    }
}
