use super::engine::Engine;
use crate::journal::hand;
use std::collections::BTreeSet;
use std::ffi::{c_char, c_void, CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

type Ref = *const c_void;
type Tell = extern "C" fn(*mut c_void);
type Heard = extern "C" fn(Ref, *mut c_void, usize, *const *const c_char, *const u32, *const u64);

#[repr(C)]
struct Context {
    version: isize,
    info: *mut c_void,
    retain: Ref,
    release: Ref,
    describe: Ref,
}

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn FSEventStreamCreate(a: Ref, call: Heard, context: *const Context, paths: Ref, since: u64, latency: f64, flags: u32) -> *mut c_void;
    fn FSEventStreamSetDispatchQueue(stream: *mut c_void, queue: *mut c_void);
    fn FSEventStreamStart(stream: *mut c_void) -> u8;
    fn FSEventStreamStop(stream: *mut c_void);
    fn FSEventStreamInvalidate(stream: *mut c_void);
    fn FSEventStreamRelease(stream: *mut c_void);
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFArrayCreate(a: Ref, values: *const Ref, count: isize, calls: Ref) -> Ref;
    fn CFStringCreateWithBytes(a: Ref, bytes: *const u8, count: isize, encoding: u32, external: u8) -> Ref;
    fn CFRelease(item: Ref);
}
extern "C" {
    fn dispatch_queue_create(name: *const c_char, kind: Ref) -> *mut c_void;
    fn dispatch_sync_f(queue: *mut c_void, context: *mut c_void, work: extern "C" fn(*mut c_void));
    fn dispatch_release(queue: *mut c_void);
}

unsafe fn bytes<'a>(from: *const u8, length: usize) -> &'a [u8] {
    if from.is_null() || length == 0 { &[] } else { std::slice::from_raw_parts(from, length) }
}

unsafe fn place(from: *const u8, length: usize) -> Option<PathBuf> {
    let text = bytes(from, length);
    text.starts_with(b"/").then(|| PathBuf::from(OsStr::from_bytes(text)))
}

#[no_mangle]
pub unsafe extern "C" fn nu_arrive_open(folder: *const u8, length: usize, tool: *const u8, count: usize) -> *mut Mutex<Engine> {
    let (folder, tool) = (place(folder, length), place(tool, count));
    catch_unwind(|| Box::into_raw(Box::new(Mutex::new(Engine::open(folder, tool.filter(|t| t.is_file())))))).unwrap_or(null_mut())
}

#[no_mangle]
pub unsafe extern "C" fn nu_arrive_ask(engine: *const Mutex<Engine>, ask: *const u8, length: usize, size: *mut usize) -> *mut u8 {
    let (Some(engine), false) = (engine.as_ref(), size.is_null()) else { return null_mut() };
    let ask = bytes(ask, length);
    match catch_unwind(AssertUnwindSafe(|| engine.lock().unwrap_or_else(|e| e.into_inner()).ask(ask))) {
        Ok(reply) => hand(reply, size),
        Err(_) => hand(b"{\"error\":\"failed\"}".to_vec(), size),
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_arrive_close(engine: *mut Mutex<Engine>) {
    if !engine.is_null() {
        drop(Box::from_raw(engine));
    }
}

pub struct Ear {
    stream: *mut c_void,
    queue: *mut c_void,
    tell: Tell,
    context: *mut c_void,
}

extern "C" fn heard(_: Ref, info: *mut c_void, _: usize, _: *const *const c_char, _: *const u32, _: *const u64) {
    let _ = catch_unwind(AssertUnwindSafe(|| unsafe {
        let ear = &*(info as *const Ear);
        (ear.tell)(ear.context);
    }));
}

#[no_mangle]
pub unsafe extern "C" fn nu_arrive_listen(folders: *const u8, length: usize, tell: Tell, context: *mut c_void) -> *mut Ear {
    let all: BTreeSet<&str> = std::str::from_utf8(bytes(folders, length)).unwrap_or("").split('\0').filter(|p| p.starts_with('/')).collect();
    if all.is_empty() {
        return null_mut();
    }
    let items: Vec<Ref> = all.iter().map(|p| CFStringCreateWithBytes(null(), p.as_ptr(), p.len() as isize, 0x0800_0100, 0)).filter(|p| !p.is_null()).collect();
    let paths = CFArrayCreate(null(), items.as_ptr(), items.len() as isize, &raw const kCFTypeArrayCallBacks as Ref);
    items.iter().for_each(|p| CFRelease(*p));
    let name = CString::new("nucrate.arrivals").unwrap_or_default();
    let ear = Box::into_raw(Box::new(Ear { stream: null_mut(), queue: dispatch_queue_create(name.as_ptr(), null()), tell, context }));
    let info = Context { version: 0, info: ear.cast(), retain: null(), release: null(), describe: null() };
    let stream = FSEventStreamCreate(null(), heard, &info, paths, u64::MAX, 1.0, 0x10);
    CFRelease(paths);
    if !stream.is_null() {
        (*ear).stream = stream;
        FSEventStreamSetDispatchQueue(stream, (*ear).queue);
        if FSEventStreamStart(stream) != 0 {
            return ear;
        }
    }
    nu_arrive_deaf(ear);
    null_mut()
}

extern "C" fn end(ear: *mut c_void) {
    unsafe {
        let stream = (*(ear as *mut Ear)).stream;
        if !stream.is_null() {
            FSEventStreamStop(stream);
            FSEventStreamInvalidate(stream);
            FSEventStreamRelease(stream);
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn nu_arrive_deaf(ear: *mut Ear) {
    if !ear.is_null() {
        let queue = (*ear).queue;
        dispatch_sync_f(queue, ear.cast(), end);
        dispatch_release(queue);
        drop(Box::from_raw(ear));
    }
}
