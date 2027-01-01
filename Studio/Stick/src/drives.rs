use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType, CFURL, CFUUID};
use objc2_disk_arbitration::{self as da, DADisk, DASession};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub name: String,
    pub format: String,
    pub uuid: String,
    pub place: String,
    pub node: String,
    pub protocol: String,
    pub internal: bool,
    pub network: bool,
    pub removable: bool,
    pub writable: bool,
    pub mount: PathBuf,
}

const NOBODY: &str = "00000000-0000-0000-0000-000000000000";

type Words = CFRetained<CFDictionary<CFString, CFType>>;

fn words(path: &Path) -> Option<Words> {
    let url = CFURL::from_directory_path(path)?;
    unsafe {
        let session = DASession::new(None)?;
        let disk = DADisk::from_volume_path(None, &session, &url)?;
        Some(CFRetained::cast_unchecked(disk.description()?))
    }
}

pub fn describe(path: &Path) -> Option<Volume> {
    let words = words(path)?;
    let text = |key: &CFString| words.get(key)?.downcast::<CFString>().ok().map(|text| text.to_string());
    let flag = |key: &CFString| words.get(key)?.downcast::<CFBoolean>().ok().map(|flag| flag.value());
    let uuid = |key: &CFString| {
        let found = words.get(key)?.downcast::<CFUUID>().ok()?;
        CFUUID::new_string(None, Some(&found)).map(|text| text.to_string()).filter(|text| text != NOBODY)
    };
    let mount = |key: &CFString| words.get(key)?.downcast::<CFURL>().ok()?.to_file_path();
    let names = unsafe {
        [
            da::kDADiskDescriptionVolumeNameKey,
            da::kDADiskDescriptionVolumeKindKey,
            da::kDADiskDescriptionDevicePathKey,
            da::kDADiskDescriptionMediaBSDNameKey,
            da::kDADiskDescriptionDeviceProtocolKey,
        ]
    };
    let flags = unsafe {
        [
            da::kDADiskDescriptionDeviceInternalKey,
            da::kDADiskDescriptionVolumeNetworkKey,
            da::kDADiskDescriptionMediaRemovableKey,
            da::kDADiskDescriptionMediaWritableKey,
        ]
    };
    let (identity, root) = unsafe { (da::kDADiskDescriptionVolumeUUIDKey, da::kDADiskDescriptionVolumePathKey) };
    let [name, format, place, node, protocol] = names.map(|key| text(key).unwrap_or_default());
    let [internal, network, removable, writable] = flags.map(flag);
    Some(Volume {
        name,
        format: format.to_ascii_lowercase(),
        uuid: uuid(identity).unwrap_or_default(),
        place,
        node,
        protocol,
        internal: internal.unwrap_or(true),
        network: network.unwrap_or(true),
        removable: removable.unwrap_or(false),
        writable: writable.unwrap_or(false),
        mount: mount(root)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v_1_and_v_2_the_disk_of_this_mac() {
        let home = describe(Path::new("/")).unwrap();
        assert_eq!((home.mount.as_path(), home.format.as_str()), (Path::new("/"), "apfs"));
        assert!(home.node.starts_with("disk") && !home.network && !home.removable && !home.name.is_empty());
        assert_eq!(home.uuid.len(), 36);
        assert!(describe(Path::new("/no such folder")).is_none_or(|found| found.mount != Path::new("/no such folder")));
    }
}
