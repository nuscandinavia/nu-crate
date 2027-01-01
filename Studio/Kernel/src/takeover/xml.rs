pub struct Tag<'a> {
    pub kind: &'a str,
    rest: &'a str,
}

fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out += &rest[..at];
        rest = &rest[at..];
        let Some(end) = rest.find(';').filter(|end| *end < 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let word = &rest[1..end];
        let code = word.strip_prefix("#x").map(|hex| u32::from_str_radix(hex, 16)).or_else(|| word.strip_prefix('#').map(str::parse));
        match (word, code.and_then(Result::ok).and_then(char::from_u32)) {
            ("amp", _) => out.push('&'),
            ("lt", _) => out.push('<'),
            ("gt", _) => out.push('>'),
            ("quot", _) => out.push('"'),
            ("apos", _) => out.push('\''),
            (_, Some(found)) => out.push(found),
            _ => out += &rest[..=end],
        }
        rest = &rest[end + 1..];
    }
    out + rest
}

impl Tag<'_> {
    pub fn word(&self, wanted: &str) -> Option<String> {
        let mut rest = self.rest;
        while let Some((name, more)) = rest.split_once('=') {
            let more = more.trim_start();
            let quote = more.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (value, after) = more[1..].split_once(quote)?;
            if name.trim() == wanted {
                return Some(plain(value));
            }
            rest = after;
        }
        None
    }
}

pub fn tags(text: &str) -> impl Iterator<Item = Tag<'_>> {
    text.split('<').skip(1).filter_map(|piece| {
        let mut quote = None;
        let end = piece.find(|c: char| {
            match quote {
                Some(open) if open == c => quote = None,
                None if matches!(c, '"' | '\'') => quote = Some(c),
                None if c == '>' => return true,
                _ => {}
            }
            false
        })?;
        let tag = piece[..end].trim_end_matches('/');
        let (kind, rest) = tag.split_once(char::is_whitespace).unwrap_or((tag, ""));
        Some(Tag { kind, rest })
    })
}
