use std::sync::atomic::{AtomicU32, Ordering::*};

const READY: u32 = 1;
const WRITING: u32 = 2;
const READER: u32 = 4;

#[derive(Default)]
pub(super) struct Chunk(AtomicU32, AtomicU32);

pub(super) struct Read<'a>(&'a [Chunk]);

impl Drop for Read<'_> {
    fn drop(&mut self) {
        for chunk in self.0 {
            chunk.0.fetch_sub(READER, Release);
        }
    }
}

impl Chunk {
    pub(super) fn ready(&self) -> bool {
        self.covers(super::CHUNK)
    }

    pub(super) fn covers(&self, count: usize) -> bool {
        if self.0.load(Acquire) & READY == 0 { return false; }
        let prefix = self.1.load(Relaxed);
        prefix == 0 || prefix as usize >= count
    }

    pub(super) fn prefix(&self, frames: usize) {
        self.1.store(frames as u32, Relaxed);
    }

    pub(super) fn read(&self) -> Option<Read<'_>> {
        Self::pin(std::slice::from_ref(self))
    }

    pub(super) fn pin(chunks: &[Self]) -> Option<Read<'_>> {
        for (i, chunk) in chunks.iter().enumerate() {
            if chunk.0.fetch_add(READER, Acquire) & READY == 0 {
                drop(Read(&chunks[..=i]));
                return None;
            }
        }
        Some(Read(chunks))
    }

    pub(super) fn fill_empty(&self, change: impl FnOnce()) -> bool {
        if self.0.compare_exchange(0, WRITING, Acquire, Relaxed).is_err() {
            return false;
        }
        change();
        self.0.fetch_xor(WRITING | READY, Release);
        true
    }

    pub(super) fn write(&self, ready: bool, change: impl FnOnce()) {
        loop {
            let old = self.0.load(Relaxed);
            if old & WRITING == 0 && self.0.compare_exchange(old, old & !READY | WRITING, AcqRel, Relaxed).is_ok() {
                break;
            }
            std::thread::yield_now();
        }
        while self.0.load(Acquire) >= READER {
            std::thread::yield_now();
        }
        change();
        self.0.fetch_xor(if ready { WRITING | READY } else { WRITING }, Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eviction_waits_for_every_reader_and_excludes_new_ones() {
        let chunks: [Chunk; 2] = Default::default();
        let first = &chunks[0];
        assert!(first.fill_empty(|| {}));
        assert!(Chunk::pin(&chunks).is_none());
        let one = first.read().unwrap();
        let two = first.read().unwrap();
        std::thread::scope(|scope| {
            let writer = scope.spawn(|| first.write(false, || {}));
            while first.ready() {
                std::thread::yield_now();
            }
            assert!(first.read().is_none());
            drop(one);
            assert!(!writer.is_finished());
            drop(two);
            writer.join().unwrap();
        });
        assert!(!first.ready());
        assert!(first.fill_empty(|| {}));
        assert!(!first.fill_empty(|| panic!()));
        assert!(first.read().is_some());
    }
}
