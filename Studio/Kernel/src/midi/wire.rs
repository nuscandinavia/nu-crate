use std::cell::UnsafeCell;
use std::mem::MaybeUninit;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub time: u64,
    pub port: u16,
    pub status: u8,
    pub a: u8,
    pub b: u8,
}

#[derive(Default)]
pub struct Parser {
    status: u8,
    first: Option<u8>,
}

impl Parser {
    pub const fn new() -> Self {
        Self { status: 0, first: None }
    }

    pub fn feed(&mut self, bytes: &[u8], mut out: impl FnMut(u8, u8, u8)) {
        for &byte in bytes {
            match byte {
                0xf8.. => {}
                0xf0..=0xf7 => (self.status, self.first) = (0, None),
                0x80.. => (self.status, self.first) = (byte, None),
                _ if self.status == 0 => {}
                _ if matches!(self.status & 0xf0, 0xc0 | 0xd0) => out(self.status, byte, 0),
                _ => match self.first.take() {
                    None => self.first = Some(byte),
                    Some(first) => out(self.status, first, byte),
                },
            }
        }
    }
}

struct Cell {
    turn: AtomicUsize,
    event: UnsafeCell<MaybeUninit<Event>>,
}

pub struct Ring {
    cells: Box<[Cell]>,
    head: AtomicUsize,
    tail: AtomicUsize,
    lost: AtomicBool,
}

unsafe impl Sync for Ring {}
unsafe impl Send for Ring {}

impl Ring {
    pub const SIZE: usize = 1 << 14;

    pub fn new() -> Self {
        let cells = (0..Self::SIZE).map(|n| Cell { turn: AtomicUsize::new(n), event: UnsafeCell::new(MaybeUninit::uninit()) }).collect();
        Self { cells, head: AtomicUsize::new(0), tail: AtomicUsize::new(0), lost: AtomicBool::new(false) }
    }

    pub fn push(&self, event: Event) -> bool {
        let mut at = self.head.load(Relaxed);
        loop {
            let cell = &self.cells[at % Self::SIZE];
            let turn = cell.turn.load(Acquire);
            if turn == at {
                match self.head.compare_exchange_weak(at, at + 1, Relaxed, Relaxed) {
                    Ok(_) => {
                        unsafe { (*cell.event.get()).write(event) };
                        cell.turn.store(at + 1, Release);
                        return true;
                    }
                    Err(now) => at = now,
                }
            } else if turn < at {
                self.lost.store(true, Release);
                return false;
            } else {
                at = self.head.load(Relaxed);
            }
        }
    }

    pub fn pop(&self) -> Option<Event> {
        let at = self.tail.load(Relaxed);
        let cell = &self.cells[at % Self::SIZE];
        if cell.turn.load(Acquire) != at + 1 {
            return None;
        }
        let event = unsafe { (*cell.event.get()).assume_init_read() };
        cell.turn.store(at + Self::SIZE, Release);
        self.tail.store(at + 1, Relaxed);
        Some(event)
    }

    pub fn lost(&self) -> bool {
        self.lost.swap(false, AcqRel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(chunks: &[&[u8]]) -> Vec<(u8, u8, u8)> {
        let (mut parser, mut out) = (Parser::default(), vec![]);
        for chunk in chunks {
            parser.feed(chunk, |s, a, b| out.push((s, a, b)));
        }
        out
    }

    #[test]
    fn messages_are_read_across_packets() {
        assert_eq!(read(&[&[0x90, 11, 127, 0x80, 11, 0]]), [(0x90, 11, 127), (0x80, 11, 0)]);
        assert_eq!(read(&[&[0x90, 11], &[127]]), [(0x90, 11, 127)]);
        assert_eq!(read(&[&[0xc3, 5, 6, 0xd1, 9]]), [(0xc3, 5, 0), (0xc3, 6, 0), (0xd1, 9, 0)]);
        assert_eq!(read(&[&[0xe2, 0x01, 0x40]]), [(0xe2, 1, 0x40)]);
    }

    #[test]
    fn running_status_holds_until_a_common_message() {
        assert_eq!(read(&[&[0xb0, 19, 1, 51, 2, 19], &[3]]), [(0xb0, 19, 1), (0xb0, 51, 2), (0xb0, 19, 3)]);
        assert_eq!(read(&[&[0xb0, 19, 0xf8, 1, 0xfe, 19, 2]]), [(0xb0, 19, 1), (0xb0, 19, 2)]);
        assert_eq!(read(&[&[0xb0, 19, 1, 0xf1, 5, 19, 2]]), [(0xb0, 19, 1)]);
        assert_eq!(read(&[&[0xb0, 19, 1, 0xf0, 0, 2, 11, 127, 0xf7, 19, 2, 0xb0, 7, 8]]), [(0xb0, 19, 1), (0xb0, 7, 8)]);
        assert_eq!(read(&[&[0xb0, 19, 0x91, 5, 6]]), [(0x91, 5, 6)]);
        assert_eq!(read(&[&[1, 2, 3]]), []);
    }

    #[test]
    fn any_bytes_are_survived() {
        let mut seed = 7u32;
        let mut parser = Parser::default();
        for _ in 0..200_000 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            parser.feed(&[(seed >> 16) as u8], |s, a, b| assert!(s >= 0x80 && s < 0xf0 && a < 128 && b < 128));
        }
    }

    #[test]
    fn a_full_ring_says_so_and_goes_on() {
        let ring = Ring::new();
        for n in 0..Ring::SIZE {
            assert!(ring.push(Event { time: n as u64, ..Event::default() }));
        }
        assert!(!ring.push(Event::default()));
        assert!(ring.lost() && !ring.lost());
        assert_eq!(ring.pop().unwrap().time, 0);
        assert!(ring.push(Event { time: 1 << 40, ..Event::default() }));
        let mut last = 0;
        while let Some(event) = ring.pop() {
            assert!(event.time > last);
            last = event.time;
        }
        assert_eq!(last, 1 << 40);
    }

    #[test]
    fn several_threads_push_at_once() {
        let ring = Ring::new();
        let (mut got, mut last) = (0, [0u64; 3]);
        std::thread::scope(|scope| {
            for port in 0..3u16 {
                let ring = &ring;
                scope.spawn(move || {
                    for time in 1..=40_000 {
                        while !ring.push(Event { time, port, ..Event::default() }) {
                            std::thread::yield_now();
                        }
                    }
                });
            }
            while got < 120_000 {
                if let Some(event) = ring.pop() {
                    assert_eq!(event.time, last[event.port as usize] + 1);
                    last[event.port as usize] = event.time;
                    got += 1;
                }
            }
        });
    }
}
