use super::{axis, kind::Trust, rank::Weights, Axis};

pub const AXES: usize = 8;
pub(super) const SHAPE: [Axis; AXES] = [
    axis(1, -4.5904, 2.1886),
    axis(16, 2.1241, 0.5758),
    axis(21, 2.6523, 1.6461),
    axis(12, 0.3460, 0.2427),
    axis(18, 0.4967, 0.1651),
    axis(7, -15.1663, 2.9977),
    axis(30, 616.0000, 213.6719),
    axis(11, -24.3566, 5.4451),
];
pub(super) const DRIVE: [(Axis, f32); 4] = [
    (axis(0, 51.1001, 1.9049), 1.4200),
    (axis(8, -16.4202, 3.0169), 0.4640),
    (axis(14, 1.2178, 0.4608), 0.3430),
    (axis(15, 1.7316, 0.4609), 0.2150),
];
pub(super) const PACE: f32 = 0.2580;
pub(super) const MIDDLE: f32 = 0.2355;
pub(super) const WIDTH: f32 = 1.7540;

pub const WEIGHTS: Weights = Weights {
    pitch: -0.35,
    off: 0.0286,
    far: 0.0768,
    half: 0.0000,
    exact: 0.0515,
    key: [0., 2.2, 1.6, 1.5, -0.4, -1., -2.5],
    shifted: -0.25,
    apart: -0.2400,
    drop: -0.1000,
    sound: [-0.2086, -0.1343, -0.1145, -0.1006, -0.1105, -0.0571, -0.1964, -0.1341],
    genre: 1.5,
    kind: 1.,
    least: -4.,
    kick: -0.3,
    trust: Trust { genre: 1., people: 0.75, label: 0.5, style: 0.9, alike: 0.2, doubt: 0.02 },
    year: -0.2984,
    people: 1.9597,
    album: 0.9846,
    label: 0.2182,
    next: 1.4591,
    near: 0.6829,
    together: 0.5449,
    again: 1.9811,
    lately: 0.5000,
    stars: 0.8600,
    liked: 0.1950,
    heard: -6.,
    rest: 1.5,
};
