use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Moment {
    pub secs: i64,
    pub micros: i64,
}

pub struct Parts {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + (month <= 2) as i64, month, doy - (153 * mp + 2) / 5 + 1)
}

fn days(year: i64, month: i64, day: i64) -> i64 {
    let y = year - (month <= 2) as i64;
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468
}

fn split(secs: i64) -> Parts {
    let (year, month, day) = civil(secs.div_euclid(86400));
    let rest = secs.rem_euclid(86400);
    Parts { year, month, day, hour: rest / 3600, minute: rest / 60 % 60, second: rest % 60 }
}

pub fn local(secs: i64) -> Parts {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&secs, &mut tm) };
    Parts { year: tm.tm_year as i64 + 1900, month: tm.tm_mon as i64 + 1, day: tm.tm_mday as i64, hour: tm.tm_hour as i64, minute: tm.tm_min as i64, second: tm.tm_sec as i64 }
}

impl Parts {
    pub fn day_text(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
    pub fn text(&self) -> String {
        format!("{} {:02}:{:02}:{:02}", self.day_text(), self.hour, self.minute, self.second)
    }
}

impl Moment {
    pub fn now() -> Self {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Moment { secs: since.as_secs() as i64, micros: since.subsec_micros() as i64 }
    }
    pub fn of(at: f64) -> Self {
        let whole = (at * 1e6).round_ties_even() as i64;
        Moment { secs: whole.div_euclid(1_000_000), micros: whole.rem_euclid(1_000_000) }
    }
    pub fn less(self, millis: i64) -> Self {
        let whole = self.secs * 1_000_000 + self.micros - millis * 1000;
        Moment { secs: whole.div_euclid(1_000_000), micros: whole.rem_euclid(1_000_000) }
    }
    pub fn stored(self) -> String {
        format!("{}.{:03} +00:00", split(self.secs).text(), self.micros / 1000)
    }
    pub fn iso(self) -> String {
        let p = split(self.secs);
        format!("{}T{:02}:{:02}:{:02}.{:03}+00:00", p.day_text(), p.hour, p.minute, p.second, self.micros / 1000)
    }
    pub fn float(self) -> f64 {
        (self.secs * 1_000_000 + self.micros) as f64 / 1e6
    }
    pub fn naive_float(self) -> f64 {
        self.secs as f64 + self.micros as f64 / 1e6
    }
    pub fn folder(self) -> String {
        let p = local(self.secs);
        format!("{:04}{:02}{:02}-{:02}{:02}{:02}", p.year, p.month, p.day, p.hour, p.minute, p.second)
    }
    pub fn local_iso(self) -> String {
        let p = local(self.secs);
        let tail = if self.micros == 0 { String::new() } else { format!(".{:06}", self.micros) };
        format!("{}T{:02}:{:02}:{:02}{tail}", p.day_text(), p.hour, p.minute, p.second)
    }
}

fn digits(text: &[u8], at: usize, n: usize) -> Option<i64> {
    let part = text.get(at..at + n)?;
    part.iter().all(u8::is_ascii_digit).then(|| part.iter().fold(0, |v, b| v * 10 + (b - b'0') as i64))
}

pub fn read(text: &str) -> Option<Moment> {
    let text = text.trim();
    let b = text.as_bytes();
    let (year, month, day) = (digits(b, 0, 4)?, digits(b, 5, 2)?, digits(b, 8, 2)?);
    if b[4] != b'-' || b[7] != b'-' || !(1..=12).contains(&month) || !(1..=31).contains(&day) || year < 1 {
        return None;
    }
    let (mut hour, mut minute, mut second, mut micros, mut at) = (0, 0, 0, 0, 10);
    if b.len() > 10 {
        (hour, minute, at) = (digits(b, 11, 2)?, digits(b, 14, 2)?, 16);
        if b.get(16) == Some(&b':') {
            (second, at) = (digits(b, 17, 2)?, 19);
            if matches!(b.get(19), Some(b'.' | b',')) {
                let mut scale = 100_000;
                at = 20;
                while let Some(d) = b.get(at).filter(|d| d.is_ascii_digit()) {
                    micros += (d - b'0') as i64 * scale;
                    scale /= 10;
                    at += 1;
                }
            }
        }
        if hour > 23 || minute > 59 || second > 59 {
            return None;
        }
    }
    let rest = text.get(at..)?.trim_start();
    let naive = days(year, month, day) * 86400 + hour * 3600 + minute * 60 + second;
    let secs = if rest.is_empty() {
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        (tm.tm_year, tm.tm_mon, tm.tm_mday) = (year as i32 - 1900, month as i32 - 1, day as i32);
        (tm.tm_hour, tm.tm_min, tm.tm_sec, tm.tm_isdst) = (hour as i32, minute as i32, second as i32, -1);
        unsafe { libc::mktime(&mut tm) }
    } else if rest.starts_with('Z') {
        naive
    } else {
        let sign = match rest.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let zone = &rest.as_bytes()[1..];
        let (h, m) = if zone.get(2) == Some(&b':') { (digits(zone, 0, 2)?, digits(zone, 3, 2)?) } else if zone.get(1) == Some(&b':') { (digits(zone, 0, 1)?, digits(zone, 2, 2)?) } else { (digits(zone, 0, 2)?, digits(zone, 2, 2).unwrap_or(0)) };
        naive - sign * (h * 3600 + m * 60)
    };
    Some(Moment { secs, micros })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms() {
        let at = read("2026-02-28 23:59:59.987 +00:00").unwrap();
        assert_eq!(at.stored(), "2026-02-28 23:59:59.987 +00:00");
        assert_eq!(at.iso(), "2026-02-28T23:59:59.987+00:00");
        assert_eq!(read("2025-04-12 19:11:29.274 -05:00 (Central Daylight Time)").unwrap().stored(), "2025-04-13 00:11:29.274 +00:00");
        assert_eq!(read("2025-04-12T19:11:29Z").unwrap().secs, 1744485089);
        assert_eq!(read("1970-01-01 00:00:00 +00:00").unwrap().secs, 0);
        assert!(read("").is_none() && read("hello world").is_none() && read("2025-13-01").is_none());
        let now = Moment::now();
        let p = local(now.secs);
        assert_eq!(read(&p.text()).unwrap().secs, now.secs);
        assert_eq!(Moment { secs: 100, micros: 500 }.less(1).micros, 999_500);
    }
}
