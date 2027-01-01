use super::song::{code, Buffers, Format};
use std::ffi::c_void;
use std::ptr::null_mut;

const PACKET: u32 = 4096;
const ENDED: i32 = 0x656e_6465;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Packet {
    start: i64,
    frames: u32,
    size: u32,
}

type Feed = unsafe extern "C" fn(*mut c_void, *mut u32, *mut Buffers, *mut *mut Packet, *mut c_void) -> i32;

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn AudioConverterNew(from: *const Format, to: *const Format, out: *mut *mut c_void) -> i32;
    fn AudioConverterDispose(item: *mut c_void) -> i32;
    fn AudioConverterSetProperty(item: *mut c_void, id: u32, size: u32, data: *const c_void) -> i32;
    fn AudioConverterFillComplexBuffer(
        item: *mut c_void, feed: Feed, own: *mut c_void, packets: *mut u32, data: *mut Buffers, list: *mut Packet,
    ) -> i32;
}

struct Machine(*mut c_void);

impl Drop for Machine {
    fn drop(&mut self) {
        unsafe { AudioConverterDispose(self.0) };
    }
}

impl Machine {
    fn new(from: &Format, to: &Format) -> Option<Self> {
        let mut item = null_mut();
        let state = unsafe { AudioConverterNew(from, to, &mut item) };
        (state == 0 && !item.is_null()).then_some(Machine(item))
    }

    fn set(&self, name: &[u8; 4], data: &[u8]) -> bool {
        unsafe { AudioConverterSetProperty(self.0, code(name), data.len() as u32, data.as_ptr().cast()) == 0 }
    }
}

fn plain(rate: u32) -> Format {
    Format { rate: rate as f64, id: code(b"lpcm"), flags: 12, packet: 4, packed: 1, frame: 4, channels: 2, bits: 16, reserved: 0 }
}

fn packed(rate: u32) -> Format {
    Format { rate: rate as f64, id: code(b"alac"), flags: 1, packet: 0, packed: PACKET, frame: 0, channels: 2, bits: 0, reserved: 0 }
}

fn cookie(rate: u32) -> [u8; 24] {
    let mut out = [0; 24];
    out[..4].copy_from_slice(&PACKET.to_be_bytes());
    out[4..12].copy_from_slice(&[0, 16, 40, 10, 14, 2, 0, 255]);
    out[20..].copy_from_slice(&rate.to_be_bytes());
    out
}

struct Samples<'a> {
    data: &'a [i16],
}

unsafe extern "C" fn samples(_: *mut c_void, count: *mut u32, out: *mut Buffers, _: *mut *mut Packet, own: *mut c_void) -> i32 {
    let own = &mut *own.cast::<Samples>();
    let take = (*count as usize * 2).min(own.data.len());
    let (now, rest) = own.data.split_at(take);
    own.data = rest;
    ((*out).data, (*out).size, (*out).channels) = (now.as_ptr().cast_mut().cast(), (take * 2) as u32, 2);
    *count = take as u32 / 2;
    0
}

struct Packets<'a> {
    data: &'a [u8],
    sizes: &'a [[u8; 4]],
    now: Packet,
}

unsafe extern "C" fn packets(_: *mut c_void, count: *mut u32, out: *mut Buffers, list: *mut *mut Packet, own: *mut c_void) -> i32 {
    let own = &mut *own.cast::<Packets>();
    let Some((size, sizes)) = own.sizes.split_first() else {
        *count = 0;
        return ENDED;
    };
    let size = u32::from_le_bytes(*size);
    let (now, rest) = own.data.split_at(size as usize);
    (own.data, own.sizes) = (rest, sizes);
    own.now = Packet { start: 0, frames: 0, size };
    ((*out).data, (*out).size, (*out).channels) = (now.as_ptr().cast_mut().cast(), size, 2);
    if !list.is_null() {
        *list = &mut own.now;
    }
    *count = 1;
    0
}

pub fn encode(sound: &[i16], rate: u32) -> Option<Vec<u8>> {
    let machine = Machine::new(&plain(rate), &packed(rate))?;
    let most = (sound.len() / 2).div_ceil(PACKET as usize) + 4;
    let mut out = vec![0u8; sound.len() * 2 + most * 64];
    let mut list = vec![Packet::default(); most];
    let mut feed = Samples { data: sound };
    let mut count = most as u32;
    let mut to = Buffers { count: 1, channels: 2, size: out.len() as u32, data: out.as_mut_ptr().cast() };
    let state = unsafe {
        AudioConverterFillComplexBuffer(machine.0, samples, (&mut feed as *mut Samples).cast(), &mut count, &mut to, list.as_mut_ptr())
    };
    if state != 0 || count == 0 {
        return None;
    }
    let list = &list[..count as usize];
    let mut all = Vec::with_capacity(to.size as usize + list.len() * 4 + 4);
    all.extend(count.to_le_bytes());
    list.iter().for_each(|packet| all.extend(packet.size.to_le_bytes()));
    list.iter().for_each(|packet| all.extend(&out[packet.start as usize..][..packet.size as usize]));
    Some(all)
}

pub fn decode(bytes: &[u8], frames: usize, rate: u32) -> Option<Vec<i16>> {
    let (count, rest) = bytes.split_first_chunk::<4>()?;
    let (sizes, data) = rest.split_at_checked(u32::from_le_bytes(*count) as usize * 4)?;
    let sizes = sizes.as_chunks::<4>().0;
    if sizes.iter().map(|size| u32::from_le_bytes(*size) as usize).sum::<usize>() != data.len() {
        return None;
    }
    let machine = Machine::new(&packed(rate), &plain(rate))?;
    machine.set(b"dmgc", &cookie(rate)).then_some(())?;
    let mut out = vec![0i16; frames * 2];
    let mut feed = Packets { data, sizes, now: Packet::default() };
    let mut done = 0;
    while done < out.len() {
        let mut count = ((out.len() - done) / 2) as u32;
        let mut to = Buffers { count: 1, channels: 2, size: count * 4, data: out[done..].as_mut_ptr().cast() };
        let state = unsafe {
            AudioConverterFillComplexBuffer(machine.0, packets, (&mut feed as *mut Packets).cast(), &mut count, &mut to, null_mut())
        };
        done += count as usize * 2;
        if state != 0 && state != ENDED || count == 0 {
            break;
        }
    }
    (done == out.len()).then_some(out)
}
