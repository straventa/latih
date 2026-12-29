//! The SNAP timestamp, parsed by hand so that no date library is needed.

/// Seconds since 1970-01-01 UTC for `YYYY-MM-DDTHH:MM:SS`, an optional
/// fraction (ignored), then `Z` or `+HH:MM` / `-HH:MM`. `None` for anything
/// else, including dates that do not exist.
pub fn unix_seconds(timestamp: &str) -> Option<i64> {
    let bytes = timestamp.as_bytes();
    let number = |from: usize, len: usize, min: i64, max: i64| {
        bytes
            .get(from..from + len)?
            .iter()
            .try_fold(0, |n, d| {
                d.is_ascii_digit()
                    .then(|| n * 10 + i64::from(d.wrapping_sub(b'0')))
            })
            .filter(|n| (min..=max).contains(n))
    };
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if separators.iter().any(|&(i, c)| bytes.get(i) != Some(&c)) {
        return None;
    }
    let year = number(0, 4, 0, 9999)?;
    let month = number(5, 2, 1, 12)?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in_month = match month {
        2 => 28 + i64::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let day = number(8, 2, 1, days_in_month)?;
    let time = number(11, 2, 0, 23)? * 3600 + number(14, 2, 0, 59)? * 60 + number(17, 2, 0, 59)?;

    let mut zone = 19;
    if bytes.get(zone) == Some(&b'.') {
        let digits = bytes[20..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 {
            return None;
        }
        zone = 20 + digits;
    }
    let offset = match bytes.get(zone..)? {
        b"Z" => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let seconds = number(zone + 1, 2, 0, 23)? * 3600 + number(zone + 4, 2, 0, 59)? * 60;
            if *sign == b'+' {
                seconds
            } else {
                -seconds
            }
        }
        _ => return None,
    };

    // Days since 1970-01-01, counting years from March so that the leap day
    // comes last.
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + time - offset)
}

/// The SNAP timestamp in Jakarta time, `2026-01-15T10:00:00+07:00`, of a
/// number of seconds since 1970-01-01 UTC. Stops at the end of the year 9999.
pub fn jakarta_timestamp(unix_seconds: u64) -> String {
    const LAST: u64 = 253_402_275_599;
    let seconds = unix_seconds.min(LAST) + 7 * 3600;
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

#[cfg(test)]
mod tests {
    use super::unix_seconds;
    use proptest::prelude::*;

    #[test]
    fn known_instants() {
        let cases = [
            ("1970-01-01T00:00:00Z", 0),
            ("1970-01-01T07:00:00+07:00", 0),
            ("1969-12-31T23:59:59Z", -1),
            ("2000-02-29T12:00:00Z", 951_825_600),
            ("2026-01-15T10:00:00+07:00", 1_768_446_000),
            ("2026-01-15T10:00:00.999+07:00", 1_768_446_000),
            ("2026-01-14T22:00:00-05:00", 1_768_446_000),
            // An offset with minutes, both ways.
            ("2026-01-15T08:30:00+05:30", 1_768_446_000),
            ("2025-12-31T23:30:00-03:30", 1_767_236_400),
        ];
        for (text, seconds) in cases {
            assert_eq!(unix_seconds(text), Some(seconds), "{text}");
        }
    }

    #[test]
    fn anything_else_is_refused() {
        for text in [
            "",
            "2026-01-15",
            "2026-01-15T10:00:00",
            "2026-01-15 10:00:00+07:00",
            "2026-01-15t10:00:00+07:00",
            "2026-01-15T10:00:00+0700",
            "2026-01-15T10:00:00+07",
            "2026-01-15T10:00:00.+07:00",
            "2026-01-15T10:00:00+07:00 ",
            "2026-01-15T10:00:00+24:00",
            "2026-01-15T10:00:00+07:60",
            "2026-13-15T10:00:00Z",
            "2026-00-15T10:00:00Z",
            "2026-01-00T10:00:00Z",
            "2026-04-31T10:00:00Z",
            "2026-02-29T10:00:00Z",
            "2100-02-29T10:00:00Z",
            "2026-01-15T24:00:00Z",
            "2026-01-15T10:60:00Z",
            "2026-01-15T10:00:60Z",
            "+026-01-15T10:00:00Z",
            "2026-01-15T10:00:0é0Z",
        ] {
            assert_eq!(unix_seconds(text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn never_panics(text in ".*", tail in ".{0,12}") {
            unix_seconds(&text);
            unix_seconds(&format!("2026-01-15T10:00:00{tail}"));
        }
    }
}
