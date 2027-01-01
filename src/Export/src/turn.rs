use crate::{progress::Canceled, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use stick::{model::Fault, sound::{self, Aim}};

#[derive(Deserialize)]
pub struct Order {
    from: PathBuf,
    to: PathBuf,
}

pub fn run(order: &Order) -> Result<Value> {
    if !order.from.is_absolute() || !order.to.is_absolute() || order.from == order.to {
        return Err("Expected two absolute paths".into());
    }
    let to = match (order.to.parent().and_then(|folder| folder.canonicalize().ok()), order.to.file_name()) {
        (Some(folder), Some(name)) => folder.join(name),
        _ => order.to.clone(),
    };
    let done = sound::look(&order.from).and_then(|facts| sound::turn(&order.from, &to, Aim::of(&facts), None, &Canceled, &mut |_| {}));
    Ok(match done {
        Ok(_) => json!({"done": true}),
        Err(error) => {
            let full = matches!(&error, Fault::Full) || matches!(&error, Fault::Disk(error) if matches!(error.raw_os_error(), Some(28 | 69)));
            json!({"done": false, "full": full, "why": error.to_string()})
        }
    })
}
