//! Reads the prepared library snapshot into flat tables for the app.
//! Anything unusual returns None and the app decodes the same file itself.
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{borrow::Cow, collections::HashMap, fmt, marker::PhantomData};

const NONE: u64 = u64::MAX;

#[derive(Deserialize)]
#[derive(Clone)]
struct Text<'a>(#[serde(borrow)] Cow<'a, str>);

struct Real(f64);
impl<'de> Deserialize<'de> for Real {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(input)?.get();
        raw.parse().ok().filter(|value: &f64| value.is_finite()).map(Self)
            .ok_or_else(|| serde::de::Error::custom("number"))
    }
}

struct Pairs<'a, T>(Vec<(Cow<'a, str>, T)>);
impl<'de: 'a, 'a, T: Deserialize<'de>> Deserialize<'de> for Pairs<'a, T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Walk<'a, T>(PhantomData<(&'a (), T)>);
        impl<'de: 'a, 'a, T: Deserialize<'de>> Visitor<'de> for Walk<'a, T> {
            type Value = Pairs<'a, T>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a map")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut out = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some((key, value)) = map.next_entry::<Text<'de>, T>()? {
                    out.push((key.0, value));
                }
                Ok(Pairs(out))
            }
        }
        input.deserialize_map(Walk(PhantomData))
    }
}

#[derive(Deserialize)]
struct Point<'a> {
    kind: i64,
    time_ms: i64,
    color_id: i64,
    color_code: i64,
    loop_numerator: i64,
    loop_denominator: i64,
    loop_time_ms: Option<i64>,
    active_loop: bool,
    #[serde(borrow)]
    comment: Text<'a>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Song<'a> {
    #[serde(borrow)]
    id: Text<'a>,
    uuid: Text<'a>,
    title: Text<'a>,
    artist: Text<'a>,
    album: Text<'a>,
    genre: Text<'a>,
    key: Text<'a>,
    path: Text<'a>,
    stamp: Text<'a>,
    anlz: Text<'a>,
    released: Text<'a>,
    comment: Option<Text<'a>>,
    label: Option<Text<'a>>,
    analysis_note: Option<Text<'a>>,
    style: Option<Text<'a>>,
    artwork: Option<Text<'a>>,
    art_override: Option<Text<'a>>,
    rating: i64,
    color: i64,
    duration: Real,
    bpm: Real,
    first: Real,
    hot: Pairs<'a, Real>,
    memory: Vec<Real>,
    pink_hot: Vec<Text<'a>>,
    pink_memory: Vec<Real>,
    protected: bool,
    untitled: Option<bool>,
    gridless: Option<bool>,
    grid_locked: Option<bool>,
    varies: Option<Real>,
    raw_cues: Option<Vec<Point<'a>>>,
    manual_colors: Option<IgnoredAny>,
    album_artist: Option<Text<'a>>,
    remixer: Option<Text<'a>>,
    original_artist: Option<Text<'a>>,
    composer: Option<Text<'a>>,
    lyricist: Option<Text<'a>>,
    subtitle: Option<Text<'a>>,
    isrc: Option<Text<'a>>,
    year: Option<i64>,
    track: Option<i64>,
    disc: Option<i64>,
}

#[derive(Deserialize)]
struct Shelf<'a> {
    #[serde(borrow)]
    id: Text<'a>,
    name: Text<'a>,
    parent: Text<'a>,
    order: i64,
    kind: i64,
    ids: Vec<Text<'a>>,
    unavailable: bool,
}

#[derive(Deserialize)]
struct Facts<'a> {
    #[serde(borrow)]
    a: Option<Text<'a>>,
    c: Option<Text<'a>>,
    g: Option<Text<'a>>,
    w: Option<Text<'a>>,
    p: Option<i64>,
    n: Option<i64>,
    d: Option<i64>,
    b: Option<i64>,
    r: Option<i64>,
    t: Option<i64>,
    s: Option<i64>,
    l: Option<Text<'a>>,
    x: Option<Text<'a>>,
    o: Option<Text<'a>>,
    y: Option<Text<'a>>,
    u: Option<Text<'a>>,
    i: Option<Text<'a>>,
    e: Option<i64>,
}

#[derive(Deserialize)]
struct Source<'a> {
    #[serde(borrow)]
    tracks: Vec<Song<'a>>,
    lists: Vec<Shelf<'a>>,
    facts: Option<Pairs<'a, Facts<'a>>>,
}

#[derive(Default)]
struct Words<'a> {
    text: Vec<u8>,
    ends: Vec<u64>,
    seen: HashMap<Cow<'a, str>, u64>,
}
impl<'a> Words<'a> {
    fn add(&mut self, value: &str) -> u64 {
        self.text.extend_from_slice(value.as_bytes());
        self.ends.push(self.text.len() as u64);
        self.ends.len() as u64 - 1
    }
    fn share(&mut self, value: Cow<'a, str>) -> u64 {
        if let Some(&at) = self.seen.get(&value) {
            return at;
        }
        let at = self.add(&value);
        self.seen.insert(value, at);
        at
    }
    fn option(&mut self, value: Option<Text<'a>>) -> u64 {
        value.map_or(NONE, |v| self.share(v.0))
    }
}

/// Every table is a plain array. Text is a list of end offsets into UTF-8 bytes.
pub struct Catalog {
    text: Vec<u8>,
    ends: Vec<u64>,
    data: Vec<u64>,
}

fn whole(value: Option<i64>) -> [u64; 2] {
    value.map_or([0, 0], |v| [1, v as u64])
}

fn read(input: &[u8]) -> Option<Catalog> {
    let source: Source = serde_json::from_slice(input).ok()?;
    let mut words = Words { text: Vec::with_capacity(input.len()), ..Default::default() };
    let mut data = Vec::with_capacity(source.tracks.len() * 48);
    let mut ids: HashMap<Cow<str>, u64> = HashMap::with_capacity(source.tracks.len());
    data.push(source.tracks.len() as u64);
    data.push(source.lists.len() as u64);
    data.push(source.facts.as_ref().map_or(0, |f| f.0.len()) as u64);
    let about: HashMap<Cow<str>, &Facts> = source.facts.iter().flat_map(|f| &f.0).map(|(id, fact)| (id.clone(), fact)).collect();
    for song in source.tracks {
        let fact = about.get(&song.id.0).copied();
        if song.manual_colors.is_some() {
            return None;
        }
        let id = words.add(&song.id.0);
        if ids.insert(song.id.0, id).is_some() {
            return None;
        }
        data.push(id);
        for own in [&song.uuid, &song.title, &song.path, &song.stamp, &song.anlz] {
            data.push(words.add(&own.0));
        }
        for common in [song.artist, song.album, song.genre, song.key, song.released] {
            data.push(words.share(common.0));
        }
        for maybe in [song.comment, song.label, song.analysis_note, song.style, song.artwork, song.art_override] {
            data.push(words.option(maybe));
        }
        let further = [
            (song.album_artist, fact.and_then(|f| f.l.clone())),
            (song.remixer, fact.and_then(|f| f.x.clone())),
            (song.original_artist, fact.and_then(|f| f.o.clone())),
            (song.composer, fact.and_then(|f| f.w.clone())),
            (song.lyricist, fact.and_then(|f| f.y.clone())),
            (song.subtitle, fact.and_then(|f| f.u.clone())),
            (song.isrc, fact.and_then(|f| f.i.clone())),
        ];
        for (own, known) in further {
            data.push(words.option(own.or(known).filter(|text| !text.0.is_empty())));
        }
        for (own, known) in [(song.year, fact.and_then(|f| f.e)), (song.track, fact.and_then(|f| f.n)), (song.disc, fact.and_then(|f| f.d))] {
            data.extend(whole(own.or(known).filter(|n| *n > 0)));
        }
        data.extend([song.rating as u64, song.color as u64]);
        data.extend([song.duration.0, song.bpm.0, song.first.0].map(f64::to_bits));
        data.extend([Some(song.protected), song.untitled, song.gridless, song.grid_locked].map(|flag| (flag == Some(true)) as u64));
        data.push(song.varies.map_or(NONE, |bpm| bpm.0.to_bits()));
        data.push(song.hot.0.len() as u64);
        for (slot, at) in song.hot.0 {
            data.extend([words.share(slot), at.0.to_bits()]);
        }
        data.push(song.memory.len() as u64);
        data.extend(song.memory.iter().map(|t| t.0.to_bits()));
        data.push(song.pink_hot.len() as u64);
        for slot in song.pink_hot {
            data.push(words.share(slot.0));
        }
        data.push(song.pink_memory.len() as u64);
        data.extend(song.pink_memory.iter().map(|t| t.0.to_bits()));
        data.push(song.raw_cues.as_ref().map_or(NONE, |v| v.len() as u64));
        for p in song.raw_cues.into_iter().flatten() {
            data.extend([p.kind, p.time_ms, p.color_id, p.color_code, p.loop_numerator, p.loop_denominator].map(|v| v as u64));
            data.extend(whole(p.loop_time_ms));
            data.push(p.active_loop as u64);
            data.push(words.share(p.comment.0));
        }
    }
    for list in source.lists {
        data.extend([words.add(&list.id.0), words.add(&list.name.0), words.share(list.parent.0)]);
        data.extend([list.order as u64, list.kind as u64, list.unavailable as u64, list.ids.len() as u64]);
        for id in list.ids {
            data.push(match ids.get(&id.0) {
                Some(&at) => at,
                None => words.share(id.0),
            });
        }
    }
    for (id, fact) in source.facts.into_iter().flat_map(|f| f.0) {
        data.push(match ids.get(&id) {
            Some(&at) => at,
            None => words.share(id),
        });
        for text in [fact.a, fact.c, fact.g, fact.w] {
            data.push(words.option(text));
        }
        for value in [fact.p, fact.n, fact.d, fact.b, fact.r, fact.t, fact.s] {
            data.extend(whole(value));
        }
    }
    Some(Catalog { text: words.text, ends: words.ends, data })
}

/// # Safety
/// input points to len readable bytes. The result is null or belongs to the
/// caller, who releases it once with nu_catalog_release.
#[no_mangle]
pub unsafe extern "C" fn nu_catalog_read(input: *const u8, len: usize) -> *mut Catalog {
    if input.is_null() || len == 0 {
        return std::ptr::null_mut();
    }
    let bytes = std::slice::from_raw_parts(input, len);
    match std::panic::catch_unwind(|| read(bytes)) {
        Ok(Some(value)) => Box::into_raw(Box::new(value)),
        _ => std::ptr::null_mut(),
    }
}

/// # Safety
/// catalog came from nu_catalog_read. The three pointers and counts stay valid
/// until it is released.
#[no_mangle]
pub unsafe extern "C" fn nu_catalog_tables(
    catalog: *const Catalog, text: *mut *const u8, ends: *mut *const u64, words: *mut usize,
    data: *mut *const u64, size: *mut usize,
) {
    let value = &*catalog;
    *text = value.text.as_ptr();
    *ends = value.ends.as_ptr();
    *words = value.ends.len();
    *data = value.data.as_ptr();
    *size = value.data.len();
}

/// # Safety
/// catalog came from nu_catalog_read and is not used again.
#[no_mangle]
pub unsafe extern "C" fn nu_catalog_release(catalog: *mut Catalog) {
    if !catalog.is_null() {
        drop(Box::from_raw(catalog));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn song(id: &str) -> serde_json::Value {
        json!({"id": id, "uuid": "u", "title": "T \u{e9} \"q\"", "artist": "A", "album": "", "genre": "DNB", "key": "8A",
               "path": "/x/y.aiff", "stamp": "s", "anlz": "", "released": "", "rating": 3, "color": 0, "comment": "", "label": null,
               "duration": 200, "bpm": 174.0, "first": 0.123456789012345678, "hot": {"A": 1.5}, "memory": [1.5, 9], "pinkHot": ["A"],
               "pinkMemory": [], "protected": false})
    }
    fn parse(value: &serde_json::Value) -> Option<Catalog> {
        read(serde_json::to_string(value).unwrap().as_bytes())
    }

    #[test]
    fn shares_words_and_keeps_order() {
        let list = json!({"id": "9", "name": "x", "parent": "root", "order": 1, "kind": 0, "ids": ["2", "1", "2", "gone"], "unavailable": false});
        let value = parse(&json!({"tracks": [song("1"), song("2")], "lists": [list], "facts": {"1": {"b": 320}}, "extra": 1})).unwrap();
        assert_eq!(value.data[..3], [2, 1, 1]);
        let word = |n: u64| {
            let start = if n == 0 { 0 } else { value.ends[n as usize - 1] as usize };
            std::str::from_utf8(&value.text[start..value.ends[n as usize] as usize]).unwrap()
        };
        assert_eq!((word(value.data[3]), word(value.data[5])), ("1", "T \u{e9} \"q\""));
        let (first, second) = (&value.data[3..], value.data[3..].iter().position(|&w| w != NONE && w < value.ends.len() as u64 && word(w) == "2").unwrap());
        assert_eq!(first[6], first[second + 6]);
        assert!(value.text.len() < 200);
    }

    #[test]
    fn tells_file_name_titles_and_missing_or_locked_grids() {
        let flags = |own: serde_json::Value| {
            let mut one = song("1");
            one.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
            let data = parse(&json!({"tracks": [one], "lists": []})).unwrap().data;
            let at = data.iter().position(|w| *w == 0.123456789012345678f64.to_bits()).unwrap();
            (data[at + 1], data[at + 2], data[at + 3], data[at + 4], data[at + 6])
        };
        assert_eq!(flags(json!({})), (0, 0, 0, 0, 1));
        assert_eq!(flags(json!({"untitled": true, "duration": 0})), (0, 1, 0, 0, 1));
        assert_eq!(flags(json!({"untitled": null, "protected": true, "gridless": true})), (1, 0, 1, 0, 1));
        assert_eq!(flags(json!({"gridLocked": true, "gridless": false})), (0, 0, 0, 1, 1));
    }

    #[test]
    fn a_changing_tempo_comes_with_the_bpm_of_the_library() {
        let found = |own: serde_json::Value| {
            let mut one = song("1");
            one.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
            let data = parse(&json!({"tracks": [one], "lists": []})).unwrap().data;
            data[data.iter().position(|w| *w == 0.123456789012345678f64.to_bits()).unwrap() + 5]
        };
        assert_eq!((found(json!({})), found(json!({"varies": null}))), (NONE, NONE));
        assert_eq!(found(json!({"varies": 121.37})), 121.37f64.to_bits());
        assert_eq!(found(json!({"varies": 121})), 121f64.to_bits());
    }

    #[test]
    fn refuses_what_the_app_must_judge() {
        let ok = json!({"tracks": [song("1")], "lists": []});
        assert!(parse(&ok).is_some());
        assert!(parse(&json!({"tracks": [song("1"), song("1")], "lists": []})).is_none());
        let mut odd = song("1");
        odd["manualColors"] = json!({"A": true});
        assert!(parse(&json!({"tracks": [odd], "lists": []})).is_none());
        let mut short = song("1");
        short.as_object_mut().unwrap().remove("path");
        assert!(parse(&json!({"tracks": [short], "lists": []})).is_none());
        let text = ok.to_string();
        assert!(read(&text.as_bytes()[..text.len() - 2]).is_none());
        assert!(read(b"").is_none() && read(b"[]").is_none() && read(b"\xff").is_none());
    }

    #[test]
    fn numbers_round_like_the_app() {
        for text in ["0.1", "123.45600000000002", "9007199254740993.0", "1e-7", "-0.0", "4.35", "272.72727272727275"] {
            let value: Real = serde_json::from_str(text).unwrap();
            assert_eq!(value.0.to_bits(), text.parse::<f64>().unwrap().to_bits());
        }
        for text in ["\"1\"", "null", "true", "[1]", "1e999"] {
            assert!(serde_json::from_str::<Real>(text).is_err(), "{text}");
        }
    }
}
