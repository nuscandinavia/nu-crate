use super::file::{u16_at, u32_at, words, File, Part};
use crate::model::Cue;

const NEVER: u32 = u32::MAX;
const MARK: [u8; 3] = [0, 3, 0xe8];

const COLORS: [u32; 65] = [
    0x000000, 0x0000ff, 0x001cff, 0x0038ff, 0x0054ff, 0x0070ff, 0x008cff, 0x00a8ff, 0x00c4ff, 0x00e0ff, 0x00ffff, 0x00ffe8, 0x00ffd1, 0x00ffba, 0x00ffa3, 0x00ff8c,
    0x00ff75, 0x00ff5e, 0x00ff47, 0x00ff30, 0x00ff1a, 0x00ff00, 0x1aff00, 0x33ff00, 0x4dff00, 0x66ff00, 0x80ff00, 0x99ff00, 0xb3ff00, 0xccff00, 0xe6ff00, 0xffff00,
    0xffe800, 0xffd100, 0xffba00, 0xffa300, 0xff8c00, 0xff7500, 0xff5e00, 0xff4700, 0xff3000, 0xff1a00, 0xff0000, 0xff0017, 0xff002e, 0xff0045, 0xff005c, 0xff0073,
    0xff008a, 0xff00a1, 0xff00b8, 0xff00cf, 0xff00e6, 0xff00ff, 0xe600ff, 0xcc00ff, 0xb300ff, 0x9900ff, 0x8000ff, 0x6600ff, 0x4d00ff, 0x3300ff, 0x1a00ff, 0x000000,
    0xffffff,
];

const LETTERS: [u8; 8] = [43, 8, 23, 60, 19, 38, 1, 32];
const LOOP: u8 = 36;

pub fn rgb(cue: &Cue) -> [u8; 3] {
    let code = match (cue.code, cue.slot()) {
        (0, 0) => 0,
        (0, _) if cue.end.is_some() => LOOP,
        (0, slot) => LETTERS[(slot as usize - 1) % 8],
        (code, _) => code,
    };
    let [_, red, green, blue] = COLORS.get(usize::from(code)).copied().unwrap_or(0).to_be_bytes();
    [red, green, blue]
}

fn end(cue: &Cue) -> Option<u32> {
    cue.end.filter(|end| *end > cue.at)
}

fn old(hot: bool, cues: &[&Cue]) -> Part<'static> {
    let mut body = Vec::with_capacity(56 * cues.len());
    let last = cues.len().wrapping_sub(1);
    for (at, cue) in cues.iter().enumerate() {
        let [before, after] = if hot { [0xffff; 2] } else { [(at as u16).wrapping_sub(1), if at == last { 0xffff } else { at as u16 + 1 }] };
        let end = end(cue);
        body.extend(b"PCPT");
        body.extend(words(&[28, 56, cue.slot(), if cue.active || cue.kind == 4 { 4 } else { 0 }, 0x0001_0000]));
        body.extend([before, after].into_iter().flat_map(u16::to_be_bytes));
        body.push(if end.is_some() { 2 } else { 1 });
        body.extend(MARK);
        body.extend(words(&[cue.at, end.unwrap_or(NEVER), 0, 0, 0, 0]));
    }
    let tail = if hot || cues.is_empty() { NEVER } else { last as u32 };
    Part::new(b"PCOB", &words(&[hot.into(), cues.len() as u32, tail]), &body)
}

fn new(hot: bool, cues: &[&Cue]) -> Part<'static> {
    let mut body = vec![];
    for cue in cues {
        let note: Vec<u8> = if cue.note.is_empty() { vec![] } else { cue.note.encode_utf16().chain([0]).flat_map(u16::to_be_bytes).collect() };
        let end = end(cue);
        body.extend(b"PCP2");
        body.extend(words(&[16, 88 + note.len() as u32, cue.slot()]));
        body.push(if end.is_some() { 2 } else { 1 });
        body.extend(MARK);
        body.extend(words(&[cue.at, end.unwrap_or(NEVER)]));
        body.extend([if hot { 0 } else { cue.shade }, 1, 0, 0, 0, 0, 0, 0]);
        body.extend([cue.beats, cue.per].into_iter().flat_map(u16::to_be_bytes));
        body.extend(words(&[note.len() as u32]));
        body.extend(note);
        body.push(cue.code);
        body.extend(rgb(cue));
        body.extend([0; 40]);
    }
    let mut head = words(&[hot.into()]);
    head.extend((cues.len() as u16).to_be_bytes());
    head.extend([0, 0]);
    Part::new(b"PCO2", &head, &body)
}

pub fn lists(cues: &[Cue], modern: bool) -> Vec<Part<'static>> {
    let pick = |test: &dyn Fn(u32) -> bool| cues.iter().filter(|cue| test(cue.slot())).collect::<Vec<_>>();
    if modern {
        let high = pick(&|slot| slot > 3);
        return vec![old(true, &high), old(false, &[]), new(true, &pick(&|slot| slot > 0)), new(false, &pick(&|slot| slot == 0))];
    }
    vec![old(true, &pick(&|slot| (1..4).contains(&slot))), old(false, &pick(&|slot| slot == 0))]
}

fn cue(slot: u32, looped: bool, at: u32, end: u32, active: bool) -> Cue {
    Cue { kind: Cue::kind_of(slot, active && looped), at, end: looped.then_some(end), active, ..Cue::default() }
}

pub fn old_lists(file: &File) -> Vec<Cue> {
    let mut out = vec![];
    for part in file.parts.iter().filter(|part| part.is(b"PCOB")) {
        let rows = part.body().chunks_exact(56).take_while(|row| row.starts_with(b"PCPT"));
        out.extend(rows.map(|row| cue(u32_at(row, 12), row[28] == 2, u32_at(row, 32), u32_at(row, 36), u32_at(row, 16) == 4)));
    }
    out
}

fn note(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).take_while(|unit| *unit != 0).collect();
    String::from_utf16_lossy(&units)
}

fn entry(row: &[u8]) -> Cue {
    let slot = u32_at(row, 12);
    let mut out = cue(slot, row[16] == 2, u32_at(row, 20), u32_at(row, 24), false);
    if slot == 0 {
        out.shade = row.get(28).copied().unwrap_or(0);
    }
    if row.len() >= 44 {
        (out.beats, out.per) = (u16_at(row, 36), u16_at(row, 38));
        let length = u32_at(row, 40) as usize;
        if let Some(text) = length.checked_add(44).and_then(|end| row.get(44..end)) {
            out.note = note(text);
            out.code = row.get(44 + length).copied().unwrap_or(0);
        }
    }
    out
}

pub fn new_lists(file: &File, strict: bool) -> Option<Vec<Cue>> {
    let mut out = vec![];
    for part in file.parts.iter().filter(|part| part.is(b"PCO2")) {
        let mut rest = part.body();
        let before = out.len();
        while rest.len() >= 28 && rest.starts_with(b"PCP2") {
            let length = u32_at(rest, 8) as usize;
            let Some(row) = rest.get(..length).filter(|row| row.len() >= 28) else { break };
            out.push(entry(row));
            rest = &rest[length..];
        }
        if strict && (!rest.is_empty() || out.len() - before != usize::from(u16_at(part.head(), 4))) {
            return None;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(kind: u8, at: u32) -> Cue {
        Cue { kind, at, ..Cue::default() }
    }

    #[test]
    fn cu_1_to_cu_12_lists_come_back() {
        let cues = vec![
            Cue { shade: 3, note: "Ærlig 🔥".into(), ..row(0, 10) },
            Cue { end: Some(900), active: true, beats: 4, per: 1, ..row(4, 500) },
            Cue { code: 22, ..row(1, 20) },
            Cue { code: 5, end: Some(700), beats: 1, per: 2, ..row(5, 600) },
        ];
        let (dat, ext) = (File::new(lists(&cues, false)), File::new(lists(&cues, true)));
        let mut found = ext.strict_cues().unwrap();
        found.sort_by_key(|cue| (cue.slot() > 0, cue.at));
        let mut wanted = cues.clone();
        (wanted[1].active, wanted[1].kind) = (false, 0);
        assert_eq!(found, [wanted[0].clone(), wanted[1].clone(), wanted[2].clone(), wanted[3].clone()]);
        let old: Vec<_> = dat.old_cues().iter().map(|cue| (cue.kind, cue.at, cue.end)).collect();
        assert_eq!(old, [(1, 20, None), (0, 10, None), (4, 500, Some(900))]);
        assert_eq!(ext.old_cues().len(), 1);
    }

    #[test]
    fn cu_21_code_nothing_takes_the_color_of_its_letter() {
        assert_eq!(rgb(&row(1, 0)), [0xff, 0, 0x17]);
        assert_eq!(rgb(&row(5, 0)), [0x4d, 0, 0xff]);
        assert_eq!(rgb(&row(0, 0)), [0, 0, 0]);
        assert_eq!(rgb(&Cue { end: Some(5), ..row(2, 0) }), [0xff, 0x8c, 0]);
        assert_eq!(rgb(&Cue { code: 64, ..row(2, 0) }), [0xff; 3]);
        assert_eq!(rgb(&Cue { code: 200, ..row(2, 0) }), [0; 3]);
    }
}
