//! The Jakarta timestamp.

use latih_core::{jakarta_timestamp, unix_seconds};
use proptest::prelude::*;

#[test]
fn known_instants() {
    let cases = [
        (0, "1970-01-01T07:00:00+07:00"),
        (951_825_600, "2000-02-29T19:00:00+07:00"),
        (1_768_446_000, "2026-01-15T10:00:00+07:00"),
        // The new year comes to Jakarta seven hours early.
        (1_798_736_399, "2026-12-31T23:59:59+07:00"),
        (1_798_736_400, "2027-01-01T00:00:00+07:00"),
        (253_402_275_599, "9999-12-31T23:59:59+07:00"),
        (253_402_275_600, "9999-12-31T23:59:59+07:00"),
        (u64::MAX, "9999-12-31T23:59:59+07:00"),
    ];
    for (seconds, text) in cases {
        assert_eq!(jakarta_timestamp(seconds), text, "{seconds}");
    }
}

proptest! {
    #[test]
    fn unix_seconds_reads_it_back(seconds in 0..=253_402_275_599_u64) {
        let read = unix_seconds(&jakarta_timestamp(seconds));
        prop_assert_eq!(read, i64::try_from(seconds).ok());
    }
}
