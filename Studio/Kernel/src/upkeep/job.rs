use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

const HANDS: usize = 3;
const WAITED: u32 = 0x19;

extern "C" {
    fn pthread_set_qos_class_self_np(class: u32, below: i32) -> i32;
}

pub fn waited() {
    unsafe { pthread_set_qos_class_self_np(WAITED, 0) };
}

#[derive(Default)]
pub struct Job {
    pub stop: AtomicBool,
    pub stage: AtomicU32,
    pub done: AtomicUsize,
    pub total: AtomicUsize,
}

impl Job {
    pub fn on(&self) -> bool {
        !self.stop.load(Relaxed)
    }

    pub fn enter(&self, stage: u32, total: usize) {
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
        self.stage.store(stage, Relaxed);
    }

    pub fn each<T: Sync, R: Send>(&self, items: &[T], work: impl Fn(&T) -> R + Sync) -> Option<Vec<R>> {
        let next = AtomicUsize::new(0);
        let found = Mutex::new(Vec::with_capacity(items.len()));
        std::thread::scope(|scope| {
            for _ in 0..HANDS.min(items.len()) {
                scope.spawn(|| {
                    waited();
                    let mut own = Vec::new();
                    while self.on() {
                        let n = next.fetch_add(1, Relaxed);
                        let Some(item) = items.get(n) else { break };
                        own.push((n, work(item)));
                        self.done.fetch_add(1, Relaxed);
                    }
                    found.lock().unwrap().extend(own);
                });
            }
        });
        let mut found = found.into_inner().unwrap();
        if found.len() < items.len() {
            return None;
        }
        found.sort_unstable_by_key(|f| f.0);
        Some(found.into_iter().map(|f| f.1).collect())
    }
}
