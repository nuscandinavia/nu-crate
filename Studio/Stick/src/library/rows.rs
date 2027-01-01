use super::text;
use crate::model::Song;

pub const LIMIT: usize = 4012;

fn word(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

fn half(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}

fn level(out: &mut Vec<u8>, start: usize) {
    while (out.len() - start) % 4 != 0 {
        out.push(0);
    }
}

pub struct Refs {
    pub artist: u32,
    pub album: u32,
    pub genre: u32,
    pub label: u32,
    pub key: u32,
}

fn small(number: u64) -> u32 {
    number.try_into().unwrap_or(0)
}

pub fn song(out: &mut Vec<u8>, song: &Song, ids: &Refs) {
    let start = out.len();
    half(out, 0x24);
    half(out, 0);
    for value in [
        song.link, song.rate, 0, song.size, small(song.content), small(song.owner), song.cover, ids.key, 0, ids.label, 0, song.bitrate, song.track, song.tempo, ids.genre,
        ids.album, ids.artist, song.id,
    ] {
        word(out, value);
    }
    for value in [song.disc, song.plays, song.year, song.bits, song.seconds, 0x29] {
        half(out, value);
    }
    out.extend([song.color, song.rating]);
    half(out, song.kind);
    half(out, 3);
    let table = out.len();
    out.resize(table + 42, 0);
    let file = song.path.rsplit('/').next().unwrap_or_default();
    let mut texts = [""; 21];
    for (slot, value) in [
        (0, song.isrc.as_str()),
        (7, if song.loads { "ON" } else { "" }),
        (10, &song.created),
        (11, &song.released),
        (14, &song.analysis),
        (15, &song.added),
        (16, &song.comment),
        (17, &song.title),
        (19, file),
        (20, &song.path),
    ] {
        texts[slot] = value;
    }
    for (slot, value) in texts.into_iter().enumerate() {
        if !text::short(value) {
            level(out, start);
        }
        let at = (out.len() - start).min(65_535) as u16;
        out[table + 2 * slot..table + 2 * slot + 2].copy_from_slice(&at.to_le_bytes());
        text::put(out, value);
    }
}

pub fn person(out: &mut Vec<u8>, id: u32, name: &str) {
    half(out, 0x60);
    half(out, 0);
    word(out, id);
    named(out, 10, name);
}

pub fn album(out: &mut Vec<u8>, id: u32, name: &str) {
    half(out, 0x80);
    half(out, 0);
    for value in [0, 0, id, 0] {
        word(out, value);
    }
    named(out, 22, name);
}

fn named(out: &mut Vec<u8>, near: u8, name: &str) {
    if text::short(name) {
        out.extend([3, near]);
    } else {
        out.extend([3, near + 2, 0, 0]);
    }
    text::put(out, name);
}

pub fn word_row(out: &mut Vec<u8>, id: u32, name: &str) {
    word(out, id);
    text::put(out, name);
}

pub fn key(out: &mut Vec<u8>, id: u32, name: &str) {
    word(out, id);
    word_row(out, id, name);
}

pub fn color(out: &mut Vec<u8>, id: u8, name: &str) {
    word(out, 0);
    out.extend([id, id, 0, 0]);
    text::put(out, name);
}

pub fn list(out: &mut Vec<u8>, list: &crate::model::List) {
    for value in [list.parent, 0, list.order, list.id, list.folder.into()] {
        word(out, value);
    }
    text::put(out, &list.name);
}

pub fn three(out: &mut Vec<u8>, values: [u32; 3]) {
    values.into_iter().for_each(|value| word(out, value));
}

pub fn heading(out: &mut Vec<u8>, id: u16, kind: u16, name: &str) {
    let start = out.len();
    half(out, id);
    half(out, kind);
    text::wide(out, &format!("\u{fffa}{name}\u{fffb}"));
    level(out, start);
}

pub fn fixed(item: u16) -> u8 {
    match item {
        2 => 2,
        3 => 3,
        4 => 1,
        5 => 5,
        14 => 4,
        15 => 6,
        _ => 0x63,
    }
}

pub fn menu(out: &mut Vec<u8>, slot: &crate::model::Slot) {
    half(out, slot.item);
    half(out, slot.id);
    out.extend([fixed(slot.item), u8::from(!slot.shown) | if slot.item == 27 { 2 } else { 0 }]);
    half(out, slot.order);
}

pub fn sort(out: &mut Vec<u8>, slot: &crate::model::Slot, column: bool) {
    half(out, slot.item);
    half(out, slot.id);
    out.extend([u8::from(!slot.shown) | if column { 2 } else { 0 }, slot.order as u8, 0, 0]);
}

pub fn property(out: &mut Vec<u8>, songs: u32, background: u8, day: &str, name: &str) {
    let start = out.len();
    out.extend([0x80, 2, 0, 0]);
    word(out, songs);
    out.extend([0, background, 0, 0]);
    text::put(out, day);
    out.extend([0x19, 0x1e]);
    text::put(out, "1000");
    text::put(out, name);
    out.extend([0; 8]);
    level(out, start);
}

pub fn tag(out: &mut Vec<u8>, tag: &crate::model::Tag, order: u32) {
    let start = out.len();
    half(out, 0x0680);
    half(out, 0);
    for value in [0, 0, tag.parent, order, tag.id] {
        word(out, value);
    }
    out.extend([0, 0, 0, tag.group.into(), 3, 0x1f, 0]);
    if !text::short(&tag.name) {
        out[start + 0x1d] = 0x20;
        out.push(0);
    }
    let before = out.len();
    if text::short(&tag.name) { text::put(out, &tag.name) } else { text::wide(out, &tag.name) }
    let end = out.len() - start;
    let length = (32 + out.len() - before + 8).next_multiple_of(4);
    out[start + 0x1e] = end as u8;
    out.push(3);
    out.resize(start + length, 0);
}

pub fn owner(out: &mut Vec<u8>, owner: u32) {
    let start = out.len();
    out.extend([0, 7, 0, 0]);
    out.extend([0; 20]);
    word(out, owner);
    out.extend([3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.truncate(start + 0x1d);
    out.extend([0x22, 0x23, 0x24, 0x25, 0x26, 3, 3, 3, 3, 3]);
    out.resize(start + 60, 0);
}
