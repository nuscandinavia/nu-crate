use super::*;

const BEAT: f64 = 0.5;
const FIRST: f64 = 0.25;
const NAN: f64 = f64::NAN;

struct Desk {
    hand: Hand,
    scene: Scene,
}

impl Desk {
    fn new(at: f64) -> Self {
        let scene = Scene { time: 100., at, cue: NAN, beat: BEAT, first: FIRST, end: 300., from: 0., to: 0., snaps: true, gridded: true, playing: true, busy: false };
        Desk { hand: Hand::default(), scene }
    }

    fn free(at: f64) -> Self {
        let mut desk = Desk::new(at);
        desk.scene.snaps = false;
        desk
    }

    fn tell(&mut self, what: u8, value: f64) -> Reply {
        let reply = self.hand.told(what, value, &self.scene);
        if reply.act == 3 {
            (self.scene.from, self.scene.to) = (reply.from, reply.to);
        }
        reply
    }

    fn wait(&mut self, seconds: f64) -> Reply {
        let mut last = NOTHING;
        for _ in 0..(seconds * 20.).round() as usize {
            (self.scene.time, self.scene.at) = (self.scene.time + 0.05, self.scene.at + 0.05);
            if self.scene.runs() && self.scene.at >= self.scene.to {
                self.scene.at -= self.scene.to - self.scene.from;
            }
            let reply = self.tell(5, 0.);
            if reply.act != 0 {
                last = reply;
            }
        }
        last
    }

    fn at(&mut self, at: f64) -> &mut Self {
        self.scene.time += (at - self.scene.at).abs();
        self.scene.at = at;
        self
    }

    fn tap(&mut self) -> Reply {
        let reply = self.tell(0, 0.);
        self.tell(1, 0.);
        reply
    }

    fn out(&mut self) -> Reply {
        let reply = self.tell(2, 0.);
        self.tell(3, 0.);
        reply
    }

    fn drop(&mut self) {
        (self.scene.from, self.scene.to) = (0., 0.);
        self.tell(8, NAN);
    }

    fn looping(at: f64, from: f64, to: f64) -> Self {
        let mut desk = Desk::new(at);
        (desk.scene.from, desk.scene.to) = (from, to);
        desk
    }
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn swift_sees_the_same_sizes() {
    assert_eq!((size_of::<Hand>(), size_of::<Scene>(), size_of::<Reply>()), (32, 72, 32));
}

#[test]
fn in_and_out_snap_like_cues() {
    let mut desk = Desk::new(10.31);
    assert_eq!(desk.tap(), marked(10.25));
    assert!(desk.hand.waits());
    let reply = desk.at(12.2).out();
    assert_eq!((reply.act, reply.from, reply.to, reply.beats), (3, 10.25, 12.25, 4.));
    assert!(!desk.hand.waits());
}

#[test]
fn in_and_out_are_exact_without_quantize() {
    let mut desk = Desk::free(10.31);
    assert_eq!(desk.tap(), marked(10.31));
    let reply = desk.at(12.2317).out();
    assert_eq!((reply.act, reply.from, reply.to, reply.beats), (3, 10.31, 12.2317, 0.));
    let mut desk = Desk::free(10.31);
    desk.tap();
    assert_eq!(desk.at(12.3104).out().beats, 4.);
}

#[test]
fn a_song_without_a_grid_is_never_snapped() {
    let mut desk = Desk::new(10.31);
    desk.scene.gridded = false;
    desk.tap();
    let reply = desk.at(12.31).out();
    assert_eq!((reply.from, reply.to, reply.beats), (10.31, 12.31, 0.));
}

#[test]
fn in_again_moves_the_start() {
    let mut desk = Desk::new(10.31);
    desk.tap();
    assert_eq!(desk.at(14.3).tap(), marked(14.25));
    let reply = desk.at(15.2).out();
    assert_eq!((reply.from, reply.to), (14.25, 15.25));
}

#[test]
fn out_alone_loops_from_the_cue() {
    let mut desk = Desk::new(20.2);
    desk.scene.cue = 18.25;
    let reply = desk.out();
    assert_eq!((reply.act, reply.from, reply.to, reply.beats), (3, 18.25, 20.25, 4.));
    for (cue, at) in [(NAN, 20.), (20.25, 20.2), (30.25, 20.), (18.25, 18.3), (18.25, 18.25 + 129. * BEAT)] {
        let mut desk = Desk::new(at);
        desk.scene.cue = cue;
        assert_eq!(desk.out(), NOTHING, "{cue} {at}");
    }
}

#[test]
fn out_before_in_is_ignored_and_the_mark_stays() {
    for mut desk in [Desk::new(20.25), Desk::free(20.25)] {
        desk.tap();
        assert_eq!(desk.at(18.).out(), NOTHING);
        assert!(desk.hand.waits());
        assert_eq!(desk.at(21.25).out().act, 3);
    }
}

#[test]
fn a_fast_out_gives_one_beat_or_the_exact_length() {
    let mut desk = Desk::new(10.4);
    desk.tap();
    let reply = desk.at(10.45).out();
    assert_eq!((reply.from, reply.to, reply.beats), (10.25, 10.75, 1.));
    let mut desk = Desk::free(10.4);
    desk.tap();
    let reply = desk.at(10.52).out();
    assert_eq!((reply.from, reply.to, reply.beats), (10.4, 10.52, 0.));
    let mut desk = Desk::free(10.4);
    desk.tap();
    let reply = desk.at(10.401).out();
    assert!(close(reply.to - reply.from, LEAST));
}

#[test]
fn short_beat_lengths_keep_their_name() {
    for (part, beats) in [(0.25, 0.5), (0.125, 0.25), (0.0625, 0.125), (0.375, 0.75), (0.75, 1.5), (0.3, 0.)] {
        let mut desk = Desk::free(10.);
        desk.tap();
        assert_eq!(desk.at(10. + part).out().beats, beats, "{part}");
    }
}

#[test]
fn loops_stop_at_both_ends_of_the_song() {
    let mut desk = Desk::free(-0.4);
    assert_eq!(desk.tap(), marked(0.));
    assert_eq!(desk.at(1.).out().from, 0.);
    let mut desk = Desk::free(299.);
    desk.tap();
    assert_eq!(desk.at(301.).out().to, 300.);
    let mut desk = Desk::free(300.);
    desk.tap();
    assert_eq!(desk.out(), TOO_FAR);
    assert!(desk.hand.waits());
}

#[test]
fn holding_in_makes_four_beats() {
    let mut desk = Desk::new(10.3);
    desk.tell(0, 0.);
    assert_eq!(desk.wait(0.9), NOTHING);
    let reply = desk.wait(0.2);
    assert_eq!((reply.act, reply.from, reply.to, reply.beats), (3, 10.25, 12.25, 4.));
    assert_eq!(desk.wait(3.), NOTHING);
    desk.tell(1, 0.);
    assert_eq!((desk.hand.edge, desk.hand.held), (0, 0));
}

#[test]
fn holding_in_does_nothing_on_a_paused_song_or_after_a_tap() {
    let mut desk = Desk::new(10.3);
    desk.scene.playing = false;
    desk.tell(0, 0.);
    assert_eq!(desk.wait(3.), NOTHING);
    let mut desk = Desk::new(10.3);
    desk.tap();
    assert_eq!(desk.wait(3.), NOTHING);
    assert!(desk.hand.waits());
}

#[test]
fn a_device_that_sends_its_own_long_press_gets_one_loop() {
    let mut desk = Desk::new(10.3);
    desk.tell(0, 0.);
    desk.wait(0.5);
    let reply = desk.tell(6, 4.);
    assert_eq!((reply.act, reply.from, reply.to, reply.beats), (3, 10.25, 12.25, 4.));
    assert_eq!(desk.wait(2.), NOTHING);
    desk.tell(1, 0.);
    let mut desk = Desk::new(10.3);
    desk.tell(0, 0.);
    desk.wait(1.1);
    assert_eq!(desk.tell(6, 4.), TAKEN);
    assert_eq!(desk.tell(6, 4.), NOTHING);
    desk.tell(1, 0.);
    assert_eq!(desk.tell(6, 4.), NOTHING);
}

#[test]
fn a_loop_button_without_in_held_is_left_alone() {
    let mut desk = Desk::new(10.3);
    assert_eq!(desk.tell(6, 4.), NOTHING);
    desk.tap();
    assert_eq!(desk.tell(6, 4.), NOTHING);
}

#[test]
fn a_press_while_looping_adjusts_and_a_second_press_ends_it() {
    for (which, edge) in [(0, START), (2, END)] {
        let mut desk = Desk::looping(11., 10.25, 12.25);
        assert_eq!(desk.tell(which, 0.), TAKEN);
        desk.tell(which + 1, 0.);
        assert_eq!(desk.hand.edge, edge);
        desk.tell(which, 0.);
        desk.tell(which + 1, 0.);
        assert_eq!(desk.hand.edge, 0);
        assert_eq!((desk.scene.from, desk.scene.to), (10.25, 12.25));
    }
}

#[test]
fn the_other_button_switches_the_edge() {
    let mut desk = Desk::looping(11., 10.25, 12.25);
    desk.tap();
    desk.out();
    assert_eq!(desk.hand.edge, END);
    desk.tap();
    assert_eq!(desk.hand.edge, START);
}

#[test]
fn holding_and_turning_ends_with_the_release() {
    let mut desk = Desk::looping(11., 10.25, 12.25);
    desk.tell(2, 0.);
    let reply = desk.tell(4, 0.1);
    assert!(reply.act == 3 && close(reply.to, 12.35) && reply.beats == 0.);
    assert_eq!(desk.hand.edge, END);
    desk.tell(3, 0.);
    assert_eq!(desk.hand.edge, 0);
}

#[test]
fn the_wheel_moves_the_edge_and_stays_within_its_limits() {
    let mut desk = Desk::looping(11., 10.25, 12.25);
    desk.tap();
    let mut moved = 0;
    for _ in 0..1000 {
        moved += (desk.tell(4, 0.0001).act == 3) as usize;
    }
    assert!((99..=101).contains(&moved) && (desk.scene.from - 10.35).abs() < 0.0011, "{moved} {}", desk.scene.from);
    desk.tell(4, 50.);
    assert!(close(desk.scene.to - desk.scene.from, LEAST));
    desk.tell(4, -500.);
    assert_eq!(desk.scene.from, 0.);
    desk.out();
    desk.tell(4, 500.);
    assert!(close(desk.scene.to, LONGEST * BEAT));
    desk.tell(4, -500.);
    assert!(close(desk.scene.to, LEAST));
    let mut desk = Desk::looping(298., 297.25, 299.25);
    desk.out();
    desk.tell(4, 9.);
    assert_eq!(desk.scene.to, 300.);
    assert_eq!(desk.tell(4, f64::NAN), TAKEN);
    assert_eq!(desk.scene.to, 300.);
}

#[test]
fn back_on_the_beat_is_a_beat_loop_again() {
    let mut desk = Desk::looping(11., 10.25, 12.25);
    desk.out();
    assert_eq!(desk.tell(4, 0.02).beats, 0.);
    assert_eq!(desk.tell(4, -0.02).beats, 4.);
    assert_eq!(desk.tell(4, 0.5).beats, 5.);
}

#[test]
fn a_longer_loop_than_the_limit_can_still_shrink() {
    let mut desk = Desk::looping(20., 10.25, 10.25 + 200. * BEAT);
    desk.out();
    assert_eq!(desk.tell(4, 1.), TAKEN);
    assert!(close(desk.tell(4, -1.).to, 109.25));
    desk.tap();
    assert_eq!(desk.tell(4, -1.), TAKEN);
    assert!(close(desk.tell(4, 1.).from, 11.25));
}

#[test]
fn ten_quiet_seconds_end_the_adjusting() {
    let mut desk = Desk::looping(11., 10.25, 12.25);
    desk.out();
    desk.wait(9.);
    desk.tell(4, 0.01);
    desk.wait(9.);
    assert_eq!(desk.hand.edge, END);
    desk.wait(1.2);
    assert_eq!(desk.hand.edge, 0);
    desk.tell(2, 0.);
    desk.wait(15.);
    assert_eq!(desk.hand.edge, END);
}

#[test]
fn the_wheel_is_free_when_nothing_is_adjusted() {
    assert_eq!(Desk::looping(11., 10.25, 12.25).tell(4, 1.), NOTHING);
    let mut desk = Desk::new(11.);
    desk.tap();
    assert_eq!(desk.tell(4, 1.), NOTHING);
}

#[test]
fn a_mark_left_far_behind_goes_away() {
    let mut desk = Desk::new(10.25);
    desk.tap();
    desk.at(10.25 + 127. * BEAT).tell(5, 0.);
    assert!(desk.hand.waits());
    desk.at(10.25 + 129. * BEAT).tell(5, 0.);
    assert!(!desk.hand.waits());
    let mut desk = Desk::new(100.25);
    desk.tap();
    desk.at(100.25 - 127. * BEAT).tell(5, 0.);
    assert!(desk.hand.waits());
    desk.at(100.25 - 129. * BEAT).tell(5, 0.);
    assert!(!desk.hand.waits());
}

#[test]
fn a_new_song_an_exit_or_another_loop_clears_the_mark() {
    let mut desk = Desk::new(10.25);
    desk.tap();
    desk.tell(9, 0.);
    assert!(!desk.hand.waits());
    desk.tap();
    assert_eq!(desk.tell(7, 0.), TAKEN);
    assert!(!desk.hand.waits());
    assert_eq!(desk.tell(7, 0.), NOTHING);
    desk.tap();
    desk.tell(8, 20.);
    assert!(!desk.hand.waits());
}

#[test]
fn a_jump_keeps_the_mark() {
    let mut desk = Desk::new(10.25);
    desk.tap();
    desk.at(30.25).tell(5, 0.);
    desk.at(12.25).tell(5, 0.);
    let reply = desk.out();
    assert_eq!((reply.from, reply.to), (10.25, 12.25));
}

#[test]
fn a_loop_from_elsewhere_ends_the_adjusting() {
    let mut desk = Desk::new(10.25);
    desk.tap();
    desk.at(12.25).out();
    desk.out();
    assert_eq!(desk.hand.edge, END);
    desk.tell(8, 10.25);
    assert_eq!(desk.hand.edge, 0);
}

#[test]
fn leaving_the_loop_ends_the_adjusting() {
    let mut desk = Desk::new(10.25);
    desk.tap();
    desk.at(12.25).out();
    desk.out();
    assert_eq!(desk.hand.edge, END);
    desk.drop();
    assert_eq!((desk.hand.edge, desk.hand.waits()), (0, false));
}

#[test]
fn a_waiting_hot_cue_blocks_the_out() {
    let mut desk = Desk::new(10.25);
    desk.tap();
    desk.scene.busy = true;
    assert_eq!(desk.at(12.25).out(), NOTHING);
    assert!(desk.hand.waits());
}
