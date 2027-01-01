use crate::{
    files::{Step, Watch},
    model::{broken, Fault, Result},
};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, PoisonError,
    },
    thread,
};

const MOST: usize = 12;

struct Turn<'a> {
    watch: &'a dyn Watch,
    failed: &'a AtomicUsize,
    at: usize,
}

impl Watch for Turn<'_> {
    fn stopped(&self) -> bool {
        self.failed.load(Ordering::Relaxed) < self.at || self.watch.stopped()
    }

    fn step(&self, step: Step) {
        self.watch.step(step);
    }
}

pub fn hands() -> usize {
    thread::available_parallelism().map_or(2, usize::from).clamp(1, MOST)
}

pub fn each<T: Send>(count: usize, watch: &dyn Watch, work: &(dyn Fn(usize, &dyn Watch) -> Result<T> + Sync)) -> Result<Vec<T>> {
    let (next, failed) = (AtomicUsize::new(0), AtomicUsize::new(usize::MAX));
    let faults = Mutex::new(Vec::<(usize, Fault)>::new());
    let one = || {
        let mut done = vec![];
        while failed.load(Ordering::Relaxed) == usize::MAX && !watch.stopped() {
            let at = next.fetch_add(1, Ordering::Relaxed);
            if at >= count {
                break;
            }
            match work(at, &Turn { watch, failed: &failed, at }) {
                Ok(value) => done.push((at, value)),
                Err(fault) => {
                    faults.lock().unwrap_or_else(PoisonError::into_inner).push((at, fault));
                    failed.fetch_min(at, Ordering::Relaxed);
                }
            }
        }
        done
    };
    let mut all = thread::scope(|scope| {
        let jobs: Vec<_> = (0..hands().min(count)).map(|_| scope.spawn(one)).collect();
        jobs.into_iter().flat_map(|job| job.join().unwrap_or_default()).collect::<Vec<_>>()
    });
    watch.check()?;
    let faults = faults.into_inner().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, fault)) = faults.into_iter().min_by_key(|(at, _)| *at) {
        return Err(fault);
    }
    if all.len() != count {
        return broken("The work on the songs ended early");
    }
    all.sort_unstable_by_key(|(at, _)| *at);
    Ok(all.into_iter().map(|(_, value)| value).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{files::Unwatched, model::refuse};
    use std::time::Duration;

    #[test]
    fn answers_come_in_order() {
        let found = each(1000, &Unwatched, &|at, _| Ok(at * 2)).unwrap();
        assert!(found.iter().enumerate().all(|(at, value)| *value == at * 2));
        assert!(each(0, &Unwatched, &|at, _| Ok(at)).unwrap().is_empty());
    }

    #[test]
    fn the_first_song_with_an_error_counts() {
        for _ in 0..50 {
            let found = each(200, &Unwatched, &|at, watch| {
                if at == 3 {
                    thread::sleep(Duration::from_millis(2));
                    watch.check()?;
                }
                if at >= 3 { refuse(format!("song {at}")) } else { Ok(()) }
            });
            assert_eq!(found.unwrap_err().to_string(), "song 3");
        }
    }

    #[test]
    fn a_stop_ends_the_work() {
        struct Now(AtomicUsize);
        impl Watch for Now {
            fn stopped(&self) -> bool {
                self.0.fetch_add(1, Ordering::Relaxed) > 20
            }
        }
        assert!(matches!(each(1000, &Now(AtomicUsize::new(0)), &|_, watch| watch.check()), Err(Fault::Stopped)));
    }

    #[test]
    fn a_panic_is_an_error() {
        assert!(each(20, &Unwatched, &|at, _| { assert!(at != 7, "wanted by the test"); Ok(()) }).is_err());
    }
}
