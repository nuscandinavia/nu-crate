//! Query a snapshot of the on-screen order, already folded with the user's locale.
//! A hit cannot extend into the next record, even when fields contain newlines.
use memchr::memmem::Finder;

fn matches(data: &[u8], ends: &[usize], query: &[u8], output: &mut [u8]) -> bool {
    let tests: Vec<_> = query.split(|&c| c == 0).filter(|s| !s.is_empty()).map(Finder::new).collect();
    let mut start = 0;
    if ends.len() != output.len() { return false; }
    for (result, &end) in output.iter_mut().zip(ends) {
        let Some(row) = data.get(start..end) else { return false };
        *result = u8::from(tests.iter().all(|test| test.find(row).is_some()));
        start = end;
    }
    start == data.len()
}

/// # Safety
/// Inputs are immutable byte or usize arrays of the specified lengths.
/// The disjoint output must accept count bytes. No pointer escapes the call.
#[no_mangle]
pub unsafe extern "C" fn nu_filter_rows(
    data: *const u8, length: usize, ends: *const usize, count: usize,
    query: *const u8, size: usize, output: *mut u8,
) -> bool {
    if data.is_null() || ends.is_null() || query.is_null() || output.is_null()
        || count == 0 || size == 0 || size > 4096 { return false; }
    matches(std::slice::from_raw_parts(data, length),
        std::slice::from_raw_parts(ends, count),
        std::slice::from_raw_parts(query, size),
        std::slice::from_raw_parts_mut(output, count))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_multiterm_and_boundaries() {
        let mut result = [0; 4];
        assert!(matches(b"deep140ukdeep140", &[7,9,9,16], b"140\0eep", &mut result));
        assert_eq!(result,[1,0,0,1]);
        assert!(matches(b"deep140ukdeep140", &[7,9,9,16], b"0uk", &mut result));
        assert_eq!(result,[0,0,0,0]);
        assert!(!matches(b"bad", &[3,2,3,4], b"a", &mut result));
    }
}
