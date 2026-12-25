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
pub(crate) fn format(time: Millis) -> String {
    let seconds = time.min(MAX_TIME) / 1000 + JAKARTA_SECONDS;
    let (day, rest) = (seconds / 86_400, seconds % 86_400);
    // Days to a date, with years counted from March so that the leap day is last.
    let z = day + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let date = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let (h, m, s) = (rest / 3600, rest % 3600 / 60, rest % 60);
    format!("{year:04}-{month:02}-{date:02}T{h:02}:{m:02}:{s:02}+07:00")
}

/// The instant of an ISO 8601 timestamp with an offset, not before 1970.
pub(crate) fn parse(text: &str) -> Option<Millis> {
    let seconds = u64::try_from(latih_core::unix_seconds(text)?).ok()?;
    Some(seconds.saturating_mul(1000).min(MAX_TIME))
}
