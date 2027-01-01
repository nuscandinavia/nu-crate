use crate::{
    grip::Grip,
    journal::{JOURNAL, LAST, NEXT, STAGE},
    trail::Proofs,
    Result,
};
use ::stick::hand::{self, Who};

const SHELF: usize = 200;

pub fn slot(tag: &str, at: usize) -> String {
    format!("{STAGE}/{tag}-{}/{at}", at / SHELF)
}

pub fn parked(tag: &str, at: usize) -> String {
    format!("{STAGE}/{tag}-{}/old-{at}", at / SHELF)
}

pub fn park_of(slot: &str) -> Option<String> {
    let (folder, at) = slot.rsplit_once('/')?;
    digits(at).then(|| format!("{folder}/old-{at}"))
}

pub fn spare(tag: &str, at: usize) -> String {
    format!("{STAGE}/{tag}-back/{at}")
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn ours(tag: &str, folder: &str) -> bool {
    let rest = folder.strip_prefix(tag).and_then(|rest| rest.strip_prefix('-'));
    !tag.is_empty() && rest.is_some_and(|rest| rest == "back" || rest.starts_with("hold-") || digits(rest))
}

pub fn set_aside(grip: &Grip) -> Result<String> {
    let day = ::stick::files::today();
    for n in 1.. {
        let name = if n == 1 { format!("NU CRATE set aside {day}") } else { format!("NU CRATE set aside {day} {n}") };
        if grip.place(Who::Stage, STAGE, &name)? {
            grip.stick.settle(&name)?;
            return Ok(name);
        }
    }
    Err("The work folder of an interrupted update could not be set aside".into())
}

pub fn clear(grip: &Grip, tag: &str, proofs: &Proofs) -> Result<Option<String>> {
    let stick = grip.stick;
    for (name, folder) in stick.list(STAGE)? {
        if !folder || !ours(tag, &name) {
            continue;
        }
        let path = format!("{STAGE}/{name}");
        for (file, inner) in stick.list(&path)? {
            let slot = format!("{path}/{}", file.trim_start_matches("._"));
            if inner || !digits(&slot[path.len() + 1..]) {
                continue;
            }
            if stick.holds(&slot)? {
                grip.discard(Who::Slot, &slot, &mut |seen, _| proofs.slot(&slot, seen))?;
            } else if proofs.made(&slot) {
                stick.at(&slot)?.map_or(Ok(()), |at| hand::clear_pair(&at))?;
            }
        }
        grip.shut(&path, None)?;
    }
    grip.discard(Who::Next, NEXT, &mut |seen, _| proofs.next(seen))?;
    grip.discard(Who::Last, LAST, &mut |seen, _| proofs.journal(seen))?;
    grip.discard(Who::Journal, JOURNAL, &mut |seen, _| proofs.journal(seen))?;
    grip.shut(STAGE, None)?;
    if stick.holds(STAGE)? { set_aside(grip).map(Some) } else { Ok(None) }
}
