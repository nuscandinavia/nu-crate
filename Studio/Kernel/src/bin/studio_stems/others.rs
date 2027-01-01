use std::ffi::c_void;

extern "C" {
    fn proc_listallpids(buffer: *mut c_void, size: i32) -> i32;
    fn proc_name(pid: i32, buffer: *mut c_void, size: u32) -> i32;
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct Others {
    pub analysis: bool,
}

impl Others {
    pub fn look() -> Self {
        let mut pids = vec![0i32; 8192];
        let count = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) }.max(0) as usize;
        let mut out = Others::default();
        for pid in &pids[..count.min(pids.len())] {
            let mut name = [0u8; 64];
            let size = unsafe { proc_name(*pid, name.as_mut_ptr().cast(), 64) }.max(0) as usize;
            let name = name[..size.min(64)].to_ascii_lowercase();
            out.analysis |= name == b"studio_analyse";
        }
        out
    }
}
