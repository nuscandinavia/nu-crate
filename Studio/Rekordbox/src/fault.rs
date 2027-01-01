use crate::trouble::Res;

pub const MADE: &str = "A made-up fault.";

#[cfg(not(feature = "faults"))]
#[inline(always)]
pub fn at(_: &str) -> Res<()> {
    Ok(())
}

#[cfg(feature = "faults")]
pub fn at(name: &str) -> Res<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let n = COUNT.fetch_add(1, Ordering::SeqCst) + 1;
    let Ok(plans) = std::env::var("NU_FAULT") else { return Ok(()) };
    plans.split(',').try_for_each(|plan| one(plan, n, name))
}

#[cfg(feature = "faults")]
fn one(plan: &str, n: u64, name: &str) -> Res<()> {
    use std::sync::atomic::Ordering;
    if plan == "count" {
        eprintln!("{n} {name}");
        return Ok(());
    }
    if plan == "times" {
        static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        eprintln!("{:.3} {name}", START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64());
        return Ok(());
    }
    let (kind, when) = plan.split_once(':').unwrap_or((plan, "0"));
    static ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let here = match when.split_once('>') {
        Some((first, then)) => (ARMED.load(Ordering::SeqCst) && then == name) || (name == first && ARMED.swap(true, Ordering::SeqCst) && then == name),
        None => when.parse() == Ok(n) || when == name,
    };
    match kind {
        "kill" if here => unsafe {
            libc::kill(libc::getpid(), libc::SIGKILL);
            loop {
                libc::pause();
            }
        },
        "error" if here => crate::trouble::failed(MADE),
        "full" if when.parse::<u64>().is_ok_and(|w| n >= w) && (name.starts_with("put") || name.starts_with("copy")) => Err(std::io::Error::from_raw_os_error(libc::ENOSPC).into()),
        "pause" if here => {
            println!("{{\"event\": \"paused\"}}");
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            Ok(())
        }
        _ => Ok(()),
    }
}
