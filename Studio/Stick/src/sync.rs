use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub library: u64,
    pub automatic: bool,
    pub ticked: Vec<u64>,
    pub places: BTreeMap<u64, u32>,
    pub times: BTreeMap<u64, i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub id: u64,
    pub parent: u64,
    pub kind: u8,
    pub place: u32,
}

const FOLDER: u8 = 1;
const LIMIT: usize = 16 * 1024 * 1024;

fn line(out: &mut String, node: &Node, time: i64, check: u8) {
    let Node { id, parent, kind, place } = node;
    let _ = write!(out, "    <NODE Id=\"{id:X}\" ParentId=\"{parent:X}\" Attribute=\"{kind}\" Lib_Type=\"0\" Dev_ID=\"{place}\" Timestamp=\"{time}\" CheckType=\"{check}\"/>\r\n");
}

fn folders(nodes: &[Node], ticked: &BTreeSet<u64>) -> Vec<Node> {
    let known: BTreeMap<u64, &Node> = nodes.iter().map(|node| (node.id, node)).collect();
    let mut open = BTreeMap::new();
    for id in ticked {
        let mut above = known.get(id).map_or(0, |node| node.parent);
        while let Some(folder) = known.get(&above).filter(|folder| !open.contains_key(&folder.id)) {
            open.insert(folder.id, *folder);
            above = folder.parent;
        }
    }
    let mut out: Vec<Node> = vec![];
    let mut listed = BTreeSet::from([0]);
    while !open.is_empty() {
        let mut later = BTreeMap::new();
        let before = out.len();
        for (id, folder) in open {
            if listed.contains(&folder.parent) {
                listed.insert(id);
                out.push(folder.clone());
            } else {
                later.insert(id, folder);
            }
        }
        if out.len() == before {
            out.extend(later.into_values().cloned());
            break;
        }
        open = later;
    }
    out
}

pub fn write(library: u64, automatic: bool, nodes: &[Node], ticked: &[u64], now: i64, times: &BTreeMap<u64, i64>) -> Vec<u8> {
    let known: BTreeMap<u64, &Node> = nodes.iter().map(|node| (node.id, node)).collect();
    let marks: BTreeSet<u64> = ticked.iter().copied().filter(|id| known.contains_key(id)).collect();
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n\r\n<Sync DBID=\"{library}\" AutomaticSync=\"{}\" AllPlaylists=\"0\" IncludeCue=\"1\" ForcedSync=\"0\" Timestamp=\"0\">\r\n  <Playlists>\r\n",
        u8::from(automatic)
    );
    line(&mut out, &Node { kind: FOLDER, ..Node::default() }, 0, 2);
    for folder in folders(nodes, &marks) {
        line(&mut out, &Node { kind: FOLDER, ..folder }, 0, 2);
    }
    let mut seen = BTreeSet::new();
    for id in ticked.iter().filter(|id| marks.contains(id)) {
        if seen.insert(id) {
            line(&mut out, known[id], times.get(id).copied().unwrap_or(now), 1);
        }
    }
    out.push_str("  </Playlists>\r\n</Sync>\r\n");
    out.into_bytes()
}

struct Scan<'a> {
    text: &'a str,
}

type Marks<'a> = Vec<(&'a str, String)>;

fn name(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|sign: char| !(sign.is_alphanumeric() || matches!(sign, '_' | '-' | '.' | ':' | '\u{b7}')))?;
    let first = text.chars().next()?;
    (end > 0 && (first.is_alphabetic() || matches!(first, '_' | ':'))).then(|| text.split_at(end))
}

fn plain(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let end = at + rest[at..].find(';')?;
        out.push(match &rest[at + 1..end] {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            code => {
                let code = code.strip_prefix('#')?;
                let value = code.strip_prefix('x').map_or_else(|| code.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok())?;
                char::from_u32(value).filter(|sign| allowed(*sign))?
            }
        });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn allowed(sign: char) -> bool {
    matches!(sign, '\t' | '\r' | '\n') || sign >= ' ' && !matches!(sign, '\u{7f}' | '\u{fffe}' | '\u{ffff}')
}

fn blank(text: &str) -> bool {
    text.bytes().all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n'))
}

impl<'a> Scan<'a> {
    fn upto(&mut self, end: &str) -> Option<&'a str> {
        let at = self.text.find(end)?;
        let found = &self.text[..at];
        self.text = &self.text[at + end.len()..];
        Some(found)
    }

    fn marks(&mut self) -> Option<(&'a str, Marks<'a>, bool)> {
        let (tag, rest) = name(self.text)?;
        self.text = rest;
        let mut marks: Marks = vec![];
        loop {
            let rest = self.text.trim_start_matches([' ', '\t', '\r', '\n']);
            let gap = rest.len() < self.text.len();
            for (end, closed) in [("/>", true), (">", false)] {
                if let Some(after) = rest.strip_prefix(end) {
                    self.text = after;
                    return Some((tag, marks, closed));
                }
            }
            let (key, rest) = name(rest).filter(|_| gap)?;
            let rest = rest.trim_start().strip_prefix('=')?.trim_start();
            let quote = rest.chars().next().filter(|sign| matches!(sign, '"' | '\''))?;
            let (value, rest) = rest[1..].split_once(quote)?;
            let known = marks.iter().any(|(other, _)| *other == key);
            if known || marks.len() == 64 || key == "xmlns" || key.starts_with("xmlns:") || value.contains('<') {
                return None;
            }
            marks.push((key, plain(value)?));
            self.text = rest;
        }
    }
}

fn find<'a>(marks: &'a Marks, key: &str) -> Option<&'a str> {
    marks.iter().find(|(own, _)| *own == key).map(|(_, value)| value.as_str())
}

impl Record {
    fn node(&mut self, marks: &Marks) {
        let whole = |key: &str| find(marks, key).and_then(|value| value.parse::<i64>().ok()).unwrap_or(0);
        let Some(id) = find(marks, "Id").and_then(|id| u64::from_str_radix(id, 16).ok()) else { return };
        if let Some(place) = u32::try_from(whole("Dev_ID")).ok().filter(|place| *place != 0 && id != 0) {
            self.places.insert(id, place);
        }
        if find(marks, "CheckType") != Some("1") || find(marks, "Attribute") == Some("1") {
            return;
        }
        if !self.ticked.contains(&id) {
            self.ticked.push(id);
        }
        self.times.insert(id, whole("Timestamp"));
    }
}

pub fn read(bytes: &[u8]) -> Option<Record> {
    if bytes.len() > LIMIT {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !text.chars().all(allowed) {
        return None;
    }
    let mut scan = Scan { text };
    if let Some(rest) = text.strip_prefix("<?xml") {
        scan.text = rest;
        let head = scan.upto("?>")?.to_ascii_lowercase();
        if let Some((_, coding)) = head.split_once("encoding") {
            let coding = coding.trim_start().strip_prefix('=')?.trim_start();
            if !["\"utf-8\"", "'utf-8'"].iter().any(|good| coding.starts_with(good)) {
                return None;
            }
        }
    }
    let mut open: Vec<&str> = vec![];
    let mut out: Option<Record> = None;
    while !scan.text.is_empty() {
        let at = scan.text.find('<').unwrap_or(scan.text.len());
        let (before, rest) = scan.text.split_at(at);
        if if open.is_empty() { !blank(before) } else { plain(before).is_none() } {
            return None;
        }
        scan.text = rest;
        if rest.is_empty() {
            break;
        }
        if let Some(rest) = rest.strip_prefix("<!--") {
            scan.text = rest;
            if scan.upto("-->")?.contains("--") {
                return None;
            }
        } else if let Some(rest) = rest.strip_prefix("<![CDATA[").filter(|_| !open.is_empty()) {
            scan.text = rest;
            scan.upto("]]>")?;
        } else if let Some(rest) = rest.strip_prefix("<?") {
            scan.text = rest;
            if scan.upto("?>")?.to_ascii_lowercase().starts_with("xml ") {
                return None;
            }
        } else if rest.starts_with("<!") {
            return None;
        } else if let Some(rest) = rest.strip_prefix("</") {
            scan.text = rest;
            if open.pop()? != scan.upto(">")?.trim_end() {
                return None;
            }
        } else {
            scan.text = &rest[1..];
            let (tag, marks, closed) = scan.marks()?;
            if tag == "Sync" || open.is_empty() {
                if tag != "Sync" || out.is_some() || !open.is_empty() {
                    return None;
                }
                out = Some(Record { library: find(&marks, "DBID")?.parse().ok()?, automatic: find(&marks, "AutomaticSync") == Some("1"), ..Record::default() });
            } else if tag == "NODE" {
                out.as_mut()?.node(&marks);
            }
            if !closed {
                open.push(tag);
                if open.len() > 32 {
                    return None;
                }
            }
        }
    }
    out.filter(|_| open.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: u64, parent: u64, kind: u8, place: u32) -> Node {
        Node { id, parent, kind, place }
    }

    #[test]
    fn sy_1_to_sy_12_folders_come_first() {
        let nodes = [node(42, 9, 0, 42), node(9, 12, 1, 9), node(12, 0, 1, 12), node(50, 0, 1, 50), node(43, 0, 4, 1)];
        let text = String::from_utf8(write(55, true, &nodes, &[42, 43, 99], 7, &BTreeMap::from([(43, 5)]))).unwrap();
        let lines: Vec<&str> = text.split("\r\n").collect();
        assert_eq!(lines[..5], [
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
            "",
            "<Sync DBID=\"55\" AutomaticSync=\"1\" AllPlaylists=\"0\" IncludeCue=\"1\" ForcedSync=\"0\" Timestamp=\"0\">",
            "  <Playlists>",
            "    <NODE Id=\"0\" ParentId=\"0\" Attribute=\"1\" Lib_Type=\"0\" Dev_ID=\"0\" Timestamp=\"0\" CheckType=\"2\"/>",
        ]);
        assert_eq!(lines[5..9], [
            "    <NODE Id=\"C\" ParentId=\"0\" Attribute=\"1\" Lib_Type=\"0\" Dev_ID=\"12\" Timestamp=\"0\" CheckType=\"2\"/>",
            "    <NODE Id=\"9\" ParentId=\"C\" Attribute=\"1\" Lib_Type=\"0\" Dev_ID=\"9\" Timestamp=\"0\" CheckType=\"2\"/>",
            "    <NODE Id=\"2A\" ParentId=\"9\" Attribute=\"0\" Lib_Type=\"0\" Dev_ID=\"42\" Timestamp=\"7\" CheckType=\"1\"/>",
            "    <NODE Id=\"2B\" ParentId=\"0\" Attribute=\"4\" Lib_Type=\"0\" Dev_ID=\"1\" Timestamp=\"5\" CheckType=\"1\"/>",
        ]);
        assert_eq!(lines[9..], ["  </Playlists>", "</Sync>", ""]);
        let found = read(text.as_bytes()).unwrap();
        assert_eq!((found.library, found.automatic, found.ticked), (55, true, vec![42, 43]));
        assert_eq!((found.places, found.times), (BTreeMap::from([(9, 9), (12, 12), (42, 42), (43, 1)]), BTreeMap::from([(42, 7), (43, 5)])));
    }

    #[test]
    fn sy_34_every_line_with_an_id_on_the_usb_tells_the_place() {
        let line = |id: &str, kind: &str, place: &str, check: &str| format!("<NODE Id='{id}' Attribute='{kind}' Dev_ID='{place}' {check}/>");
        let lines = [line("1", "1", "11", "CheckType='2'"), line("2", "1", "12", ""), line("3", "0", "13", "CheckType='0'"), line("4", "1", "0", "CheckType='2'"), line("5", "1", "x", "CheckType='2'"), line("0", "1", "9", "CheckType='2'"), line("6", "0", "16", "CheckType='1'")];
        let found = read(format!("<Sync DBID='7'>{}</Sync>", lines.concat()).as_bytes()).unwrap();
        assert_eq!((found.places, found.ticked), (BTreeMap::from([(1, 11), (2, 12), (3, 13), (6, 16)]), vec![6]));
    }

    #[test]
    fn sy_32_what_is_not_in_order_counts_as_absent() {
        let good = "\u{feff}<?xml version='1.0' encoding='utf-8'?><!-- a --><Sync DBID='7' x='&#65;&amp;'><?go on?><a><![CDATA[<]]></a><NODE Id='zz' CheckType='1'/>t&lt;</Sync>\n";
        assert_eq!(read(good.as_bytes()), Some(Record { library: 7, ..Record::default() }));
        for bad in [
            "", "<Sync/>", "<Sync DBID='x'/>", "<Sync DBID='1'>", "<Sync DBID='1'/><Sync DBID='1'/>", "<Sync DBID='1'><Sync DBID='1'/></Sync>", "<Sync DBID='1'><a></b></Sync>",
            "a<Sync DBID='1'/>", "<Sync DBID='1'/>a", "<!DOCTYPE a><Sync DBID='1'/>", "<Sync DBID='1' DBID='1'/>", "<Sync xmlns='a' DBID='1'/>", "<Sync DBID='1'>\u{1}</Sync>",
            "<?xml version='1.0' encoding='latin1'?><Sync DBID='1'/>", "<Other DBID='1'/>", "<Sync DBID='1'>&no;</Sync>", "<Sync DBID=1/>",
        ] {
            assert_eq!(read(bad.as_bytes()), None, "{bad}");
        }
        let deep = |levels: usize| format!("<Sync DBID='1'>{}{}</Sync>", "<a>".repeat(levels), "</a>".repeat(levels));
        assert!(read(deep(31).as_bytes()).is_some() && read(deep(32).as_bytes()).is_none());
    }
}
