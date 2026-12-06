#![allow(missing_docs, clippy::indexing_slicing)]

use std::time::Duration;

use vd_types::time::{Clock, ElapsedMicros, FakeClock, SystemClock, UnixMicros};

#[test]
fn unix_micros_transparent_json_roundtrip() {
    let ts = UnixMicros::from_micros(1_796_556_000_123_456);
    let json = serde_json::to_string(&ts).unwrap();
    assert_eq!(json, "1796556000123456");

    let decoded: UnixMicros = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, ts);
    assert_eq!(decoded.as_micros(), 1_796_556_000_123_456);
}

#[test]
fn elapsed_micros_transparent_json_and_duration() {
    let elapsed = ElapsedMicros::from_micros(250_000);
    let json = serde_json::to_string(&elapsed).unwrap();
    assert_eq!(json, "250000");

    let decoded: ElapsedMicros = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, elapsed);
    assert_eq!(decoded.as_micros(), 250_000);
    assert_eq!(decoded.as_duration(), Duration::from_millis(250));
}

#[test]
fn elapsed_since_computes_delta_and_saturates_when_earlier() {
    let start = UnixMicros::from_micros(1_000_000);
    let later = UnixMicros::from_micros(1_250_500);
    assert_eq!(
        later.elapsed_since(start),
        ElapsedMicros::from_micros(250_500)
    );
    assert_eq!(start.elapsed_since(later), ElapsedMicros::from_micros(0));
}

#[test]
fn unix_micros_duration_addition_helpers() {
    let base = UnixMicros::from_micros(1_000);
    assert_eq!(
        base.checked_add_duration(Duration::from_micros(500)),
        Some(UnixMicros::from_micros(1_500))
    );
    assert_eq!(
        base.saturating_add(Duration::from_micros(500)),
        UnixMicros::from_micros(1_500)
    );

    let near_max = UnixMicros::from_micros(u64::MAX - 10);
    assert_eq!(
        near_max.checked_add_duration(Duration::from_micros(20)),
        None
    );
    assert_eq!(
        near_max.saturating_add(Duration::from_micros(20)),
        UnixMicros::from_micros(u64::MAX)
    );
}

#[test]
fn fake_clock_tracks_set_and_advance() {
    let clock = FakeClock::new(UnixMicros::from_micros(10_000));
    assert_eq!(clock.now(), UnixMicros::from_micros(10_000));

    clock.advance(Duration::from_millis(42));
    assert_eq!(clock.now(), UnixMicros::from_micros(52_000));

    clock.set(UnixMicros::from_micros(999_999));
    assert_eq!(clock.now(), UnixMicros::from_micros(999_999));
}

#[test]
fn system_clock_returns_post_2025_timestamp() {
    let clock = SystemClock;
    let now = clock.now();
    // 2025-01-01T00:00:00Z in microseconds.
    assert!(now.as_micros() > 1_735_689_600_000_000);
}
