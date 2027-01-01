use crate::{
    carry::{carry, dated, Input, Target},
    proof::{self, Files, Seal},
    stick::{birth, held, now, pairs},
    trail,
    Result,
};
use rustix::fs::{self as at, Mode, OFlags};
use serde_json::{json, Value};
use std::{
    ffi::OsStr,
    fs::{self, File},
    io::Write,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use ::stick::{drives::{self, Volume}, files, hand::{Place, Shift}, names::composed};

const CONTENTS: &str = "Contents";
const PIONEER: &str = "PIONEER";
const EXTRA: u64 = 64 * 1024 * 1024;
const VOLUME_DIR: &str = "/Volumes";
const OTHER: &str = "Another program writes to the USB. Use a blank drive";
pub(crate) fn paired(_uuid: &str, _name: &str) -> bool {
    false
}

fn validate(volume: &Volume, path: &Path, _permit: bool, still: bool) -> Result<()> {
    if volume.protocol != "USB"
        || volume.internal
        || volume.network
        || !volume.removable
        || !(volume.writable || still)
        || volume.mount != path
        || volume.place.is_empty()
        || volume.node.is_empty()
        || volume.uuid.is_empty()
    {
        return Err("Choose a writable, external removable FAT or exFAT USB drive with a stable volume identity".into());
    }
    if !matches!(volume.format.as_str(), "msdos" | "exfat") {
        return Err("This USB is not FAT32 or exFAT. Format it first".into());
    }
    Ok(())
}

pub(crate) fn volume(path: &Path) -> Option<(String, String)> {
    drives::describe(path).filter(|found| !found.uuid.is_empty()).map(|found| (found.uuid, found.name))
}

pub(crate) fn mount(path: &Path) -> Result<PathBuf> {
    let found = at::statfs(path)?;
    let name = unsafe { std::ffi::CStr::from_ptr(found.f_mntonname.as_ptr()) };
    Ok(PathBuf::from(<OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(name.to_bytes())))
}

pub struct Device {
    path: PathBuf,
    pub(crate) root: File,
    pub(crate) identity: String,
    pub(crate) name: String,
    pub(crate) filesystem: String,
    pub(crate) volume: String,
    free: u64,
    cluster: u64,
}

impl Device {
    pub fn open(path: &Path, expected: Option<&str>) -> Result<Self> {
        Self::admit(path, expected, false, false)
    }
    pub fn update(path: &Path, expected: Option<&str>, permit: bool) -> Result<Self> {
        Self::admit(path, expected, permit, false)
    }
    pub fn still(path: &Path, expected: Option<&str>) -> Result<Self> {
        Self::admit(path, expected, true, true)
    }
    fn admit(path: &Path, expected: Option<&str>, permit: bool, still: bool) -> Result<Self> {
        if path.parent() != Some(Path::new(VOLUME_DIR))
            || path.canonicalize()? != path
            || !path.symlink_metadata()?.is_dir()
        {
            return Err("Select the top level of a blank USB volume".into());
        }
        let root = File::from(at::open(path, dir_flags(), Mode::empty())?);
        let media = drives::describe(path).ok_or("Missing USB identity. No files written")?;
        validate(&media, path, permit, still)?;
        let metadata = root.metadata()?;
        if metadata.dev() == fs::metadata(VOLUME_DIR)?.dev()
            || metadata.dev() != fs::metadata(path)?.dev()
        {
            return Err("USB mount changed".into());
        }
        let stats = at::fstatvfs(&root)?;
        if !still && stats.f_flag.contains(at::StatVfsMountFlags::RDONLY) || stats.f_frsize == 0 {
            return Err("USB is read only or has unknown geometry".into());
        }
        let parts = json!([
            media.name,
            media.format,
            media.uuid,
            media.place,
            media.node,
            path,
            metadata.dev(),
            stats.f_fsid,
            stats.f_blocks,
            stats.f_frsize
        ]);
        let identity = blake3::hash(parts.to_string().as_bytes())
            .to_hex()
            .to_string();
        if expected.is_some_and(|s| s != identity) {
            return Err("USB identity changed. Select and confirm the drive again".into());
        }
        Ok(Self {
            path: path.to_owned(),
            root,
            identity,
            name: media.name,
            filesystem: media.format,
            volume: media.uuid,
            free: stats.f_bavail.saturating_mul(stats.f_frsize),
            cluster: stats.f_frsize,
        })
    }
    pub fn probe(&self) -> Result<Value> {
        empty_except(&self.root, &[])?;
        Ok(
            json!({"name":self.name,"identity":self.identity,"freeBytes":self.free,"filesystem":self.filesystem}),
        )
    }
    pub fn publish(
        &self,
        stage: &Path,
        step: &mut dyn FnMut(u64, u64) -> Result<()>,
    ) -> Result<()> {
        let current = Self::open(&self.path, Some(&self.identity))?;
        let required = measure(stage, current.cluster)?;
        if current.free < required.saturating_add(EXTRA) {
            return Err(format!(
                "Insufficient USB space. Need {:.2} GB including a 64 MiB reserve",
                (required + EXTRA) as f64 / 1e9
            )
            .into());
        }
        let recheck = || -> Result<()> {
            Self::open(&self.path, Some(&self.identity))?;
            if self.root.metadata()?.dev() != fs::metadata(&self.path)?.dev() {
                return Err("Mounted USB changed".into());
            }
            crate::progress::check()
        };
        let total = measure(stage, 1)?;
        let mut done = None;
        let wrote = publish_tree(&self.root, stage, recheck, &mut |bytes| {
            let count = done.unwrap_or(0) + bytes;
            done = Some(count);
            step(count, total)
        })
        .map_err(|e| -> Box<dyn std::error::Error> {
            if done.is_none() {
                return e;
            }
            let reason = if crate::progress::canceled() {
                "Export canceled".to_owned()
            } else {
                format!("USB export stopped — {e}")
            };
            crate::progress::Partial(format!("{reason}. The USB has an incomplete copy. Erase it before the next export")).into()
        })?;
        let _ = trail::leave(&self.volume, &wrote);
        Ok(())
    }
}

pub(crate) fn dir_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

pub(crate) fn system_item(name: &str) -> bool {
    matches!(
        name,
        ".Spotlight-V100"
            | ".Trashes"
            | ".fseventsd"
            | ".DS_Store"
            | ".TemporaryItems"
            | ".DocumentRevisions-V100"
    )
}

pub(crate) fn empty_except(root: &File, allowed: &[&str]) -> Result<()> {
    for entry in at::Dir::read_from(root)? {
        let entry = entry?;
        let name = entry.file_name().to_str()?;
        let owner = name.strip_prefix("._").unwrap_or(name);
        if !matches!(owner, "." | "..") && !system_item(owner) && !allowed.contains(&owner) {
            return Err("USB contains an existing library or other data. Use a blank drive".into());
        }
    }
    Ok(())
}

// Conservative FAT allocation accounting. Reject any single file above 4 GiB
// even on exFAT since the legacy catalog cannot describe it faithfully.
fn measure(path: &Path, cluster: u64) -> Result<u64> {
    let m = path.symlink_metadata()?;
    if m.is_file() && m.len() <= u64::from(u32::MAX) {
        return Ok((m.len().max(1).div_ceil(cluster) + 1) * cluster);
    }
    if !m.is_dir() {
        return Err("Unsupported staged file".into());
    }
    let mut size = 2 * cluster;
    for entry in path.read_dir()? {
        size = size.saturating_add(measure(&entry?.path(), cluster)?);
    }
    Ok(size)
}

pub(crate) fn open_folder(parent: &File, name: &OsStr) -> Result<File> {
    let folder = File::from(at::openat(parent, name, dir_flags(), Mode::empty())?);
    if folder.metadata()?.dev() != parent.metadata()?.dev() {
        return Err("Unexpected nested filesystem".into());
    }
    Ok(folder)
}

struct Leaf {
    folder: usize,
    name: String,
    source: PathBuf,
}

#[derive(Default)]
struct Tree {
    folders: Vec<(usize, String)>,
    files: Vec<Leaf>,
}

fn named(name: &OsStr) -> Result<String> {
    Ok(composed(name.to_str().ok_or("A file name cannot be read")?))
}

impl Tree {
    // Audio, artwork and analysis come first. Write the catalog files only
    // after all assets have verified.
    fn grow(&mut self, above: usize, name: String, source: &Path) -> Result<()> {
        self.folders.push((above, name));
        let folder = self.folders.len();
        let mut entries = source.read_dir()?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|entry| {
            let last = matches!(entry.file_name().to_str(), Some("rekordbox" | "export.pdb" | "exportLibrary.db"));
            (last, entry.file_name())
        });
        for entry in entries {
            let (name, kind) = (named(&entry.file_name())?, entry.file_type()?);
            if kind.is_dir() {
                self.grow(folder, name, &entry.path())?;
            } else if kind.is_file() {
                self.files.push(Leaf { folder, name, source: entry.path() });
            } else {
                return Err("Unexpected link or special file".into());
            }
        }
        Ok(())
    }

    fn chain(&self, mut folder: usize) -> Vec<usize> {
        let mut out = vec![];
        while folder > 0 {
            out.push(folder);
            folder = self.folders[folder - 1].0;
        }
        out.reverse();
        out
    }

    fn path(&self, at: usize) -> String {
        let leaf = &self.files[at];
        let folders = self.chain(leaf.folder).into_iter().map(|folder| self.folders[folder - 1].1.as_str());
        folders.chain([leaf.name.as_str()]).collect::<Vec<_>>().join("/")
    }
}

// No target-side path is ever opened with truncation or followed through a link.
// All target I/O is relative to a handle held since preflight. A mount replacement
// cannot redirect the copy, even during a long track.
struct Drive<'a> {
    root: &'a File,
    tree: &'a Tree,
    made: usize,
    held: Vec<(usize, File)>,
    ends: [usize; 2],
    pairs: bool,
    time: i64,
    files: &'a mut Files,
    wrote: &'a mut dyn FnMut(u64) -> Result<()>,
}

impl Drive<'_> {
    fn enter(&mut self, folder: usize) -> Result<&File> {
        let chain = self.tree.chain(folder);
        let same = chain.iter().zip(&self.held).take_while(|(wanted, (there, _))| *wanted == there).count();
        self.held.truncate(same);
        for &next in &chain[same..] {
            let parent = self.held.last().map_or(self.root, |(_, file)| file);
            let name = self.tree.folders[next - 1].1.as_str();
            if next > self.made {
                if Place::on(parent, name, self.pairs)?.ok_or(OTHER)?.new_folder()? != Shift::Done {
                    return Err(OTHER.into());
                }
                self.made = next;
                (self.wrote)(0)?;
            }
            let file = open_folder(parent, OsStr::new(name))?;
            self.held.push((next, file));
        }
        Ok(self.held.last().map_or(self.root, |(_, file)| file))
    }

    fn until(&mut self, folder: usize) -> Result<()> {
        for next in self.made + 1..=folder {
            self.enter(next)?;
        }
        Ok(())
    }
}

// The macOS FAT and exFAT implementations can refuse RENAME_EXCL.
// Always use exclusive file creation instead.
impl Target for Drive<'_> {
    fn begin(&mut self, at: usize) -> Result<File> {
        let leaf = &self.tree.files[at];
        self.until(leaf.folder)?;
        let pairs = self.pairs;
        let folder = self.enter(leaf.folder)?;
        let place = Place::on(folder, &leaf.name, pairs)?.ok_or(OTHER)?;
        Ok(place.fresh()?.ok_or(OTHER)?)
    }

    fn block(&mut self, _: usize, file: &mut File, data: &[u8]) -> Result<()> {
        file.write_all(data)?;
        (self.wrote)(data.len() as u64)
    }

    fn last(&mut self, file: &File) {
        dated(file, self.time);
    }

    fn done(&mut self, at: usize, file: &File, hash: &str) -> Result<()> {
        self.files.set(&self.tree.path(at), Seal { mark: Some(held(file)?.mark()), sum: proof::sum(hash) });
        if self.ends.contains(&(at + 1)) {
            files::settle(file)?;
        }
        Ok(())
    }
}

fn copy_tree(root: &File, name: &str, source: &Path, time: i64, files: &mut Files, wrote: &mut dyn FnMut(u64) -> Result<()>) -> Result<File> {
    let mut tree = Tree::default();
    tree.grow(0, name.to_owned(), source)?;
    let count = tree.files.len();
    let late = tree.files.iter().position(|leaf| tree.folders[leaf.folder - 1].1 == "rekordbox").unwrap_or(count);
    let open = |at: usize| -> std::io::Result<Input> {
        let file = at::open(&tree.files[at].source, OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())?;
        Ok(Box::new(File::from(file)))
    };
    let mut drive = Drive { root, tree: &tree, made: 0, held: vec![], ends: [late, count], pairs: pairs(root)?, time, files, wrote };
    carry(0..late, &open, &mut drive)?;
    files::settle_held(root)?;
    carry(late..count, &open, &mut drive)?;
    drive.until(tree.folders.len())?;
    files::settle_held(root)?;
    open_folder(root, OsStr::new(name))
}

pub(crate) fn publish_tree(
    root: &File,
    stage: &Path,
    check: impl Fn() -> Result<()>,
    wrote: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<Files> {
    check()?;
    empty_except(root, &[])?;
    let (time, mut files) = (birth(now()), Files::default());
    let audio = copy_tree(root, CONTENTS, &stage.join("Contents"), time, &mut files, wrote)?;
    check()?;
    empty_except(root, &[CONTENTS])?;
    let db = copy_tree(root, PIONEER, &stage.join("PIONEER"), time, &mut files, wrote)?;
    check()?;
    for (name, handle) in [(CONTENTS, audio), (PIONEER, db)] {
        if open_folder(root, OsStr::new(name))?.metadata()?.ino() != handle.metadata()?.ino() {
            return Err("USB folder changed".into());
        }
    }
    empty_except(root, &["Contents", "PIONEER"])?;
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, os::unix::fs::symlink};

    fn temp() -> tempfile::TempDir {
        tempfile::tempdir_in("target").unwrap()
    }

    fn volume() -> tempfile::TempDir {
        tempfile::tempdir_in(std::env::var_os("NU_EXPORT_TEST_VOLUME").unwrap_or("target".into())).unwrap()
    }

    fn tree(root: &Path) {
        fs::create_dir_all(root.join("Contents/Artist/Record")).unwrap();
        fs::create_dir_all(root.join("PIONEER/rekordbox")).unwrap();
        fs::write(
            root.join("Contents/Artist/Record/file.aiff"),
            vec![40; 1024 * 1024 + 31],
        )
        .unwrap();
        fs::write(root.join("PIONEER/rekordbox/export.pdb"), b"DeviceSQL").unwrap();
    }

    #[test]
    fn media_identity_guards() {
        let path = Path::new("/Volumes/Synthetic");
        let media = || Volume {
            name: "Synthetic".into(),
            format: "exfat".into(),
            uuid: "Synthetic".into(),
            place: "USB2".into(),
            node: "disk-Test".into(),
            protocol: "USB".into(),
            internal: false,
            network: false,
            removable: true,
            writable: true,
            mount: path.to_owned(),
        };
        validate(&media(), path, false, false).unwrap();
        assert!(validate(&media(), Path::new("/Volumes/Changed"), true, false).is_err());
        for m in [
            Volume {
                internal: true,
                ..media()
            },
            Volume {
                network: true,
                ..media()
            },
            Volume {
                removable: false,
                ..media()
            },
            Volume {
                writable: false,
                ..media()
            },
            Volume {
                format: "apfs".into(),
                ..media()
            },
            Volume {
                place: String::new(),
                ..media()
            },
            Volume {
                uuid: String::new(),
                ..media()
            },
            Volume {
                protocol: "Virtual Interface".into(),
                ..media()
            },
        ] {
            assert!(validate(&m, path, false, false).is_err())
        }
    }

    #[test]
    fn copies_readback_and_publishes_both_roots() {
        let work = temp();
        let dest = volume();
        tree(work.path());
        let handle = File::open(dest.path()).unwrap();
        fs::create_dir(dest.path().join(".Spotlight-V100")).unwrap();
        assert!(measure(work.path(), 65536).unwrap() > 1024 * 1024);
        publish_tree(&handle, work.path(), || Ok(()), &mut |_| Ok(())).unwrap();
        assert_eq!(
            fs::read(dest.path().join("PIONEER/rekordbox/export.pdb")).unwrap(),
            b"DeviceSQL"
        );
        assert_eq!(
            fs::read(dest.path().join("Contents/Artist/Record/file.aiff")).unwrap(),
            vec![40; 1024 * 1024 + 31]
        );
        assert!(publish_tree(&handle, work.path(), || Ok(()), &mut |_| Ok(())).is_err());
    }

    #[test]
    fn existing_library_or_link_prevents_writes() {
        let work = temp();
        tree(work.path());
        for name in ["PIONEER", ".PIONEER", "Contents", "set.wav", ".pending"] {
            let dest = volume();
            let handle = File::open(dest.path()).unwrap();
            let target = dest.path().join(name);
            symlink(work.path(), &target).unwrap();
            assert!(publish_tree(&handle, work.path(), || Ok(()), &mut |_| Ok(())).is_err());
            assert!(target.is_symlink());
            assert!(dest.path().read_dir().unwrap().all(|e| e.unwrap().file_name().to_str().unwrap().ends_with(name)));
        }
    }

    #[test]
    fn hidden_companions_are_not_foreign_data() {
        let dest = volume();
        let handle = File::open(dest.path()).unwrap();
        fs::write(dest.path().join("._.Trashes"), b"").unwrap();
        empty_except(&handle, &[]).unwrap();
        fs::write(dest.path().join("._Contents"), b"").unwrap();
        assert!(empty_except(&handle, &[]).is_err());
        empty_except(&handle, &[CONTENTS]).unwrap();
        fs::write(dest.path().join("._set.wav"), b"").unwrap();
        assert!(empty_except(&handle, &[CONTENTS]).is_err());
    }

    #[test]
    fn space_counts_clusters_and_companions() {
        let work = temp();
        fs::write(work.path().join("one"), vec![0; 4097]).unwrap();
        fs::write(work.path().join("two"), b"").unwrap();
        assert_eq!(measure(work.path(), 4096).unwrap(), (2 + 3 + 2) * 4096);
    }

    #[test]
    fn identity_change_stops_before_database_is_visible() {
        let work = temp();
        let dest = volume();
        tree(work.path());
        let handle = File::open(dest.path()).unwrap();
        let seen = Cell::new(0);
        let result = publish_tree(&handle, work.path(), || {
            seen.set(seen.get() + 1);
            if seen.get() == 1 {
                Ok(())
            } else {
                Err("Changed USB".into())
            }
        }, &mut |_| Ok(()));
        assert!(result.is_err());
        assert!(!dest.path().join("PIONEER").exists());
        assert!(dest.path().join("Contents").exists());
    }

    #[test]
    fn other_writer_survives() {
        let work = temp();
        let dest = volume();
        tree(work.path());
        let handle = File::open(dest.path()).unwrap();
        let incoming = dest.path().join("PIONEER");
        let result = publish_tree(&handle, work.path(), || {
            if dest.path().join(CONTENTS).exists() {
                fs::write(&incoming, b"new data")?
            }
            Ok(())
        }, &mut |_| Ok(()));
        assert!(result.is_err());
        assert_eq!(fs::read(incoming).unwrap(), b"new data");
        assert!(dest.path().join("Contents").exists());
    }

    #[test]
    fn cancel_stops_before_the_library_is_written() {
        let work = temp();
        let dest = volume();
        tree(work.path());
        let handle = File::open(dest.path()).unwrap();
        let mut seen = vec![];
        let result = publish_tree(&handle, work.path(), || Ok(()), &mut |bytes| {
            seen.push(bytes);
            if bytes > 0 {
                return Err("Canceled".into());
            }
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(seen, [0, 0, 0, 1024 * 1024]);
        assert!(!dest.path().join("PIONEER").exists());
    }
}
