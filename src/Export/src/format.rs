use crate::{device, progress, Result};
use ::stick::hand::{self, Place, Who};
use objc2_core_foundation::{
    CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CFUUID,
};
use objc2_disk_arbitration::*;
use rustix::fs::{self as at, Mode};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    ffi::{c_char, c_void, CString},
    fs::{self, File},
    io::{Read, Seek, Write},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr::NonNull,
    time::{Duration, Instant},
};

const VOLUMES: &str = "/Volumes";
const MBR: &str = "FDisk_partition_scheme";
const MBR_LIMIT: u64 = 1 << 41;
const EFI: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const APFS: [&str; 3] = [
    "7C3457EF-0000-11AA-AA11-00306543ECAC",
    "EF57347C-0000-11AA-AA11-00306543ECAC",
    "Apple_APFS",
];
const SETS: [&str; 4] = [
    "52414944-0000-11AA-AA11-00306543ECAC",
    "53746F72-6167-11AA-AA11-00306543ECAC",
    "Apple_RAID",
    "Apple_CoreStorage",
];
const BACKUPS: [&str; 4] = [
    "Backups.backupdb",
    ".com.apple.timemachine.supported",
    ".com.apple.TMCheckpoint",
    "backup_manifest.plist",
];
const LIBRARIES: [(&str, &str); 4] = [
    ("PIONEER", "Rekordbox library"),
    (".PIONEER", "Rekordbox library"),
    ("Engine Library", "Engine DJ library"),
    ("_Serato_", "Serato library"),
];
const OWN: [&str; 4] = [
    "Music",
    "Library/Pioneer",
    "Library/Application Support/Pioneer",
    "Library/Application Support/rekordbox6",
];
const COUNT_LIMIT: u64 = 500_000;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOObjectRelease(object: u32) -> i32;
    fn IORegistryEntryGetRegistryEntryID(entry: u32, id: *mut u64) -> i32;
    fn IORegistryEntrySearchCFProperty(
        entry: u32,
        plane: *const c_char,
        key: &CFString,
        allocator: *const c_void,
        options: u32,
    ) -> Option<NonNull<CFType>>;
}
#[link(name = "DiskArbitration", kind = "framework")]
extern "C" {
    fn DADiskCopyIOMedia(disk: &DADisk) -> u32;
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Fat32,
    Exfat,
}
impl Kind {
    fn personality(self) -> &'static str {
        match self {
            Self::Fat32 => "MS-DOS FAT32",
            Self::Exfat => "ExFAT",
        }
    }
    fn driver(self) -> &'static str {
        match self {
            Self::Fat32 => "msdos",
            Self::Exfat => "exfat",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Fat32 => "FAT32",
            Self::Exfat => "exFAT",
        }
    }
    fn check_name(self, name: &str) -> Result<()> {
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_');
        if name.is_empty() {
            return Err("Enter a name for the USB".into());
        }
        if name.chars().count() > 11 {
            return Err("Use at most 11 characters for the name".into());
        }
        if !name.chars().all(plain)
            || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
            || name.ends_with(' ')
        {
            return Err("Use letters, digits, spaces, - and _ in the name, and start with a letter or digit".into());
        }
        if self == Self::Fat32 && name.chars().any(|c| c.is_ascii_lowercase()) {
            return Err("FAT32 names use capital letters".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Target {
    drive: String,
    filesystem: Option<Kind>,
    name: Option<String>,
    #[serde(default)]
    keep: Vec<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Order {
    drive: String,
    identity: String,
    filesystem: Kind,
    name: String,
    #[serde(default)]
    keep: Vec<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Untouched,
    Erased,
}
#[derive(Debug)]
pub struct Stop {
    text: String,
    state: State,
    canceled: bool,
}
impl Stop {
    fn untouched(reason: impl ToString) -> Self {
        Self {
            text: format!("{}. Nothing was erased.", sentence(reason)),
            state: State::Untouched,
            canceled: false,
        }
    }
    fn erased(reason: impl ToString) -> Self {
        Self {
            text: format!(
                "{}. The old contents are gone and the USB cannot be used until it is formatted again.",
                sentence(reason)
            ),
            state: State::Erased,
            canceled: false,
        }
    }
    pub fn report(&self) -> Value {
        json!({"error":self.text,"canceled":self.canceled,"erased":self.state == State::Erased})
    }
}
fn sentence(reason: impl ToString) -> String {
    reason.to_string().trim().trim_end_matches('.').to_owned()
}

#[derive(Clone, Debug, Default)]
struct Node {
    bsd: String,
    entry: u64,
    whole: bool,
    size: u64,
    block: u64,
    content: String,
    media: String,
    path: String,
    vendor: String,
    model: String,
    serial: String,
    protocol: String,
    bus: String,
    internal: bool,
    removable: bool,
    writable: bool,
    network: bool,
    kind: String,
    format: String,
    name: String,
    uuid: String,
    mount: Option<PathBuf>,
}

fn node(disk: &DADisk) -> Option<Node> {
    unsafe {
        let info: CFRetained<CFDictionary<CFString, CFType>> =
            CFRetained::cast_unchecked(disk.description()?);
        let flag = |key| Some(info.get(key)?.downcast::<CFBoolean>().ok()?.value());
        let text = |key| {
            let found = info.get(key)?.downcast::<CFString>().ok()?.to_string();
            Some(found.trim().to_owned())
        };
        let number = |key| {
            let found = info.get(key)?.downcast::<CFNumber>().ok()?.as_i64()?;
            u64::try_from(found).ok()
        };
        let uuid = |key| {
            let found = info.get(key)?.downcast::<CFUUID>().ok()?;
            Some(CFUUID::new_string(None, Some(&found))?.to_string())
        };
        let media = DADiskCopyIOMedia(disk);
        let (mut entry, mut serial) = (0, String::new());
        if media != 0 {
            if IORegistryEntryGetRegistryEntryID(media, &mut entry) != 0 {
                entry = 0;
            }
            let key = CFString::from_str("USB Serial Number");
            if let Some(found) = IORegistryEntrySearchCFProperty(
                media,
                c"IOService".as_ptr(),
                &key,
                std::ptr::null(),
                3,
            ) {
                let found = CFRetained::from_raw(found);
                serial = found
                    .downcast::<CFString>()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
            }
            IOObjectRelease(media);
        }
        Some(Node {
            bsd: text(kDADiskDescriptionMediaBSDNameKey)?,
            entry,
            serial,
            whole: flag(kDADiskDescriptionMediaWholeKey).unwrap_or(false),
            size: number(kDADiskDescriptionMediaSizeKey).unwrap_or(0),
            block: number(kDADiskDescriptionMediaBlockSizeKey).unwrap_or(0),
            content: text(kDADiskDescriptionMediaContentKey).unwrap_or_default(),
            media: text(kDADiskDescriptionMediaNameKey).unwrap_or_default(),
            path: text(kDADiskDescriptionMediaPathKey).unwrap_or_default(),
            vendor: text(kDADiskDescriptionDeviceVendorKey).unwrap_or_default(),
            model: text(kDADiskDescriptionDeviceModelKey).unwrap_or_default(),
            protocol: text(kDADiskDescriptionDeviceProtocolKey).unwrap_or_default(),
            bus: text(kDADiskDescriptionDevicePathKey).unwrap_or_default(),
            internal: flag(kDADiskDescriptionDeviceInternalKey).unwrap_or(true),
            removable: flag(kDADiskDescriptionMediaRemovableKey).unwrap_or(false),
            writable: flag(kDADiskDescriptionMediaWritableKey).unwrap_or(false),
            network: flag(kDADiskDescriptionVolumeNetworkKey).unwrap_or(false),
            kind: text(kDADiskDescriptionVolumeKindKey)
                .unwrap_or_default()
                .to_ascii_lowercase(),
            format: text(kDADiskDescriptionVolumeTypeKey).unwrap_or_default(),
            name: text(kDADiskDescriptionVolumeNameKey).unwrap_or_default(),
            uuid: uuid(kDADiskDescriptionVolumeUUIDKey).unwrap_or_default(),
            mount: info
                .get(kDADiskDescriptionVolumePathKey)
                .and_then(|p| p.downcast::<CFURL>().ok())
                .and_then(|p| p.to_file_path()),
        })
    }
}

fn holds(node: &Node, list: &[&str]) -> bool {
    list.iter().any(|c| node.content.eq_ignore_ascii_case(c))
}

fn whole_name(bsd: &str) -> bool {
    bsd.strip_prefix("disk")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn devices() -> Result<Vec<String>> {
    let mut found = vec![];
    for entry in fs::read_dir("/dev")? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let tail = name.strip_prefix("disk").unwrap_or("");
        if tail.starts_with(|c: char| c.is_ascii_digit())
            && tail.bytes().all(|b| b.is_ascii_digit() || b == b's')
        {
            found.push(name);
        }
    }
    found.sort();
    Ok(found)
}

struct Drive {
    disk: Node,
    parts: Vec<Node>,
}

impl Drive {
    fn read(target: &str) -> Result<Self> {
        let session = unsafe { DASession::new(None) }.ok_or("Disk Arbitration is unavailable")?;
        let named = |bsd: &str| -> Option<Node> {
            let bsd = CString::new(bsd).ok()?;
            let disk = unsafe {
                DADisk::from_bsd_name(None, &session, NonNull::new(bsd.as_ptr().cast_mut())?)
            }?;
            node(&disk)
        };
        let bsd = if whole_name(target) {
            target.to_owned()
        } else {
            let path = Path::new(target);
            if path.parent() != Some(Path::new(VOLUMES)) || path.canonicalize()? != path {
                return Err("Choose a connected USB drive".into());
            }
            let url = CFURL::from_directory_path(path).ok_or("Unreadable volume path")?;
            let whole = unsafe {
                DADisk::from_volume_path(None, &session, &url).and_then(|d| d.whole_disk())
            };
            whole
                .and_then(|d| node(&d))
                .ok_or("macOS does not know the drive behind this volume")?
                .bsd
        };
        let names = devices()?;
        let mut disk = named(&bsd).ok_or("The USB is no longer connected")?;
        if holds(&disk, &APFS) {
            let store = names
                .iter()
                .filter(|name| whole_name(name))
                .filter_map(|name| named(name))
                .find(|d| !d.path.is_empty() && disk.path.starts_with(&format!("{}/", d.path)));
            disk = store.unwrap_or(disk);
        }
        let slices = format!("{}s", disk.bsd);
        let below = format!("{}/", disk.path);
        let parts = names
            .iter()
            .filter(|name| **name != disk.bsd)
            .filter_map(|name| {
                let part = named(name)?;
                let inside = !disk.path.is_empty() && part.path.starts_with(&below);
                (name.starts_with(&slices) || inside).then_some(part)
            })
            .collect();
        Ok(Self { disk, parts })
    }

    fn identity(&self) -> String {
        let d = &self.disk;
        let parts = self
            .parts
            .iter()
            .map(|p| json!([p.bsd, p.entry, p.size, p.content, p.kind, p.name, p.uuid]))
            .collect::<Vec<_>>();
        let pins = json!([
            d.bsd, d.entry, d.size, d.block, d.content, d.media, d.vendor, d.model, d.serial,
            d.protocol, d.bus, parts
        ]);
        blake3::hash(pins.to_string().as_bytes())
            .to_hex()
            .to_string()
    }

    fn mounts(&self) -> impl Iterator<Item = &Path> {
        self.parts
            .iter()
            .chain([&self.disk])
            .filter_map(|p| p.mount.as_deref())
    }

    fn refusal(&self, keep: &[PathBuf]) -> Option<String> {
        let d = &self.disk;
        let all = || self.parts.iter().chain([d]);
        if !trial(d) {
            if virtual_disk(d) {
                return Some("This is a disk image, not a USB drive.".into());
            }
            if d.internal {
                return Some("This is a drive inside the Mac. Only USB drives can be formatted here.".into());
            }
            if d.protocol != "USB" {
                return Some("Only USB drives can be formatted here.".into());
            }
            if !d.removable {
                return Some("macOS reports this drive as a fixed disk. Format it in Disk Utility.".into());
            }
            if d.bus.is_empty() {
                return Some("This drive has no stable identity.".into());
            }
        }
        if all().any(|p| holds(p, &APFS)) {
            return Some("This drive uses APFS. Erase it in Disk Utility first, as MS-DOS (FAT) with Master Boot Record.".into());
        }
        if !d.whole || d.entry == 0 || d.size == 0 {
            return Some("This drive has no stable identity.".into());
        }
        if all().any(|p| holds(p, &SETS)) {
            return Some("This drive is part of a disk set. Take it apart in Disk Utility first.".into());
        }
        if !d.writable {
            return Some("This drive is write protected.".into());
        }
        if d.size > MBR_LIMIT {
            return Some("This drive is larger than 2 TB. A Master Boot Record cannot use all of it, and players do not read a GUID Partition Map.".into());
        }
        if all().any(|p| p.network)
            || self.mounts().any(|m| m.parent() != Some(Path::new(VOLUMES)))
        {
            return Some("macOS uses this drive for the system.".into());
        }
        if self.mounts().any(|m| BACKUPS.iter().any(|b| m.join(b).symlink_metadata().is_ok())) {
            return Some("This drive has Time Machine backups.".into());
        }
        let used = keep.iter().cloned().chain(own_paths()).any(|p| {
            let Some(real) = p.ancestors().find_map(|a| a.canonicalize().ok()) else {
                return false;
            };
            let dev = fs::metadata(&real).map(|m| m.dev()).ok();
            self.mounts().any(|m| {
                real.starts_with(m) || dev.is_some() && dev == fs::metadata(m).map(|m| m.dev()).ok()
            })
        });
        used.then(|| "This drive has music or files that NU CRATE uses.".into())
    }

    fn title(&self) -> String {
        let first = self
            .parts
            .iter()
            .chain([&self.disk])
            .filter(|p| !holds(p, &[EFI]))
            .map(|p| p.name.as_str())
            .find(|n| !n.is_empty());
        first.map_or_else(|| self.hardware(), str::to_owned)
    }

    fn hardware(&self) -> String {
        let d = &self.disk;
        let name = format!("{} {}", d.vendor, d.model);
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            "USB drive".into()
        } else {
            name
        }
    }

    fn contents(&self) -> Value {
        let start = Instant::now();
        let (mut files, mut used, mut more) = (0, 0, false);
        let mut libraries = vec![];
        for root in self.mounts() {
            for (folder, name) in LIBRARIES {
                if root.join(folder).is_dir() && !libraries.contains(&name) {
                    libraries.push(name);
                }
            }
            if let Ok(s) = at::statvfs(root) {
                used += s.f_blocks.saturating_sub(s.f_bfree).saturating_mul(s.f_frsize);
            }
            let dev = fs::metadata(root).map(|m| m.dev()).ok();
            let mut left = vec![root.to_owned()];
            while let Some(folder) = left.pop() {
                let Ok(entries) = folder.read_dir() else {
                    more = true;
                    continue;
                };
                for entry in entries.flatten() {
                    if files >= COUNT_LIMIT || start.elapsed() > Duration::from_secs(4) {
                        more = true;
                        left.clear();
                        break;
                    }
                    let name = entry.file_name();
                    let name = name.to_string_lossy();
                    if name.starts_with("._") || device::system_item(&name) {
                        continue;
                    }
                    match entry.metadata() {
                        Ok(m) if m.is_dir() && Some(m.dev()) == dev => left.push(entry.path()),
                        Ok(m) if !m.is_dir() => files += 1,
                        _ => more = true,
                    }
                }
            }
        }
        let closed = self
            .parts
            .iter()
            .filter(|p| p.mount.is_none() && !holds(p, &[EFI]))
            .count();
        json!({"files":files,"more":more,"usedBytes":used,"libraries":libraries,"closed":closed})
    }

    fn summary(&self) -> Value {
        json!({"node":self.disk.bsd,"name":self.title(),"hardware":self.hardware(),"size":self.disk.size,
            "volumes":self.mounts().collect::<Vec<_>>()})
    }
}

fn own_paths() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    OWN.iter()
        .map(|p| home.join(p))
        .chain([home.clone(), std::env::temp_dir()])
        .chain(std::env::current_exe())
        .chain(std::env::current_dir())
        .collect()
}

fn virtual_disk(d: &Node) -> bool {
    matches!(d.protocol.as_str(), "Virtual Interface" | "Disk Image") || d.model == "Disk Image"
}

#[cfg(not(test))]
fn trial(_: &Node) -> bool {
    false
}
#[cfg(test)]
fn trial(d: &Node) -> bool {
    virtual_disk(d) && tests::attached(&d.bsd)
}

pub fn drives() -> Result<Value> {
    let found = devices()?
        .iter()
        .filter(|name| whole_name(name))
        .filter_map(|name| Drive::read(name).ok())
        .filter(|d| d.disk.protocol == "USB" && !d.disk.internal && !virtual_disk(&d.disk))
        .filter(|d| !holds(&d.disk, &APFS))
        .map(|d| d.summary())
        .collect::<Vec<_>>();
    Ok(json!({"drives":found}))
}

pub fn describe(target: &Target) -> Result<Value> {
    let drive = Drive::read(&target.drive)?;
    let mut out = drive.summary();
    out["identity"] = json!(drive.identity());
    if let (Some(kind), Some(name)) = (target.filesystem, &target.name) {
        if let Err(problem) = kind.check_name(name) {
            out["nameProblem"] = json!(problem.to_string());
        }
    }
    match drive.refusal(&target.keep) {
        Some(reason) => out["refused"] = json!(reason),
        None => out["contents"] = drive.contents(),
    }
    Ok(out)
}

fn diskutil(args: &[&str]) -> std::result::Result<(), String> {
    let out = Command::new("/usr/sbin/diskutil")
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let all = [out.stderr, out.stdout].concat();
    let text = String::from_utf8_lossy(&all);
    let line = |wanted: fn(&str) -> bool| text.lines().map(str::trim).find(|l| wanted(l));
    Err(line(|l| l.to_lowercase().contains("dissented"))
        .or_else(|| line(|l| !l.is_empty()))
        .unwrap_or("diskutil gave no reason")
        .chars()
        .take(200)
        .collect())
}

fn busy(reason: &str) -> String {
    let app = reason
        .rsplit_once('(')
        .and_then(|(_, tail)| tail.split_once(')'))
        .and_then(|(path, _)| Path::new(path).file_name())
        .map(|name| name.to_string_lossy().into_owned());
    match app {
        Some(app) => format!("{app} is using the USB. Close its files and try again"),
        None => "Another app is using the USB. Close its files and try again".into(),
    }
}

fn admit(order: &Order) -> std::result::Result<Drive, Stop> {
    if !whole_name(&order.drive) {
        return Err(Stop::untouched("Choose a whole USB drive"));
    }
    let drive = Drive::read(&order.drive).map_err(Stop::untouched)?;
    if drive.identity() != order.identity {
        return Err(Stop::untouched("The USB changed after you confirmed. Check it and confirm again"));
    }
    if let Some(reason) = drive.refusal(&order.keep) {
        return Err(Stop::untouched(reason));
    }
    Ok(drive)
}

pub fn format(order: &Order, say: &mut dyn FnMut(&str)) -> std::result::Result<Value, Stop> {
    let kind = order.filesystem;
    kind.check_name(&order.name).map_err(Stop::untouched)?;
    let first = admit(order)?;
    let bsd = first.disk.bsd.as_str();
    let mounted = first.mounts().count() > 0;
    let back = |stop: Stop| {
        if mounted {
            let _ = diskutil(&["mountDisk", bsd]);
        }
        stop
    };
    say("unmounting");
    if mounted {
        diskutil(&["unmountDisk", bsd]).map_err(|e| back(Stop::untouched(busy(&e))))?;
    }
    let last = admit(order).map_err(back)?;
    if last.mounts().count() > 0 {
        return Err(Stop::untouched("The USB was opened again by macOS or another app. Try again"));
    }
    if progress::canceled() {
        return Err(back(Stop {
            canceled: true,
            ..Stop::untouched("Format canceled")
        }));
    }
    say("erasing");
    let erased = diskutil(&["eraseDisk", kind.personality(), &order.name, "MBRFormat", bsd]);
    if let Err(reason) = erased {
        return Err(match Drive::read(bsd) {
            Ok(now) if now.identity() == order.identity => back(Stop::untouched(format!("macOS could not start the format: {reason}"))),
            Ok(_) => Stop::erased(format!("The format failed: {reason}")),
            Err(_) => Stop::erased("The USB was disconnected during the format"),
        });
    }
    say("checking");
    check(&first.disk, kind, &order.name)
        .map_err(|e| Stop::erased(format!("The check after the format failed: {e}")))
}

fn check(before: &Node, kind: Kind, name: &str) -> Result<Value> {
    let limit = Instant::now() + Duration::from_secs(20);
    let mut asked = false;
    let (drive, mount) = loop {
        let drive = Drive::read(&before.bsd)?;
        if let Some(mount) = drive.parts.first().and_then(|p| p.mount.clone()) {
            break (drive, mount);
        }
        if Instant::now() > limit {
            return Err("the new volume did not open".into());
        }
        if !asked && limit.duration_since(Instant::now()) < Duration::from_secs(15) {
            let _ = diskutil(&["mountDisk", &before.bsd]);
            asked = true;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let disk = &drive.disk;
    if (disk.entry, disk.size, &disk.serial) != (before.entry, before.size, &before.serial) {
        return Err("another drive took its place".into());
    }
    let [part] = drive.parts.as_slice() else {
        return Err("the drive has more than one partition".into());
    };
    if disk.content != MBR {
        return Err("the partition map is not a Master Boot Record".into());
    }
    if part.kind != kind.driver() || kind == Kind::Fat32 && !part.format.contains("FAT32") {
        return Err(format!("the file system is not {}", kind.title()).into());
    }
    if part.name != name {
        return Err("the name does not match".into());
    }
    if mount.parent() != Some(Path::new(VOLUMES)) {
        return Err("the new volume opened in an unexpected place".into());
    }
    let root = File::from(at::open(&mount, device::dir_flags(), Mode::empty())?);
    try_file(&root)?;
    device::empty_except(&root, &[])?;
    let stats = at::fstatvfs(&root)?;
    Ok(json!({"path":mount,"name":part.name,"filesystem":kind.title(),"scheme":"Master Boot Record",
        "freeBytes":stats.f_bavail.saturating_mul(stats.f_frsize),"cluster":stats.f_frsize}))
}

pub(crate) fn try_file(root: &File) -> Result<()> {
    const NAME: &str = ".nu-check";
    let place = Place::on(root, NAME, true)?.ok_or("the drive could not be opened")?;
    let mut file = place.fresh()?.ok_or("a test file is in the way")?;
    let data = [0x4e; 4096];
    let mut found = vec![];
    let wrote = (|| -> std::io::Result<()> {
        file.write_all(&data)?;
        file.sync_all()?;
        file.rewind()?;
        file.read_to_end(&mut found).map(|_| ())
    })();
    hand::discard(Who::Check, &place, &mut |seen, _| -> std::io::Result<bool> { Ok(seen.made(&file)? && (wrote.is_err() || seen.is(&data)?)) })?;
    drop(file);
    wrote?;
    if found != data {
        return Err("a test file did not read back".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local!(static IMAGES: RefCell<Vec<String>> = const { RefCell::new(vec![]) });

    pub fn attached(bsd: &str) -> bool {
        IMAGES.with_borrow(|all| all.iter().any(|b| b == bsd))
            || std::env::var("NU_EXPORT_TEST_DISK").is_ok_and(|b| b == bsd)
    }

    struct Image {
        folder: tempfile::TempDir,
        bsd: String,
    }
    impl Image {
        fn new(size: &str, create: &[&str], attach: &[&str]) -> Self {
            let folder = tempfile::tempdir_in("target").unwrap();
            let file = folder.path().join("d.sparseimage");
            let made = Command::new("/usr/bin/hdiutil")
                .args(["create", "-quiet", "-type", "SPARSE", "-size", size])
                .args(create)
                .arg(&file)
                .status()
                .unwrap();
            assert!(made.success());
            let mut image = Self { folder, bsd: String::new() };
            image.attach(attach);
            image
        }
        fn attach(&mut self, args: &[&str]) {
            let out = Command::new("/usr/bin/hdiutil")
                .args(["attach", "-nobrowse", "-noautoopen"])
                .args(args)
                .arg(self.folder.path().join("d.sparseimage"))
                .output()
                .unwrap();
            assert!(out.status.success());
            let text = String::from_utf8(out.stdout).unwrap();
            let first = text.split_whitespace().next().unwrap();
            self.bsd = first.strip_prefix("/dev/").unwrap().to_owned();
            IMAGES.with_borrow_mut(|all| all.push(self.bsd.clone()));
        }
        fn detach(&mut self) {
            IMAGES.with_borrow_mut(|all| all.retain(|b| *b != self.bsd));
            let done = |force: &[&str]| {
                Command::new("/usr/bin/hdiutil")
                    .args(["detach", "-quiet"])
                    .args(force)
                    .arg(format!("/dev/{}", self.bsd))
                    .status()
                    .is_ok_and(|s| s.success())
            };
            assert!(done(&[]) || done(&["-force"]));
            self.bsd.clear();
        }
        fn drive(&self) -> Drive {
            Drive::read(&self.bsd).unwrap()
        }
        fn mount(&self) -> PathBuf {
            self.drive().mounts().next().unwrap().to_owned()
        }
        fn order(&self, filesystem: Kind, name: &str) -> Order {
            Order {
                drive: self.bsd.clone(),
                identity: self.drive().identity(),
                filesystem,
                name: name.into(),
                keep: vec![],
            }
        }
        fn refused(&self, keep: &[PathBuf]) -> String {
            self.drive().refusal(keep).unwrap_or_default()
        }
    }
    impl Drop for Image {
        fn drop(&mut self) {
            if !self.bsd.is_empty() {
                self.detach();
            }
        }
    }

    fn hide(bsd: &str) {
        let part = format!("{bsd}s1");
        diskutil(&["unmount", &part]).unwrap();
        diskutil(&["mount", "nobrowse", &part]).unwrap();
    }

    fn stick() -> Drive {
        Drive {
            disk: Node {
                bsd: "disk-Test".into(),
                entry: 7,
                whole: true,
                size: 64_000_000_000,
                block: 512,
                content: MBR.into(),
                model: "Flash".into(),
                serial: "A1".into(),
                protocol: "USB".into(),
                bus: "USB2".into(),
                removable: true,
                writable: true,
                ..Node::default()
            },
            parts: vec![Node {
                bsd: "disk-Tests1".into(),
                entry: 8,
                kind: "hfs".into(),
                name: "OLD".into(),
                uuid: "Synthetic".into(),
                ..Node::default()
            }],
        }
    }

    #[test]
    fn only_a_plain_usb_stick_is_admitted() {
        assert_eq!(stick().refusal(&[]), None);
        let refused = |change: &dyn Fn(&mut Drive), reason: &str| {
            let mut drive = stick();
            change(&mut drive);
            let found = drive.refusal(&[]).unwrap_or_default();
            assert!(found.contains(reason), "{reason}: {found}");
        };
        refused(&|d| d.disk.internal = true, "inside the Mac");
        refused(&|d| d.disk.protocol = "Virtual Interface".into(), "disk image");
        refused(&|d| d.disk.protocol = "Disk Image".into(), "disk image");
        refused(&|d| d.disk.model = "Disk Image".into(), "disk image");
        refused(&|d| d.disk.protocol = "Thunderbolt".into(), "Only USB");
        refused(&|d| d.disk.protocol = String::new(), "Only USB");
        refused(&|d| d.disk.removable = false, "fixed disk");
        refused(&|d| d.disk.bus = String::new(), "identity");
        refused(&|d| d.disk.entry = 0, "identity");
        refused(&|d| d.disk.whole = false, "identity");
        refused(&|d| d.disk.size = 0, "identity");
        refused(&|d| d.disk.writable = false, "write protected");
        refused(&|d| d.disk.size = MBR_LIMIT + 512, "2 TB");
        refused(&|d| d.disk.content = APFS[1].into(), "APFS");
        refused(&|d| d.parts[0].content = APFS[0].to_lowercase(), "APFS");
        refused(&|d| d.parts[0].content = "Apple_RAID".into(), "disk set");
        refused(&|d| d.parts[0].content = SETS[1].into(), "disk set");
        refused(&|d| d.parts[0].network = true, "system");
        refused(&|d| d.parts[0].mount = Some("/".into()), "system");
        refused(&|d| d.parts[0].mount = Some("/System/Volumes/Data".into()), "system");
        let mut full = stick();
        full.disk.size = MBR_LIMIT;
        assert_eq!(full.refusal(&[]), None);
    }

    #[test]
    fn every_pin_changes_the_identity() {
        let base = stick().identity();
        assert_eq!(base, stick().identity());
        let changes: [&dyn Fn(&mut Drive); 12] = [
            &|d| d.disk.bsd = "disk-Other".into(),
            &|d| d.disk.entry = 9,
            &|d| d.disk.size += 512,
            &|d| d.disk.media = "Other".into(),
            &|d| d.disk.model = "Other".into(),
            &|d| d.disk.serial = "A2".into(),
            &|d| d.disk.bus = "USB3".into(),
            &|d| d.parts[0].entry = 9,
            &|d| d.parts[0].uuid = "Other".into(),
            &|d| d.parts[0].name = "NEW".into(),
            &|d| d.parts[0].kind = "exfat".into(),
            &|d| d.parts.clear(),
        ];
        for change in changes {
            let mut drive = stick();
            change(&mut drive);
            assert_ne!(drive.identity(), base);
        }
        let mut drive = stick();
        drive.parts[0].mount = Some("/Volumes/OLD".into());
        assert_eq!(drive.identity(), base);
    }

    #[test]
    fn names_follow_the_file_system() {
        for name in ["SET 1", "NU_CRATE", "A", "12345678901", "B-2"] {
            Kind::Fat32.check_name(name).unwrap();
            Kind::Exfat.check_name(name).unwrap();
        }
        Kind::Exfat.check_name("Set_a").unwrap();
        assert!(Kind::Fat32.check_name("Set_a").is_err());
        for name in ["", " ", "A ", " A", "-A", "123456789012", "A/B", "A:B", "A.B", "Å", "A\nB", "%noformat%"] {
            assert!(Kind::Fat32.check_name(name).is_err(), "{name}");
            assert!(Kind::Exfat.check_name(name).is_err(), "{name}");
        }
    }

    #[test]
    fn orders_name_a_whole_disk() {
        for name in ["disk", "disk4s1", "disk4 ", "/dev/disk4", "rdisk4", "disk4;x", ""] {
            assert!(!whole_name(name), "{name}");
        }
        assert!(whole_name("disk12"));
        for path in ["/", "/Volumes", "/Volumes/../etc", "/tmp", "/Volumes/not-connected-test"] {
            assert!(Drive::read(path).is_err(), "{path}");
        }
    }

    #[test]
    fn busy_names_the_app() {
        let line = "Unmount of disk9 failed: dissented by PID 12 (/Applications/Some App.app/Contents/MacOS/Some App)";
        assert!(busy(line).starts_with("Some App is using the USB"));
        assert!(busy("no detail").starts_with("Another app is using the USB"));
    }

    #[test]
    #[ignore = "attaches and formats its own disk images"]
    fn formats_images_and_keeps_out_of_everything_else() {
        let mut image = Image::new("300m", &["-layout", "NONE", "-fs", "HFS+", "-volname", "OLD"], &[]);
        let mount = image.mount();
        fs::create_dir_all(mount.join("PIONEER/rekordbox")).unwrap();
        fs::write(mount.join("PIONEER/rekordbox/export.pdb"), b"synthetic").unwrap();
        fs::write(mount.join("set.wav"), vec![1; 100_000]).unwrap();
        let shown = describe(&Target { drive: image.mount().to_str().unwrap().into(), filesystem: Some(Kind::Fat32), name: Some("Set 1".into()), keep: vec![] }).unwrap();
        assert_eq!((&shown["name"], &shown["node"]), (&json!("OLD"), &json!(image.bsd)));
        assert_eq!(shown["nameProblem"], "FAT32 names use capital letters");
        assert_eq!(shown["contents"]["files"], 2);
        assert_eq!(shown["contents"]["libraries"], json!(["Rekordbox library"]));
        assert_eq!(shown["contents"]["more"], false);

        assert!(image.refused(&[mount.join("Music/not there/a.aiff")]).contains("NU CRATE uses"));
        fs::create_dir(mount.join("Backups.backupdb")).unwrap();
        assert!(image.refused(&[]).contains("Time Machine"));
        fs::remove_dir(mount.join("Backups.backupdb")).unwrap();
        assert_eq!(image.refused(&[]), "");

        let order = image.order(Kind::Fat32, "SET 1");
        let open = File::open(mount.join("set.wav")).unwrap();
        let stop = format(&order, &mut |_| ()).unwrap_err();
        println!("busy: {}", stop.text);
        assert!(stop.state == State::Untouched && stop.text.contains("is using the USB"));
        assert_eq!(fs::read(mount.join("set.wav")).unwrap().len(), 100_000);
        drop(open);

        progress::cancel();
        let stop = format(&order, &mut |_| ()).unwrap_err();
        progress::reset();
        println!("canceled: {}", stop.text);
        assert!(stop.canceled && stop.state == State::Untouched);
        assert_eq!(fs::read(image.mount().join("set.wav")).unwrap().len(), 100_000);

        let mut stages = vec![];
        let done = format(&order, &mut |s| stages.push(s.to_owned())).unwrap();
        hide(&image.bsd);
        println!("{done}");
        assert_eq!(stages, ["unmounting", "erasing", "checking"]);
        assert_eq!((&done["name"], &done["filesystem"]), (&json!("SET 1"), &json!("FAT32")));
        let stop = format(&order, &mut |_| ()).unwrap_err();
        assert!(stop.text.contains("changed after you confirmed"));

        let done = format(&image.order(Kind::Exfat, "Set_2"), &mut |_| ()).unwrap();
        hide(&image.bsd);
        println!("{done}");
        assert_eq!((&done["name"], &done["filesystem"]), (&json!("Set_2"), &json!("exFAT")));

        let order = image.order(Kind::Fat32, "SET 3");
        let node = image.bsd.clone();
        image.detach();
        let stop = format(&order, &mut |_| ()).unwrap_err();
        println!("gone: {}", stop.text);
        assert!(stop.state == State::Untouched);
        let other = Image::new("300m", &["-layout", "NONE", "-fs", "HFS+", "-volname", "OTHER"], &[]);
        fs::write(other.mount().join("keep.txt"), b"keep").unwrap();
        println!("node {node} is now {}", other.bsd);
        assert_eq!(node, other.bsd);
        let stop = format(&order, &mut |_| ()).unwrap_err();
        assert!(stop.text.contains("changed after you confirmed") && stop.state == State::Untouched);
        assert_eq!(fs::read(other.mount().join("keep.txt")).unwrap(), b"keep");
    }

    #[test]
    #[ignore = "attaches its own disk images"]
    fn refuses_images_with_the_wrong_shape() {
        let mut image = Image::new("200m", &["-layout", "NONE", "-fs", "HFS+", "-volname", "LOCKED"], &[]);
        image.detach();
        image.attach(&["-readonly"]);
        assert!(image.refused(&[]).contains("write protected"));
        drop(image);
        let image = Image::new("3t", &["-layout", "NONE"], &["-nomount"]);
        assert!(image.refused(&[]).contains("2 TB"));
        drop(image);
        let image = Image::new("200m", &["-fs", "APFS", "-volname", "CONTAINER"], &[]);
        assert!(image.refused(&[]).contains("APFS"));
        let volume = Drive::read("/Volumes/CONTAINER").unwrap();
        assert_eq!(volume.disk.bsd, image.bsd);
        assert!(volume.refusal(&[]).unwrap().contains("APFS"));
    }

    #[test]
    #[ignore = "formats the disk image named by NU_EXPORT_TEST_DISK"]
    fn formats_the_given_image() {
        let bsd = std::env::var("NU_EXPORT_TEST_DISK").unwrap();
        let exfat = std::env::var("NU_EXPORT_TEST_KIND").is_ok_and(|k| k == "exfat");
        let kind = if exfat { Kind::Exfat } else { Kind::Fat32 };
        let drive = Drive::read(&bsd).unwrap();
        let order = Order { drive: bsd.clone(), identity: drive.identity(), filesystem: kind, name: "NUTEST".into(), keep: vec![] };
        let done = format(&order, &mut |_| ()).unwrap();
        hide(&bsd);
        println!("{done}");
    }
}
