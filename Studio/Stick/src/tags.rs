use crate::model::Tag;
use std::collections::{BTreeMap, BTreeSet};

type Group = Option<u32>;
type Spot = (i64, u32);
type Rank = (Group, Option<Spot>, Option<Spot>);

fn group(tag: &Tag) -> Group {
    (!tag.group).then_some(tag.parent)
}

fn spot(tag: &Tag) -> Spot {
    (tag.order, tag.id)
}

struct Ranks {
    known: BTreeSet<u32>,
    anchors: BTreeMap<(Group, Spot), Spot>,
}

impl Ranks {
    fn new(stick: &[Tag], library: &[Tag]) -> Self {
        let homes: BTreeMap<(Group, u32), Spot> = library.iter().map(|tag| ((group(tag), tag.id), spot(tag))).collect();
        let anchor = |tag: &Tag| Some(((group(tag), spot(tag)), *homes.get(&(group(tag), tag.id))?));
        Self { known: library.iter().map(|tag| tag.id).collect(), anchors: stick.iter().filter_map(anchor).collect() }
    }

    fn unknown(&self, tag: &Tag) -> Option<Rank> {
        let (group, own) = (group(tag), spot(tag));
        let before = self.anchors.range((group, (i64::MIN, 0))..(group, own)).next_back();
        (!self.known.contains(&tag.id)).then(|| (group, before.map(|(_, anchor)| *anchor), Some(own)))
    }
}

pub fn merge(stick: &[Tag], library: &[Tag]) -> Vec<Tag> {
    let ranks = Ranks::new(stick, library);
    let ours = library.iter().map(|tag| ((group(tag), Some(spot(tag)), None), tag));
    let theirs = stick.iter().filter_map(|tag| Some((ranks.unknown(tag)?, tag)));
    let mut all: Vec<(Rank, &Tag)> = ours.chain(theirs).collect();
    all.sort_by_key(|(rank, _)| *rank);
    let mut counts: BTreeMap<Group, i64> = all.iter().filter(|((_, _, own), _)| own.is_some()).map(|((group, ..), _)| (*group, 0)).collect();
    let numbered = |((group, ..), tag): (Rank, &Tag)| {
        let order = counts.get_mut(&group).map_or(tag.order, |count| {
            *count += 1;
            *count
        });
        Tag { order, ..tag.clone() }
    };
    all.into_iter().map(numbered).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(id: u32, parent: u32, order: i64, name: &str) -> Tag {
        Tag { id, parent, order, name: name.into(), group: parent == 0 }
    }

    fn shown(tags: &[Tag], parent: u32) -> Vec<(u32, i64)> {
        tags.iter().filter(|tag| tag.parent == parent).map(|tag| (tag.id, tag.order)).collect()
    }

    #[test]
    fn tl_21_known_tags_keep_the_places_of_the_library() {
        let stick = [tag(1, 0, 1, "Mood"), tag(11, 1, 1, "Dark"), tag(12, 1, 2, "Warm")];
        let library = [tag(1, 0, 4, "Mood"), tag(2, 0, 2, "Room"), tag(12, 1, 3, "Warm"), tag(11, 1, 7, "Deep")];
        let found = merge(&stick, &library);
        assert_eq!(shown(&found, 0), [(2, 2), (1, 4)]);
        assert_eq!(shown(&found, 1), [(12, 3), (11, 7)]);
        assert!(found.iter().any(|tag| tag.name == "Deep") && found.iter().all(|tag| tag.name != "Dark"));
    }

    #[test]
    fn tl_21_unknown_tags_stay_behind_their_neighbor() {
        let stick = [tag(1, 0, 1, "Mood"), tag(9, 1, 1, "first"), tag(11, 1, 2, "Dark"), tag(8, 1, 3, "second"), tag(7, 1, 4, "third"), tag(12, 1, 5, "Warm")];
        let library = [tag(1, 0, 1, "Mood"), tag(12, 1, 1, "Warm"), tag(11, 1, 2, "Dark"), tag(13, 1, 3, "New")];
        assert_eq!(shown(&merge(&stick, &library), 1), [(9, 1), (12, 2), (11, 3), (8, 4), (7, 5), (13, 6)]);
    }

    #[test]
    fn tl_20_without_a_library_all_tags_stay() {
        let stick = [tag(5, 0, 2, "Room"), tag(1, 0, 1, "Mood"), tag(50, 5, 3, "Club")];
        assert_eq!(merge(&stick, &[]).iter().map(|tag| (tag.id, tag.order)).collect::<Vec<_>>(), [(1, 1), (5, 2), (50, 1)]);
        assert_eq!(merge(&[], &stick).len(), 3);
    }

    fn ids(tags: &[Tag]) -> Vec<(u32, i64)> {
        tags.iter().map(|tag| (tag.id, tag.order)).collect()
    }

    #[test]
    fn tags_with_equal_numbers_go_by_their_id() {
        let stick = [tag(1, 0, 1, "Mood"), tag(14, 1, 2, "d"), tag(11, 1, 2, "a"), tag(12, 1, 2, "b"), tag(13, 1, 2, "c")];
        let library = [tag(1, 0, 1, "Mood"), tag(13, 1, 5, "c"), tag(11, 1, 5, "a")];
        let wanted = [(1, 1), (11, 1), (12, 2), (13, 3), (14, 4)];
        assert_eq!(ids(&merge(&stick, &library)), wanted);
        let turned = |tags: &[Tag]| tags.iter().rev().cloned().collect::<Vec<_>>();
        assert_eq!(ids(&merge(&turned(&stick), &turned(&library))), wanted);
    }

    #[test]
    fn tags_inside_each_other_and_without_a_parent_all_stay_once() {
        let inner = |id, parent, order| Tag { group: false, ..tag(id, parent, order, "") };
        let stick = [inner(5, 6, 1), inner(6, 5, 1), inner(7, 7, 1), inner(8, 999, 2), inner(9, 999, 1)];
        assert_eq!(ids(&merge(&stick, &[])), [(6, 1), (5, 1), (7, 1), (9, 1), (8, 2)]);
        let library = [inner(6, 5, 4), inner(5, 6, 3), inner(8, 999, 9)];
        assert_eq!(ids(&merge(&stick, &library)), [(6, 4), (5, 3), (7, 1), (9, 1), (8, 2)]);
    }

    #[test]
    fn a_tag_the_library_keeps_elsewhere_is_no_neighbor() {
        let stick = [tag(1, 0, 1, "Mood"), tag(2, 0, 2, "Room"), tag(11, 1, 1, "Dark"), tag(12, 1, 2, "Club"), tag(9, 1, 3, "own")];
        let library = [tag(1, 0, 1, "Mood"), tag(2, 0, 2, "Room"), tag(13, 1, 1, "New"), tag(11, 1, 2, "Dark"), tag(12, 2, 6, "Club")];
        assert_eq!(ids(&merge(&stick, &library)), [(1, 1), (2, 2), (13, 1), (11, 2), (9, 3), (12, 6)]);
    }
}
