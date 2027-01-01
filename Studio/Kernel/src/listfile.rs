use serde::Deserialize;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::os::raw::c_int;
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

const EINVAL: c_int = 22;
const EIO: c_int = 5;

#[derive(Deserialize)]
struct Line {
    path: String,
    title: String,
    artist: String,
    seconds: f64,
    #[serde(default)]
    album: String,
    #[serde(default)]
    genre: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    bpm: f64,
    #[serde(default)]
    rating: u8,
}

#[derive(Deserialize)]
struct List {
    name: String,
    songs: Vec<Line>,
}

fn flat(text: &str) -> String {
    text.split(char::is_control).map(str::trim).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

impl Line {
    fn words(&self) -> String {
        let (artist, title) = (flat(&self.artist), flat(&self.title));
        match (artist.is_empty(), title.is_empty()) {
            (false, false) => format!("{artist} - {title}"),
            (true, true) => Path::new(&self.path).file_stem().map(|s| flat(&s.to_string_lossy())).unwrap_or_default(),
            _ => artist + &title,
        }
    }
}

impl List {
    fn text(&self) -> String {
        self.songs.iter().fold(String::new(), |mut out, song| {
            let _ = writeln!(out, "{}", song.words());
            out
        })
    }

    fn m3u(&self) -> String {
        let mut out = format!("#EXTM3U\n#EXTENC:UTF-8\n#PLAYLIST:{}\n", flat(&self.name));
        for song in self.songs.iter().filter(|song| song.path.starts_with('/') && !song.path.contains(['\n', '\r'])) {
            let seconds = if song.seconds.is_finite() && song.seconds > 0.0 { song.seconds.round() as i64 } else { -1 };
            let _ = writeln!(out, "#EXTINF:{seconds},{}\n{}", song.words(), song.path);
        }
        out
    }

    fn csv(&self) -> String {
        fn cell(value: &str) -> String {
            let guard = if value.trim_start_matches(|c: char| c.is_whitespace() || c.is_control() || c == '\u{feff}')
                .starts_with(['=', '+', '-', '@']) { "'" } else { "" };
            format!("\"{guard}{}\"", value.replace('"', "\"\""))
        }
        fn number(value: f64) -> String {
            if value.is_finite() && value > 0. { value.to_string() } else { String::new() }
        }
        let mut out = String::from("Position,Artist,Title,Album,Genre,BPM,Key,Rating,Duration (seconds),Path\r\n");
        for (index, song) in self.songs.iter().enumerate() {
            let _ = write!(out, "{},{},{},{},{},{},{},{},{},{}\r\n",
                index + 1, cell(&song.artist), cell(&song.title), cell(&song.album), cell(&song.genre),
                number(song.bpm), cell(&song.key), song.rating, number(song.seconds), cell(&song.path));
        }
        out
    }

    fn save(&self, path: &Path) -> io::Result<()> {
        let body = match path.extension().and_then(OsStr::to_str).unwrap_or("").to_ascii_lowercase().as_str() {
            "txt" => self.text(),
            "csv" => self.csv(),
            "m3u" | "m3u8" => self.m3u(),
            _ => return Err(io::Error::from_raw_os_error(EINVAL)),
        };
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy();
        let draft = path.with_file_name(format!(".{:.60}.{}", name, std::process::id()));
        let mut file = std::fs::File::create_new(&draft)?;
        let written = (|| {
                file.write_all(body.as_bytes())?;
                file.sync_all()
            })()
            .and_then(|()| std::fs::rename(&draft, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&draft);
        }
        written
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_studio_list_save(list: *const u8, length: usize, path: *const u8, size: usize) -> c_int {
    if list.is_null() || path.is_null() {
        return EINVAL;
    }
    let (list, path) = (std::slice::from_raw_parts(list, length), Path::new(OsStr::from_bytes(std::slice::from_raw_parts(path, size))));
    let Ok(list) = serde_json::from_slice::<List>(list) else { return EINVAL };
    match catch_unwind(AssertUnwindSafe(|| list.save(path))) {
        Ok(Ok(())) => 0,
        Ok(Err(error)) => error.raw_os_error().unwrap_or(EIO),
        Err(_) => EIO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Room(std::path::PathBuf);
    impl Room {
        fn new(name: &str) -> Self {
            let at = std::env::temp_dir().join(format!("nu-listfile-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            std::fs::create_dir_all(&at).unwrap();
            Self(at)
        }
    }
    impl Drop for Room {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn song(path: &str, artist: &str, title: &str, seconds: f64) -> Line {
        Line { path: path.into(), title: title.into(), artist: artist.into(), seconds,
               album: String::new(), genre: String::new(), key: String::new(), bpm: 0., rating: 0 }
    }

    fn call(json: &str, path: &Path) -> c_int {
        let at = path.as_os_str().as_bytes();
        unsafe { nu_studio_list_save(json.as_ptr(), json.len(), at.as_ptr(), at.len()) }
    }

    #[test]
    fn both_kinds() {
        let list = List {
            name: "dec\n26".into(),
            songs: vec![song("/M/Ø æ.aiff", "Kjærlighet", "Natt\r\nTog", 200.6), song("/M/two.wav", "", "Two", f64::NAN), song("/M/03 x.wav", "", "", 0.0), song("gone.wav", "A", "B", 3.0)],
        };
        assert_eq!(list.text(), "Kjærlighet - Natt Tog\nTwo\n03 x\nA - B\n");
        assert_eq!(list.m3u(), "#EXTM3U\n#EXTENC:UTF-8\n#PLAYLIST:dec 26\n#EXTINF:201,Kjærlighet - Natt Tog\n/M/Ø æ.aiff\n#EXTINF:-1,Two\n/M/two.wav\n#EXTINF:-1,03 x\n/M/03 x.wav\n");
    }

    #[test]
    fn the_app_reads_its_own_list() {
        let room = Room::new("again");
        let songs: Vec<String> = ["Å #1.wav", "b, c.aiff"].iter().map(|n| room.0.join(n).to_string_lossy().into_owned()).collect();
        songs.iter().for_each(|path| std::fs::write(path, b"x").unwrap());
        let json = serde_json::json!({"name": "Set", "songs": songs.iter().map(|p| serde_json::json!({"path": p, "title": "T", "artist": "A", "seconds": 61.0})).collect::<Vec<_>>()}).to_string();
        for name in ["Set.m3u8", "Set.m3u"] {
            let file = room.0.join(name);
            assert_eq!(call(&json, &file), 0);
            let found = crate::added::files::find(&[file.to_string_lossy().into_owned()]);
            assert_eq!(found.paths.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>(), songs);
            assert!(found.refused.is_empty());
        }
        assert_eq!(call(&json, &room.0.join("Set.TXT")), 0);
        assert_eq!(std::fs::read_to_string(room.0.join("Set.TXT")).unwrap(), "A - T\nA - T\n");
        assert_eq!(std::fs::read_dir(&room.0).unwrap().count(), 5);
    }

    #[test]
    fn csv_preserves_occurrences_and_quotes_metadata() {
        let room = Room::new("csv");
        let file = room.0.join("list.CSV");
        let row = serde_json::json!({"artist":"Ø, \"DJ\"", "title":"\t=1+1", "album":"a\nb", "genre":"House",
            "bpm":123.5, "key":"9A", "rating":4, "seconds":61.5, "path":"/mix,a.wav"});
        let data = serde_json::json!({"name":"Set","songs":[row,row]}).to_string();
        assert_eq!(call(&data, &file), 0);
        let text = std::fs::read_to_string(file).unwrap();
        let fields = "\"Ø, \"\"DJ\"\"\",\"'\t=1+1\",\"a\nb\",\"House\",123.5,\"9A\",4,61.5,\"/mix,a.wav\"\r\n";
        assert!(text.ends_with(&format!("1,{fields}2,{fields}")));
    }

    #[test]
    fn a_failed_save_keeps_the_old_file() {
        let room = Room::new("fail");
        let at = room.0.join("Folder.m3u8");
        std::fs::create_dir(&at).unwrap();
        assert_ne!(call(r#"{"name":"a","songs":[]}"#, &at), 0);
        assert!(at.is_dir());
        assert_eq!(std::fs::read_dir(&room.0).unwrap().count(), 1);
        assert_eq!(call("{", &room.0.join("b.txt")), EINVAL);
        assert_eq!(call(r#"{"name":"a","songs":[]}"#, &room.0.join("no/b.txt")), 2);
    }
}
