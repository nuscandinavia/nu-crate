use crate::{engine::Engine, Message};
use cue_kernel::stems::lay::SEGMENT;
use std::{
    io::{Read, Write},
    path::Path,
    process::{Child, Stdio},
    sync::mpsc::{channel, Sender},
    thread,
};

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

pub struct Worker {
    child: Child,
    to: Sender<Vec<f32>>,
    pub number: u32,
}

impl Drop for Worker {
    fn drop(&mut self) {
        unsafe { kill(-(self.child.id() as i32), 9) };
        let _ = self.child.wait();
    }
}

fn floats(from: &mut impl Read, count: usize, bytes: &mut [u8]) -> Option<Vec<f32>> {
    from.read_exact(&mut bytes[..count * 4]).ok()?;
    Some(bytes[..count * 4].as_chunks::<4>().0.iter().map(|x| f32::from_le_bytes(*x)).collect())
}

impl Worker {
    pub fn start(engine: &Engine, work: &Path, number: u32, tell: &Sender<Message>) -> Result<Worker, String> {
        std::fs::create_dir_all(work).map_err(|why| why.to_string())?;
        let mut child = engine
            .command("stems", work)?
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|why| why.to_string())?;
        let (Some(mut pipe), Some(mut out)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("The stem separation could not start. Try again.".into());
        };
        let (to, inbox) = channel::<Vec<f32>>();
        thread::spawn(move || {
            for block in inbox {
                let bytes: Vec<u8> = block.iter().flat_map(|x| x.to_le_bytes()).collect();
                if pipe.write_all(&bytes).and_then(|_| pipe.flush()).is_err() {
                    break;
                }
            }
        });
        let tell = tell.clone();
        thread::spawn(move || {
            let mut bytes = vec![0; 6 * SEGMENT * 4];
            let mut size = [0; 4];
            if out.read_exact(&mut size).is_ok() && i32::from_le_bytes(size) as usize == SEGMENT {
                let _ = tell.send(Message::Up(number));
                while let Some(parts) = floats(&mut out, 6 * SEGMENT, &mut bytes) {
                    if parts.iter().any(|x| !x.is_finite()) || tell.send(Message::Part(number, parts)).is_err() {
                        break;
                    }
                }
            }
            let _ = tell.send(Message::Ended(number));
        });
        Ok(Worker { child, to, number })
    }

    pub fn send(&self, block: Vec<f32>) {
        let _ = self.to.send(block);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{job::Job, Desk, Shelf, Song, DECK, TRIES};
    use std::{
        os::unix::process::CommandExt,
        process::Command,
        time::{Duration, Instant},
    };

    fn desk(name: &str) -> Desk {
        let work = std::env::temp_dir().join(format!("stems-{name}-{}", std::process::id()));
        Desk {
            engine: serde_json::from_str(r#"{"schema":1,"profile":"","shared":[],"models":{}}"#).unwrap(),
            shelf: Shelf::open(&work).unwrap(),
            keep: work.join("keep"),
            work,
            jobs: vec![],
            held: Default::default(),
            worker: None,
            flight: vec![],
            starts: 0,
            fails: Default::default(),
            rested: Instant::now(),
            looked: None,
            others: Default::default(),
            serial: 0,
            sender: channel().0,
        }
    }

    #[test]
    fn no_process_scan_without_background_work() {
        let mut desk = desk("idle");
        desk.look();
        assert!(desk.looked.is_none());
        desk.jobs.push(Job::new("deck".into(), DECK, None, 1));
        desk.look();
        assert!(desk.looked.is_none());
        std::fs::remove_dir_all(desk.work).unwrap();
    }

    #[test]
    fn a_silent_worker_releases_both_requests_and_uses_the_restart_limit() {
        let mut desk = desk("silent");
        let path = desk.work.join("deck");
        let mut job = Job::new(path.clone(), DECK, None, 1);
        let song = Song { rate: 44_100, sides: [(); 2].map(|_| vec![0.2; SEGMENT]) };
        let book = desk.shelf.take(&path, &song, true).unwrap();
        job.begin(song, book);
        desk.jobs.push(job);
        for number in 1..=TRIES {
            let child = Command::new("/bin/sleep").arg("60").process_group(0).spawn().unwrap();
            desk.worker = Some(Worker { child, to: channel().0, number });
            assert!(desk.feed() && desk.feed());
            assert_eq!(desk.flight.len(), 2);
            assert!(!desk.jobs[0].left());
            desk.rested = Instant::now();
            desk.look();
            assert!(desk.worker.is_some());
            desk.rested -= Duration::from_secs(600);
            desk.hear(Message::Up(number - 1));
            desk.look();
            assert!(desk.worker.is_none() && desk.flight.is_empty());
            assert_eq!(desk.fails[&path], number);
            assert_eq!(desk.jobs.is_empty(), number == TRIES);
            assert!(desk.jobs.first().is_none_or(Job::left));
        }
        std::fs::remove_dir_all(desk.work).unwrap();
    }
}
