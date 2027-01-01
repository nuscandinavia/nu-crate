use crate::model::{Look, Slot};

pub struct Item {
    pub id: u16,
    pub kind: u16,
    pub name: &'static str,
}

const fn item(id: u16, kind: u16, name: &'static str) -> Item {
    Item { id, kind, name }
}

pub const ITEMS: [Item; 27] = [
    item(1, 128, "GENRE"),
    item(2, 129, "ARTIST"),
    item(3, 130, "ALBUM"),
    item(4, 131, "TRACK"),
    item(5, 133, "BPM"),
    item(6, 134, "RATING"),
    item(7, 135, "YEAR"),
    item(8, 136, "REMIXER"),
    item(9, 137, "LABEL"),
    item(10, 138, "ORIGINAL ARTIST"),
    item(11, 139, "KEY"),
    item(12, 141, "CUE"),
    item(13, 142, "COLOR"),
    item(14, 146, "TIME"),
    item(15, 147, "BITRATE"),
    item(16, 148, "FILE NAME"),
    item(17, 132, "PLAYLIST"),
    item(18, 152, "HOT CUE BANK"),
    item(19, 149, "HISTORY"),
    item(20, 145, "SEARCH"),
    item(21, 150, "COMMENTS"),
    item(22, 140, "DATE ADDED"),
    item(23, 151, "DJ PLAY COUNT"),
    item(24, 144, "FOLDER"),
    item(25, 161, "DEFAULT"),
    item(26, 162, "ALPHABET"),
    item(27, 170, "MATCHING"),
];

const MENUS: [(u16, u16, u16); 22] = [
    (1, 1, 0), (2, 2, 1), (3, 3, 2), (4, 4, 3), (5, 17, 5), (6, 5, 0), (7, 6, 0), (8, 7, 0), (9, 8, 0), (10, 9, 0), (11, 10, 0),
    (12, 11, 4), (15, 13, 0), (17, 24, 9), (18, 20, 7), (19, 14, 0), (20, 15, 0), (21, 16, 0), (22, 19, 6), (23, 18, 0), (26, 27, 8), (27, 22, 10),
];

const SORTS: [(u16, u16, u16); 17] = [
    (0, 25, 1), (1, 26, 2), (2, 2, 3), (3, 3, 4), (4, 5, 5), (5, 6, 6), (6, 1, 0), (7, 21, 0), (8, 14, 0), (9, 8, 0), (10, 9, 0),
    (11, 10, 0), (12, 11, 7), (13, 15, 0), (15, 13, 0), (16, 23, 0), (17, 22, 0),
];

pub const COLORS: [&str; 8] = ["Pink", "Red", "Orange", "Yellow", "Green", "Aqua", "Blue", "Purple"];

pub fn name(item: u16) -> Option<&'static str> {
    ITEMS.iter().find(|known| known.id == item).map(|known| known.name)
}

fn slots(list: &[(u16, u16, u16)]) -> Vec<Slot> {
    list.iter().map(|&(id, item, order)| Slot { id, item, order, shown: order > 0 }).collect()
}

impl Default for Look {
    fn default() -> Self {
        Self { name: String::new(), background: 0, menus: slots(&MENUS), sorts: slots(&SORTS), column: None, colors: COLORS.map(str::to_owned) }
    }
}

pub fn count(slots: &mut [Slot]) {
    slots.iter_mut().filter(|slot| !slot.shown).for_each(|slot| slot.order = 0);
    let mut shown: Vec<&mut Slot> = slots.iter_mut().filter(|slot| slot.shown).collect();
    shown.sort_by_key(|slot| (slot.order == 0, slot.order, slot.id));
    for (order, slot) in (1..).zip(shown) {
        slot.order = order;
    }
}

pub fn tidy(slots: &[Slot]) -> Vec<Slot> {
    let mut out: Vec<Slot> = slots.iter().filter(|slot| name(slot.item).is_some()).copied().collect();
    out.sort_by_key(|slot| (slot.shown, slot.order == 0, slot.order, slot.id));
    let mut next = 0;
    for slot in &mut out {
        next += u16::from(slot.shown);
        slot.order = if slot.shown { next } else { 0 };
    }
    out.sort_by_key(|slot| if slot.shown { (true, slot.order) } else { (false, slot.id) });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dl_56_shown_items_count_from_one() {
        let slot = |id, item, order, shown| Slot { id, item, order, shown };
        let found = tidy(&[slot(9, 1, 0, true), slot(3, 2, 7, true), slot(2, 3, 7, true), slot(5, 4, 4, false), slot(4, 5, 0, false), slot(1, 99, 1, true)]);
        assert_eq!(found, [slot(4, 5, 0, false), slot(5, 4, 0, false), slot(2, 3, 1, true), slot(3, 2, 2, true), slot(9, 1, 3, true)]);
    }

    #[test]
    fn ol_68_shown_items_are_counted_where_they_stand() {
        let slot = |id, order, shown| Slot { id, item: id, order, shown };
        let mut slots = [slot(1, 9, true), slot(2, 3, false), slot(3, 0, true), slot(4, 2, true)];
        count(&mut slots);
        assert_eq!(slots.map(|slot| slot.order), [2, 0, 3, 1]);
    }

    #[test]
    fn dl_57_defaults() {
        let look = Look::default();
        assert_eq!(look.menus.iter().filter(|slot| slot.shown).count(), 10);
        assert_eq!(look.sorts.iter().filter(|slot| slot.shown).count(), 7);
        assert!(look.menus.windows(2).chain(look.sorts.windows(2)).all(|pair| pair[0].id < pair[1].id));
    }
}
