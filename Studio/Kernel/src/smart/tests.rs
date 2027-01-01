use super::library::{civil, date, fold, since};
use super::rule::*;
use super::*;

const BLANK: [&str; TEXTS] = [""; TEXTS];

pub fn track(id: &str, texts: &[(usize, &str)], numbers: &[(usize, i64)], dates: &[(usize, &str)], tags: &[i64]) -> serde_json::Value {
    let mut words = BLANK;
    let mut amounts = [0i64; NUMBERS];
    let mut stamps = [""; DATES];
    texts.iter().for_each(|&(at, v)| words[at] = v);
    numbers.iter().for_each(|&(at, v)| amounts[at] = v);
    dates.iter().for_each(|&(at, v)| stamps[at] = v);
    serde_json::json!([id, words, amounts, stamps, tags])
}

pub fn file(tracks: Vec<serde_json::Value>, lists: serde_json::Value) -> Vec<u8> {
    serde_json::json!({"version": 1, "tracks": tracks, "tags": [["3850000001", "ROLL", "Mood", true], ["12", "LOW", "Mood", false]],
                       "colors": [[1, "Pink"], [7, "Blue"]], "keys": ["Am", "10A", "2A", "1B"], "lists": lists, "taken": ["77"]}).to_string().into_bytes()
}

fn matches(tracks: Vec<serde_json::Value>, rule: &str) -> Vec<String> {
    let lib = Library::read(&file(tracks, serde_json::json!([]))).unwrap();
    let today = days("2026-12-24").unwrap();
    lib.members(&Matcher::new(Rule::parse(rule).as_ref(), today)).iter().map(|&at| lib.ids[at as usize].clone()).collect()
}

fn one(property: &str, op: u8, left: &str, right: &str, unit: &str) -> String {
    format!("<NODE Id=\"1\" LogicalOperator=\"1\" AutomaticUpdate=\"0\"><CONDITION PropertyName=\"{property}\" Operator=\"{op}\" ValueUnit=\"{unit}\" ValueLeft=\"{left}\" ValueRight=\"{right}\"/></NODE>")
}

#[test]
fn a_rule_is_written_back_as_it_was_read() {
    for text in [
        one("genre", 8, "House", "", ""),
        one("comments", 1, "&lt;&amp;&quot;&gt; &#233; &#94;&#96; it's", "", ""),
        "<NODE Id=\"-1535466113\" LogicalOperator=\"2\" AutomaticUpdate=\"1\"/>".to_owned(),
        "<NODE Id=\"1\" LogicalOperator=\"1\" AutomaticUpdate=\"0\" Later=\"x\"><CONDITION PropertyName=\"aura\" Operator=\"99\" Mood=\"calm\"/><NODE LogicalOperator=\"2\"><CONDITION PropertyName=\"genre\"/></NODE><!-- a > b --></NODE>".to_owned(),
    ] {
        assert_eq!(Rule::parse(&text).unwrap().write(), text);
    }
    let loose = "<?xml version=\"1.0\"?>\n<NODE LogicalOperator='1'\n Id = \"5\">\n  <CONDITION ValueLeft=\"a&apos;b\" PropertyName=\"name\" Operator=\"8\"></CONDITION>\n</NODE>\n";
    let rule = Rule::parse(loose).unwrap();
    assert_eq!(rule.conditions().count(), 1);
    assert_eq!(value(rule.conditions().next().unwrap(), "ValueLeft"), "a'b");
    for broken in ["", "text", "<LIST/>", "<NODE", "<NODE Id=5/>", "<NODE><CONDITION PropertyName=\"x\"", "<NODE><CONDITION>"] {
        assert!(Rule::parse(broken).is_none(), "{broken}");
    }
}

#[test]
fn text_is_compared_like_rekordbox() {
    assert_eq!(fold("Ébano ＡＢ　ひら ß Œ"), "ebano ab ヒラ ss oe");
    let rows = || vec![track("1", &[(GENRE, "DNB")], &[], &[], &[]), track("2", &[(GENRE, "Dnb / Roller")], &[], &[], &[]), track("3", &[], &[], &[], &[]),
                       track("4", &[(GENRE, "Déép")], &[], &[], &[])];
    for (op, left, want) in [(1, "dnb", vec!["1"]), (2, "dnb", vec!["2", "3", "4"]), (1, "", vec!["3"]), (2, "", vec!["1", "2", "4"]), (8, "nb", vec!["1", "2"]),
                             (9, "nb", vec!["4"]), (8, "", vec![]), (9, "", vec![]), (10, "DNB", vec!["1", "2"]), (11, "roller", vec!["2"]), (8, "deep", vec!["4"]),
                             (3, "dnb", vec![])] {
        assert_eq!(matches(rows(), &one("genre", op, left, "", "")), want, "{op} {left}");
    }
}

#[test]
fn numbers_colors_and_tags() {
    let rows = || vec![track("1", &[], &[(BPM, 17400), (RATING, 5), (COLOR, 1)], &[], &[3850000001, 12]), track("2", &[], &[(BPM, 12050)], &[], &[12]), track("3", &[], &[], &[], &[])];
    for (rule, want) in [
        (one("bpm", 5, "12000", "12100", "0"), vec!["2"]),
        (one("bpm", 1, "17400", "0", "0"), vec!["1"]),
        (one("rating", 2, "1", "0", ""), vec!["1", "2", "3"]),
        (one("rating", 4, "1", "0", ""), vec!["2", "3"]),
        (one("grouping", 1, "0", "", ""), vec!["2", "3"]),
        (one("grouping", 1, "Pink", "", ""), vec!["2", "3"]),
        (one("grouping", 3, "0", "", ""), vec![]),
        (one("myTag", 8, "-444967295", "", ""), vec!["1"]),
        (one("myTag", 8, "3850000001", "", ""), vec!["1"]),
        (one("myTag", 9, "-444967295", "", ""), vec!["2", "3"]),
        (one("myTag", 1, "12", "", ""), vec![]),
        (one("aura", 1, "", "", ""), vec![]),
        ("<NODE LogicalOperator=\"1\"/>".to_owned(), vec![]),
    ] {
        assert_eq!(matches(rows(), &rule), want, "{rule}");
    }
}

#[test]
fn dates_and_the_last_months() {
    let today = days("2026-12-24").unwrap();
    assert_eq!(since("6", "month", today), days("2026-06-30").unwrap());
    assert_eq!(since("1", "month", today), days("2026-11-30").unwrap());
    assert_eq!(since("12", "Month", today), days("2025-12-31").unwrap());
    assert_eq!(since("1", "day", today), today);
    assert_eq!(since("7", "week", today), today - 6);
    assert_eq!(since("-3", "day", today), today);
    for day in [1, 59, 60, 365, 11_016, 20_811] {
        let (year, month) = date(day);
        assert!((civil(year, month, 1)..civil(year, month + 1, 1)).contains(&day));
    }
    let rows = || vec![track("1", &[], &[], &[(RELEASED, "2026-06-30")], &[]), track("2", &[], &[], &[(RELEASED, "2026-06-29")], &[]),
                       track("3", &[], &[], &[], &[]), track("4", &[], &[], &[(RELEASED, "2026-12-24 11:00:00")], &[])];
    for (op, left, right, unit, want) in [(6, "6", "", "month", vec!["1", "4"]), (7, "6", "", "month", vec!["2"]), (1, "2026-12-24", "", "", vec!["4"]),
                                          (2, "2026-12-24", "", "", vec!["1", "2"]), (2, "soon", "", "", vec!["1", "2", "4"]), (1, "", "", "", vec![]),
                                          (3, "2026-06-29", "", "", vec!["1", "4"]), (4, "2026-06-30", "", "", vec!["2"]), (5, "2026-06-29", "2026-06-30", "", vec!["1", "2"]),
                                          (6, "1", "", "day", vec!["4"])] {
        assert_eq!(matches(rows(), &one("dateReleased", op, left, right, unit)), want, "{op} {left}");
    }
}

#[test]
fn any_and_all() {
    let rows = || vec![track("1", &[(GENRE, "UKG")], &[(RATING, 4)], &[], &[]), track("2", &[(GENRE, "UKG")], &[], &[], &[]), track("3", &[], &[(RATING, 4)], &[], &[])];
    let rule = |logic: &str| format!("<NODE Id=\"1\" LogicalOperator=\"{logic}\" AutomaticUpdate=\"0\"><CONDITION PropertyName=\"genre\" Operator=\"1\" ValueLeft=\"UKG\"/><CONDITION PropertyName=\"rating\" Operator=\"3\" ValueLeft=\"3\"/></NODE>");
    assert_eq!(matches(rows(), &rule("1")), ["1"]);
    assert_eq!(matches(rows(), &rule("2")), ["1", "2", "3"]);
}

#[test]
fn every_property_and_operator_survives_the_editor() {
    for property in &PROPERTIES {
        for &operator in property.kind.operators() {
            let (left, right) = match property.kind {
                Kind::Text => ("a \"b\" & é", ""),
                Kind::Bpm => ("120", "126.5"),
                Kind::Number => ("3", "12"),
                Kind::Time => ("2:05", "10:00"),
                Kind::Stars => ("2", "5"),
                Kind::Date if operator > 5 => ("6", ""),
                Kind::Date => ("2026-01-02", "2026-06-30"),
                Kind::Color => ("7", ""),
                Kind::Tag => ("3850000001", ""),
            };
            let row = Row { property: property.name.into(), operator, left: left.into(), right: if operator == 5 { right.into() } else { String::new() },
                            unit: if property.kind == Kind::Date && operator > 5 { "month".into() } else { String::new() }, kept: None };
            let draft = Draft { name: "x".into(), all: true, rows: vec![row.clone()] };
            assert!(draft.missing(None).is_empty(), "{} {operator}", property.name);
            let written = draft.rule("4180000002", None).write();
            assert!(written.starts_with("<NODE Id=\"-114967294\" LogicalOperator=\"1\" AutomaticUpdate=\"0\"><CONDITION PropertyName=\""), "{written}");
            let back = Draft::of("x", &Rule::parse(&written).unwrap());
            assert_eq!(back.rows, [Row { kept: Some(0), ..row }], "{written}");
        }
    }
    let row = |property: &str, operator, left: &str, right: &str| Row { property: property.into(), operator, left: left.into(), right: right.into(), ..Row::default() }.stored();
    assert_eq!(row("bpm", 5, "174", "120,25"), Some(["0", "12025", "17400"].map(String::from)));
    assert_eq!(row("rating", 3, "2", ""), Some(["", "2", "0"].map(String::from)));
    for (property, op, left) in [("bpm", 1, ""), ("bpm", 1, "1.234"), ("bpm", 1, "x"), ("duration", 1, "3:75"), ("rating", 1, "6"), ("genre", 8, ""), ("genre", 3, "a"),
                                 ("dateReleased", 1, "2026"), ("dateReleased", 6, "0"), ("myTag", 8, ""), ("grouping", 1, "9"), ("nothing", 1, "a")] {
        assert_eq!(row(property, op, left, ""), None, "{property} {op} {left}");
    }
}

#[test]
fn an_edit_keeps_what_it_does_not_know() {
    let text = "<NODE AutomaticUpdate=\"1\" Id=\"9\" LogicalOperator=\"1\" New=\"1\"><CONDITION PropertyName=\"aura\" Operator=\"99\" ValueLeft=\"x\"/><CONDITION Mood=\"calm\" PropertyName=\"genre\" Operator=\"8\" ValueUnit=\"\" ValueLeft=\"a\" ValueRight=\"odd\"/><EXTRA a=\"1\"/></NODE>";
    let old = Rule::parse(text).unwrap();
    let mut draft = Draft::of("n", &old);
    assert_eq!(draft.rule("9", Some(&old)).write(), text);
    draft.rows[1].left = "b".into();
    draft.all = false;
    assert!(draft.missing(Some(&old)).is_empty());
    assert_eq!(draft.rule("9", Some(&old)).write(), text.replace("LogicalOperator=\"1\"", "LogicalOperator=\"2\"").replace("ValueLeft=\"a\" ValueRight=\"odd\"", "ValueLeft=\"b\" ValueRight=\"\""));
    draft.rows.remove(0);
    assert_eq!(draft.rule("9", Some(&old)).conditions().count(), 1);
}

#[test]
fn keys_are_in_order() {
    let lib = Library::read(&file(vec![], serde_json::json!([]))).unwrap();
    assert_eq!(lib.keys, ["1B", "2A", "10A", "Am"]);
    assert!(Library::read(b"{\"version\":2}").is_none() && Library::read(b"").is_none());
}

