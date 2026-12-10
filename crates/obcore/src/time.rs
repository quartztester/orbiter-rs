// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Modified Julian Date time system, matching Orbiter conventions.
//!
//! MJD = JD − 2400000.5; epoch MJD 0 = 1858-11-17T00:00:00.
//! Calendar conversion follows the same arithmetic as Orbiter's
//! `Orbiter::DateToMjd` / `Orbiter::MjdToDate` (proleptic Gregorian calendar).

use std::fmt;

/// Modified Julian Date as a fractional day count.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Mjd(pub f64);

impl Mjd {
    /// MJD of the Unix epoch (1970-01-01T00:00:00).
    pub const UNIX_EPOCH: Mjd = Mjd(40587.0);
    /// Days per Julian year (for mean-motion style conversions).
    pub const YEAR_DAYS: f64 = 365.25;

    pub const fn new(mjd: f64) -> Self {
        Mjd(mjd)
    }

    /// Calendar date at 0h UT. `year` may be negative; months 1..=12.
    pub fn from_calendar(year: i32, month: u32, day: u32) -> Mjd {
        Self::from_calendar_time(year, month, day, 0.0)
    }

    /// Calendar date + fraction of day (0.0 ..< 1.0) -> MJD.
    /// Exact integer day count (Howard Hinnant days_from_civil), proleptic Gregorian.
    pub fn from_calendar_time(year: i32, month: u32, day: u32, dayfrac: f64) -> Mjd {
        Mjd(days_from_civil(year as i64, month, day) as f64 + UNIX_EPOCH_MJD as f64 + dayfrac)
    }

    /// Split into calendar parts (UTC). Returns `(year, month, day, dayfrac)`.
    /// `dayfrac` is the fraction of the day elapsed, in [0, 1).
    pub fn to_calendar(self) -> (i32, u32, u32, f64) {
        let z = self.0.floor();
        let f = self.0 - z;
        let (y, m, d) = civil_from_days(z as i64 - UNIX_EPOCH_MJD);
        (y, m, d, f)
    }

    /// ISO 8601 UTC string, e.g. `2016-02-08T07:10:08Z`. Microsecond precision.
    pub fn to_iso8601(self) -> String {
        let (y, m, d, frac) = self.to_calendar();
        // round to microseconds to avoid 59.9999999 drift
        let secs_total = (frac * 86400.0 * 1e6).round() / 1e6;
        let (secs_total, extra_day) = if secs_total >= 86400.0 {
            (secs_total - 86400.0, 1)
        } else {
            (secs_total, 0)
        };
        let (y, m, d) = if extra_day == 1 {
            Self::new(self.0 + 1.0).to_calendar_ymd()
        } else {
            (y, m, d + extra_day)
        };
        let h = (secs_total / 3600.0) as u32;
        let mi = ((secs_total % 3600.0) / 60.0) as u32;
        let s = secs_total % 60.0;
        let si = s as u32;
        let micros = ((s - si as f64) * 1e6).round() as u32;
        if micros == 0 {
            format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{si:02}Z")
        } else {
            format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{si:02}.{micros:06}Z")
        }
    }

    fn to_calendar_ymd(self) -> (i32, u32, u32) {
        let (y, m, d, _) = self.to_calendar();
        (y, m, d)
    }

    /// Parse an ISO 8601 UTC string. Accepts `YYYY-MM-DD` and
    /// `YYYY-MM-DDTHH:MM[:SS[.ffffff]][Z]`.
    pub fn parse_iso8601(s: &str) -> Result<Mjd, TimeError> {
        let s = s.trim().trim_end_matches('Z').trim_end_matches('z');
        let (date, time) = match s.split_once(['T', 't']) {
            Some((d, t)) => (d, Some(t)),
            None => (s, None),
        };
        let mut dp = date.split('-');
        let y: i32 = next(&mut dp, "year")?;
        let m: u32 = next(&mut dp, "month")?;
        let d: u32 = next(&mut dp, "day")?;
        if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
            return Err(TimeError(format!("bad calendar date in {s:?}")));
        }
        let mut frac = 0.0;
        if let Some(t) = time {
            let mut tp = t.split(':');
            let h: u32 = next(&mut tp, "hour")?;
            let mi: u32 = next(&mut tp, "minute")?;
            let sec: f64 = match tp.next() {
                Some(x) => x
                    .parse()
                    .map_err(|_| TimeError(format!("bad seconds in {t:?}")))?,
                None => 0.0,
            };
            if h > 23 || mi > 59 || !(0.0..=60.0).contains(&sec) {
                return Err(TimeError(format!("bad time in {t:?}")));
            }
            frac = (h as f64 * 3600.0 + mi as f64 * 60.0 + sec) / 86400.0;
        }
        Ok(Self::from_calendar_time(y, m, d, frac))
    }

    /// Julian Date.
    pub fn to_jd(self) -> f64 {
        self.0 + 2400000.5
    }

    /// From Julian Date.
    pub fn from_jd(jd: f64) -> Mjd {
        Mjd(jd - 2400000.5)
    }

    /// Truncate to midnight (start of the UTC day).
    pub fn floor_day(self) -> Mjd {
        Mjd(self.0.floor())
    }
}

/// MJD of 1970-01-01 (Unix epoch), days.
const UNIX_EPOCH_MJD: i64 = 40587;

/// Days since 1970-01-01 for a proleptic-Gregorian civil date (Howard Hinnant).
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400); // [0, 400)
    let mp = if m > 2 { m - 3 } else { m + 9 } as i64; // [0, 12), March-based
    let doy = (153 * mp + 2) / 5 + d as i64 - 1; // [0, 366)
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146097)
    era * 146097 + doe - 719468
}

/// Inverse of [`days_from_civil`].
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097); // [0, 146097)
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; // [0, 400)
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 366)
    let mp = (5 * doy + 2) / 153; // [0, 12)
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y } as i32, m, d)
}

fn next<'a, T: std::str::FromStr>(
    it: &mut dyn Iterator<Item = &'a str>,
    what: &str,
) -> Result<T, TimeError> {
    let tok = it
        .next()
        .ok_or_else(|| TimeError(format!("missing {what}")))?;
    tok.parse()
        .map_err(|_| TimeError(format!("bad {what} {tok:?}")))
}

/// Simple parse error type (no external deps).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeError(pub String);

impl fmt::Display for TimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "iso8601 parse error: {}", self.0)
    }
}

impl std::error::Error for TimeError {}

// --- date arithmetic -----------------------------------------------------

impl std::ops::Add<f64> for Mjd {
    type Output = Mjd;
    /// Add days.
    fn add(self, days: f64) -> Mjd {
        Mjd(self.0 + days)
    }
}

impl std::ops::Sub<f64> for Mjd {
    type Output = Mjd;
    fn sub(self, days: f64) -> Mjd {
        Mjd(self.0 - days)
    }
}

impl std::ops::Sub<Mjd> for Mjd {
    type Output = f64;
    /// Elapsed days between two instants.
    fn sub(self, other: Mjd) -> f64 {
        self.0 - other.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mjd_epoch_is_1858_nov_17() {
        // MJD 0 must be 1858-11-17T00:00:00
        assert_eq!(Mjd(0.0).to_iso8601(), "1858-11-17T00:00:00Z");
        assert_eq!(Mjd::from_calendar(1858, 11, 17), Mjd(0.0));
        // one day later
        assert_eq!(Mjd(1.0).to_iso8601(), "1858-11-18T00:00:00Z");
    }

    #[test]
    fn known_dates() {
        // 2000-01-01T12:00 = JD 2451545.0 = MJD 51544.5
        assert_eq!(Mjd::from_calendar(2000, 1, 1).to_jd(), 2451544.5);
        assert!((Mjd(51544.5).to_jd() - 2451545.0).abs() < 1e-9);
        assert_eq!(Mjd::from_calendar(1970, 1, 1), Mjd::UNIX_EPOCH);
        assert_eq!(Mjd(40587.5).to_iso8601(), "1970-01-01T12:00:00Z");
        // leap day
        assert_eq!(
            Mjd::from_calendar(2016, 3, 1)
                - Mjd(0.0)
                - (Mjd::from_calendar(2016, 2, 28) - Mjd(0.0)),
            2.0
        );
        assert_eq!(Mjd::from_calendar(2016, 2, 29), Mjd(57447.0));
    }

    #[test]
    fn mjd_57451_is_2016() {
        // scenario default date from Solar system.scn
        let m = Mjd(57451.2987058334);
        let iso = m.to_iso8601();
        assert!(iso.starts_with("2016-"), "{iso}");
        let (y, mo, d, _) = m.to_calendar();
        assert_eq!((y, mo, d), (2016, 3, 4));
        // roundtrip within 1 microsecond
        let back = Mjd::parse_iso8601(&iso).unwrap();
        assert!(
            ((back - m) * 86400e6).abs() < 1.0,
            "roundtrip {iso}: {back:?} vs {m:?}"
        );
    }

    #[test]
    fn iso_parse_and_format_roundtrip_grid() {
        let cases = [
            (Mjd(0.0), "1858-11-17T00:00:00Z"),
            (Mjd(51544.5), "2000-01-01T12:00:00Z"),
            (Mjd(57451.0), "2016-03-04T00:00:00Z"),
            (Mjd(57451.99999), "2016-03-04T23:59:59.136000Z"),
        ];
        for (m, iso) in cases {
            assert_eq!(m.to_iso8601(), iso);
            assert!((Mjd::parse_iso8601(iso).unwrap() - m).abs() < 1e-9);
        }
        // date-only parse = midnight
        assert_eq!(Mjd::parse_iso8601("2016-03-04").unwrap(), Mjd(57451.0));
    }

    #[test]
    fn julian_date_conversions() {
        let m = Mjd(57451.2987058334);
        assert!((Mjd::from_jd(m.to_jd()) - m).abs() < 1e-9);
        // JD of MJD 0 is 2400000.5
        assert!((Mjd(0.0).to_jd() - 2400000.5).abs() < 1e-9);
    }

    #[test]
    fn date_arithmetic() {
        let a = Mjd::parse_iso8601("2016-03-04T07:10:08Z").unwrap();
        let b = a + 1.5; // +36h
        assert_eq!(b.to_iso8601(), "2016-03-05T19:10:08Z");
        assert!((b - a - 1.5).abs() < 1e-12);
        assert_eq!((a - 365.0).to_calendar().0, 2015);
        assert_eq!(Mjd(57451.9).floor_day(), Mjd(57451.0));
    }

    #[test]
    fn parse_errors() {
        assert!(Mjd::parse_iso8601("2016-13-01").is_err());
        assert!(Mjd::parse_iso8601("2016-02").is_err());
        assert!(Mjd::parse_iso8601("not a date").is_err());
        assert!(Mjd::parse_iso8601("2016-02-08T25:00:00Z").is_err());
    }
}
