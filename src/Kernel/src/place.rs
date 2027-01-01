use std::path::{Path, PathBuf};

fn at(key: &str) -> Option<PathBuf> {
    std::env::var_os(key).filter(|path| !path.is_empty()).map(PathBuf::from)
}

pub fn parts() -> PathBuf {
    at("NU_PARTS").unwrap_or_else(built)
}

pub fn data() -> PathBuf {
    at("NU_DATA").unwrap_or_else(|| built().join("Data"))
}

pub fn backups() -> PathBuf {
    let usual = "Backups";
    at("NU_BACKUPS").unwrap_or_else(|| built().join(usual))
}

fn built() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    std::env::current_exe().ok().as_deref().and_then(Path::parent).and_then(Path::parent).map(|contents| contents.join("Resources/Studio")).unwrap_or(home)
}
