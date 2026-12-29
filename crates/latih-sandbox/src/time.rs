//! The simulated clock is shown in Asia/Jakarta, which is always UTC+7.

use crate::Millis;

/// The last instant of the year 9999 in Jakarta. Later times are cut to this.
pub(crate) const MAX_TIME: Millis = 253_402_275_599_000;

const JAKARTA_SECONDS: u64 = 7 * 3600;

/// The Jakarta calendar day, counted from 1970-01-01.
pub(crate) fn jakarta_day(time: Millis) -> u64 {
    (time.min(MAX_TIME) / 1000 + JAKARTA_SECONDS) / 86_400
}

/// `YYYY-MM-DDTHH:MM:SS+07:00`.
pub fn format(time: Millis) -> String {
    latih_core::jakarta_timestamp(time / 1000)
}

/// The instant of an ISO 8601 timestamp with an offset, not before 1970.
pub(crate) fn parse(text: &str) -> Option<Millis> {
    let seconds = u64::try_from(latih_core::unix_seconds(text)?).ok()?;
    Some(seconds.saturating_mul(1000).min(MAX_TIME))
}
