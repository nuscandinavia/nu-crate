mod check;
mod hide;
mod latest;
mod notices;
mod words;

use std::{path::Path, process::ExitCode};

pub type Result<T> = std::result::Result<T, String>;

pub fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn files(root: &Path) -> Result<Vec<std::path::PathBuf>> {
    let mut out = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(folder) = open.pop() {
        for item in std::fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))? {
            let item = item.map_err(|e| e.to_string())?;
            let kind = item.file_type().map_err(|e| e.to_string())?;
            if kind.is_dir() {
                open.push(item.path());
            } else {
                out.push(item.path());
            }
        }
    }
    out.sort();
    Ok(out)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        ["notices", out, extra, rest @ ..] => notices::write(Path::new(out), Path::new(extra), rest),
        ["table", list, out] => notices::table(Path::new(list), Path::new(out)),
        ["hide", word, files @ ..] => hide::all(word, files),
        ["check", app, rest @ ..] => check::run(Path::new(app), rest),
        ["latest", app, out] => latest::write(Path::new(app), Path::new(out)),
        ["seal", file, download] => latest::seal(Path::new(file), Path::new(download)),
        _ => Err("ship-tools notices <out> <extra.json> <metadata.json>… | table <licenses.json> <out> | hide <path> <file>… | check <app> [--words <words.json>] [catalog.json]… | latest <app> <latest.json> | seal <latest.json> <zip or dmg>".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}
