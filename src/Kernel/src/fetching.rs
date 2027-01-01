const ENGINE: u32 = 1;
const HERE: u32 = 2;
const RUNNING: u32 = 4;
const CANCELED: u32 = 8;
const ASKED: u32 = 16;
const ONLINE: u32 = 32;
const COSTLY: u32 = 64;
const RETURNED: u32 = 128;
const SPENT: u32 = 256;

const PAUSES: [f64; 3] = [30., 120., 600.];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Rest,
    Start,
    Later(f64),
    Offline,
    Costly,
}

fn next(flags: u32, tries: u32, since: f64) -> Next {
    let is = |fact: u32| flags & fact != 0;
    if !is(ENGINE) || is(HERE) {
        return Next::Rest;
    }
    if is(ASKED) {
        return if is(RUNNING) { Next::Rest } else { Next::Start };
    }
    if is(CANCELED) || is(SPENT) {
        return Next::Rest;
    }
    if !is(ONLINE) {
        return Next::Offline;
    }
    if is(COSTLY) {
        return Next::Costly;
    }
    if is(RUNNING) {
        return Next::Rest;
    }
    let pause = match tries {
        0 => return Next::Start,
        _ if is(RETURNED) => PAUSES[0],
        n => match PAUSES.get(n as usize - 1) {
            Some(pause) => *pause,
            None => return Next::Rest,
        },
    };
    let left = pause - since.max(0.);
    if left > 0. { Next::Later(left) } else { Next::Start }
}

#[no_mangle]
pub extern "C" fn nu_studio_model_next(flags: u32, tries: u32, since: f64) -> f64 {
    match next(flags, tries, since) {
        Next::Start => 0.,
        Next::Later(left) => left,
        Next::Rest => -1.,
        Next::Offline => -2.,
        Next::Costly => -3.,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: u32 = ENGINE | ONLINE;

    #[test]
    fn the_first_launch_starts_by_itself() {
        assert_eq!(next(READY, 0, 0.), Next::Start);
        assert_eq!(nu_studio_model_next(READY, 0, 0.), 0.);
    }

    #[test]
    fn nothing_starts_without_an_engine_or_with_the_model() {
        for facts in [ONLINE, READY | HERE, ONLINE | ASKED, READY | HERE | ASKED] {
            assert_eq!(next(facts, 0, 0.), Next::Rest, "{facts}");
        }
    }

    #[test]
    fn a_cancel_holds_until_a_person_asks() {
        for more in [0, ONLINE, ONLINE | RETURNED, ONLINE | COSTLY] {
            for tries in 0..5 {
                assert_eq!(next(ENGINE | CANCELED | more, tries, 1e9), Next::Rest);
            }
        }
        assert_eq!(next(READY | CANCELED | ASKED, 0, 0.), Next::Start);
    }

    #[test]
    fn it_waits_for_a_normal_connection() {
        for running in [0, RUNNING] {
            assert_eq!(next(ENGINE | running, 0, 0.), Next::Offline);
            assert_eq!(next(READY | COSTLY | running, 0, 0.), Next::Costly);
        }
        assert_eq!(nu_studio_model_next(ENGINE, 0, 0.), -2.);
        assert_eq!(nu_studio_model_next(READY | COSTLY, 0, 0.), -3.);
    }

    #[test]
    fn a_person_starts_it_on_any_connection() {
        for facts in [ENGINE, READY, READY | COSTLY, READY | SPENT] {
            assert_eq!(next(facts | ASKED, 9, 0.), Next::Start);
            assert_eq!(next(facts | ASKED | RUNNING, 9, 0.), Next::Rest);
        }
    }

    #[test]
    fn one_download_at_a_time() {
        assert_eq!(next(READY | RUNNING, 0, 0.), Next::Rest);
        assert_eq!(nu_studio_model_next(READY | RUNNING, 0, 0.), -1.);
    }

    #[test]
    fn failures_wait_longer_each_time_and_then_for_the_next_launch() {
        for (tries, pause) in [(1, 30.), (2, 120.), (3, 600.)] {
            assert_eq!(next(READY, tries, 0.), Next::Later(pause));
            assert_eq!(next(READY, tries, pause - 1.), Next::Later(1.));
            assert_eq!(next(READY, tries, pause), Next::Start);
            assert_eq!(next(READY, tries, -5.), Next::Later(pause));
        }
        for tries in [4, 5, u32::MAX] {
            assert_eq!(next(READY, tries, 1e9), Next::Rest);
        }
    }

    #[test]
    fn a_connection_that_returns_gives_another_chance_but_never_at_once() {
        for tries in [1, 3, 4, 40] {
            assert_eq!(next(READY | RETURNED, tries, 0.), Next::Later(30.));
            assert_eq!(next(READY | RETURNED, tries, 31.), Next::Start);
        }
    }

    #[test]
    fn a_wrong_file_or_a_full_disk_waits_for_the_next_launch() {
        for tries in 1..5 {
            assert_eq!(next(READY | SPENT, tries, 1e9), Next::Rest);
            assert_eq!(next(READY | SPENT | RETURNED, tries, 1e9), Next::Rest);
            assert_eq!(next(ENGINE | SPENT, tries, 1e9), Next::Rest);
        }
    }

    #[test]
    fn a_clock_that_cannot_be_read_still_waits() {
        assert_eq!(next(READY, 1, f64::NAN), Next::Later(30.));
    }
}
