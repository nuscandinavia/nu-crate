use std::{
    process::Command,
    sync::{Condvar, Mutex},
};

static HELD: Mutex<bool> = Mutex::new(false);
static CHANGED: Condvar = Condvar::new();

pub fn hold(yes: bool) {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = yes;
    CHANGED.notify_all();
}

pub fn breathe() {
    let held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    drop(CHANGED.wait_while(held, |held| *held));
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Power {
    pub low: bool,
    pub left: Option<u32>,
}

impl Power {
    pub fn look() -> Self {
        let ask = |args: &[&str]| {
            let out = Command::new("/usr/bin/pmset").args(args).output();
            out.map(|out| String::from_utf8_lossy(&out.stdout).into_owned()).unwrap_or_default()
        };
        Self::read(&ask(&["-g"]), &ask(&["-g", "batt"]))
    }

    fn read(settings: &str, battery: &str) -> Self {
        let low = settings.lines().any(|l| {
            let mut words = l.split_whitespace();
            words.next() == Some("lowpowermode") && words.next() == Some("1")
        });
        let left = battery.lines().next().is_some_and(|l| l.contains("Battery Power")).then(|| {
            battery.split('%').next().and_then(|s| s.rsplit(|c: char| !c.is_ascii_digit()).next()).and_then(|s| s.parse().ok())
        });
        Self { low, left: left.flatten() }
    }

    pub fn wait(&self) -> Option<&'static str> {
        match self {
            Power { left: Some(left), .. } if *left < 25 => Some("Waiting for power. The battery is below 25%."),
            Power { low: true, .. } => Some("Waiting. Low Power Mode is on."),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Duration};

    #[test]
    fn reads_power() {
        let on = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t17%; discharging; 1:02 remaining present: true\n";
        let own = Power::read("System-wide power settings:\n lowpowermode         0\n", on);
        assert_eq!(own, Power { low: false, left: Some(17) });
        assert!(own.wait().is_some());
        let own = Power::read(" lowpowermode 1", "Now drawing from 'AC Power'\n -InternalBattery-0\t17%; charging\n");
        assert_eq!(own, Power { low: true, left: None });
        assert!(own.wait().unwrap().contains("Low Power"));
        assert_eq!(Power::read("", "").wait(), None);
    }

    #[test]
    fn holds_and_lets_go() {
        hold(true);
        let own = thread::spawn(breathe);
        thread::sleep(Duration::from_millis(30));
        assert!(!own.is_finished());
        hold(false);
        own.join().unwrap();
    }
}
