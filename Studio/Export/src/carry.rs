use crate::{progress, Result};
use rustix::fs as at;
use std::{
    fs::File,
    io::{self, Read, Seek},
    ops::Range,
    sync::mpsc::{channel, sync_channel, Receiver, Sender, SyncSender},
    thread,
};

pub const BLOCK: usize = 1024 * 1024;
const AHEAD: usize = 4;
const BEHIND: usize = 8;
const FALSE: &str = "The USB gave back something else than was written";

pub type Input<'a> = Box<dyn Read + 'a>;
pub type Open<'a> = &'a (dyn Fn(usize) -> io::Result<Input<'a>> + Sync);

enum Part {
    Data(Vec<u8>),
    End(blake3::Hash),
    Broken(io::Error),
}

fn read(open: Open, files: Range<usize>, more: &SyncSender<Part>, empty: &Receiver<Vec<u8>>) {
    for at in files {
        let whole = || -> io::Result<Option<blake3::Hash>> {
            let (mut input, mut hash) = (open(at)?, blake3::Hasher::new());
            loop {
                let mut block = empty.try_recv().unwrap_or_default();
                block.clear();
                input.by_ref().take(BLOCK as u64).read_to_end(&mut block)?;
                if block.is_empty() {
                    return Ok(Some(hash.finalize()));
                }
                hash.update(&block);
                if more.send(Part::Data(block)).is_err() {
                    return Ok(None);
                }
            }
        };
        let last = match whole() {
            Ok(Some(hash)) => more.send(Part::End(hash)),
            Ok(None) => return,
            Err(error) => {
                let _ = more.send(Part::Broken(error));
                return;
            }
        };
        if last.is_err() {
            return;
        }
    }
}

fn prove(done: &Receiver<(File, blake3::Hash)>, said: &Sender<io::Result<bool>>) {
    let mut block = vec![0; BLOCK];
    while let Ok((mut file, wanted)) = done.recv() {
        let mut same = || -> io::Result<bool> {
            let mut hash = blake3::Hasher::new();
            file.rewind()?;
            loop {
                let size = file.read(&mut block)?;
                if size == 0 {
                    return Ok(hash.finalize() == wanted);
                }
                if progress::canceled() {
                    return Ok(true);
                }
                hash.update(&block[..size]);
            }
        };
        if said.send(same()).is_err() {
            return;
        }
    }
}

fn heard(said: &Receiver<io::Result<bool>>, wait: usize) -> Result<usize> {
    let mut good = 0;
    while let Some(same) = if good < wait { said.recv().ok() } else { said.try_recv().ok() } {
        if !same? {
            return Err(FALSE.into());
        }
        good += 1;
    }
    Ok(good)
}

pub trait Target {
    fn begin(&mut self, at: usize) -> Result<File>;
    fn block(&mut self, at: usize, file: &mut File, data: &[u8]) -> Result<()>;
    fn last(&mut self, _: &File) {}
    fn done(&mut self, at: usize, file: &File, hash: &str) -> Result<()>;
    fn broke(&mut self, _: usize, _: &File) {}
}

pub fn dated(file: &File, time: i64) {
    let _ = ::stick::hand::dated(file, time.div_euclid(crate::stick::SECOND));
}

pub fn carry(files: Range<usize>, open: Open, target: &mut dyn Target) -> Result<()> {
    let count = files.len();
    if count == 0 {
        return Ok(());
    }
    let (more, parts) = sync_channel(AHEAD);
    let (back, empty) = channel();
    let (finished, done) = sync_channel(BEHIND);
    let (told, said) = channel();
    thread::scope(move |scope| {
        let all = files.clone();
        scope.spawn(move || read(open, all, &more, &empty));
        scope.spawn(move || prove(&done, &told));
        let mut good = 0;
        for at in files {
            let mut file = target.begin(at)?;
            let _ = at::fcntl_nocache(&file, true);
            let mut fill = || -> Result<blake3::Hash> {
                loop {
                    match parts.recv().map_err(|_| "The files could not be read")? {
                        Part::Data(block) => {
                            target.block(at, &mut file, &block)?;
                            let _ = back.send(block);
                        }
                        Part::End(hash) => return Ok(hash),
                        Part::Broken(error) => return Err(error.into()),
                    }
                }
            };
            let hash = match fill() {
                Ok(hash) => hash,
                Err(error) => {
                    target.broke(at, &file);
                    return Err(error);
                }
            };
            target.last(&file);
            at::fsync(&file)?;
            target.done(at, &file, hash.to_hex().as_str())?;
            finished.send((file, hash)).map_err(|_| FALSE)?;
            good += heard(&said, 0)?;
        }
        drop(finished);
        good += heard(&said, count - good)?;
        progress::check()?;
        if good == count { Ok(()) } else { Err(FALSE.into()) }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write, path::PathBuf};

    struct Folder {
        root: PathBuf,
        hashes: Vec<String>,
        bend: Option<usize>,
        bytes: usize,
    }

    impl Target for Folder {
        fn begin(&mut self, at: usize) -> Result<File> {
            Ok(File::options().read(true).write(true).create_new(true).open(self.root.join(at.to_string()))?)
        }
        fn block(&mut self, at: usize, file: &mut File, data: &[u8]) -> Result<()> {
            self.bytes += data.len();
            if self.bend == Some(at) {
                return Ok(file.write_all(&data.iter().map(|byte| byte ^ 1).collect::<Vec<_>>())?);
            }
            Ok(file.write_all(data)?)
        }
        fn done(&mut self, _: usize, _: &File, hash: &str) -> Result<()> {
            self.hashes.push(hash.to_owned());
            Ok(())
        }
    }

    fn folder(bend: Option<usize>) -> (tempfile::TempDir, Folder) {
        let room = tempfile::tempdir_in("target").unwrap();
        let root = room.path().to_owned();
        (room, Folder { root, hashes: vec![], bend, bytes: 0 })
    }

    fn sizes() -> Vec<usize> {
        vec![0, 1, BLOCK, BLOCK + 1, 5 * BLOCK + 17, 3, 0, 2 * BLOCK].into_iter().chain((0..40).map(|n| n * 11)).collect()
    }

    fn bytes(at: usize) -> Vec<u8> {
        (0..sizes()[at]).map(|n| (n * 31 + at * 7 + n / 250) as u8).collect()
    }

    #[test]
    fn every_file_arrives_whole_and_in_order() {
        let (room, mut to) = folder(None);
        let count = sizes().len();
        carry(0..count, &|at| Ok(Box::new(io::Cursor::new(bytes(at)))), &mut to).unwrap();
        for at in 0..count {
            assert_eq!(fs::read(room.path().join(at.to_string())).unwrap(), bytes(at));
            assert_eq!(to.hashes[at], blake3::hash(&bytes(at)).to_hex().as_str());
        }
        assert_eq!(to.bytes, sizes().iter().sum::<usize>());
    }

    #[test]
    fn a_wrong_byte_on_the_target_is_seen() {
        for bend in [1, 4, sizes().len() - 1] {
            let (_room, mut to) = folder(Some(bend));
            let found = carry(0..sizes().len(), &|at| Ok(Box::new(io::Cursor::new(bytes(at)))), &mut to);
            assert_eq!(found.unwrap_err().to_string(), FALSE);
        }
    }

    #[test]
    fn a_source_that_fails_stops_the_work() {
        let (room, mut to) = folder(None);
        let found = carry(0..10, &|at| if at == 3 { Err(io::Error::from_raw_os_error(5)) } else { Ok(Box::new(io::Cursor::new(bytes(at)))) }, &mut to);
        assert_eq!(found.unwrap_err().downcast_ref::<io::Error>().unwrap().raw_os_error(), Some(5));
        assert!(!room.path().join("4").exists());
    }
}
