use crate::Result;
use serde_json::json;
use std::{
    fmt,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

static CANCELED: AtomicBool = AtomicBool::new(false);

pub fn cancel() {
    CANCELED.store(true, Ordering::Relaxed);
}
pub fn canceled() -> bool {
    CANCELED.load(Ordering::Relaxed)
}
#[cfg(test)]
pub fn reset() {
    CANCELED.store(false, Ordering::Relaxed);
}
#[cfg(test)]
type Work = Box<dyn FnOnce()>;
#[cfg(test)]
thread_local!(static WORK: std::cell::RefCell<Option<(&'static str, Work)>> = const { std::cell::RefCell::new(None) });
#[cfg(test)]
pub fn at(stage: &'static str, work: impl FnOnce() + 'static) {
    WORK.set(Some((stage, Box::new(work))));
}
#[cfg(test)]
fn reached(stage: &str) {
    if let Some((_, work)) = WORK.with_borrow_mut(|work| work.take_if(|(wanted, _)| *wanted == stage)) {
        work();
    }
}
pub fn check() -> Result<()> {
    if canceled() {
        return Err("Export canceled".into());
    }
    Ok(())
}

pub struct Canceled;

impl stick::files::Watch for Canceled {
    fn stopped(&self) -> bool {
        canceled()
    }
}

#[derive(Debug)]
pub struct Partial(pub String);
impl fmt::Display for Partial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Partial {}

pub struct Progress {
    live: bool,
    drive: Option<usize>,
    last: Option<(&'static str, Instant)>,
}
impl Progress {
    pub fn new(live: bool) -> Self {
        Self { live, drive: None, last: None }
    }
    pub fn of(live: bool, drive: usize) -> Self {
        Self { live, drive: Some(drive), last: None }
    }
    pub fn send(&mut self, stage: &'static str, done: usize, total: usize, title: &str, part: f64) {
        #[cfg(test)]
        reached(stage);
        let quiet = self
            .last
            .is_some_and(|(s, at)| s == stage && at.elapsed() < Duration::from_millis(60));
        if !self.live || quiet {
            return;
        }
        self.last = Some((stage, Instant::now()));
        let mut line = json!({"stage":stage,"done":done,"total":total,"title":title,"part":part.clamp(0., 1.)});
        if let Some(drive) = self.drive {
            line["drive"] = json!(drive);
        }
        println!("{line}");
    }
}
