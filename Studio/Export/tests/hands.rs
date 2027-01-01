use std::{
    fs,
    path::{Path, PathBuf},
};

const WORDS: &[&str] = &[
    "remove_file", "remove_dir", "remove_dir_all", "rename", "renameat", "renameat_with", "renamex_np", "renameatx_np", "unlink", "unlinkat", "rmdir",
    "set_len", "ftruncate", "OpenOptions", "create_new", "hard_link", "linkat", "symlink", "symlinkat", "mkdirat", "mknodat", "exchangedata",
    "fclonefileat", "clonefileat", "clonefile", "copyfile", "fcopyfile", "persist", "persist_noclobber", "tempfile", "tempdir", "tempdir_in", "TempDir",
    "NamedTempFile", "NSFileManager", "libc", "TRUNC", "CREATE", "WRONLY", "RDWR", "dlsym", "asm", "syscall",
];
const PAIRS: &[&str] = &["fs :: write", "fs :: copy", "File :: create", "File :: options", "truncate ( true )", "extern \"C\"", "Command :: new", "at :: link", "fs :: link", "Connection :: open", "Connection :: open_with_flags"];
const LOOKS: &[&str] = &["read_dir", "read_to_string", "create_dir", "create_dir_all", "is_dir", "exists", "try_exists", "metadata", "symlink_metadata", "canonicalize", "read_link"];
const OPENS: &[&str] = &["fs :: read", "File :: open"];
const RECORD: &[&str] = &["choice", "grip", "journal", "known", "ledger", "memory", "mend", "seen", "stage", "swap", "tapes", "trail", "twin"];
const LOOKED: &[(&str, &str, &str, usize)] = &[
    ("ledger", "canonicalize", "pub fn real(record: &Path)", 2),
    ("ledger", "metadata", "seen.file.metadata()?.mode()", 1),
    ("trail", "metadata", "fs::metadata(file)", 2),
    ("trail", "File :: open", "File::open(&source.file)", 2),
    ("tapes", "is_dir", "order.folder.is_absolute() && above.is_dir()", 2),
    ("tapes", "exists", "order.folder.exists()", 1),
    ("tapes", "canonicalize", "order.folder.canonicalize()?", 2),
    ("tapes", "metadata", "own.metadata()?.dev() == device", 7),
    ("tapes", "read_dir", "fs::read_dir(&self.folder)?", 1),
    ("tapes", "File :: open", "File::open(&self.home.folder)?", 2),
];
const FROM_FS: &[&str] = &["write", "copy", "remove_file", "remove_dir", "remove_dir_all", "rename", "hard_link"];
const KNOWN: &[(&str, &str, &str, usize)] = &[
    ("Export/src/format.rs", "Command :: new", "Command::new(\"/usr/sbin/diskutil\")", 1),
    ("Export/src/format.rs", "extern \"C\"", "IORegistryEntryGetRegistryEntryID", 1),
    ("Export/src/format.rs", "extern \"C\"", "DADiskCopyIOMedia", 1),
    ("Export/src/history.rs", "Connection :: open_with_flags", "?mode=ro&immutable=1", 1),
    ("Export/src/bond.rs", "Connection :: open_with_flags", "OpenFlags::SQLITE_OPEN_READ_ONLY", 1),
    ("Stick/src/one/key.rs", "Connection :: open_with_flags", "pub fn open(path: &Path, mode: Mode)", 1),
    ("Stick/src/one/key.rs", "extern \"C\"", "CCRandomGenerateBytes", 1),
];

fn tokens(text: &str) -> Vec<String> {
    let signs = text.chars().collect::<Vec<_>>();
    let is = |at: usize, sign: char| signs.get(at) == Some(&sign);
    let word = |sign: &char| sign.is_alphanumeric() || *sign == '_';
    let (mut out, mut at) = (vec![], 0);
    while at < signs.len() {
        let start = at;
        let marks = signs[(at + 1).min(signs.len())..].iter().take_while(|sign| **sign == '#').count();
        if is(at, 'r') && is(at + 1 + marks, '"') {
            at += marks + 2;
            while at < signs.len() && !(is(at, '"') && (1..=marks).all(|n| is(at + n, '#'))) {
                at += 1;
            }
            at += marks + 1;
            out.push("\"\"".into());
        } else if word(&signs[at]) {
            at += signs[at..].iter().take_while(|sign| word(sign)).count();
            out.push(signs[start..at].iter().collect());
        } else if is(at, '"') {
            at += 1;
            while at < signs.len() && !is(at, '"') {
                at += if is(at, '\\') { 2 } else { 1 };
            }
            at += 1;
            out.push(signs[start..at.min(signs.len())].iter().collect());
        } else if is(at, '\'') && (is(at + 1, '\\') || is(at + 2, '\'')) {
            at += if is(at + 1, '\\') { 3 } else { 2 };
            while at < signs.len() && !is(at, '\'') {
                at += 1;
            }
            at += 1;
        } else if is(at, '/') && is(at + 1, '/') {
            at += signs[at..].iter().take_while(|sign| **sign != '\n').count();
        } else if is(at, ':') && is(at + 1, ':') {
            at += 2;
            out.push("::".into());
        } else {
            at += 1;
            if !signs[start].is_whitespace() {
                out.push(signs[start].into());
            }
        }
    }
    out
}

fn looks(text: &str) -> Vec<String> {
    let all = tokens(text);
    let mut out = vec![];
    for at in 0..all.len() {
        let is = |words: &&&str| words.split(' ').enumerate().all(|(n, part)| all.get(at + n).is_some_and(|word| word == part));
        out.extend(LOOKS.iter().chain(OPENS).filter(is).map(|words| (*words).to_owned()));
    }
    out
}

fn found(text: &str) -> Vec<String> {
    let all = tokens(text);
    let mut out = vec![];
    for (at, word) in all.iter().enumerate() {
        let serde = word == "rename" && all.get(at + 1).is_some_and(|next| next == "=");
        if WORDS.contains(&word.as_str()) && !serde {
            out.push(word.clone());
        }
        for pair in PAIRS {
            if pair.split(' ').enumerate().all(|(n, part)| all.get(at + n).is_some_and(|word| word == part)) {
                out.push((*pair).to_owned());
            }
        }
        if word == "fs" && all.get(at + 1).is_some_and(|next| next == "::") && all.get(at + 2).is_some_and(|next| next == "{") {
            let mut deep = 0;
            for word in &all[at + 2..] {
                deep += i32::from(word == "{") - i32::from(word == "}");
                if deep == 0 {
                    break;
                }
                if FROM_FS.contains(&word.as_str()) {
                    out.push(format!("fs :: {word}"));
                }
            }
        }
    }
    out
}

fn sources(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_stem().unwrap().to_str().unwrap().to_owned();
        if ["trial", "tests"].contains(&name.as_str()) {
            continue;
        }
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn shipped(text: &str) -> &str {
    let end = text.match_indices("#[cfg(test)]").find(|(at, mark)| text[at + mark.len()..].trim_start().starts_with("mod tests {")).map_or(text.len(), |(at, _)| at);
    &text[..end]
}

#[test]
fn only_the_hand_module_removes_moves_or_writes_over() {
    let studio = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut all = vec![];
    for part in ["Export/src", "Stick/src"] {
        sources(&studio.join(part), &mut all);
    }
    assert!(all.len() > 60);
    let (mut faults, mut hands) = (vec![], 0);
    for path in all {
        let name = path.strip_prefix(studio).unwrap().to_str().unwrap().to_owned();
        let text = fs::read_to_string(&path).unwrap();
        let text = shipped(&text);
        let mut calls = found(text);
        if name == "Stick/src/hand.rs" || name.starts_with("Stick/src/hand/") {
            hands += calls.len();
            continue;
        }
        for (_, call, proof, count) in KNOWN.iter().filter(|(file, ..)| *file == name) {
            for _ in 0..*count {
                let at = calls.iter().position(|found| found == call).unwrap_or_else(|| panic!("{call} is gone from {name}, take it off the list"));
                calls.remove(at);
            }
            assert!(text.contains(proof), "{name} {proof}");
        }
        faults.extend(calls.into_iter().map(|call| format!("{name}: {call}")));
    }
    assert!(hands > 10, "{hands}");
    assert!(faults.is_empty(), "Only Stick/src/hand.rs may do this:\n{}", faults.join("\n"));
}

#[test]
fn only_the_hand_module_reaches_into_the_record() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for name in RECORD {
        let text = fs::read_to_string(source.join(format!("{name}.rs"))).unwrap();
        let text = shipped(&text);
        let mut calls = looks(text);
        for (_, call, proof, count) in LOOKED.iter().filter(|(file, ..)| file == name) {
            assert_eq!(calls.iter().filter(|found| found == call).count(), *count, "{name}: {call}");
            assert!(text.contains(proof), "{name}: {proof}");
            calls.retain(|found| found != call);
        }
        assert!(calls.is_empty(), "{name}.rs opens files of the record itself, use hand::read, list, opened, home, folder: {calls:?}");
    }
    for text in ["fs::read(a)", "std::fs::read(&a)", "File::open(a)", "a.join(b).exists()", "fs::create_dir_all(a)", "for a in fs::read_dir(b)? {"] {
        assert_eq!(looks(text).len(), 1, "{text}");
    }
    assert!(looks("hand::read(&a)?; hand::list(b); \"exists\"").is_empty());
}

#[test]
fn the_reader_sees_every_forbidden_call() {
    for word in WORDS {
        assert_eq!(found(&format!("fn a() {{ b::{word}(c)?; }}")), [*word], "{word}");
    }
    for text in ["std::fs::write(a, b)", "fs::copy(a, b)", "File::create(a)", "File::options()", "x.truncate(true)", "extern \"C\" {", "at::link(a, b)", "Connection::open(a)", "Command::new(\"/bin/rm\")", "use std::fs::{self, write};", "use std::{fs::{self, rename}, io};",
        "a('\"'); fs::write(b, '\\'')", "a(r#\"\"\"#); fs::write(b, c)", "a(b'\\\\'); fs::write(b, \"\\\"\")"] {
        assert!(!found(text).is_empty(), "{text}");
    }
    for text in ["#[serde(rename = \"of\")]", "#[serde(rename_all = \"lowercase\")]", "out.truncate(3)", "\"unlink\"", "// remove_file", "file.write(a)", "hand::write(a, b)", "use std::fs::{self, File};"] {
        assert!(found(text).is_empty(), "{text} {:?}", found(text));
    }
    assert_eq!(shipped("a\n#[cfg(test)]\nmod tests {\nremove_file\n}\n"), "a\n");
    assert_eq!(shipped("a\n#[cfg(test)]\nfn b() {}\nc"), "a\n#[cfg(test)]\nfn b() {}\nc");
}
