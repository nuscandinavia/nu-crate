use super::{
    rows::fixed,
    sheet::{u16_at, u32_at, Book, Leaf},
    text,
};
use crate::{
    look::name,
    model::{Look, Result, Slot},
};
use std::collections::BTreeSet;

struct Strict<'a> {
    rows: Vec<&'a [u8]>,
}

fn strict<'a>(book: &Book<'a>, kind: u32, length: impl Fn(&[u8]) -> Option<usize>) -> Option<Strict<'a>> {
    let (leaves, whole) = book.walk(kind);
    let mut rows = vec![];
    if !whole {
        return None;
    }
    for leaf in &leaves {
        let mut spots = spots(leaf, &length)?;
        rows.extend(spots.iter().map(|(at, size)| &leaf.bytes[40 + at..40 + at + size]));
        spots.sort_unstable();
        if spots.windows(2).any(|pair| pair[0].0 + pair[0].1 > pair[1].0) {
            return None;
        }
    }
    Some(Strict { rows })
}

fn spots(leaf: &Leaf, length: impl Fn(&[u8]) -> Option<usize>) -> Option<Vec<(usize, usize)>> {
    let there = leaf.slots.iter().filter(|(_, there)| *there);
    there.map(|(at, _)| {
        let row = leaf.bytes.get(40 + at..(40 + leaf.used).min(leaf.bytes.len()))?;
        length(row).filter(|size| *size <= row.len()).map(|size| (*at, size))
    }).collect()
}

fn orderly(slots: &[Slot]) -> Option<()> {
    let once = |values: Vec<u16>| values.iter().collect::<BTreeSet<_>>().len() == values.len();
    let shown = slots.iter().filter(|slot| slot.shown);
    let good = once(slots.iter().map(|slot| slot.id).collect())
        && once(slots.iter().map(|slot| slot.item).collect())
        && once(shown.map(|slot| slot.order).collect())
        && slots.iter().all(|slot| name(slot.item).is_some() && slot.shown == (slot.order != 0));
    good.then_some(())
}

pub fn read(book: &Book) -> Result<Look> {
    for kind in [6, 17, 18] {
        book.rows(kind)?;
    }
    Ok(told(book).unwrap_or_default())
}

fn told(book: &Book) -> Option<Look> {
    let eight = |_: &[u8]| Some(8);
    let menus = strict(book, 17, eight)?.rows;
    let sorts = strict(book, 18, eight)?.rows;
    let mut look = Look::default();
    if menus.is_empty() || sorts.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(menus.len());
    for row in menus {
        let (item, flags) = (u16_at(row, 0), row[5]);
        if row[4] != fixed(item) || flags & !1 != if item == 27 { 2 } else { 0 } {
            return None;
        }
        out.push(Slot { id: u16_at(row, 2), item, order: u16_at(row, 6), shown: flags & 1 == 0 });
    }
    orderly(&out)?;
    look.menus = out;
    let (mut out, mut column) = (vec![], vec![]);
    for row in sorts {
        let (item, flags) = (u16_at(row, 0), row[4]);
        if flags > 3 || u16_at(row, 6) != 0 {
            return None;
        }
        if flags & 2 != 0 {
            column.push(item);
        }
        out.push(Slot { id: u16_at(row, 2), item, order: row[5].into(), shown: flags & 1 == 0 });
    }
    orderly(&out)?;
    if column.len() > 1 {
        return None;
    }
    (look.sorts, look.column) = (out, column.pop());
    let colors = strict(book, 6, |row| Some(8 + text::take(row.get(8..)?)?.1))?.rows;
    let mut seen = BTreeSet::new();
    for row in colors {
        let id = usize::from(u16_at(row, 5));
        if !(1..=8).contains(&id) || !seen.insert(id) || u32_at(row, 0) != 0 && usize::from(row[4]) != id {
            return None;
        }
        look.colors[id - 1] = title(&row[8..])?;
    }
    Some(look)
}

fn title(bytes: &[u8]) -> Option<String> {
    let name = if bytes[0] == 0x90 {
        let length = usize::from(u16_at(bytes, 1));
        let mut units: Vec<u16> = text::units(bytes.get(4..length)?).collect();
        if units.last() == Some(&0) {
            units.pop();
        }
        String::from_utf16(&units).ok()?
    } else {
        text::take(bytes)?.0
    };
    (!name.contains('\0')).then_some(name)
}
