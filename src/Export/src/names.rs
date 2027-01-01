use ::stick::model::{People, Song};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Names {
    pub album_artist: String,
    pub remixer: String,
    pub original_artist: String,
    pub composer: String,
    pub lyricist: String,
    pub subtitle: String,
    pub isrc: String,
    pub year: u16,
    pub track: u32,
    pub disc: u16,
}

impl Names {
    pub fn of(song: &Song) -> Self {
        let text = |text: &str| text.trim().to_owned();
        let People { album, remixer, original, composer, lyricist } = &song.people;
        Self {
            album_artist: text(album),
            remixer: text(remixer),
            original_artist: text(original),
            composer: text(composer),
            lyricist: text(lyricist),
            subtitle: text(&song.subtitle),
            isrc: text(&song.isrc),
            year: song.year,
            track: song.track,
            disc: song.disc,
        }
    }

    pub fn put(&self, song: &mut Song) {
        song.people = People {
            album: self.album_artist.clone(),
            remixer: self.remixer.clone(),
            original: self.original_artist.clone(),
            composer: self.composer.clone(),
            lyricist: self.lyricist.clone(),
        };
        (song.subtitle, song.isrc) = (self.subtitle.clone(), self.isrc.clone());
        (song.year, song.track, song.disc) = (self.year, self.track, self.disc);
    }

    pub fn fits(&self, wanted: &Self, album: &str) -> bool {
        if album.is_empty() { *self == Self { album_artist: String::new(), ..wanted.clone() } } else { self == wanted }
    }

    pub fn over(&self, there: &Self, was: Option<&Self>, same_album: bool) -> Self {
        let text = |pick: fn(&Self) -> &String| match pick(self) {
            own if !own.is_empty() || was.is_some_and(|was| !pick(was).is_empty()) => own.clone(),
            _ => pick(there).clone(),
        };
        let count = |pick: fn(&Self) -> u32| match pick(self) {
            0 if was.is_none_or(|was| pick(was) == 0) => pick(there),
            own => own,
        };
        Self {
            album_artist: if same_album { text(|names| &names.album_artist) } else { self.album_artist.clone() },
            remixer: text(|names| &names.remixer),
            original_artist: text(|names| &names.original_artist),
            composer: text(|names| &names.composer),
            lyricist: text(|names| &names.lyricist),
            subtitle: text(|names| &names.subtitle),
            isrc: text(|names| &names.isrc),
            year: count(|names| names.year.into()) as u16,
            track: count(|names| names.track),
            disc: count(|names| names.disc.into()) as u16,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_empty_here_stays_unless_it_was_ours() {
        let named = |remixer: &str, track: u32| Names { remixer: remixer.into(), track, album_artist: "VA".into(), ..Default::default() };
        assert_eq!(named("", 0).over(&named("Theirs", 4), None, true), named("Theirs", 4));
        assert_eq!(named("", 0).over(&named("Ours", 4), Some(&named("Ours", 4)), true), named("", 0));
        assert_eq!(named("New", 2).over(&named("Old", 4), None, true), named("New", 2));
        let none = Names::default();
        assert_eq!((none.over(&named("", 0), None, true).album_artist, none.over(&named("", 0), None, false).album_artist), ("VA".to_owned(), String::new()));
    }

    #[test]
    fn a_song_keeps_what_it_was_given() {
        let names = Names { album_artist: "VA".into(), remixer: "R".into(), subtitle: "S".into(), track: 4, year: 1999, ..Default::default() };
        let mut song = Song::default();
        names.put(&mut song);
        assert_eq!(Names::of(&song), names);
        assert!(Names::default().fits(&Names { album_artist: "VA".into(), ..Default::default() }, ""));
        assert!(!Names::default().fits(&names, "One"));
    }
}
