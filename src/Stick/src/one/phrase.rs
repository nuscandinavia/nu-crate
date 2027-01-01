pub const MISSING: &str = "This build has no key for the newer USB library. The README says how to add one";
pub const GIVEN: bool = option_env!("NU_USB_KEY").is_some();
pub const PHRASE: &[u8] = match option_env!("NU_USB_KEY") {
    Some(key) => key.as_bytes(),
    None => &[],
};
