use std::io::{Error, ErrorKind};

fn reason(error: &Error) -> &'static str {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => "The disk is full.",
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => "NU CRATE cannot write to its data folder.",
        ErrorKind::NotFound => "The data folder is missing.",
        _ => "Try again.",
    }
}

pub(crate) fn failed(what: &str, held: Option<&str>, error: &Error) -> String {
    held.map_or_else(|| format!("{what} could not be saved. {}", reason(error)), str::to_owned)
}

pub(crate) fn shut(what: &str) -> String {
    format!("{what} cannot be opened, so new changes are not saved. Restore a backup under Settings › Library › Files and backups.")
}

pub(crate) fn broken(what: &str) -> String {
    format!("The file for {what} is damaged, so new changes are not saved. Restore a backup under Settings › Library › Files and backups.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_what_happened() {
        let said = |code| failed("The change", None, &Error::from_raw_os_error(code));
        assert_eq!(said(28), "The change could not be saved. The disk is full.");
        assert_eq!(said(13), "The change could not be saved. NU CRATE cannot write to its data folder.");
        assert_eq!(said(30), "The change could not be saved. NU CRATE cannot write to its data folder.");
        assert_eq!(said(2), "The change could not be saved. The data folder is missing.");
        assert_eq!(said(5), "The change could not be saved. Try again.");
    }

    #[test]
    fn a_held_file_keeps_its_own_reason() {
        let why = shut("The list of added tracks");
        assert_eq!(why, "The list of added tracks cannot be opened, so new changes are not saved. Restore a backup under Settings › Library › Files and backups.");
        assert_eq!(broken("added tracks"), "The file for added tracks is damaged, so new changes are not saved. Restore a backup under Settings › Library › Files and backups.");
        assert_eq!(failed("The change", Some(&why), &ErrorKind::PermissionDenied.into()), why);
    }
}
