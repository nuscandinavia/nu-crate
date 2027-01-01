use std::{collections::BTreeMap, fs, path::{Path, PathBuf}};
use stick::{
    anlz::File,
    files::Unwatched,
    sound::{look, turn, Aim, Block, Stream},
    waves::Waver,
};

fn room(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from)
}

fn songs(folder: &Path) -> BTreeMap<String, PathBuf> {
    fs::read_dir(folder).unwrap().flatten().map(|entry| (entry.file_name().to_string_lossy()[..2].to_owned(), entry.path())).collect()
}

#[test]
fn the_waves_of_the_golden_sounds() {
    let (Some(golden), Some(raw)) = (room("NU_GOLDEN"), room("NU_SOUNDS")) else { return };
    let mut all = songs(&raw);
    all.extend(songs(&golden.join("sound/encoded")));
    let like = fs::read_to_string(golden.join("sound/pwv2-like-rekordbox.txt")).unwrap();
    let mut seen = 0;
    for (number, path) in all {
        let folder = golden.join("sound/scan").join(&number);
        if !folder.is_dir() {
            continue;
        }
        let mut stream = Stream::open(&path).unwrap();
        let (mut waver, mut block, mut pairs) = (Waver::new(stream.rate()), Block::default(), vec![]);
        let mut frames = 0;
        while stream.next(&mut block).unwrap() {
            frames += block.len();
            block.pairs(&mut pairs);
            waver.push(&pairs);
        }
        let waves = waver.finish();
        let read = |end: &str| fs::read(folder.join(format!("ANLZ0000.{end}"))).unwrap();
        let (dat, ext, two) = (read("DAT"), read("EXT"), read("2EX"));
        let (dat, ext, two) = (File::read(&dat).unwrap(), File::read(&ext).unwrap(), File::read(&two).unwrap());
        assert_eq!(dat.part(b"PWAV"), Some(&waves.pwav[..]), "{number} PWAV");
        let hex = like.lines().find_map(|line| line.strip_prefix(number.as_str())).map(|line| line.trim().to_owned());
        let round = frames % (stream.rate() as usize * 100 / 75) == 0;
        let small = hex.map(|hex| (0..100).map(|at| u8::from_str_radix(&hex[2 * at..2 * at + 2], 16).unwrap()).collect::<Vec<_>>());
        if let Some(small) = small.or_else(|| dat.part(b"PWV2").filter(|_| !round).map(<[u8]>::to_vec)) {
            assert_eq!(small, waves.pwv2, "{number} PWV2");
        }
        for (file, tag, made) in [(&ext, b"PWV3", &waves.pwv3), (&ext, b"PWV4", &waves.pwv4), (&ext, b"PWV5", &waves.pwv5), (&two, b"PWV6", &waves.pwv6), (&two, b"PWV7", &waves.pwv7)] {
            assert!(file.part(tag) == Some(&made[..]), "{number} {}", String::from_utf8_lossy(tag));
        }
        seen += 1;
    }
    println!("{seen} sounds");
    assert!(seen >= 40);
}

fn sides(path: &Path) -> Vec<[i16; 2]> {
    let mut stream = Stream::open(path).unwrap();
    let (mut block, mut pairs, mut all) = (Block::default(), vec![], vec![]);
    while stream.next(&mut block).unwrap() {
        block.pairs(&mut pairs);
        all.extend_from_slice(&pairs);
    }
    all
}

#[test]
fn a_10_and_a_12_converted_sounds_start_where_their_source_starts() {
    let (Some(golden), Some(raw)) = (room("NU_GOLDEN"), room("NU_SOUNDS")) else { return };
    let folder = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let source = sides(&raw.join("34-source.wav"));
    for (name, bits) in [("50-apple-aac.m4a", 16), ("51-ffmpeg-aac.m4a", 16), ("54-alac.m4a", 16), ("55-alac-24.m4a", 24)] {
        let from = golden.join("sound/encoded").join(name);
        let to = folder.path().join(name).with_extension("aiff");
        let aim = Aim::of(&look(&from).unwrap());
        assert_eq!(aim.bits, bits, "{name}");
        turn(&from, &to, aim, None, &Unwatched, &mut |_| {}).unwrap();
        let made = sides(&to);
        assert_eq!(made.len(), source.len(), "{name}");
        let apart = |shift: i64| -> i64 {
            (50_000..58_000_i64).map(|at| (i64::from(made[at as usize][0]) - i64::from(source[(at + shift) as usize][0])).abs()).sum()
        };
        let best = (-2_500..=2_500).min_by_key(|shift| apart(*shift)).unwrap();
        assert_eq!(best, 0, "{name}");
        assert!(bits == 24 || !name.contains("alac") || made == source, "{name}");
    }
}
