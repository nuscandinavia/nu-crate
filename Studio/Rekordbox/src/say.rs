use crate::py;
use serde_json::{Map, Value};
use std::io::Write;

#[cfg(test)]
thread_local!(pub static HEARD: std::cell::RefCell<Vec<Value>> = const { std::cell::RefCell::new(vec![]) });

pub fn say(event: &str, rest: Vec<(&str, Value)>) {
    let mut all = Map::new();
    all.insert("event".into(), event.into());
    rest.into_iter().for_each(|(k, v)| {
        all.insert(k.into(), v);
    });
    #[cfg(test)]
    HEARD.with_borrow_mut(|heard| heard.push(Value::Object(all.clone())));
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", py::dumps(&Value::Object(all), py::TALK));
    let _ = out.flush();
}
