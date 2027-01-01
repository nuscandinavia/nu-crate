use std::{
    ffi::c_void,
    fs,
    io::Read,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};

const OPENAI: &str = "identifier codex and anchor apple generic and certificate leaf[subject.OU] = \"2DC432GLL2\"";
const TARGET: &str = "aarch64-apple-darwin";
const PACKAGE: &str = "node_modules/@openai/codex";
const UTF8: u32 = 0x0800_0100;
const PLAIN: u32 = 1 << 2;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(space: *const c_void, path: *const u8, len: isize, folder: u8) -> *const c_void;
    fn CFStringCreateWithBytes(space: *const c_void, bytes: *const u8, len: isize, encoding: u32, external: u8) -> *const c_void;
    fn CFRelease(value: *const c_void);
}
#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecStaticCodeCreateWithPath(path: *const c_void, flags: u32, code: *mut *const c_void) -> i32;
    fn SecRequirementCreateWithString(text: *const c_void, flags: u32, rule: *mut *const c_void) -> i32;
    fn SecStaticCodeCheckValidity(code: *const c_void, flags: u32, rule: *const c_void) -> i32;
}

struct Held(*const c_void);
impl Drop for Held {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

pub fn signed(path: &Path, rule: &str) -> bool {
    let bytes = path.as_os_str().as_bytes();
    unsafe {
        let url = Held(CFURLCreateFromFileSystemRepresentation(null(), bytes.as_ptr(), bytes.len() as isize, 0));
        let text = Held(CFStringCreateWithBytes(null(), rule.as_ptr(), rule.len() as isize, UTF8, 0));
        if url.0.is_null() || text.0.is_null() {
            return false;
        }
        let (mut code, mut need) = (Held(null_mut()), Held(null_mut()));
        SecStaticCodeCreateWithPath(url.0, 0, &mut code.0) == 0
            && SecRequirementCreateWithString(text.0, 0, &mut need.0) == 0
            && SecStaticCodeCheckValidity(code.0, PLAIN, need.0) == 0
    }
}

pub fn trusted(path: &Path) -> bool {
    signed(path, OPENAI)
}

fn versions(folder: PathBuf, inside: &str) -> Vec<PathBuf> {
    let mut found: Vec<(Vec<u32>, PathBuf)> = fs::read_dir(folder).into_iter().flatten().flatten()
        .map(|entry| {
            let version = entry.file_name().to_string_lossy().trim_start_matches('v').split('.').map(|part| part.parse().unwrap_or(0)).collect();
            (version, entry.path().join(inside))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found.into_iter().map(|(_, path)| path).collect()
}

pub fn places(home: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = ["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from).into();
    found.extend([".local/bin", ".npm-global/bin", ".bun/bin", ".volta/bin", ".cargo/bin", "Library/pnpm"].map(|part| home.join(part)));
    found.extend(versions(home.join(".nvm/versions/node"), "bin"));
    for apps in [PathBuf::from("/Applications"), home.join("Applications")] {
        found.push(apps.join("ChatGPT.app/Contents/Resources/codex-cli/bin"));
        found.push(apps.join("Codex.app/Contents/Resources"));
    }
    found.into_iter().map(|folder| folder.join("codex")).collect()
}

fn more(home: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = [".volta/tools/image/packages/@openai/codex/lib", ".bun/install/global", ".npm-global/lib"]
        .map(|part| home.join(part).join(PACKAGE)).into();
    found.extend(["/opt/homebrew/lib", "/usr/local/lib"].map(|part| Path::new(part).join(PACKAGE)));
    for (folder, inside) in [
        ("Library/pnpm/global", ""),
        (".local/share/fnm/node-versions", "installation/lib"),
        ("Library/Application Support/fnm/node-versions", "installation/lib"),
        (".local/share/mise/installs/node", "lib"),
        (".asdf/installs/nodejs", "lib"),
    ] {
        found.extend(versions(home.join(folder), inside).into_iter().map(|path| path.join(PACKAGE)));
    }
    found.extend(versions(home.join(".local/share/mise/installs/codex"), "codex"));
    found.extend(versions(home.join(".local/share/mise/installs/codex"), "bin/codex"));
    found
}

fn machine(path: &Path) -> bool {
    let mut head = [0; 4];
    fs::metadata(path).is_ok_and(|file| file.is_file() && file.mode() & 0o111 != 0)
        && fs::File::open(path).and_then(|mut file| file.read_exact(&mut head)).is_ok()
        && matches!(head, [0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe] | [0xca, 0xfe, 0xba, 0xbf])
}

fn native(path: &Path) -> Vec<PathBuf> {
    let Ok(real) = fs::canonicalize(path) else { return vec![] };
    if machine(&real) {
        return vec![real];
    }
    let mut found = vec![];
    if let Some(package) = real.ancestors().find(|part| part.ends_with("@openai/codex")) {
        let twin = "codex-darwin-arm64";
        for root in [package.join("node_modules/@openai").join(twin), package.with_file_name(twin), package.to_path_buf()] {
            found.extend(["bin", "codex"].map(|part| root.join("vendor").join(TARGET).join(part).join("codex")));
        }
    }
    if let Some(tools) = real.ancestors().find(|part| part.ends_with("Resources/codex-cli")) {
        found.push(tools.join("CodexCLI.app/Contents/MacOS/codex"));
    }
    found.retain(|path| machine(path));
    found
}

pub fn mark(path: &Path) -> String {
    fs::metadata(path).map(|file| format!("{:x}-{:x}-{:x}", file.ino(), file.len(), file.mtime())).unwrap_or_default()
}

pub fn first(places: impl IntoIterator<Item = PathBuf>, old: &[String], trust: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut seen = vec![];
    places.into_iter().flat_map(|place| native(&place)).find(|path| {
        let new = !seen.contains(path);
        seen.push(path.clone());
        new && !old.contains(&mark(path)) && trust(path)
    })
}

pub fn installed(home: &Path, old: &[String]) -> Option<PathBuf> {
    first(places(home).into_iter().chain(more(home)), old, trusted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn program(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, [0xcf, 0xfa, 0xed, 0xfe, 0]).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn script(path: &Path) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "#!/usr/bin/env node").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn launchers_lead_to_the_real_program() {
        let root = std::env::temp_dir().join(format!("nu-second-find-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("bin")).unwrap();
        let root = fs::canonicalize(root).unwrap();
        let all = |path: &Path| first([path.to_path_buf()], &[], |_| true);

        let nested = root.join("npm/node_modules/@openai/codex");
        let inner = nested.join("node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin/bin/codex");
        script(&nested.join("bin/codex.js"));
        program(&inner);
        symlink(nested.join("bin/codex.js"), root.join("bin/codex")).unwrap();
        assert_eq!(all(&root.join("bin/codex")), Some(inner.clone()));

        let flat = root.join("bun/node_modules/@openai/codex");
        let twin = root.join("bun/node_modules/@openai/codex-darwin-arm64/vendor/aarch64-apple-darwin/codex/codex");
        script(&flat.join("bin/codex.js"));
        program(&twin);
        assert_eq!(all(&flat), Some(twin));

        let app = root.join("ChatGPT.app/Contents/Resources/codex-cli");
        script(&app.join("bin/codex"));
        assert_eq!(all(&app.join("bin/codex")), None);
        program(&app.join("CodexCLI.app/Contents/MacOS/codex"));
        assert_eq!(all(&app.join("bin/codex")), Some(app.join("CodexCLI.app/Contents/MacOS/codex")));

        let other = root.join("other/codex");
        script(&other);
        assert_eq!(all(&other), None);

        let chain = [other, root.join("bin/codex"), app.join("bin/codex")];
        assert_eq!(first(chain.clone(), &[mark(&inner)], |_| true), Some(app.join("CodexCLI.app/Contents/MacOS/codex")));
        assert_eq!(first(chain, &[], trusted), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_signature_is_checked_against_its_owner() {
        assert!(signed(Path::new("/bin/ls"), "anchor apple"));
        assert!(!trusted(Path::new("/bin/ls")) && !trusted(Path::new("/none")) && !signed(Path::new("/bin/ls"), "not a rule"));
    }
}
