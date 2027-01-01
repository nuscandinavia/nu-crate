use super::{kind::PACKED, Kind, Mixture, Sound, AXES, STYLES};
use crate::journal::{exclusive, settled, BARRIER};
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{self, ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

pub const FILE: &str = "kin.bin";
const NAME: &[u8; 6] = b"NUKIN\0";
const SCHEMA: u16 = 2;
const HEAD: usize = 24;
const FIRST: usize = 16 + 2 + AXES + STYLES + 1;
const ROW: usize = FIRST + PACKED;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Row {
    pub uuid: u64,
    pub path: u64,
    pub sound: Option<Sound>,
    pub mixture: Option<Mixture>,
    pub kind: Option<Kind>,
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    Missing,
    Closed,
    Damaged,
    Newer,
}

pub fn mark(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    sum(text.as_bytes()).max(1)
}

fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

impl Row {
    pub fn new(uuid: &str, path: &str) -> Self {
        Self { uuid: mark(uuid), path: mark(path), ..Self::default() }
    }

    fn put(&self, out: &mut Vec<u8>) {
        out.extend(self.uuid.to_le_bytes());
        out.extend(self.path.to_le_bytes());
        out.push(u8::from(self.sound.is_some()) | u8::from(self.mixture.is_some()) << 1 | u8::from(self.kind.is_some()) << 2);
        let sound = self.sound.unwrap_or_default();
        out.push(sound.energy);
        out.extend(sound.axes.map(|v| v as u8));
        let mixture = self.mixture.unwrap_or_default();
        out.push(mixture.parent);
        out.extend(mixture.parts);
        out.extend(self.kind.unwrap_or_default().0);
    }

    fn take(b: &[u8]) -> Option<Self> {
        let word = |at: usize| u64::from_le_bytes(b[at..at + 8].try_into().unwrap());
        let mixture = Mixture { parent: b[18 + AXES], parts: b[19 + AXES..FIRST].try_into().ok()? };
        if b[16] > if b.len() > FIRST { 7 } else { 3 } || b[17] > 200 || mixture.parent > 2 {
            return None;
        }
        Some(Self {
            uuid: word(0),
            path: word(8),
            sound: (b[16] & 1 > 0).then(|| Sound { energy: b[17], axes: std::array::from_fn(|i| b[18 + i] as i8) }),
            mixture: (b[16] & 2 > 0).then_some(mixture),
            kind: if b[16] & 4 > 0 { Some(Kind(b[FIRST..].try_into().ok()?)) } else { None },
        })
    }
}

fn pack(rows: &[Row]) -> Vec<u8> {
    let mut body = Vec::with_capacity(HEAD + rows.len() * ROW);
    rows.iter().for_each(|r| r.put(&mut body));
    let mut out = Vec::with_capacity(HEAD + body.len());
    out.extend(NAME);
    out.extend(SCHEMA.to_le_bytes());
    out.extend((ROW as u32).to_le_bytes());
    out.extend((rows.len() as u32).to_le_bytes());
    out.extend(sum(&body).to_le_bytes());
    out.extend(body);
    out
}

fn unpack(bytes: &[u8]) -> Result<Vec<Row>, Trouble> {
    let half = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    if bytes.len() < HEAD || bytes[..6] != NAME[..] {
        return Err(Trouble::Damaged);
    }
    let row = match u16::from_le_bytes([bytes[6], bytes[7]]) {
        SCHEMA => ROW,
        1 => FIRST,
        SCHEMA.. => return Err(Trouble::Newer),
        0 => return Err(Trouble::Damaged),
    };
    let body = &bytes[HEAD..];
    let whole = half(8) == row && half(12).checked_mul(row) == Some(body.len()) && bytes[16..24] == sum(body).to_le_bytes();
    if !whole {
        return Err(Trouble::Damaged);
    }
    body.chunks_exact(row).map(|b| Row::take(b).ok_or(Trouble::Damaged)).collect()
}

pub fn read(path: &Path) -> Result<Vec<Row>, Trouble> {
    match std::fs::read(path) {
        Ok(bytes) => unpack(&bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(Trouble::Missing),
        Err(_) => Err(Trouble::Closed),
    }
}

fn write(path: &Path, rows: &[Row]) -> io::Result<()> {
    let draft = path.with_file_name(format!(".{FILE}-{}", std::process::id()));
    let done = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&draft)
        .and_then(|mut file| {
            file.write_all(&pack(rows))?;
            settled(&file, BARRIER)
        })
        .and_then(|()| std::fs::rename(&draft, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&draft);
    }
    done
}

fn aside(path: &Path) -> io::Result<()> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |t| t.as_secs());
    let free = (0..1000).map(|n| path.with_file_name(format!("kin.damaged-{}.bin", seconds + n))).find(|kept| !kept.exists());
    std::fs::rename(path, free.ok_or(ErrorKind::AlreadyExists)?)
}

pub struct Places {
    uuid: HashMap<u64, usize>,
    path: HashMap<u64, usize>,
}

impl Places {
    pub fn new(rows: &[Row]) -> Self {
        let mut places = Self { uuid: HashMap::with_capacity(rows.len()), path: HashMap::with_capacity(rows.len()) };
        rows.iter().enumerate().for_each(|(at, row)| places.add(row, at));
        places
    }

    fn add(&mut self, row: &Row, at: usize) {
        if row.uuid > 0 {
            self.uuid.insert(row.uuid, at);
        }
        if row.path > 0 {
            self.path.insert(row.path, at);
        }
    }

    pub fn find(&self, uuid: u64, path: u64) -> Option<usize> {
        self.uuid.get(&uuid).or_else(|| self.path.get(&path)).copied()
    }
}

pub fn merge(path: &Path, new: &[Row]) -> io::Result<usize> {
    let _lock = exclusive(path)?;
    let mut rows = match read(path) {
        Ok(rows) => rows,
        Err(Trouble::Missing) => vec![],
        Err(Trouble::Damaged) => {
            aside(path)?;
            vec![]
        }
        Err(Trouble::Newer) => return Err(ErrorKind::Unsupported.into()),
        Err(Trouble::Closed) => return Err(ErrorKind::PermissionDenied.into()),
    };
    let mut places = Places::new(&rows);
    for row in new {
        match places.find(row.uuid, row.path) {
            Some(at) => {
                let old = rows[at];
                rows[at] = Row {
                    uuid: if row.uuid > 0 { row.uuid } else { old.uuid },
                    path: if row.path > 0 { row.path } else { old.path },
                    sound: row.sound.or(old.sound),
                    mixture: row.mixture.or(old.mixture),
                    kind: row.kind.or(old.kind),
                };
                places.add(&rows[at], at);
            }
            None => {
                places.add(row, rows.len());
                rows.push(*row);
            }
        }
    }
    write(path, &rows)?;
    Ok(rows.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);
    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nu-kin-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self) -> std::path::PathBuf {
            self.0.join(FILE)
        }
        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = std::fs::read_dir(&self.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|n| !n.starts_with('.')).collect();
            names.sort();
            names
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn sound(energy: u8) -> Sound {
        Sound { energy, axes: std::array::from_fn(|i| i as i8 * 7 - 40) }
    }

    #[test]
    fn a_row_is_a_few_dozen_bytes_and_comes_back_the_same() {
        assert!(ROW <= 48);
        let rows = [
            Row { sound: Some(sound(140)), mixture: Mixture::new(1, &[0.55, 0.05, 0.4]), ..Row::new("a", "/a.aiff") },
            Row { sound: Some(sound(0)), ..Row::new("", "/b.aiff") },
            Row { mixture: Mixture::new(2, &[0., 1.]), ..Row::new("c", "") },
            Row { kind: Some(Kind([0x5a; PACKED])), ..Row::new("d", "/d.aiff") },
        ];
        assert_eq!(unpack(&pack(&rows)).unwrap(), rows);
        assert_eq!(unpack(&pack(&[])).unwrap(), []);
    }

    #[test]
    fn a_file_from_before_the_kinds_reads_as_it_was() {
        let rows = [
            Row { sound: Some(sound(140)), mixture: Mixture::new(1, &[0.55, 0.05, 0.4]), ..Row::new("a", "/a.aiff") },
            Row { sound: Some(sound(9)), ..Row::new("b", "/b.aiff") },
        ];
        let now = pack(&rows);
        let body: Vec<u8> = now[HEAD..].chunks_exact(ROW).flat_map(|row| row[..FIRST].to_vec()).collect();
        let mut old = now[..HEAD].to_vec();
        old[6] = 1;
        old[8..12].copy_from_slice(&(FIRST as u32).to_le_bytes());
        old[16..24].copy_from_slice(&sum(&body).to_le_bytes());
        old.extend(body);
        assert_eq!(unpack(&old).unwrap(), rows);
        let folder = Folder::new("before");
        std::fs::write(folder.file(), &old).unwrap();
        let kind = Some(Kind([0x21; PACKED]));
        assert_eq!(merge(&folder.file(), &[Row { kind, ..Row::new("b", "/b.aiff") }]).unwrap(), 2);
        let rows = read(&folder.file()).unwrap();
        assert_eq!(rows.iter().map(|r| (r.sound, r.kind)).collect::<Vec<_>>(), [(Some(sound(140)), None), (Some(sound(9)), kind)]);
    }

    #[test]
    fn new_songs_join_and_known_ones_keep_what_they_have() {
        let folder = Folder::new("merge");
        let file = folder.file();
        let styles = Row { mixture: Mixture::new(1, &[1.]), ..Row::new("a", "/a.aiff") };
        assert_eq!(merge(&file, &[styles, Row { sound: Some(sound(20)), ..Row::new("", "/b.aiff") }]).unwrap(), 2);
        assert_eq!(merge(&file, &[Row { sound: Some(sound(60)), ..Row::new("a", "/moved.aiff") }]).unwrap(), 2);
        assert_eq!(merge(&file, &[Row { sound: Some(sound(80)), ..Row::new("b", "/b.aiff") }]).unwrap(), 2);
        let rows = read(&file).unwrap();
        let places = Places::new(&rows);
        let a = rows[places.find(mark("a"), 0).unwrap()];
        assert_eq!((a.sound, a.mixture, a.path), (Some(sound(60)), styles.mixture, mark("/moved.aiff")));
        assert_eq!(rows[places.find(mark("b"), 0).unwrap()].sound, Some(sound(80)));
        assert_eq!(places.find(0, 0), None);
        assert_eq!(folder.names(), [FILE]);
    }

    #[test]
    fn a_damaged_file_is_kept_beside_the_new_one() {
        let folder = Folder::new("damage");
        let file = folder.file();
        merge(&file, &[Row { sound: Some(sound(20)), ..Row::new("a", "/a") }]).unwrap();
        let mut bytes = std::fs::read(&file).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&file, &bytes).unwrap();
        assert_eq!(read(&file), Err(Trouble::Damaged));
        assert_eq!(merge(&file, &[Row::new("b", "/b")]).unwrap(), 1);
        let names = folder.names();
        assert_eq!(names.len(), 2);
        let kept = names.iter().find(|n| n.starts_with("kin.damaged-")).unwrap();
        assert_eq!(std::fs::read(folder.0.join(kept)).unwrap(), bytes);
        for part in [0, 5, HEAD - 1, HEAD + 3] {
            assert_eq!(unpack(&bytes[..part]), Err(Trouble::Damaged));
        }
    }

    #[test]
    fn a_newer_file_is_left_alone() {
        let folder = Folder::new("newer");
        let file = folder.file();
        let mut bytes = pack(&[Row::new("a", "/a")]);
        bytes[6] = SCHEMA as u8 + 1;
        std::fs::write(&file, &bytes).unwrap();
        assert_eq!(read(&file), Err(Trouble::Newer));
        assert!(merge(&file, &[Row::new("b", "/b")]).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        assert_eq!(read(&folder.0.join("none")), Err(Trouble::Missing));
    }
}
