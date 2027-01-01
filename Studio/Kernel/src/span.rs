use serde::Deserialize;

pub const LIMITS: [f64; 2] = [48., 255.];
pub const LEAST: f64 = 10.;
const TURNS: [f64; 4] = [2., 0.5, 4., 0.25];

#[derive(Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(from = "[f64; 2]")]
pub struct Span {
    pub low: f64,
    pub high: f64,
}

impl From<[f64; 2]> for Span {
    fn from([a, b]: [f64; 2]) -> Self {
        let low = a.min(b).round().clamp(LIMITS[0], LIMITS[1] - LEAST);
        Self { low, high: a.max(b).round().clamp(low + LEAST, LIMITS[1]) }
    }
}

impl Span {
    pub fn holds(self, bpm: f64) -> bool {
        (self.low..=self.high).contains(&bpm.round())
    }

    pub fn turn(self, bpm: f64, options: &[(f64, f64)]) -> Option<f64> {
        if self.holds(bpm) {
            return Some(1.);
        }
        let share = |turn: f64| options.iter().filter(|(at, _)| (at / (bpm * turn) - 1.).abs() < 0.01).map(|o| o.1).fold(0., f64::max);
        TURNS.into_iter().filter(|turn| self.holds(bpm * turn)).min_by(|a, b| share(*b).total_cmp(&share(*a)))
    }

    pub fn counted(self, bpm: f64) -> f64 {
        bpm * self.turn(bpm, &[]).unwrap_or(1.)
    }

    pub fn beside(self, bpm: f64, near: f64) -> Option<f64> {
        if self.holds(bpm) {
            return None;
        }
        let close = TURNS.into_iter().map(|turn| bpm * turn).find(|at| self.holds(*at) && (at / near - 1.).abs() < 0.04);
        Some(close.unwrap_or(self.counted(bpm))).filter(|at| *at != bpm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(low: f64, high: f64) -> Span {
        Span::from([low, high])
    }

    #[test]
    fn every_tempo_lands_in_each_of_the_ranges_of_rekordbox() {
        for range in [[70., 180.], [48., 95.], [58., 115.], [68., 135.], [78., 155.], [88., 175.], [98., 195.], [108., 215.], [118., 235.], [128., 255.]] {
            let span = Span::from(range);
            assert_eq!([span.low, span.high], range);
            for bpm in range {
                assert_eq!(span.counted(bpm), bpm);
            }
            for step in 4000..=25500 {
                let bpm = f64::from(step) / 100.;
                let next = span.counted(bpm);
                let turn = next / bpm;
                assert!([0.25, 0.5, 1., 2., 4.].contains(&turn), "{bpm} {next}");
                assert!(span.holds(next), "{bpm} {next} {range:?}");
                assert_eq!(span.holds(bpm), turn == 1.);
            }
        }
    }

    #[test]
    fn limits_count_and_rounding_passes_them() {
        let span = span(98., 195.);
        for (bpm, next) in [(98., 98.), (97.98, 97.98), (97.4, 194.8), (195., 195.), (195.4, 195.4), (196., 98.), (85., 170.), (43., 172.), (220., 110.), (400., 100.)] {
            assert_eq!(span.counted(bpm), next);
        }
    }

    #[test]
    fn a_narrow_range_that_fits_nothing_changes_nothing() {
        let span = span(120., 130.);
        for (bpm, next) in [(140., 140.), (87., 87.), (174., 174.), (64., 128.), (250., 125.), (31., 124.)] {
            assert_eq!(span.counted(bpm), next);
        }
        assert_eq!(span.turn(87., &[(87., 0.4), (130.5, 0.6)]), None);
    }

    #[test]
    fn the_evidence_decides_between_counts_that_fit() {
        let span = span(100., 255.);
        assert_eq!(span.turn(60., &[(60., 0.6), (120., 0.3), (240., 0.1)]), Some(2.));
        assert_eq!(span.turn(60., &[(60., 0.6), (120., 0.1), (240., 0.3)]), Some(4.));
        assert_eq!(span.turn(60., &[]), Some(2.));
        assert_eq!(span.turn(120., &[(120., 0.4), (240., 0.6)]), Some(1.));
    }

    #[test]
    fn a_known_tempo_takes_the_count_beside_the_song() {
        let span = span(100., 255.);
        assert_eq!(span.beside(120., 240.), None);
        assert_eq!(span.beside(60., 240.), Some(240.));
        assert_eq!(span.beside(60., 128.), Some(120.));
        assert_eq!(Span::from([120., 130.]).beside(87., 174.), None);
    }

    #[test]
    fn damaged_limits_are_repaired() {
        for (from, to) in [([195., 98.], (98., 195.)), ([0., 0.], (48., 58.)), ([300., 400.], (245., 255.)), ([120., 121.], (120., 130.)), ([97.6, 195.2], (98., 195.))] {
            let span: Span = serde_json::from_value(serde_json::json!(from)).unwrap();
            assert_eq!((span.low, span.high), to);
        }
        assert!(serde_json::from_str::<Span>("[98]").is_err());
        assert_eq!(serde_json::from_str::<Option<Span>>("null").unwrap(), None);
    }
}
