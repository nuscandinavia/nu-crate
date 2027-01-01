use super::*;
use crate::{files::Unwatched, model::{Beat, Cue}, sound::Stream, waves::Waver};
use std::{os::unix::fs::{MetadataExt, PermissionsExt}, sync::atomic::{AtomicBool, Ordering}};

fn wav(seed: u32) -> Vec<u8> {
    let frames = 30_000_u32;
    let mut out = b"RIFF".to_vec();
    out.extend((36 + frames * 4).to_le_bytes());
    out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    out.extend(44_100_u32.to_le_bytes());
    out.extend(176_400_u32.to_le_bytes());
    out.extend([4, 0, 16, 0]);
    out.extend(b"data");
    out.extend((frames * 4).to_le_bytes());
    let mut state = seed;
    for _ in 0..frames {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.extend(state.to_le_bytes());
    }
    out
}

struct Shop {
    dir: tempfile::TempDir,
    order: Order,
    trios: Vec<Trio>,
}

impl Shop {
    fn new(songs: &[(&str, &str, &str)]) -> Self {
        let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let mut order = Order { owner: 7, day: "2026-12-25".into(), ..Default::default() };
        let mut trios = vec![];
        for (n, (artist, album, name)) in (1_u32..).zip(songs) {
            let folder = dir.path().join(n.to_string());
            fs::create_dir(&folder).unwrap();
            let from = folder.join(name);
            fs::write(&from, wav(n)).unwrap();
            let mut stream = Stream::open(&from).unwrap();
            let (mut waver, mut block, mut pairs) = (Waver::new(stream.rate()), sound::Block::default(), vec![]);
            while stream.next(&mut block).unwrap() {
                block.pairs(&mut pairs);
                waver.push(&pairs);
            }
            trios.push(anlz::fresh(name, &[Beat { at: 0, tempo: 12_000, count: 1 }], &waver.finish()));
            let song = Song {
                owner: 7, content: u64::from(100 + n), title: format!("Title {n}"), artist: (*artist).into(), album: (*album).into(), size: fs::metadata(&from).unwrap().len() as u32,
                kind: 11, rate: 44_100, bits: 16, bitrate: 1411, seconds: 1, tempo: 12_000, disc: 1, released: String::new(), created: "2026-12-25".into(), added: "2026-12-25".into(), link: n, loads: true,
                cues: Some(vec![Cue { kind: 1, at: 250, ..Default::default() }]), ..Default::default()
            };
            order.items.push(Item { song, from, cover: None, turn: None });
        }
        order.lists = vec![List { id: 1, parent: 0, order: 0, name: "All".into(), folder: false, songs: (1..=songs.len() as u32).collect() }];
        Self { dir, order, trios }
    }

    fn make(&self, name: &str, watch: &dyn Watch) -> (PathBuf, Result<Made>) {
        let stage = self.dir.path().join(name);
        fs::create_dir(&stage).unwrap();
        let made = make(&stage, self.order.clone(), &|at| Ok(self.trios[at].clone()), watch);
        (stage, made)
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut out: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    out.sort();
    out
}

#[test]
fn x_a_fresh_library_is_whole_and_reads_back() {
    let shop = Shop::new(&[("One", "First", "a.wav"), ("Two", "First", "b.wav"), ("One", "First", "a.wav")]);
    let (stage, made) = shop.make("out", &Unwatched);
    let made = made.unwrap();
    assert_eq!((made.library.songs.len(), made.sheets, made.bytes), (3, 9, 3 * (30_000 * 4 + 44)));
    assert_eq!(names(&stage), ["Contents", "PIONEER"]);
    assert_eq!(names(&stage.join("PIONEER/rekordbox")), ["export.pdb", "exportExt.pdb", "exportLibrary.db"]);
    for (song, item) in made.library.songs.iter().zip(&shop.order.items) {
        assert_eq!(fs::read(inside(&stage, &song.path)).unwrap(), fs::read(&item.from).unwrap());
    }
    assert_eq!(names(&stage.join("Contents/One/First")), ["a-3.wav", "a.wav"]);
}

#[test]
fn x_26_the_first_song_names_the_folder() {
    let shop = Shop::new(&[("Same", "Same", "a.wav"), ("SAME", "same", "b.wav"), ("same", "SAME", "c.wav")]);
    let (stage, made) = shop.make("out", &Unwatched);
    made.unwrap();
    assert_eq!(names(&stage.join("Contents")), ["Same"]);
    assert_eq!(names(&stage.join("Contents/Same")), ["Same"]);
    assert_eq!(names(&stage.join("Contents/Same/Same")).len(), 3);
}

#[test]
fn x_a_converted_song_is_described_as_the_new_file() {
    let mut shop = Shop::new(&[("One", "First", "a.wav")]);
    let facts = sound::look(&shop.order.items[0].from).unwrap();
    shop.order.items[0].turn = Some(Aim::of(&facts));
    let (stage, made) = shop.make("out", &Unwatched);
    let made = made.unwrap();
    let song = &made.library.songs[0];
    assert_eq!((song.kind, song.rate, song.bits), (TURNED, 44_100, 16));
    assert_eq!(names(&stage.join("Contents/One/First")), ["a.aiff"]);
    assert_eq!(u64::from(song.size), fs::metadata(inside(&stage, &song.path)).unwrap().len());
}

#[test]
fn x_23_converted_and_original_songs_with_one_name() {
    let mut shop = Shop::new(&[("One", "First", "a.wav"), ("One", "First", "a.aiff"), ("One", "First", "A.wave"), ("One", "First", "b.aiff"), ("one", "first", "a-1.aiff")]);
    for at in [0, 2, 3] {
        shop.order.items[at].turn = Some(Aim::of(&sound::look(&shop.order.items[at].from).unwrap()));
    }
    let (stage, made) = shop.make("out", &Unwatched);
    let songs = made.unwrap().library.songs;
    let found: Vec<_> = songs.iter().map(|song| song.path.rsplit('/').next().unwrap()).collect();
    assert_eq!(found, ["a-1-1.aiff", "a.aiff", "A-3.aiff", "b.aiff", "a-1.aiff"]);
    assert_eq!(names(&stage.join("Contents/One/First")).len(), 5);
    for (song, item) in songs.iter().zip(&shop.order.items) {
        let (there, source) = (fs::read(inside(&stage, &song.path)).unwrap(), fs::read(&item.from).unwrap());
        assert_eq!(there == source, item.turn.is_none(), "{}", song.path);
        let first = &source[44..46];
        assert!(item.turn.is_none() || there[there.len() - (source.len() - 44)..][..2] == [first[1], first[0]], "{}", song.path);
        assert_eq!(song.analysis, format!("{}/ANLZ0000.DAT", crate::names::analysis_folder(&song.path)));
    }
}

#[test]
fn x_wrong_orders_are_refused_in_plain_words() {
    let mut shop = Shop::new(&[("One", "First", "a.wav"), ("Two", "First", "b.wav")]);
    shop.order.items[1].song.content = shop.order.items[0].song.content;
    assert_eq!(shop.make("twice", &Unwatched).1.unwrap_err().to_string(), "Title 2 is there twice");
    shop.order.items[1].song.content = 5;
    shop.order.items[1].song.size += 1;
    assert_eq!(shop.make("other", &Unwatched).1.unwrap_err().to_string(), "Title 2 changed during the export");
    fs::remove_file(&shop.order.items[1].from).unwrap();
    assert!(shop.make("gone", &Unwatched).1.unwrap_err().to_string().starts_with("Title 2 — "));
    shop.order.items.clear();
    assert_eq!(shop.make("none", &Unwatched).1.unwrap_err().to_string(), "No tracks selected");
}

struct Early(AtomicBool);

impl Watch for Early {
    fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn step(&self, _: Step) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn x_a_stop_ends_the_export() {
    let shop = Shop::new(&[("One", "First", "a.wav"), ("Two", "First", "b.wav")]);
    assert!(matches!(shop.make("out", &Early(AtomicBool::new(false))).1, Err(Fault::Stopped)));
}

#[test]
fn x_70_a_changed_file_does_not_pass_the_check() {
    let shop = Shop::new(&[("One", "First", "a.wav"), ("Two", "First", "b.wav")]);
    let (stage, made) = shop.make("out", &Unwatched);
    let library = made.unwrap().library;
    check(&stage, &library, &Unwatched).unwrap();
    let sheet = inside(&stage, &library.songs[1].analysis);
    let right = fs::read(&sheet).unwrap();
    fs::write(&sheet, &right[..right.len() / 2]).unwrap();
    assert!(check(&stage, &library, &Unwatched).is_err());
    fs::write(&sheet, right).unwrap();
    let mut other = library.clone();
    other.songs[0].rating = 3;
    assert!(check(&stage, &other, &Unwatched).is_err());
    fs::write(inside(&stage, &library.songs[0].path), b"short").unwrap();
    assert_eq!(check(&stage, &library, &Unwatched).unwrap_err().to_string(), "The sound of Title 1 did not verify");
}

#[test]
fn x_a_song_comes_over_bare_and_whole() {
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let (from, to) = (dir.path().join("a.wav"), dir.path().join("b.wav"));
    fs::write(&from, wav(9)).unwrap();
    fs::set_permissions(&from, fs::Permissions::from_mode(0o444)).unwrap();
    assert_eq!(bring(&from, &to, &Unwatched, &|_| ()).unwrap(), 30_000 * 4 + 44);
    assert_eq!(fs::read(&from).unwrap(), fs::read(&to).unwrap());
    assert_eq!(fs::metadata(&to).unwrap().mode() & 0o777, 0o600);
    assert!(bring(&from, &to, &Unwatched, &|_| ()).is_err());
    std::os::unix::fs::symlink(&from, dir.path().join("link")).unwrap();
    assert!(bring(&dir.path().join("link"), &dir.path().join("c.wav"), &Unwatched, &|_| ()).is_err());
}
