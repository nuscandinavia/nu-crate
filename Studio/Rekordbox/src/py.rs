use serde_json::{Map, Value};
use unicode_normalization::UnicodeNormalization;

pub fn nfc(text: &str) -> String {
    text.nfc().collect()
}

pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'ı' | '\u{13a0}'..='\u{13f5}' => out.push(c),
            '\u{13f8}'..='\u{13fd}' => out.push(char::from_u32(c as u32 - 8).unwrap()),
            '\u{ab70}'..='\u{abbf}' => out.push(char::from_u32(c as u32 - 38864).unwrap()),
            c if c.is_ascii() => out.push(c.to_ascii_lowercase()),
            c => out.extend(c.to_lowercase().flat_map(char::to_uppercase).flat_map(char::to_lowercase)),
        }
    }
    out
}

pub fn plain(path: &str) -> String {
    fold(&nfc(path))
}

pub fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn float(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let size = v.abs();
    if (1e-4..1e16).contains(&size) {
        let text = format!("{v}");
        return if text.contains('.') { text } else { text + ".0" };
    }
    let text = format!("{v:e}");
    let (head, tail) = text.split_once('e').unwrap();
    let (sign, digits) = match tail.strip_prefix('-') {
        Some(rest) => ('-', rest),
        None => ('+', tail),
    };
    format!("{head}e{sign}{digits:0>2}")
}

pub fn round_even(v: f64) -> i64 {
    v.round_ties_even() as i64
}

pub fn round3(v: f64) -> f64 {
    format!("{v:.3}").parse().unwrap_or(v)
}

#[derive(Clone, Copy)]
pub struct Style {
    pub ascii: bool,
    pub item: &'static str,
    pub pair: &'static str,
}

pub const TALK: Style = Style { ascii: false, item: ", ", pair: ": " };
pub const DATA: Style = Style { ascii: false, item: ",", pair: ":" };
pub const PLAIN: Style = Style { ascii: true, item: ", ", pair: ": " };
pub const TIGHT: Style = Style { ascii: true, item: ",", pair: ":" };

pub fn text(out: &mut String, value: &str, ascii: bool) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 32 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ascii && !(' '..='~').contains(&c) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

pub fn put(out: &mut String, value: &Value, style: Style) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(n), _) => out.push_str(&n.to_string()),
            (_, Some(n)) => out.push_str(&n.to_string()),
            _ => out.push_str(&float(n.as_f64().unwrap_or(0.0))),
        },
        Value::String(s) => text(out, s, style.ascii),
        Value::Array(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(style.item);
                }
                put(out, item, style);
            }
            out.push(']');
        }
        Value::Object(items) => {
            out.push('{');
            for (n, (key, item)) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(style.item);
                }
                text(out, key, style.ascii);
                out.push_str(style.pair);
                put(out, item, style);
            }
            out.push('}');
        }
    }
}

pub fn dumps(value: &Value, style: Style) -> String {
    let mut out = String::new();
    put(&mut out, value, style);
    out
}

pub fn indented(value: &Value) -> String {
    fn go(out: &mut String, value: &Value, deep: usize) {
        match value {
            Value::Object(items) if !items.is_empty() => {
                out.push('{');
                for (n, (key, item)) in items.iter().enumerate() {
                    out.push_str(if n > 0 { ",\n" } else { "\n" });
                    out.push_str(&"  ".repeat(deep + 1));
                    text(out, key, true);
                    out.push_str(": ");
                    go(out, item, deep + 1);
                }
                out.push('\n');
                out.push_str(&"  ".repeat(deep));
                out.push('}');
            }
            other => put(out, other, PLAIN),
        }
    }
    let mut out = String::new();
    go(&mut out, value, 0);
    out
}

pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

pub fn int(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(b) => Some(*b as i64),
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|v| v as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

pub fn shown(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        other => dumps(other, TALK),
    }
}

pub trait Ask {
    fn text(&self, key: &str) -> &str;
    fn some(&self, key: &str) -> Option<&Value>;
    fn list(&self, key: &str) -> &[Value];
    fn number(&self, key: &str) -> Option<i64>;
}

impl Ask for Value {
    fn text(&self, key: &str) -> &str {
        self.get(key).and_then(Value::as_str).unwrap_or("")
    }
    fn some(&self, key: &str) -> Option<&Value> {
        self.get(key).filter(|v| truthy(v))
    }
    fn list(&self, key: &str) -> &[Value] {
        self.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }
    fn number(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(int)
    }
}

pub fn map(items: Vec<(&str, Value)>) -> Map<String, Value> {
    items.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

pub fn lines(text: &str) -> Vec<&str> {
    let (mut out, mut from) = (Vec::new(), 0);
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if matches!(c, '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            out.push(&text[from..at]);
            from = at + c.len_utf8();
            if c == '\r' && matches!(chars.peek(), Some((_, '\n'))) {
                chars.next();
                from += 1;
            }
        }
    }
    if from < text.len() {
        out.push(&text[from..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_as_python_prints_them() {
        for (v, want) in [(1.0, "1.0"), (0.1, "0.1"), (1e16, "1e+16"), (123456789012345680.0, "1.2345678901234568e+17"), (1e-5, "1e-05"), (0.0001, "0.0001"), (-0.0, "-0.0"), (1766688000.123456, "1766688000.123456"), (1.5e300, "1.5e+300")] {
            assert_eq!(float(v), want);
        }
    }

    #[test]
    fn folding() {
        assert_eq!(fold("Straße ΣΑΣ ς İ ı ŉ Ꭰ"), "strasse σασ σ i̇ ı ʼn Ꭰ");
        assert_eq!(quoted("/a b/é~.jpg"), "%2Fa%20b%2F%C3%A9~.jpg");
        assert_eq!(lines("a\r\nb\n\nc"), ["a", "b", "", "c"]);
    }

    #[test]
    fn text_as_python_writes_it() {
        let v = serde_json::json!({"a": ["é😀\u{7f}", 1, 1.0, null, true]});
        assert_eq!(dumps(&v, TIGHT), "{\"a\":[\"\\u00e9\\ud83d\\ude00\\u007f\",1,1.0,null,true]}");
        assert_eq!(dumps(&v, TALK), "{\"a\": [\"é😀\u{7f}\", 1, 1.0, null, true]}");
        assert_eq!(indented(&serde_json::json!({"a": {}, "b": {"c": 1}})), "{\n  \"a\": {},\n  \"b\": {\n    \"c\": 1\n  }\n}");
    }
}
