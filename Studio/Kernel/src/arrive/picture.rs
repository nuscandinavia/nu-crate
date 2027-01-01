use crate::cover::baseline;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null;

type Ref = *const c_void;
const NAMES: [&str; 8] = ["cover", "folder", "front", "artwork", "album", "albumart", "art", "sleeve"];
pub const KINDS: [&str; 8] = ["jpg", "jpeg", "png", "webp", "gif", "tif", "tiff", "bmp"];
static SIDE: i32 = 1200;
const MOST: u64 = 60 << 20;

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    static kCGImageSourceCreateThumbnailFromImageAlways: Ref;
    static kCGImageSourceThumbnailMaxPixelSize: Ref;
    static kCGImageSourceCreateThumbnailWithTransform: Ref;
    static kCGImageDestinationLossyCompressionQuality: Ref;
    fn CGImageSourceCreateWithData(data: Ref, options: Ref) -> Ref;
    fn CGImageSourceCreateThumbnailAtIndex(source: Ref, index: usize, options: Ref) -> Ref;
    fn CGImageDestinationCreateWithData(data: Ref, kind: Ref, count: usize, options: Ref) -> Ref;
    fn CGImageDestinationAddImage(to: Ref, image: Ref, options: Ref);
    fn CGImageDestinationFinalize(to: Ref) -> bool;
}
#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGImageGetWidth(image: Ref) -> usize;
    fn CGImageGetHeight(image: Ref) -> usize;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    static kCFBooleanTrue: Ref;
    fn CFDataCreate(a: Ref, bytes: *const u8, count: isize) -> Ref;
    fn CFDataCreateMutable(a: Ref, limit: isize) -> Ref;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFDataGetLength(data: Ref) -> isize;
    fn CFDictionaryCreate(a: Ref, keys: *const Ref, values: *const Ref, count: isize, k: Ref, v: Ref) -> Ref;
    fn CFNumberCreate(a: Ref, kind: isize, value: *const c_void) -> Ref;
    fn CFStringCreateWithBytes(a: Ref, bytes: *const u8, count: isize, encoding: u32, external: u8) -> Ref;
    fn CFRelease(item: Ref);
}

struct Held(Ref);
impl Held {
    fn new(item: Ref) -> Option<Self> {
        (!item.is_null()).then_some(Self(item))
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

unsafe fn table(rows: &[(Ref, Ref)]) -> Option<Held> {
    let (keys, values): (Vec<Ref>, Vec<Ref>) = rows.iter().copied().unzip();
    Held::new(CFDictionaryCreate(null(), keys.as_ptr(), values.as_ptr(), rows.len() as isize, &raw const kCFTypeDictionaryKeyCallBacks as Ref, &raw const kCFTypeDictionaryValueCallBacks as Ref))
}

pub fn jpeg(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 1 << 20 && baseline(data).is_some() {
        return Some(data.to_vec());
    }
    unsafe {
        let given = Held::new(CFDataCreate(null(), data.as_ptr(), data.len() as isize))?;
        let source = Held::new(CGImageSourceCreateWithData(given.0, null()))?;
        let side = Held::new(CFNumberCreate(null(), 3, (&raw const SIDE).cast()))?;
        let wish = table(&[
            (kCGImageSourceCreateThumbnailFromImageAlways, kCFBooleanTrue),
            (kCGImageSourceCreateThumbnailWithTransform, kCFBooleanTrue),
            (kCGImageSourceThumbnailMaxPixelSize, side.0),
        ])?;
        let image = Held::new(CGImageSourceCreateThumbnailAtIndex(source.0, 0, wish.0))?;
        if CGImageGetWidth(image.0) < 32 || CGImageGetHeight(image.0) < 32 {
            return None;
        }
        let out = Held::new(CFDataCreateMutable(null(), 0))?;
        let name = b"public.jpeg";
        let kind = Held::new(CFStringCreateWithBytes(null(), name.as_ptr(), name.len() as isize, 0x0800_0100, 0))?;
        let to = Held::new(CGImageDestinationCreateWithData(out.0, kind.0, 1, null()))?;
        let good = 0.9f64;
        let good = Held::new(CFNumberCreate(null(), 13, (&raw const good).cast()))?;
        let how = table(&[(kCGImageDestinationLossyCompressionQuality, good.0)])?;
        CGImageDestinationAddImage(to.0, image.0, how.0);
        if !CGImageDestinationFinalize(to.0) {
            return None;
        }
        let bytes = std::slice::from_raw_parts(CFDataGetBytePtr(out.0), CFDataGetLength(out.0) as usize).to_vec();
        baseline(&bytes).is_some().then_some(bytes)
    }
}

pub fn beside(song: &Path, alone: bool) -> Option<PathBuf> {
    let own = crate::added::files::stem(song).to_lowercase();
    let folder = song.parent()?;
    let mut all: Vec<(usize, PathBuf)> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let kind = crate::added::files::ending(&path);
            let info = entry.metadata().ok().filter(|i| i.is_file() && i.len() > 100 && i.len() < MOST)?;
            if !KINDS.contains(&kind.as_str()) || entry.file_name().to_string_lossy().starts_with('.') || info.len() == 0 {
                return None;
            }
            let name = crate::added::files::stem(&path).to_lowercase();
            let bare: String = name.chars().filter(|c| c.is_alphabetic()).collect();
            let rank = if name == own { 0 } else { 1 + NAMES.iter().position(|n| bare == *n || name.ends_with(&format!(" {n}")))? };
            Some((rank, path))
        })
        .collect();
    if all.is_empty() && alone {
        all = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).filter(|p| KINDS.contains(&crate::added::files::ending(p).as_str()) && !super::ready::hidden(p)).map(|p| (0, p)).collect();
        if all.len() > 1 {
            return None;
        }
    }
    all.sort();
    all.into_iter().next().map(|(_, path)| path)
}
