use crate::{FIX_TTL_S, Point};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    ActiveRmc,
    Gps,
    Differential,
    Pps,
    RtkFixed,
    RtkFloat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fix {
    pub point: Point,
    pub quality: Quality,
    pub received_s: u64,
}

/// One receiver. Reset to default on restart, even if sharing was enabled.
pub struct Gnss {
    line: [u8; 128],
    len: usize,
    last: Option<Fix>,
    utc: Option<(u32, u64)>,
    sharing: bool,
}

impl Default for Gnss {
    fn default() -> Self {
        Self {
            line: [0; 128],
            len: 0,
            last: None,
            utc: None,
            sharing: false,
        }
    }
}

impl Gnss {
    /// Feed arbitrary UART chunks. Ignore damaged lines, clear on explicit loss of fix.
    pub fn ingest(&mut self, bytes: &[u8], now_s: u64) {
        for &byte in bytes {
            if byte == b'$' {
                self.len = 0;
            } else if self.len == 0 {
                continue;
            } else if byte == b'\n' {
                if let Some(body) = checked_body(&self.line[1..self.len]) {
                    let mut fields = body.split(',');
                    match fields.next() {
                        Some("GNGGA" | "GPGGA") => {
                            self.last = parse_fix(fields, false, now_s);
                            if self.last.is_none() {
                                self.utc = None;
                            }
                        }
                        Some("GNRMC" | "GPRMC") => {
                            self.last = parse_fix(fields.clone(), true, now_s);
                            let stamp = self.last.and_then(|_| rmc_utc(fields));
                            // A receiver repeating one sentence cannot renew its clock.
                            if stamp != self.utc.map(|(utc, _)| utc) {
                                self.utc = stamp.map(|utc| (utc, now_s));
                            }
                        }
                        _ => {}
                    }
                }
                self.len = 0;
                continue;
            } else if self.len == self.line.len() {
                self.len = 0;
                continue;
            }
            self.line[self.len] = byte;
            self.len += 1;
        }
    }

    /// For displaying age, including expired fixes.
    pub fn last_fix(&self) -> Option<Fix> {
        self.last
    }

    pub fn fresh_fix(&self, now_s: u64) -> Option<Fix> {
        let fix = self.last?;
        (now_s.checked_sub(fix.received_s)? <= FIX_TTL_S).then_some(fix)
    }

    /// Unix seconds from a checked active RMC, advanced by monotonic age.
    pub fn fresh_utc(&self, now_s: u64) -> Option<u32> {
        let (utc, received) = self.utc?;
        let age = now_s.checked_sub(received)?;
        (age <= FIX_TTL_S).then(|| utc + age as u32)
    }

    pub fn set_sharing(&mut self, enabled: bool) {
        self.sharing = enabled;
    }

    pub fn sharing(&self) -> bool {
        self.sharing
    }

    /// Call at dispatch time for POSITION_APP. Never queue encoded fixes.
    pub fn position_payload(&self, now_s: u64) -> Option<[u8; 12]> {
        if !self.sharing {
            return None;
        }
        Some(self.fresh_fix(now_s)?.point.encode())
    }
}

fn checked_body(line: &[u8]) -> Option<&str> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let (body, checksum) = core::str::from_utf8(line).ok()?.split_once('*')?;
    if checksum.len() != 2 || !checksum.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let xor = body.bytes().fold(0, |a, b| a ^ b);
    (xor == u8::from_str_radix(checksum, 16).ok()?).then_some(body)
}

fn rmc_utc(mut fields: core::str::Split<'_, char>) -> Option<u32> {
    let time = fields.next()?;
    let date = fields.nth(7)?;
    let time = match time.split_once('.') {
        Some((whole, fraction))
            if !fraction.is_empty() && fraction.bytes().all(|b| b.is_ascii_digit()) =>
        {
            whole
        }
        Some(_) => return None,
        None => time,
    };
    if time.len() != 6
        || date.len() != 6
        || !time.bytes().chain(date.bytes()).all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let pair = |s: &str, i: usize| s[i..i + 2].parse::<u32>().ok();
    let (hour, minute, second) = (pair(time, 0)?, pair(time, 2)?, pair(time, 4)?);
    let (day, month, yy) = (pair(date, 0)?, pair(date, 2)?, pair(date, 4)?);
    if hour >= 24 || minute >= 60 || second >= 60 || !(1..=12).contains(&month) {
        return None;
    }
    // Interpret two-digit years in 1980..=2079. Every fourth year here is leap.
    let year = if yy >= 80 { 1900 + yy } else { 2000 + yy };
    let mut months = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if year.is_multiple_of(4) {
        months[1] = 29;
    }
    let index = month as usize - 1;
    if day == 0 || day > months[index] {
        return None;
    }
    let years = year - 1970;
    let days = years * 365 + (years + 1) / 4 + months[..index].iter().sum::<u32>() + day - 1;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

fn parse_fix(mut fields: core::str::Split<'_, char>, rmc: bool, received_s: u64) -> Option<Fix> {
    fields.next()?; // UTC
    if rmc && fields.next()? != "A" {
        return None;
    }
    let lat = coordinate(fields.next()?, fields.next()?, true)?;
    let lon = coordinate(fields.next()?, fields.next()?, false)?;
    let quality = if rmc {
        // Older receivers omit mode. Reject estimated, manual and simulated fixes.
        match fields.nth(5) {
            None | Some("" | "A" | "D" | "P" | "R" | "F") => Quality::ActiveRmc,
            _ => return None,
        }
    } else {
        match fields.next()? {
            "1" => Quality::Gps,
            "2" => Quality::Differential,
            "3" => Quality::Pps,
            "4" => Quality::RtkFixed,
            "5" => Quality::RtkFloat,
            _ => return None,
        }
    };
    Some(Fix {
        point: Point::new(lat, lon)?,
        quality,
        received_s,
    })
}

fn coordinate(value: &str, hemisphere: &str, latitude: bool) -> Option<i32> {
    let sign = match (latitude, hemisphere) {
        (true, "N") | (false, "E") => 1,
        (true, "S") | (false, "W") => -1,
        _ => return None,
    };
    let (whole, fraction) = value.split_once('.')?;
    if whole.len() != if latitude { 4 } else { 5 }
        || !(1..=7).contains(&fraction.len())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole: i32 = whole.parse().ok()?;
    let minutes = (whole % 100) * 10_000_000
        + fraction.parse::<i32>().ok()? * 10_i32.pow(7 - fraction.len() as u32);
    let degrees = whole / 100;
    let limit = if latitude { 90 } else { 180 };
    if minutes >= 600_000_000 || degrees > limit || (degrees == limit && minutes != 0) {
        return None;
    }
    Some(sign * (degrees * 10_000_000 + (minutes + 30) / 60))
}
