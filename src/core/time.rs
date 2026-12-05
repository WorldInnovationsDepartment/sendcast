//! Times are stored as Unix seconds and exchanged as RFC 3339 with an offset.

use chrono::{DateTime, LocalResult, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;

use crate::error::Problem;

pub const EXAMPLE: &str = "2027-01-10T08:00:00+02:00";

pub fn to_rfc3339(ts: i64) -> String {
    DateTime::<Utc>::from_timestamp(ts, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Parse a time that must carry a UTC offset (API and CLI input).
pub fn parse_with_offset(s: &str, path: &str) -> Result<i64, Problem> {
    let s = s.trim();
    match DateTime::parse_from_rfc3339(s) {
        Ok(t) => Ok(t.timestamp()),
        Err(_) => {
            let no_offset = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").is_ok()
                || NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").is_ok();
            let p = if no_offset {
                Problem::new(
                    "time_without_offset",
                    format!("The time '{s}' has no UTC offset, so it is ambiguous"),
                )
            } else {
                Problem::new("bad_time", format!("'{s}' is not a time in RFC 3339 form"))
            };
            Err(p.at(path).hint(format!("Give the offset, for example {EXAMPLE} or 2027-01-10T06:00:00Z.")))
        }
    }
}

/// Parse a wall-clock time in the instance's time zone (the composer's input).
pub fn parse_local(s: &str, tz: Tz, path: &str) -> Result<i64, Problem> {
    let s = s.trim();
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Ok(t.timestamp());
    }
    let naive = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S"))
        .map_err(|_| Problem::new("bad_time", format!("'{s}' is not a date and time")).at(path))?;
    match tz.from_local_datetime(&naive) {
        LocalResult::Single(t) => Ok(t.timestamp()),
        LocalResult::Ambiguous(t, _) => Ok(t.timestamp()),
        LocalResult::None => {
            Err(Problem::new("time_skipped", format!("{s} does not exist in {tz} (a clock change)"))
                .at(path)
                .hint("Pick a time an hour later."))
        }
    }
}

/// A Unix time shown in a time zone, as `YYYY-MM-DDTHH:MM` for form inputs.
pub fn to_local_input(ts: i64, tz: Tz) -> String {
    tz.timestamp_opt(ts, 0).single().map(|t| t.format("%Y-%m-%dT%H:%M").to_string()).unwrap_or_default()
}

pub fn to_local_display(ts: i64, tz: Tz) -> String {
    tz.timestamp_opt(ts, 0).single().map(|t| t.format("%a %-d %b %Y, %H:%M").to_string()).unwrap_or_default()
}

/// The source of "now", replaceable in tests.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> i64;
    fn as_any(&self) -> &dyn std::any::Any;
}

pub struct SystemClock;
impl Clock for SystemClock {
    fn now(&self) -> i64 {
        crate::now()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A clock tests move by hand.
#[derive(Default)]
pub struct ManualClock(pub std::sync::atomic::AtomicI64);
impl ManualClock {
    pub fn at(ts: i64) -> ManualClock {
        ManualClock(std::sync::atomic::AtomicI64::new(ts))
    }
    pub fn set(&self, ts: i64) {
        self.0.store(ts, std::sync::atomic::Ordering::SeqCst)
    }
    pub fn advance(&self, secs: i64) {
        self.0.fetch_add(secs, std::sync::atomic::Ordering::SeqCst);
    }
}
impl Clock for ManualClock {
    fn now(&self) -> i64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_required() {
        assert_eq!(parse_with_offset("2027-01-10T08:00:00+02:00", "at").unwrap(), 1_799_560_800);
        let p = parse_with_offset("2027-01-10T08:00:00", "at").unwrap_err();
        assert_eq!(p.code, "time_without_offset");
        assert_eq!(p.path.as_deref(), Some("at"));
        assert!(p.hint.unwrap().contains(EXAMPLE));
    }

    #[test]
    fn local_time_in_zone() {
        let kyiv: Tz = "Europe/Kyiv".parse().unwrap();
        assert_eq!(parse_local("2027-01-10T08:00", kyiv, "at").unwrap(), 1_799_560_800);
        assert_eq!(to_local_input(1_799_560_800, kyiv), "2027-01-10T08:00");
    }
}
