use super::book::{Book, Edit};
use super::job::Job;
use super::scan::{run, Request};
use crate::journal::hand;
use serde_json::json;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::AtomicI32;
use std::sync::{Arc, Mutex};

struct Shared {
    job: Job,
    state: AtomicI32,
    result: Mutex<Vec<u8>>,
}

pub struct Check(Arc<Shared>);

const DONE: i32 = 1;
const STOPPED: i32 = 2;
const FAILED: i32 = 3;

unsafe fn bytes<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() { &[] } else { std::slice::from_raw_parts(from, length) }
}

#[no_mangle]
pub unsafe extern "C" fn nu_upkeep_start(input: *const u8, length: usize) -> *mut Check {
    let Ok(request) = serde_json::from_slice::<Request>(bytes(input, length)) else { return null_mut() };
    let shared = Arc::new(Shared { job: Job::default(), state: AtomicI32::new(0), result: Mutex::default() });
    let own = shared.clone();
    let started = std::thread::Builder::new().name("library-check".into()).stack_size(4 << 20).spawn(move || {
        let found = catch_unwind(AssertUnwindSafe(|| run(&request, &own.job)));
        let state = match found {
            Ok(Ok(Some(report))) => {
                *own.result.lock().unwrap() = serde_json::to_vec(&report).unwrap_or_default();
                DONE
            }
            Ok(Ok(None)) => STOPPED,
            _ => FAILED,
        };
        own.state.store(state, Release);
    });
    if started.is_err() {
        return null_mut();
    }
    Box::into_raw(Box::new(Check(shared)))
}

#[no_mangle]
pub unsafe extern "C" fn nu_upkeep_state(check: *const Check, stage: *mut u32, done: *mut usize, total: *mut usize) -> i32 {
    let Some(check) = check.as_ref() else { return FAILED };
    stage.write(check.0.job.stage.load(Relaxed));
    done.write(check.0.job.done.load(Relaxed));
    total.write(check.0.job.total.load(Relaxed));
    check.0.state.load(Acquire)
}

#[no_mangle]
pub unsafe extern "C" fn nu_upkeep_result(check: *const Check, size: *mut usize) -> *mut u8 {
    let Some(check) = check.as_ref() else { return null_mut() };
    hand(std::mem::take(&mut *check.0.result.lock().unwrap()), size)
}

#[no_mangle]
pub unsafe extern "C" fn nu_upkeep_close(check: *mut Check) {
    if !check.is_null() {
        let check = Box::from_raw(check);
        check.0.job.stop.store(true, Relaxed);
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_upkeep_book(path: *const u8, length: usize, edit: *const u8, count: usize, size: *mut usize) -> *mut u8 {
    let path = Path::new(OsStr::from_bytes(bytes(path, length)));
    let edit = serde_json::from_slice::<Edit>(bytes(edit, count)).unwrap_or_default();
    let answer = catch_unwind(AssertUnwindSafe(|| match Book::change(path, edit) {
        Ok(book) => json!(book),
        Err(error) => json!({"error": error.to_string()}),
    }))
    .unwrap_or_else(|_| json!({"error": "failed"}));
    hand(answer.to_string().into_bytes(), size)
}

#[no_mangle]
pub unsafe extern "C" fn nu_upkeep_facts(path: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let path = Path::new(OsStr::from_bytes(bytes(path, length)));
    match catch_unwind(|| super::sound::facts(path)).ok().flatten() {
        Some(facts) => hand(serde_json::to_vec(&facts).unwrap_or_default(), size),
        None => null_mut(),
    }
}
