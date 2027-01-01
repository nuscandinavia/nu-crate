use std::{env, ffi::c_void, process::exit, ptr::null_mut};

#[repr(C)]
struct Description {
    kind: u32,
    part: u32,
    maker: u32,
    flags: u32,
    mask: u32,
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioComponentFindNext(after: *mut c_void, wanted: *const Description) -> *mut c_void;
    fn AudioComponentInstanceNew(component: *mut c_void, made: *mut *mut c_void) -> i32;
    fn AudioUnitSetProperty(unit: *mut c_void, id: u32, scope: u32, element: u32, data: *const u32, size: u32) -> i32;
    fn AudioUnitInitialize(unit: *mut c_void) -> i32;
}

extern "C" {
    fn alarm(seconds: u32) -> u32;
}

const CURRENT_DEVICE: u32 = 2000;

fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

fn opens(device: u32) -> bool {
    let wanted = Description { kind: code(b"auou"), part: code(b"ahal"), maker: code(b"appl"), flags: 0, mask: 0 };
    let mut unit = null_mut();
    unsafe {
        let found = AudioComponentFindNext(null_mut(), &wanted);
        !found.is_null()
            && AudioComponentInstanceNew(found, &mut unit) == 0
            && AudioUnitSetProperty(unit, CURRENT_DEVICE, 0, 0, &device, 4) == 0
            && AudioUnitInitialize(unit) == 0
    }
}

fn main() {
    let Some(device) = env::args().nth(1).and_then(|v| v.parse().ok()) else { exit(2) };
    unsafe { alarm(3) };
    exit(if opens(device) { 0 } else { 1 });
}
