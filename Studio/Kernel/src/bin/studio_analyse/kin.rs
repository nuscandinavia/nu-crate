use cue_kernel::kin::{
    hear, pulse,
    shelf::{self, Row},
    Kind, Sound,
};
use serde_json::Value;
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
};

const AHEAD: usize = 6;

struct Array {
    shape: Vec<usize>,
    values: Vec<f32>,
}

fn array(npz: &[u8], name: &str) -> Option<Array> {
    let mut zip = zip::ZipArchive::new(Cursor::new(npz)).ok()?;
    let mut bytes = vec![];
    zip.by_name(&format!("{name}.npy")).ok()?.read_to_end(&mut bytes).ok()?;
    let long = *bytes.get(6)? > 1;
    let (from, size) = if long { (12, u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?) as usize) } else { (10, u16::from_le_bytes(bytes.get(8..10)?.try_into().ok()?).into()) };
    let head = std::str::from_utf8(bytes.get(from..from + size)?).ok()?;
    if !head.contains("'<f4'") || head.contains("'fortran_order': True") {
        return None;
    }
    let shape: Vec<usize> = head.split_once("'shape': (")?.1.split_once(')')?.0.split(',').filter_map(|n| n.trim().parse().ok()).collect();
    let body = &bytes[from + size..];
    let count = shape.iter().try_fold(1usize, |a, b| a.checked_mul(*b))?;
    (count.checked_mul(4) == Some(body.len())).then(|| Array { shape, values: body.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect() })
}

pub type Heard = ([f32; hear::RAW], [f32; pulse::PULSE]);

pub fn raw(bands: &[u8], voice: &[u8]) -> Option<Heard> {
    let (bands, voice) = (array(bands, "p")?, array(voice, "power")?);
    if bands.shape.len() != 3 || bands.shape[1..] != [8, 11] || voice.shape.len() != 2 {
        return None;
    }
    let (bands, voice, wide) = (&bands.values, &voice.values, voice.shape[1]);
    Some((hear::measure(bands, voice, wide)?, pulse::measure(bands, voice, wide)?))
}

pub fn told((raw, pulse): &Heard, bpm: f64) -> (Sound, Option<Kind>) {
    #[cfg(not(test))]
    let kind = cue_kernel::ask::kind(raw, pulse, bpm);
    #[cfg(test)]
    let kind = Some(Kind::new(&[1.; cue_kernel::kin::kind::KINDS], pulse[0]));
    (Sound::new(raw, bpm), kind)
}

fn latest(run: &Path, audio: &str) -> Option<String> {
    let mut files: Vec<_> = fs::read_dir(run.join("manifests"))
        .ok()?
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .filter_map(|p| Some((fs::metadata(&p).ok()?.modified().ok()?, p)))
        .collect();
    files.sort_by(|a, b| b.cmp(a));
    files.iter().take(AHEAD).find_map(|(_, file)| {
        let row: Value = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        (row["path"] == audio).then(|| file.file_stem().map(|s| s.to_string_lossy().into_owned()))?
    })
}

pub fn heard(work: &Path, audio: &str, row: Row, bpm: f64, given: &Value) -> Option<()> {
    let run = work.join("run");
    let heard = match serde_json::from_value::<Vec<f32>>(given.clone()) {
        Ok(given) => {
            let (raw, pulse) = given.split_at_checked(hear::RAW)?;
            (raw.try_into().ok()?, pulse.try_into().ok()?)
        }
        Err(_) => {
            let name = latest(&run, audio)? + ".npz";
            raw(&fs::read(run.join("bands").join(&name)).ok()?, &fs::read(run.join("cache").join(&name)).ok()?)?
        }
    };
    let (sound, kind) = told(&heard, bpm);
    shelf::merge(&work.with_file_name(shelf::FILE), &[Row { sound: Some(sound), kind, ..row }]).ok().map(drop)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;
    use std::path::PathBuf;

    pub struct Room(PathBuf);
    impl Room {
        pub fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("nu-kin-{name}-{}", std::process::id()));
            for part in ["analysis/run/manifests", "analysis/run/bands", "analysis/run/cache"] {
                fs::create_dir_all(path.join(part)).unwrap();
            }
            Self(path)
        }
        pub fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn npz(name: &str, shape: &str, values: &[f32]) -> Vec<u8> {
        let mut head = format!("{{'descr': '<f4', 'fortran_order': False, 'shape': ({shape}), }}");
        while (head.len() + 11) % 64 != 0 {
            head.push(' ');
        }
        head.push('\n');
        let mut zip = zip::ZipWriter::new(Cursor::new(vec![]));
        zip.start_file(format!("{name}.npy"), zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"\x93NUMPY\x01\x00").unwrap();
        zip.write_all(&(head.len() as u16).to_le_bytes()).unwrap();
        zip.write_all(head.as_bytes()).unwrap();
        values.iter().for_each(|v| zip.write_all(&v.to_le_bytes()).unwrap());
        zip.finish().unwrap().into_inner()
    }
    pub fn bands(level: f32) -> Vec<u8> {
        npz("p", "64, 8, 11", &(0..64 * 88).map(|i| if i % 3 == 0 { level } else { level / 9. }).collect::<Vec<_>>())
    }
    pub fn voice() -> Vec<u8> {
        npz("power", "400, 6", &(0..2400).map(|i| [9., 5., 4., 1., 1., 1.][i % 6]).collect::<Vec<_>>())
    }

    #[test]
    fn a_new_song_gets_its_profile_from_its_own_analysis() {
        let room = Room::new("heard");
        let run = room.at("analysis/run");
        for (cid, path) in [("77", "/new.aiff"), ("78", "/other.aiff")] {
            fs::write(run.join(format!("manifests/{cid}.json")), json!({"path": path}).to_string()).unwrap();
        }
        fs::write(run.join("bands/77.npz"), bands(5.)).unwrap();
        fs::write(run.join("cache/77.npz"), voice()).unwrap();
        let work = room.at("analysis");
        assert!(heard(&work, "/new.aiff", Row::new("", "/song.aiff"), 174., &Value::Null).is_some());
        assert!(heard(&work, "/other.aiff", Row::new("", "/b"), 174., &Value::Null).is_none());
        assert!(heard(&work, "/none.aiff", Row::new("", "/c"), 174., &Value::Null).is_none());
        let rows = shelf::read(&room.at("kin.bin")).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].path, rows[0].sound.is_some(), rows[0].kind.is_some()), (shelf::mark("/song.aiff"), true, true));
        let (sound, pulse) = raw(&bands(5.), &voice()).unwrap();
        let given = json!([&sound[..], &pulse[..]].concat());
        assert!(heard(&work, "", Row::new("", "/given.aiff"), 174., &given).is_some());
        assert!(heard(&work, "", Row::new("", "/short.aiff"), 174., &json!(sound.to_vec())).is_none());
        let rows = shelf::read(&room.at("kin.bin")).unwrap();
        let get = |path: &str| rows.iter().find(|r| r.path == shelf::mark(path)).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((get("/given.aiff").sound, get("/given.aiff").kind), (get("/song.aiff").sound, get("/song.aiff").kind));
    }

    #[test]
    fn reads_only_the_arrays_it_knows() {
        assert_eq!(array(&npz("p", "2, 2", &[1., 2., 3., 4.]), "p").unwrap().shape, [2, 2]);
        assert!(array(&npz("p", "2, 3", &[1., 2., 3., 4.]), "p").is_none());
        assert!(array(&npz("p", "4,", &[1., 2., 3., 4.]), "q").is_none());
        assert!(array(b"nothing", "p").is_none());
    }
}
