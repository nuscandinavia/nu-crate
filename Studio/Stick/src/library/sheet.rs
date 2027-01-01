use crate::model::{broken, refuse, Result};
use std::{collections::BTreeSet, mem, ops::Range};

pub const SIZE: usize = 4096;
pub const DAMAGED: &str = "The library for older players is damaged";
pub const ROOM: usize = SIZE - HEAD - 6;
const HEAD: usize = 40;
const ALWAYS: u32 = 13;
const INDEX: u8 = 0x40;
const NONE: u32 = 0x03ff_ffff;

pub struct Table {
    pub kind: u32,
    numbered: bool,
    tight: bool,
    heap: Vec<u8>,
    ends: Vec<usize>,
}

impl Table {
    pub fn new(kind: u32) -> Self {
        Self { kind, numbered: false, tight: false, heap: vec![], ends: vec![] }
    }

    pub fn numbered(mut self) -> Self {
        self.numbered = true;
        self
    }

    pub fn tight(mut self) -> Self {
        self.tight = true;
        self
    }

    pub fn row(&mut self, fill: impl FnOnce(&mut Vec<u8>)) -> usize {
        let start = self.heap.len();
        fill(&mut self.heap);
        self.ends.push(self.heap.len());
        self.heap.len() - start
    }

    fn at(&self, row: usize) -> Range<usize> {
        let start = if row == 0 { 0 } else { self.ends[row - 1] };
        start..self.ends[row]
    }

    fn split(&self) -> Vec<Range<usize>> {
        let (mut out, mut first, mut used) = (vec![], 0, 0_usize);
        for row in 0..self.ends.len() {
            let (rows, length) = (row - first, self.at(row).len());
            let fits = if self.tight {
                HEAD + used + length + 36 * (rows + 1).div_ceil(16) <= SIZE
            } else {
                HEAD + used + 36 * rows.div_ceil(16).max(1) + length + 8 <= SIZE
            };
            if !fits && rows > 0 {
                out.push(first..row);
                (first, used) = (row, 0);
            }
            used = (used + length).next_multiple_of(4);
        }
        if first < self.ends.len() {
            out.push(first..self.ends.len());
        }
        out
    }

    fn data(&self, page: &mut [u8], rows: &Range<usize>, own: u32, next: u32, turn: u32) {
        let count = rows.len();
        let tight = self.tight || count > 255;
        let mut used = 0;
        for (slot, row) in rows.clone().enumerate() {
            let body = &self.heap[self.at(row)];
            let start = HEAD + used;
            page[start..start + body.len()].copy_from_slice(body);
            if self.numbered {
                half(page, start + 2, (slot * 32) as u16);
            }
            let (group, bit) = (SIZE - 36 * (slot / 16), slot % 16);
            half(page, group - 6 - 2 * bit, used as u16);
            page[group - 4 + bit / 8] |= 1 << (bit % 8);
            if !tight || slot + 1 == count {
                page[group - 2 + bit / 8] |= 1 << (bit % 8);
            }
            used = (used + body.len()).next_multiple_of(4);
        }
        word(page, 4, own);
        word(page, 8, self.kind);
        word(page, 12, next);
        word(page, 16, turn);
        let counts = (count | count << 13) as u32;
        word(page, 24, counts | 0x2400_0000);
        half(page, 28, (SIZE - HEAD).saturating_sub(used + 2 * count + 4 * count.div_ceil(16)) as u16);
        half(page, 30, used as u16);
        half(page, 32, if tight { 1 } else { count as u16 });
        half(page, 34, if tight { count as u16 - 1 } else { 0 });
    }
}

fn word(page: &mut [u8], at: usize, value: u32) {
    page[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn half(page: &mut [u8], at: usize, value: u16) {
    page[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn index(page: &mut [u8], kind: u32, own: u32, next: u32, filled: bool) {
    for (at, value) in [(4, own), (8, kind), (12, next), (16, 1), (24, 0x6400_0000), (32, 0x1fff_1fff), (36, 0x03ec), (40, own), (44, if filled { next } else { NONE }), (48, NONE)] {
        word(page, at, value);
    }
    for spot in page[0x3a..0xfea].chunks_exact_mut(4) {
        spot.copy_from_slice(&[0xff, 0x1f, 0xf8, 0xff]);
    }
    half(page, 0xfea, 0x1fff);
}

fn least(kind: u32) -> usize {
    match kind {
        0 => 0x88,
        2 => 10,
        3 => 22,
        7 => 20,
        8 | 12 => 12,
        5 | 17 | 18 => 8,
        _ => 4,
    }
}

pub fn bind(tables: &[Table], order: impl Iterator<Item = usize>) -> Result<Vec<u8>> {
    if let Some(table) = tables.iter().find(|table| (0..table.ends.len()).any(|row| table.at(row).len() > ROOM)) {
        return refuse(format!("A row of table {} does not fit on a page of the library for older players", table.kind));
    }
    let splits: Vec<_> = tables.iter().map(Table::split).collect();
    let mut next = 1 + 2 * tables.len() as u32;
    let mut turn = 1;
    let mut spots = vec![(0, 0); tables.len()];
    for table in order {
        if !splits[table].is_empty() {
            spots[table] = (next, turn);
            next += splits[table].len() as u32;
            turn += splits[table].len() as u32;
        }
    }
    let mut out = vec![0; next as usize * SIZE];
    for (at, value) in [(4, SIZE as u32), (8, tables.len() as u32), (12, next), (16, 1), (20, turn + 1)] {
        word(&mut out, at, value);
    }
    for (at, table) in tables.iter().enumerate() {
        let own = 1 + 2 * at as u32;
        let (further, before) = spots[at];
        let pages = splits[at].len() as u32;
        let number = |page: u32| if page == 0 { own + 1 } else { further + page - 1 };
        let (spare, last) = if pages == 0 { (own + 1, own) } else { (further + pages - 1, number(pages - 1)) };
        for (part, value) in [table.kind, spare, own, last].into_iter().enumerate() {
            word(&mut out, 28 + 16 * at + 4 * part, value);
        }
        let place = |page: u32| page as usize * SIZE..(page as usize + 1) * SIZE;
        index(&mut out[place(own)], table.kind, own, own + 1, pages > 0);
        for (page, rows) in splits[at].iter().enumerate() {
            let page = page as u32;
            let follow = if page + 1 == pages { spare } else { number(page + 1) };
            table.data(&mut out[place(number(page))], rows, number(page), follow, before + page + 1);
        }
    }
    let end = out.chunks_exact(SIZE).rposition(|page| page.iter().any(|byte| *byte != 0)).map_or(1, |page| page + 1);
    out.truncate(end * SIZE);
    Ok(out)
}

pub struct Leaf<'a> {
    pub bytes: &'a [u8],
    pub kind: u32,
    pub used: usize,
    pub slots: Vec<(usize, bool)>,
    floor: usize,
}

impl<'a> Leaf<'a> {
    pub fn rows(&self) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.slots.iter().filter(|(_, there)| *there).filter_map(|(at, _)| self.bytes.get(HEAD + at..))
    }

    fn sound(&self) -> bool {
        let least = least(self.kind);
        let mut spots = self.slots.iter().filter(|(_, there)| *there).map(|(at, _)| HEAD + at).collect::<Vec<_>>();
        spots.sort_unstable();
        spots.push(self.floor);
        spots.windows(2).all(|pair| pair[0] + least <= pair[1])
    }
}

struct Entry {
    kind: u32,
    spare: u32,
    first: u32,
    last: u32,
}

pub struct Book<'a> {
    bytes: &'a [u8],
    size: usize,
    tables: Vec<Entry>,
}

pub fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes.get(at..at + 4).map_or(0, |part| u32::from_le_bytes([part[0], part[1], part[2], part[3]]))
}

pub fn u16_at(bytes: &[u8], at: usize) -> u16 {
    bytes.get(at..at + 2).map_or(0, |part| u16::from_le_bytes([part[0], part[1]]))
}

impl<'a> Book<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self> {
        let (size, count) = (u32_at(bytes, 4) as usize, u32_at(bytes, 8) as usize);
        if !size.is_power_of_two() || !(512..=65_536).contains(&size) || !(1..=64).contains(&count) || bytes.len() < size || 28 + 16 * count > size {
            return broken("The library for older players cannot be read");
        }
        let word = |at: usize, part: usize| u32_at(bytes, 28 + 16 * at + 4 * part);
        let tables = (0..count).map(|at| Entry { kind: word(at, 0), spare: word(at, 1), first: word(at, 2), last: word(at, 3) }).collect::<Vec<_>>();
        if tables.iter().map(|table| table.kind).collect::<BTreeSet<_>>().len() != count {
            return broken(DAMAGED);
        }
        Ok(Self { bytes, size, tables })
    }

    fn page(&self, number: u32) -> Option<&'a [u8]> {
        let start = (number as usize).checked_mul(self.size)?;
        self.bytes.get(start..start + self.size)
    }

    fn leaf(&self, page: &'a [u8]) -> Option<Leaf<'a>> {
        let packed = u32_at(page, 24) as usize;
        let (mut count, there, used) = (packed & 0x1fff, packed >> 13 & 0x7ff, usize::from(u16_at(page, 30)));
        let wide = usize::from(u16_at(page, 34));
        if count & 0xff == 0xff && count < 0x100 && wide > count && wide != 0x1fff {
            count = wide;
        }
        let mut floor = self.size;
        let slots = (0..count).map(|slot| {
            let group = self.size.checked_sub(36 * (slot / 16))?;
            floor = group.checked_sub(6 + 2 * (slot % 16)).filter(|at| *at >= HEAD)?;
            Some((usize::from(u16_at(page, floor)), u16_at(page, group - 4) >> (slot % 16) & 1 == 1))
        });
        let slots = slots.collect::<Option<Vec<_>>>()?;
        if slots.iter().filter(|(_, there)| *there).count() < there || count == 0 && used != 0 {
            return None;
        }
        Some(Leaf { bytes: page, kind: u32_at(page, 8), used, slots, floor })
    }

    fn follows(&self, table: &Entry, from: &[u8]) -> bool {
        let next = u32_at(from, 12);
        let rows = |page: &&[u8]| page[27] & INDEX == 0 && u32_at(page, 8) == table.kind && u32_at(page, 4) == next && u32_at(page, 24) & 0x1fff != 0;
        next != table.spare && self.page(next).filter(rows).is_some()
    }

    fn begins(&self, table: &Entry) -> bool {
        let index = |page: &[u8]| page[27] & INDEX != 0;
        let before = |page: &&[u8]| u32_at(page, 12) == table.first && u32_at(page, 8) == table.kind && u32_at(page, 4) != 0;
        self.page(table.first).is_some_and(index) || !self.bytes.chunks_exact(self.size).skip(1).any(|page| before(&page))
    }

    pub fn walk(&self, kind: u32) -> (Vec<Leaf<'a>>, bool) {
        let mut out = vec![];
        let Some(table) = self.tables.iter().find(|table| table.kind == kind) else { return (out, kind > ALWAYS) };
        let mut been = vec![false; self.bytes.len() / self.size];
        been[0] = true;
        let mut at = table.first;
        if !self.begins(table) {
            return (out, false);
        }
        loop {
            let new = been.get_mut(at as usize).is_some_and(|been| !mem::replace(been, true));
            let Some(page) = self.page(at).filter(|_| new) else { return (out, false) };
            if page[27] & INDEX != 0 {
                if u32_at(page, 24) & 0xff_ffff != 0 || u32_at(page, 8) != kind {
                    return (out, false);
                }
            } else {
                let Some(leaf) = self.leaf(page).filter(|leaf| leaf.kind == kind && leaf.sound()) else { return (out, false) };
                out.push(leaf);
            }
            if at == table.last {
                return (out, !self.follows(table, page));
            }
            at = u32_at(page, 12);
        }
    }

    pub fn rows(&self, kind: u32) -> Result<Vec<&'a [u8]>> {
        match self.walk(kind) {
            (leaves, true) => Ok(leaves.iter().flat_map(|leaf| leaf.rows().collect::<Vec<_>>()).collect()),
            _ => broken(DAMAGED),
        }
    }
}
