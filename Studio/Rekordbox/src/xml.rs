use crate::py;
use crate::time::Moment;
use crate::trouble::{refused, Res, Trouble};

pub const TREE: &str = "masterPlaylists6.xml";
const BROKEN: &str = "The playlist file of Rekordbox cannot be read. Nothing was written.";

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Node(Node),
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub inside: Vec<Part>,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

fn broken<T>() -> Res<T> {
    refused(BROKEN)
}

pub fn plain(text: &str) -> Res<String> {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(n) = rest.find('&') {
        out.push_str(&rest[..n]);
        let end = match rest[n..].find(';') {
            Some(end) => n + end,
            None => return broken(),
        };
        let name = &rest[n + 1..end];
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = match (name.strip_prefix("#x"), name.strip_prefix('#')) {
                    (Some(hex), _) => u32::from_str_radix(hex, 16).ok(),
                    (_, Some(dec)) => dec.parse().ok(),
                    _ => None,
                };
                match code.and_then(char::from_u32) {
                    Some(c) => c,
                    None => return broken(),
                }
            }
        });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }
    fn past(&mut self, end: &str) -> Res<&'a str> {
        match self.rest().find(end) {
            Some(n) => {
                let part = &self.rest()[..n];
                self.at += n + end.len();
                Ok(part)
            }
            None => broken(),
        }
    }
    fn space(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start_matches([' ', '\t', '\r', '\n']).len();
    }
    fn aside(&mut self) -> Res<bool> {
        for (start, end) in [("<!--", "-->"), ("<?", "?>")] {
            if self.rest().starts_with(start) {
                self.at += start.len();
                self.past(end)?;
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn word(&mut self) -> Res<String> {
        let n = self.rest().find(|c: char| c.is_whitespace() || matches!(c, '=' | '/' | '>' | '<' | '"' | '\'')).unwrap_or(self.rest().len());
        if n == 0 {
            return broken();
        }
        let word = self.rest()[..n].to_string();
        self.at += n;
        Ok(word)
    }
    fn node(&mut self, deep: usize) -> Res<Node> {
        if !self.rest().starts_with('<') || deep > 200 {
            return broken();
        }
        self.at += 1;
        let mut node = Node { name: self.word()?, attrs: vec![], inside: vec![] };
        loop {
            self.space();
            if self.rest().starts_with("/>") {
                self.at += 2;
                return Ok(node);
            }
            if self.rest().starts_with('>') {
                self.at += 1;
                break;
            }
            let key = self.word()?;
            self.space();
            if !self.rest().starts_with('=') {
                return broken();
            }
            self.at += 1;
            self.space();
            let mark = match self.rest().chars().next() {
                Some(c @ ('"' | '\'')) => c.to_string(),
                _ => return broken(),
            };
            self.at += 1;
            let value = self.past(&mark)?;
            if value.contains('<') || node.attrs.iter().any(|(k, _)| *k == key) {
                return broken();
            }
            node.attrs.push((key, plain(&value.replace("\r\n", " ").replace(['\r', '\n', '\t'], " "))?));
        }
        loop {
            if self.rest().starts_with("</") {
                self.at += 2;
                if self.word()? != node.name {
                    return broken();
                }
                self.space();
                self.past(">").and_then(|gap| if gap.is_empty() { Ok(()) } else { broken() })?;
                return Ok(node);
            }
            if self.aside()? {
                continue;
            }
            if self.rest().starts_with("<!") {
                return broken();
            }
            if self.rest().starts_with('<') {
                node.inside.push(Part::Node(self.node(deep + 1)?));
                continue;
            }
            let n = match self.rest().find('<') {
                Some(n) => n,
                None => return broken(),
            };
            let text = plain(&self.rest()[..n].replace("\r\n", "\n").replace('\r', "\n"))?;
            self.at += n;
            match node.inside.last_mut() {
                Some(Part::Text(old)) => old.push_str(&text),
                _ => node.inside.push(Part::Text(text)),
            }
        }
    }
}

pub fn read(text: &str) -> Res<Node> {
    let mut reader = Reader { text: text.strip_prefix('\u{feff}').unwrap_or(text), at: 0 };
    loop {
        reader.space();
        if !reader.aside()? {
            break;
        }
    }
    let node = reader.node(0)?;
    loop {
        reader.space();
        if reader.rest().is_empty() {
            return Ok(node);
        }
        if !reader.aside()? {
            return broken();
        }
    }
}

fn safe(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;").replace('>', "&gt;")
}

impl Node {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn set(&mut self, key: &str, value: String) {
        match self.attrs.iter_mut().find(|(k, _)| k == key) {
            Some(own) => own.1 = value,
            None => self.attrs.push((key.into(), value)),
        }
    }
    pub fn nodes(&self) -> impl Iterator<Item = &Node> {
        self.inside.iter().filter_map(|p| if let Part::Node(n) = p { Some(n) } else { None })
    }
    pub fn all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        if self.name == name {
            out.push(self);
        }
        for node in self.nodes() {
            node.all(name, out);
        }
    }
    fn find(&mut self, id: &str) -> Option<&mut Node> {
        for part in &mut self.inside {
            if let Part::Node(node) = part {
                if node.name == "NODE" && node.get("Id") == Some(id) {
                    return Some(node);
                }
                if let Some(found) = node.find(id) {
                    return Some(found);
                }
            }
        }
        None
    }
    fn lay(&self, out: &mut String, indent: &str) {
        out.push_str(indent);
        out.push('<');
        out.push_str(&self.name);
        for (key, value) in &self.attrs {
            out.push_str(&format!(" {key}=\"{}\"", safe(value)));
        }
        match self.inside.as_slice() {
            [] => out.push_str("/>"),
            [Part::Text(text)] => out.push_str(&format!(">{}</{}>", safe(text), self.name)),
            parts => {
                out.push_str(">\n");
                for part in parts {
                    match part {
                        Part::Node(node) => node.lay(out, &format!("{indent}    ")),
                        Part::Text(text) => out.push_str(&format!("{indent}    {}\n", safe(text))),
                    }
                }
                out.push_str(&format!("{indent}</{}>", self.name));
            }
        }
        out.push('\n');
    }
    pub fn pretty(&self) -> String {
        let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
        self.lay(&mut out, "");
        py::lines(&out).into_iter().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n")
    }
}

pub fn hex(id: &str) -> Res<String> {
    match id.trim().parse::<i128>() {
        Ok(n) if n < 0 => Ok(format!("-{:X}", -n)),
        Ok(n) => Ok(format!("{n:X}")),
        Err(_) => refused("A playlist of Rekordbox has an unusual number. Nothing was written."),
    }
}

pub fn home(parent: &str) -> Res<String> {
    if parent == "root" || parent.is_empty() {
        Ok("0".into())
    } else {
        hex(parent)
    }
}

pub struct Playlists {
    pub root: Node,
    pub changed: bool,
}

impl Playlists {
    pub fn read(text: &str) -> Res<Self> {
        let root = read(text)?;
        if !root.nodes().any(|n| n.name == "PLAYLISTS") {
            return broken();
        }
        Ok(Playlists { root, changed: false })
    }
    fn lists(&mut self) -> Res<&mut Node> {
        for part in &mut self.root.inside {
            if let Part::Node(node) = part {
                if node.name == "PLAYLISTS" {
                    return Ok(node);
                }
            }
        }
        broken()
    }
    pub fn time(&mut self, id: &str) -> Res<Option<i64>> {
        let id = hex(id)?;
        Ok(self.lists()?.find(&id).map(|n| n.get("Timestamp").and_then(|t| t.parse().ok()).unwrap_or(0)))
    }
    pub fn stamp(&mut self, id: &str, millis: i64) -> Res<bool> {
        let id = hex(id)?;
        let Some(node) = self.lists()?.find(&id) else { return Ok(false) };
        node.set("Timestamp", millis.to_string());
        self.changed = true;
        Ok(true)
    }
    pub fn add(&mut self, id: &str, parent: &str, kind: i64, millis: i64) -> Res<()> {
        let (id, parent) = (hex(id)?, home(parent)?);
        if self.lists()?.find(&id).is_some() {
            return Err(Trouble::Failed(format!("Playlist {id} is already in the playlist file of Rekordbox.")));
        }
        let attrs = [("Id", id), ("ParentId", parent), ("Attribute", kind.to_string()), ("Timestamp", millis.to_string()), ("Lib_Type", "0".into()), ("CheckType", "0".into())];
        self.lists()?.inside.push(Part::Node(Node { name: "NODE".into(), attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v)).collect(), inside: vec![] }));
        self.changed = true;
        Ok(())
    }
}

pub fn naive_millis(now: Moment) -> i64 {
    (now.naive_float() * 1000.0) as i64
}

pub fn millis(now: Moment) -> i64 {
    (now.float() * 1000.0) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n\r\n<!-- a --><MASTER_PLAYLIST Version=\"3.0.0\" AutomaticSync=\"0\">\r\n  <PRODUCT Name=\"rekordbox &amp; co\" Version=\"7\"/>\r\n\r\n  <PLAYLISTS>\r\n    <NODE Id=\"186A0\" ParentId=\"0\" Attribute=\"0\" Timestamp=\"0\" Lib_Type=\"0\" CheckType=\"0\"/>\r\n  </PLAYLISTS>\r\n</MASTER_PLAYLIST>\r\n";

    #[test]
    fn reads_and_writes() {
        let mut lists = Playlists::read(FILE).unwrap();
        assert!(lists.stamp("100000", 5).unwrap());
        lists.add("4294967295", "root", 0, 7).unwrap();
        let text = lists.root.pretty();
        assert_eq!(text, "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<MASTER_PLAYLIST Version=\"3.0.0\" AutomaticSync=\"0\">\n    <PRODUCT Name=\"rekordbox &amp; co\" Version=\"7\"/>\n    <PLAYLISTS>\n        <NODE Id=\"186A0\" ParentId=\"0\" Attribute=\"0\" Timestamp=\"5\" Lib_Type=\"0\" CheckType=\"0\"/>\n        <NODE Id=\"FFFFFFFF\" ParentId=\"0\" Attribute=\"0\" Timestamp=\"7\" Lib_Type=\"0\" CheckType=\"0\"/>\n    </PLAYLISTS>\n</MASTER_PLAYLIST>");
        assert_eq!(read(&text).unwrap().pretty(), text);
    }

    #[test]
    fn refuses_damage() {
        for text in ["", "<A>", "<A><B></A></B>", "<A x=1/>", "<A x=\"1\" x=\"2\"/>", "<A/><B/>", "<A>&nope;</A>", "<A"] {
            assert!(read(text).is_err(), "{text}");
        }
    }
}
