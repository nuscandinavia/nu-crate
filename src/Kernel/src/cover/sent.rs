use super::put;
use crate::turns::{self, Ways};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Sent {
    cover: String,
    #[serde(default)]
    image: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct Ledger {
    #[serde(default)]
    songs: BTreeMap<String, Sent>,
    #[serde(default)]
    last: BTreeMap<String, Option<Sent>>,
}

#[derive(Serialize, Deserialize, Clone)]
struct Song {
    id: String,
    uuid: String,
    #[serde(default)]
    want: String,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Act {
    Known,
    Plan { songs: Vec<Song> },
    Sent { songs: Vec<Song>, images: BTreeMap<String, String>, #[serde(default)] turn: Option<String> },
    Restored,
    Rewind(Ways),
}

const PART: &str = "covers";

type Moves = Vec<(String, Option<Sent>, Option<Sent>)>;

fn plain(name: &str) -> bool {
    name.ends_with(".jpg") && !name.contains('/')
}

pub(super) fn act(folder: &Path, request: &[u8]) -> io::Result<Vec<u8>> {
    let file = folder.join("sent.json");
    let mut all: Ledger = match std::fs::read(&file) {
        Ok(data) => serde_json::from_slice(&data)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ledger::default(),
        Err(e) => return Err(e),
    };
    let reply: Value = match serde_json::from_slice(request)? {
        Act::Known => json!(all.songs.keys().collect::<Vec<_>>()),
        Act::Plan { songs } => json!(songs.iter().filter_map(|song| {
            let sent = all.songs.get(&song.uuid);
            if plain(&song.want) {
                return sent.is_none_or(|sent| sent.cover != song.want).then(|| json!({"id": song.id, "uuid": song.uuid, "cover": song.want}));
            }
            let image = sent.filter(|_| song.want.is_empty())?.image.as_ref()?;
            Some(json!({"id": song.id, "uuid": song.uuid, "cover": null, "image": image}))
        }).collect::<Vec<_>>()),
        Act::Sent { songs, images, turn } => {
            if songs.is_empty() && all.last.is_empty() {
                return Ok(b"true".to_vec());
            }
            all.last.clear();
            for song in songs {
                let old = all.songs.remove(&song.uuid);
                if plain(&song.want) {
                    let image = old.as_ref().map_or_else(|| images.get(&song.id).cloned(), |old| old.image.clone());
                    all.songs.insert(song.uuid.clone(), Sent { cover: song.want, image });
                }
                all.last.insert(song.uuid, old);
            }
            put(&file, &serde_json::to_vec(&all)?)?;
            let moves: Moves = all.last.iter().map(|(uuid, old)| (uuid.clone(), old.clone(), all.songs.get(uuid).cloned())).collect();
            if !moves.is_empty() {
                turns::keep(folder.parent(), turn.as_deref(), PART, &moves);
            }
            json!(true)
        }
        Act::Restored => {
            if all.last.is_empty() {
                return Ok(b"true".to_vec());
            }
            for (uuid, old) in std::mem::take(&mut all.last) {
                match old {
                    Some(old) => all.songs.insert(uuid, old),
                    None => all.songs.remove(&uuid),
                };
            }
            put(&file, &serde_json::to_vec(&all)?)?;
            json!(true)
        }
        Act::Rewind(ways) => {
            all.last.clear();
            ways.walk(folder.parent(), PART, |turn: Moves, out| {
                for (uuid, old, new) in turn {
                    match if out { old } else { new } {
                        Some(sent) => all.songs.insert(uuid, sent),
                        None => all.songs.remove(&uuid),
                    };
                }
            });
            put(&file, &serde_json::to_vec(&all)?)?;
            json!(true)
        }
    };
    Ok(serde_json::to_vec(&reply)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(folder: &Path, request: Value) -> Value {
        serde_json::from_slice(&act(folder, request.to_string().as_bytes()).unwrap()).unwrap()
    }

    #[test]
    fn covers_wait_until_they_are_sent() {
        let folder = std::env::temp_dir().join(format!("nu-cover-sent-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let song = |want: &str| json!([{"id": "7", "uuid": "a", "want": want}]);
        let plan = |want: &str| ask(&folder, json!({"do": "plan", "songs": song(want)}));
        assert_eq!(plan(""), json!([]));
        assert_eq!(plan("/Users/x/y.jpg"), json!([]));
        assert_eq!(plan("one.jpg"), json!([{"id": "7", "uuid": "a", "cover": "one.jpg"}]));
        ask(&folder, json!({"do": "sent", "songs": song("one.jpg"), "images": {"7": "/PIONEER/old.jpg"}}));
        assert_eq!(plan("one.jpg"), json!([]));
        assert_eq!(ask(&folder, json!({"do": "known"})), json!(["a"]));
        ask(&folder, json!({"do": "sent", "songs": song("two.jpg"), "images": {"7": "/PIONEER/ours.jpg"}}));
        assert_eq!(plan(""), json!([{"id": "7", "uuid": "a", "cover": null, "image": "/PIONEER/old.jpg"}]));
        ask(&folder, json!({"do": "restored"}));
        assert_eq!(plan("two.jpg"), json!([{"id": "7", "uuid": "a", "cover": "two.jpg"}]));
        assert_eq!(plan("one.jpg"), json!([]));
        ask(&folder, json!({"do": "restored"}));
        assert_eq!(plan("one.jpg"), json!([]));
        ask(&folder, json!({"do": "sent", "songs": song(""), "images": {"7": "/PIONEER/ours.jpg"}}));
        assert_eq!(plan(""), json!([]));
        ask(&folder, json!({"do": "sent", "songs": [], "images": {}}));
        ask(&folder, json!({"do": "restored"}));
        assert_eq!(plan(""), json!([]));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn covers_of_several_publishes_wait_again() {
        let room = crate::turns::tests::Room::new("covers");
        let folder = room.0.join("covers");
        std::fs::create_dir_all(&folder).unwrap();
        let song = |want: &str| json!([{"id": "7", "uuid": "a", "want": want}]);
        let plan = |want: &str| ask(&folder, json!({"do": "plan", "songs": song(want)}));
        let sent = |now: i64, want: &str| ask(&folder, json!({"do": "sent", "songs": song(want), "images": {"7": "/PIONEER/old.jpg"}, "turn": crate::turns::tests::begin(&room.0, now)}));
        sent(10, "one.jpg");
        sent(20, "two.jpg");
        assert_eq!(plan("two.jpg"), json!([]));
        ask(&folder, crate::turns::tests::back(&room.0, 15, 30));
        assert_eq!((plan("one.jpg"), plan("two.jpg")[0]["cover"].clone()), (json!([]), json!("two.jpg")));
        ask(&folder, crate::turns::tests::back(&room.0, 5, 40));
        assert_eq!((plan(""), plan("two.jpg")[0]["cover"].clone()), (json!([]), json!("two.jpg")));
        ask(&folder, crate::turns::tests::back(&room.0, 29, 50));
        assert_eq!(plan("two.jpg"), json!([]));
    }
}
