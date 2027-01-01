use crate::keys::nu_studio_camelot;
use serde_json::{json, Value as V};
use std::collections::BTreeMap;

pub const FOUND: &str = "Key analyzed";
pub const UNSURE: &str = "Key analyzed, unsure";

struct Hand<'a> {
    was: &'a str,
    key: &'a str,
}

#[derive(Default)]
struct Story<'a> {
    id: &'a str,
    found: Option<(&'a str, bool)>,
    hands: Vec<Hand<'a>>,
}

fn text<'a>(song: &'a V, field: &str) -> &'a str {
    song[field].as_str().unwrap_or_default()
}

fn code(key: &str) -> u8 {
    if key.is_empty() { 0 } else { unsafe { nu_studio_camelot(key.as_ptr(), key.len(), 0) } }
}

pub fn corrections(rows: &[V]) -> Vec<V> {
    let mut stories: BTreeMap<&str, Story> = BTreeMap::new();
    for row in rows {
        let (old, new, action) = (&row["original"], &row["proposed"], text(row, "action"));
        let (was, key) = (text(old, "key"), text(new, "key"));
        let story = stories.entry(text(old, "uuid")).or_default();
        story.id = text(old, "id");
        if action.starts_with(FOUND) {
            story.found = Some((key, action == UNSURE));
            story.hands.clear();
        } else if action == "Undo" {
            if was != key && story.hands.pop().is_some_and(|hand| (hand.was, hand.key) != (key, was)) {
                story.hands.clear();
            }
        } else if was != key || action == "Key" {
            story.hands.push(Hand { was, key });
        }
    }
    stories
        .into_iter()
        .filter_map(|(uuid, story)| {
            let (first, last) = (story.hands.first()?, story.hands.last()?);
            let kept = story.hands.len() == 1 && last.was == last.key;
            if code(last.key) == 0 || code(first.was) == code(last.key) && !kept {
                return None;
            }
            let mut lesson = json!({"uuid": uuid, "id": story.id, "was": first.was, "key": last.key});
            if let Some((key, unsure)) = story.found {
                lesson["found"] = json!(key);
                lesson["unsure"] = json!(unsure);
            }
            Some(lesson)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(was: &str, key: &str, action: &str) -> V {
        json!({"original": {"id": "1", "uuid": "u", "key": was}, "proposed": {"id": "1", "uuid": "u", "key": key}, "action": action})
    }

    #[test]
    fn only_keys_set_by_hand_are_lessons() {
        assert!(corrections(&[row("", "8A", FOUND)]).is_empty());
        assert!(corrections(&[row("8A", "8A", "Genre")]).is_empty());
        assert!(corrections(&[row("Am", "8A", "Key")]).is_empty());
        assert_eq!(corrections(&[row("8A", "9A", "Key")]), [json!({"uuid": "u", "id": "1", "was": "8A", "key": "9A"})]);
        assert_eq!(
            corrections(&[row("", "8A", UNSURE), row("8A", "9A", "Rating · Key")]),
            [json!({"uuid": "u", "id": "1", "was": "8A", "key": "9A", "found": "8A", "unsure": true})]
        );
        assert!(corrections(&[row("8A", "9A", "Key"), row("9A", "8A", FOUND)]).is_empty());
        assert!(corrections(&[row("8A", "", "Key")]).is_empty());
    }

    #[test]
    fn undo_takes_a_lesson_back() {
        let made = [row("8A", "9A", "Key"), row("9A", "10A", "Key"), row("10A", "9A", "Undo"), row("9A", "8A", "Undo")];
        assert_eq!(corrections(&made[..2])[0]["key"], "10A");
        assert_eq!(corrections(&made[..2])[0]["was"], "8A");
        assert_eq!(corrections(&made[..3])[0]["key"], "9A");
        assert!(corrections(&made).is_empty());
        assert!(corrections(&[row("", "8A", FOUND), row("8A", "", "Undo")]).is_empty());
    }

    #[test]
    fn a_key_the_user_agrees_with_counts_too() {
        let made = corrections(&[row("8A", "9A", UNSURE), row("9A", "9A", "Key")]);
        assert_eq!(made, [json!({"uuid": "u", "id": "1", "was": "9A", "key": "9A", "found": "9A", "unsure": true})]);
    }
}
