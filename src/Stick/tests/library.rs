mod common;

use common::sticks;
use std::fs;
use stick::{
    library::{self, sheet::{u32_at, Book, SIZE}},
    model::{Fault, Library, List, Session, Song},
};

#[test]
fn a_library_read_and_written_again_has_the_same_bytes() {
    for folder in sticks("export.pdb") {
        let (main, tags) = (fs::read(folder.join("export.pdb")).unwrap(), fs::read(folder.join("exportExt.pdb")).unwrap());
        let mut found = library::read(&main).unwrap();
        let day = library::about(&main).unwrap().unwrap().day;
        let extra = library::tags(&tags).unwrap();
        found.owner = extra.owner;
        found.tags = extra.tags;
        for song in &mut found.songs {
            song.tags = extra.songs.iter().filter(|(id, _)| *id == song.id).map(|(_, tag)| *tag).collect();
        }
        let again = library::write(&found, &day).unwrap();
        let same = |a: &[u8], b: &[u8]| a.len() == b.len() && a == b;
        let first = |a: &[u8], b: &[u8]| a.iter().zip(b).position(|(a, b)| a != b);
        assert!(same(&again.main, &main), "{} {} {} {:?}", folder.display(), again.main.len(), main.len(), first(&again.main, &main));
        assert!(same(&again.tags, &tags), "{} tags {} {} {:?}", folder.display(), again.tags.len(), tags.len(), first(&again.tags, &tags));
    }
}

fn shelf(kind: &str, text: &str) -> Library {
    let mut song = Song { id: 1, title: "One".into(), path: "/Contents/one.wav".into(), cover: 1, ..Song::default() };
    let mut library = Library::default();
    let text = text.to_owned();
    match kind {
        "track" => song.title = text,
        "artist" => song.artist = text,
        "album" => song.album = text,
        "genre" => song.genre = text,
        "label" => song.label = text,
        "key" => song.key = text,
        "color" => library.look.colors[2] = text,
        "playlist" => library.lists.push(List { id: 1, name: text, ..List::default() }),
        "play history" => library.sessions.push(Session { id: 1, name: text, songs: vec![1], ..Session::default() }),
        "cover path" => library.covers = [(1, text)].into(),
        "device name" => library.look.name = text,
        _ => unreachable!(),
    }
    library.songs.push(song);
    library
}

const KINDS: [&str; 11] = ["track", "artist", "album", "genre", "label", "key", "color", "playlist", "play history", "cover path", "device name"];

#[test]
fn a_text_longer_than_a_page_is_refused_by_name() {
    for kind in KINDS {
        for text in ["x".repeat(5000), "é".repeat(2500), "x".repeat(70_000)] {
            let error = library::write(&shelf(kind, &text), "2026-12-26").unwrap_err();
            assert!(matches!(&error, Fault::Long { kind: found, name } if *found == kind && *name == text), "{kind} {error}");
            assert!(error.to_string().starts_with(&format!("The text of the {kind} “")), "{error}");
        }
    }
}

#[test]
fn every_length_is_written_whole_or_refused() {
    for kind in KINDS {
        let found = |library: &Library| match kind {
            "color" => library.look.colors[2].clone(),
            "play history" => library.sessions[0].name.clone(),
            "cover path" => library.covers[&1].clone(),
            "device name" => library.look.name.clone(),
            "playlist" => library.lists[0].name.clone(),
            "track" => library.songs[0].title.clone(),
            "artist" => library.songs[0].artist.clone(),
            "album" => library.songs[0].album.clone(),
            "genre" => library.songs[0].genre.clone(),
            "label" => library.songs[0].label.clone(),
            _ => library.songs[0].key.clone(),
        };
        let fits = |length: usize| {
            let wanted = shelf(kind, &"x".repeat(length));
            let Ok(books) = library::write(&wanted, "2026-12-26") else { return false };
            let read = library::read(&books.main).unwrap();
            assert_eq!(found(&read).len(), length, "{kind}");
            assert_eq!(read.songs.len(), 1, "{kind} {length}");
            true
        };
        let longest = (3700..4100).filter(|length| fits(*length)).collect::<Vec<_>>();
        assert!(longest.len() < 399 && longest.iter().zip(3700..).all(|(length, wanted)| *length == wanted), "{kind}");
        if kind == "play history" {
            assert_eq!(longest.last(), Some(&4042));
        }
    }
}

fn pages(kind: u32, first: u32, last: u32, chain: &[u32]) -> Vec<u8> {
    let mut out = vec![0_u8; 512 * chain.len()];
    for (at, value) in [(4, 512), (8, 1), (28, kind), (36, first), (40, last)] {
        out[at..at + 4].copy_from_slice(&u32::to_le_bytes(value));
    }
    for (page, next) in chain.iter().enumerate().skip(1) {
        out[512 * page + 12..512 * page + 16].copy_from_slice(&next.to_le_bytes());
    }
    out
}

#[test]
fn a_chain_that_does_not_end_where_the_header_says_is_damage() {
    let walked = |bytes: &[u8]| {
        let (leaves, whole) = Book::open(bytes).unwrap().walk(0);
        (leaves.len(), whole, Book::open(bytes).unwrap().rows(0).is_ok())
    };
    assert_eq!(walked(&pages(0, 1, 2, &[0, 2, 0])), (2, true, true));
    assert_eq!(walked(&pages(0, 1, 3, &[0, 2, 1])), (2, false, false));
    assert_eq!(walked(&pages(0, 1, 3, &[0, 2, 2, 0])), (2, false, false));
    assert_eq!(walked(&pages(0, 1, 3, &[0, 2, 0, 0])), (2, false, false));
    assert_eq!(walked(&pages(0, 1, 3, &[0, 2, 9, 0])), (2, false, false));
    assert_eq!(walked(&pages(0, 9, 9, &[0, 0, 0])), (0, false, false));
    assert!(library::tags(&pages(3, 1, 3, &[0, 2, 1])).is_err());
    assert!(library::about(&pages(19, 1, 3, &[0, 2, 1])).is_err());
}

#[test]
fn two_rows_at_one_place_are_damage() {
    let library = Library { songs: (1..=3).map(|id| Song { id, path: format!("/Contents/{id}.wav"), ..Song::default() }).collect(), ..Library::default() };
    let mut main = library::write(&library, "2026-12-26").unwrap().main;
    let page = main.chunks_exact(SIZE).position(|page| u32_at(page, 8) == 0 && u32_at(page, 4) != 0 && page[27] & 0x40 == 0).unwrap();
    assert_eq!(library::read(&main).unwrap().songs.len(), 3);
    let end = (page + 1) * SIZE;
    main.copy_within(end - 6..end - 4, end - 8);
    assert!(library::read(&main).is_err());
}

fn colored(rows: u32) -> Vec<u8> {
    let songs = (1..=rows).map(|id| Song { id, title: format!("Song {id}"), path: format!("/Contents/{id}.wav"), ..Song::default() }).collect();
    library::write(&Library { songs, ..Library::default() }, "2026-12-26").unwrap().main
}

fn leaf(bytes: &[u8], kind: u32) -> usize {
    bytes.chunks_exact(SIZE).position(|page| u32_at(page, 8) == kind && u32_at(page, 4) != 0 && page[27] & 0x40 == 0).unwrap()
}

#[test]
fn a_broken_chain_in_the_menus_and_colors_is_damage() {
    for kind in [6, 17, 18] {
        let mut main = colored(1);
        assert!(library::read(&main).is_ok());
        let page = leaf(&main, kind);
        let own = u32_at(&main[page * SIZE..], 4);
        let entry = (0..u32_at(&main, 8) as usize).map(|at| 28 + 16 * at).find(|at| u32_at(&main, *at) == kind).unwrap();
        main[page * SIZE + 12..page * SIZE + 16].copy_from_slice(&own.to_le_bytes());
        main[entry + 12..entry + 16].copy_from_slice(&9999_u32.to_le_bytes());
        assert!(library::read(&main).is_err(), "table {kind}");
    }
}

#[test]
fn a_row_outside_its_page_is_damage() {
    for (kind, rows) in [(0, 1), (0, 3), (6, 1), (17, 1), (18, 1), (19, 1)] {
        for spot in [65_535_u16, (SIZE - 40) as u16, (SIZE - 48) as u16] {
            let mut main = colored(rows);
            let end = (leaf(&main, kind) + 1) * SIZE;
            main[end - 6..end - 4].copy_from_slice(&spot.to_le_bytes());
            assert!(library::read(&main).is_err(), "table {kind} {spot}");
        }
    }
}

fn set(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn ids(bytes: &[u8]) -> Option<Vec<(u32, String)>> {
    library::read(bytes).ok().map(|found| found.songs.into_iter().map(|song| (song.id, song.path)).collect())
}

#[test]
fn a_damaged_library_never_reads_as_an_empty_one() {
    for rows in [1, 2, 40] {
        let good = colored(rows);
        let all = ids(&good).unwrap();
        assert_eq!(all.len(), rows as usize);
        let spots = good.chunks_exact(SIZE).enumerate().filter(|(_, page)| u32_at(page, 8) == 0 && u32_at(page, 4) != 0).map(|(at, _)| at * SIZE).collect::<Vec<_>>();
        let (index, page) = (spots[0], spots[1]);
        let end = page + SIZE;
        let cases: &[(&str, &dyn Fn(&mut Vec<u8>))] = &[
            ("no tables", &|bytes| set(bytes, 8, 0)),
            ("some tables", &|bytes| set(bytes, 8, 5)),
            ("a table of another kind", &|bytes| set(bytes, 28, 6)),
            ("a table of an unknown kind", &|bytes| set(bytes, 28, 77)),
            ("no presence bits", &|bytes| bytes[end - 4..end - 2].fill(0)),
            ("no row slots", &|bytes| bytes[page + 24..page + 27].fill(0)),
            ("one row slot less", &|bytes| bytes[page + 24] -= 1),
            ("an index page instead of rows", &|bytes| bytes[page + 27] |= 0x40),
            ("the last page is the first one", &|bytes| set(bytes, 40, (index / SIZE) as u32)),
            ("the first page of another table", &|bytes| { set(bytes, 36, 3); set(bytes, 40, 3) }),
            ("a row too close to the end", &|bytes| bytes[end - 6..end - 4].copy_from_slice(&4044_u16.to_le_bytes())),
            ("a row inside another place", &|bytes| bytes[end - 6..end - 4].copy_from_slice(&96_u16.to_le_bytes())),
        ];
        for (name, damage) in cases {
            let mut bytes = good.clone();
            damage(&mut bytes);
            assert_eq!(ids(&bytes), None, "{rows} songs, {name}");
        }
        for at in (0..28 + 16 * 14).chain(index..index + 40).chain(page..page + 40).chain(end - 36..end) {
            for value in [0, 0xff, good[at] ^ 1, good[at] ^ 0x80, good[at].wrapping_add(16)] {
                let mut bytes = good.clone();
                bytes[at] = value;
                let found = ids(&bytes);
                assert!(found.is_none() || found.as_ref() == Some(&all), "{rows} songs, byte {at} ({:#x} of page {}) from {} to {value}: {:?}", at % SIZE, at / SIZE, good[at], found.map(|found| found.len()));
            }
        }
    }
}

#[test]
fn songs_a_player_deleted_stay_readable() {
    let good = colored(20);
    let page = leaf(&good, 0) * SIZE;
    let slots = (u32_at(&good, page + 24) & 0x1fff) as usize;
    assert!(slots > 16);
    let mut bytes = good.clone();
    let mut there = (0..slots).collect::<Vec<_>>();
    for slot in [3, 0, 16, 9].into_iter().chain((0..slots).filter(|slot| ![0, 3, 9, 16].contains(slot))) {
        let mark = page + SIZE - 36 * (slot / 16) - 4 + slot % 16 / 8;
        bytes[mark] &= !(1 << (slot % 8));
        let counts = u32_at(&bytes, page + 24);
        set(&mut bytes, page + 24, counts - (1 << 13));
        there.retain(|own| *own != slot);
        let found = library::read(&bytes).unwrap().songs.into_iter().map(|song| song.id as usize - 1).collect::<Vec<_>>();
        assert_eq!(found[..there.len()], there);
    }
    assert!(there.is_empty());
}

#[test]
fn an_empty_library_reads_as_an_empty_one() {
    let main = library::write(&Library::default(), "2026-12-26").unwrap();
    assert_eq!(ids(&main.main), Some(vec![]));
    let tags = library::tags(&main.tags).unwrap();
    assert!(tags.tags.is_empty() && tags.songs.is_empty());
    assert!(library::read(&[]).is_err() && library::read(&vec![0; SIZE]).is_err() && library::tags(&vec![0; 2 * SIZE]).is_err());
}
