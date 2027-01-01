mod common;

use common::{differs, dump, sticks};
use std::fs;
use stick::one::{self, Mode};

fn sorted(text: String) -> String {
    let parts = text.split("\n\n").map(|part| {
        let mut lines: Vec<&str> = part.lines().collect();
        if part.starts_with("[playlist_content]") {
            lines = lines.iter().map(|line| line.split_once(" | ").map_or(*line, |(_, rest)| rest)).collect();
            lines.sort_by_key(|line| line.split(" | ").next().and_then(|list| list.parse::<u32>().ok()));
        }
        lines.join("\n")
    });
    parts.collect::<Vec<_>>().join("\n\n")
}

#[test]
fn a_newer_library_read_and_written_again_has_the_same_rows() {
    let room = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    for folder in sticks("exportLibrary.db").into_iter().filter(|folder| !folder.to_str().unwrap().contains("kept-order")) {
        let path = folder.join("exportLibrary.db");
        let db = one::open(&path, Mode::Read).unwrap();
        one::known(&db).unwrap();
        let before = sorted(dump(&db));
        let day: String = db.query_row("SELECT createdDate FROM property", [], |row| row.get(0)).unwrap();
        let mut found = one::read(&path).unwrap();
        found.rest.people = Default::default();
        found.rest.albums.clear();
        let salt = one::salt(&path).unwrap();
        let again = one::write(&found.library, Some(&found.rest), &day, Some(salt)).unwrap();
        let next = room.path().join("exportLibrary.db");
        fs::write(&next, again).unwrap();
        assert_eq!(one::salt(&next).unwrap(), salt);
        let after = sorted(dump(&one::open(&next, Mode::Read).unwrap()));
        if let Some(what) = differs(&before, &after) {
            panic!("{}{what}", folder.display());
        }
    }
}
