const SHIP: u32 = 1;
const ON: u32 = 2;
const ASKED: u32 = 4;
const USABLE: u32 = 8;
const BARE: u32 = 16;
const COVERED: u32 = 32;
const QUIET: u32 = 64;

fn offered(flags: u32) -> bool {
    flags & (SHIP | USABLE | BARE) == SHIP | USABLE | BARE && flags & (ON | ASKED | COVERED | QUIET) == 0
}

#[no_mangle]
pub extern "C" fn nu_studio_auto_offer(flags: u32) -> bool {
    offered(flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_analysis_is_offered_once_for_a_track_without_cues() {
        let ready = SHIP | USABLE | BARE;
        assert!(offered(ready));
        for needed in [SHIP, USABLE, BARE] {
            assert!(!offered(ready & !needed), "{needed}");
        }
        for stop in [ON, ASKED, COVERED, QUIET] {
            assert!(!offered(ready | stop), "{stop}");
        }
        assert!(!offered(0));
    }
}
