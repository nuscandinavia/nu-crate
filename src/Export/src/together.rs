use crate::{
    device,
    pool::Pool,
    progress::Progress,
    update::{self, Asked, Library, Order},
    Result,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    panic::{catch_unwind, AssertUnwindSafe},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Group {
    #[serde(default)]
    library: Library,
    #[serde(default)]
    edited: BTreeSet<String>,
    tracks: Vec<Value>,
    drives: Vec<Order>,
}

fn copies(drives: &[Order]) -> Vec<bool> {
    let mut seen = BTreeSet::new();
    let id = |order: &Order| device::volume(&order.destination).map_or_else(|| order.destination.to_string_lossy().into_owned(), |(id, _)| id.to_ascii_uppercase());
    drives.iter().map(|order| !seen.insert(id(order))).collect()
}

fn one(mut order: Order, copy: bool, library: Library, pool: &Pool, progress: Progress) -> Value {
    if copy {
        return update::reply(Err(Asked("copy", "This USB is a copy of another one here and has the same ID. Format it in NU CRATE first".into()).into()));
    }
    order.library = library;
    catch_unwind(AssertUnwindSafe(|| update::reply(update::serve(order, pool, progress, true))))
        .unwrap_or_else(|_| json!({"error":"The update stopped. Plug the USB in again and NU CRATE puts it in order","canceled":false,"kind":"open"}))
}

pub fn run(group: Group, live: bool, say: &(dyn Fn(usize, &Value) + Sync)) -> Result<Vec<Value>> {
    let Group { mut library, edited, mut tracks, drives } = group;
    if drives.is_empty() {
        return Err("Choose a USB".into());
    }
    update::known(&mut library, &mut tracks);
    let pool = Pool::new(tracks, edited)?;
    let copies = copies(&drives);
    std::thread::scope(|scope| {
        let jobs = drives.into_iter().zip(copies).enumerate().map(|(at, (order, copy))| {
            let (pool, library) = (&pool, library.clone());
            scope.spawn(move || {
                let done = one(order, copy, library, pool, Progress::of(live, at));
                say(at, &done);
                done
            })
        }).collect::<Vec<_>>();
        jobs.into_iter().map(|job| job.join().map_err(|_| "The update stopped unexpectedly".into())).collect()
    })
}

pub fn told(group: Group) -> Result<Value> {
    let done = run(group, true, &|drive, done| println!("{}", json!({"drive":drive,"done":done})))?;
    Ok(json!({"drives":done.len()}))
}
