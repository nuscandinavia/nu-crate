use super::level::Level;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cost {
    pub question: f64,
    pub track: f64,
    pub answer: f64,
    pub again: [f64; 2],
}

pub const CACHED: f64 = 0.;
pub const UNSURE: f64 = 0.3;
pub const WEIGHTS: [f64; 3] = [1., 0.1, 6.];

pub const NOTE: Cost = Cost { question: 3290., track: 50., answer: 50., again: [0., 0.] };

const REVIEW: [Cost; 4] = [
    Cost { question: 4040., track: 103., answer: 146., again: [0., 0.] },
    Cost { question: 4040., track: 103., answer: 123., again: [0., 0.] },
    Cost { question: 4040., track: 103., answer: 146., again: [0., 0.] },
    Cost { question: 4040., track: 105., answer: 580., again: [0.25, 0.25] },
];

const QUIET: [Cost; 3] = [
    Cost { question: 3810., track: 174., answer: 32., again: [0., 0.] },
    Cost { question: 3840., track: 172., answer: 34., again: [0., 0.] },
    Cost { question: 3840., track: 200., answer: 50., again: [0.65, 0.12] },
];

pub fn of(ship: bool, level: Level) -> Cost {
    match level as usize {
        at @ 1.. if ship => QUIET[at - 1],
        at => REVIEW[at],
    }
}
