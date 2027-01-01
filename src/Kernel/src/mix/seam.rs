use super::*;

const SEAM: i64 = 128;

impl Deck {
    pub(super) fn sew(&self, soft: bool) {
        if let Some(reel) = unsafe { self.tape.reel.as_ref() } {
            reel.seam.store(if soft { SEAM as u32 } else { 0 }, Relaxed);
        }
    }
}

impl Reel {
    pub(super) fn sewn(&self) -> i64 {
        self.seam.load(Relaxed).into()
    }

    pub(super) fn looped(&self, head: &Head, index: i64) -> [f32; 2] {
        let fresh = self.frame(head.map(index));
        let Some((at, level)) = head.tail(index, self.sewn()) else { return fresh };
        let old = self.frame(at);
        [0, 1].map(|side| old[side] + (fresh[side] - old[side]) * level)
    }
}

impl Head {
    pub(super) fn tail(&self, index: i64, seam: i64) -> Option<(i64, f32)> {
        let (a, b) = self.span.filter(|_| seam > 0)?;
        let (first, last) = (a.round() as i64, b.round() as i64);
        let (seam, since) = (seam.min((last - first) / 2), self.within(index) - first);
        ((0..seam).contains(&since) && (index >= last || self.wrapped)).then(|| (self.real(last + since), (since + 1) as f32 / (seam + 1) as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 44100.;
    const START: f64 = 10.0123;

    struct Desk(*mut Rack, *mut Reel, u64);

    impl Desk {
        fn new(wave: impl Fn(f64) -> f32) -> Self {
            let rack = nu_rack_new();
            unsafe { nu_rack_open(rack, RATE) };
            let data: Vec<f32> = (0..(RATE * 40.) as usize).map(|i| wave(i as f64 / RATE)).collect();
            let reel = nu_reel_new(data.len(), RATE, true);
            for (chunk, part) in data.chunks(CHUNK).enumerate() {
                unsafe { nu_reel_fill(reel, chunk, part.as_ptr(), part.as_ptr(), part.len()) }
            }
            unsafe { nu_rack_send(rack, 0, 11, 0, 0., 0., 0., reel) };
            Desk(rack, reel, 1)
        }

        fn send(&self, code: u32, a: f64, b: f64, c: f64) {
            unsafe { nu_rack_send(self.0, 0, code, 0, a, b, c, null_mut()) };
        }

        fn run(&mut self, frames: usize) -> Vec<f32> {
            unsafe { nu_rack_commit(self.0) };
            let mut out = vec![];
            while out.len() < frames {
                let count = 512.min(frames - out.len());
                self.2 += 1;
                let (mut left, mut right) = (vec![0.; count], vec![0.; count]);
                for deck in 0..DECKS {
                    unsafe { nu_rack_render(self.0, deck as u32, self.2, count as u32, left.as_mut_ptr(), right.as_mut_ptr()) };
                    if deck == 0 {
                        out.extend(&left);
                    }
                }
            }
            out
        }

        fn at(&mut self) -> f64 {
            self.2 += 1;
            unsafe { nu_rack_settle(self.0, self.2) };
            let mut at = 0.;
            assert!(unsafe { nu_rack_head(self.0, 0, self.2, 0, &mut at) });
            at
        }
    }

    impl Drop for Desk {
        fn drop(&mut self) {
            unsafe {
                drop(Box::from_raw(self.0));
                nu_reel_release(self.1);
            }
        }
    }

    fn hiss(t: f64) -> f32 {
        let mut x = (t * RATE).round() as u64 ^ (5 << 40);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        ((x ^ (x >> 31)) >> 40) as f32 / (1 << 23) as f32 * 0.5 - 0.5
    }

    fn bass(t: f64) -> f32 {
        (0.8 * (t * 55. * 2. * PI).sin()) as f32
    }

    fn steepest(out: &[f32]) -> f32 {
        out.windows(2).map(|two| (two[1] - two[0]).abs()).fold(0., f32::max)
    }

    #[test]
    fn a_free_loop_is_exact_outside_its_seam() {
        for length in [0.0317, 0.41739, 1.7301] {
            let mut desk = Desk::new(hiss);
            desk.send(2, START - 0.5, 0., 0.);
            desk.send(6, START, START + length, 1.);
            desk.send(0, 0., 0., 0.);
            let out = desk.run((RATE * 6.) as usize);
            let (from, first, whole) = ((START - 0.5) * RATE, START * RATE, length * RATE);
            let mut odd = 0;
            for (i, &x) in out.iter().enumerate().skip(TAIL) {
                let past = from + i as f64 - first;
                let since = if past < whole { past } else { past % whole };
                if !(-1..=1).any(|by| x == hiss(((first + since).round() + f64::from(by)) / RATE)) {
                    odd += 1;
                    assert!(past >= whole && (since < SEAM as f64 + 2. || since > whole - 2.), "{length} {i} {since}");
                }
            }
            assert!(odd > 0);
        }
    }

    #[test]
    fn a_bass_note_does_not_click_at_the_seam() {
        let calm = 0.8 * (55. * 2. * PI / RATE) as f32;
        for (rate, lock) in [(1., 1.), (1.03, 0.), (1.03, 1.)] {
            for length in [0.4215, 1.1033] {
                let play = |soft: f64| {
                    let mut desk = Desk::new(bass);
                    desk.send(5, lock, 0., 0.);
                    desk.send(4, rate, 0., 0.);
                    desk.send(2, START, 0., 0.);
                    desk.send(6, START, START + length, soft);
                    desk.send(0, 0., 0., 0.);
                    steepest(&desk.run((RATE * 5.) as usize)[4096..])
                };
                let (hard, soft) = (play(0.), play(1.));
                println!("{rate} {lock} {length}: steepest step {hard:.4} hard, {soft:.4} soft, {calm:.4} in the note itself");
                assert!(soft < calm * 6., "{rate} {lock} {length} {soft}");
                assert!(hard > soft);
            }
        }
    }

    #[test]
    fn a_free_loop_in_reverse_does_not_click_either() {
        let calm = 0.8 * (55. * 2. * PI / RATE) as f32;
        for (rate, lock) in [(1., 1.), (1.03, 0.), (1.03, 1.)] {
            for length in [0.4215, 1.1033] {
                let play = |soft: f64| {
                    let mut desk = Desk::new(bass);
                    desk.send(5, lock, 0., 0.);
                    desk.send(4, rate, 0., 0.);
                    desk.send(2, START, 0., 0.);
                    desk.send(6, START, START + length, soft);
                    desk.send(0, 0., 0., 0.);
                    desk.run(TAIL);
                    desk.send(35, 0., 0., 0.);
                    desk.run(4096);
                    let out = desk.run((RATE * 5.) as usize);
                    let at = desk.at();
                    assert!((START..START + length).contains(&at), "{at}");
                    steepest(&out)
                };
                let (hard, soft) = (play(0.), play(1.));
                assert!(soft < calm * 6., "{rate} {lock} {length} {soft}");
                assert!(hard > soft);
            }
        }
    }

    #[test]
    fn parts_at_full_volume_give_the_song_at_the_seam_too() {
        for back in [false, true] {
            let play = |quiet: f64| {
                let mut desk = Desk::new(bass);
                let frames = unsafe { (*desk.1).frames };
                let none = vec![0i16; CHUNK * 2];
                for chunk in 0..frames.div_ceil(CHUNK) {
                    let song: Vec<i16> = (chunk * CHUNK..(chunk + 1) * CHUNK).flat_map(|i| [(bass(i as f64 / RATE) * 32768.) as i16; 2]).collect();
                    unsafe { stems::nu_stems_fill(desk.1, chunk, song.as_ptr(), none.as_ptr(), none.as_ptr()) };
                }
                desk.send(5, 1., 0., 0.);
                desk.send(2, START, 0., 0.);
                desk.send(6, START, START + 0.4215, 1.);
                for part in 1..4 {
                    desk.send(48, quiet, part as f64, 1.);
                }
                desk.send(0, 0., 0., 0.);
                desk.run(TAIL);
                if back {
                    desk.send(35, 0., 0., 0.);
                }
                desk.run(4096);
                desk.run((RATE * 2.) as usize)
            };
            let (song, alone) = (play(1.), play(0.));
            let far = song.iter().zip(&alone).map(|(a, b)| (a - b).abs()).fold(0., f32::max);
            assert!(far < 0.001, "{back} {far}");
        }
    }

    #[test]
    fn a_late_out_comes_back_to_the_right_place_without_a_click() {
        for late in [0.004, 0.031, 0.2] {
            for (rate, lock) in [(1., 1.), (1.03, 1.), (0.97, 0.)] {
                let mut desk = Desk::new(bass);
                desk.send(5, lock, 0., 0.);
                desk.send(4, rate, 0., 0.);
                desk.send(2, START, 0., 0.);
                desk.send(0, 0., 0., 0.);
                desk.run(512 * 100);
                let end = desk.at() - late;
                desk.send(6, START, end, 1.);
                let out = desk.run(512 * 20);
                let there = START + (late + 512. * 20. / RATE * rate) % (end - START);
                assert!((desk.at() - there).abs() < 1e-6, "{late} {rate} {} {there}", desk.at());
                assert!(steepest(&out) < 0.8 * (55. * 2. * PI / RATE) as f32 * 5., "{late} {rate} {}", steepest(&out));
            }
        }
    }

    #[test]
    fn a_moved_edge_keeps_the_place() {
        let calm = 0.8 * (55. * 2. * PI / RATE) as f32;
        for slip in [0., 1.] {
            let mut desk = Desk::new(bass);
            desk.send(27, slip, 0., 0.);
            desk.send(2, START, 0., 0.);
            desk.send(6, START, START + 1.2, 1.);
            desk.send(0, 0., 0., 0.);
            desk.run(TAIL);
            let mut at = START + TAIL as f64 / RATE;
            let mut played = at;
            let (mut from, mut to) = (START, START + 1.2);
            let mut worst = 0f32;
            for step in 0..400 {
                match step {
                    1..=80 => to += 0.001,
                    100..=180 => from += 0.001,
                    200..=300 => to -= 0.005,
                    _ => {}
                }
                desk.send(6, from, to, 1.);
                worst = worst.max(steepest(&desk.run(512)));
                (at, played) = (at + 512. / RATE, played + 512. / RATE);
                if at >= to {
                    at = from + (at - from) % (to - from);
                }
                assert!((desk.at() - at).abs() < 1e-6, "{slip} {step} {} {at}", desk.at());
            }
            assert!(worst < calm * 6., "{worst}");
            desk.send(6, 0., 0., 0.);
            desk.run(512);
            let there = if slip > 0. { played } else { at };
            assert!((desk.at() - there - 512. / RATE).abs() < 1e-6, "{slip} {} {there}", desk.at());
        }
    }

    #[test]
    fn a_beat_loop_keeps_its_hard_seam() {
        let mut desk = Desk::new(hiss);
        desk.send(6, START, START + 0.4, 1.);
        desk.send(6, START, START + 0.4, 0.);
        desk.run(512);
        assert_eq!(unsafe { &*desk.1 }.sewn(), 0);
        desk.send(6, START, START + 0.4, 1.);
        desk.run(512);
        assert_eq!(unsafe { &*desk.1 }.sewn(), SEAM);
    }
}
