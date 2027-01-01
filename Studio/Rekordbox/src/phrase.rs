pub const MISSING: &str = "This build has no key for Rekordbox libraries. The README says how to add one.";
pub const GIVEN: bool = option_env!("NU_REKORDBOX_KEY").is_some();
pub const MASK: [u8; 8] = [0; 8];
pub const PASS: &[u8] = match option_env!("NU_REKORDBOX_KEY") {
    Some(key) => key.as_bytes(),
    None => &[],
};
