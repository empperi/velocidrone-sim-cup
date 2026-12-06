//! Deterministic replay speed calculation and async record pacing stream.

use std::collections::VecDeque;
use std::time::Duration;

use vd_types::time::ElapsedMicros;

use crate::envelope::CaptureRecord;
use crate::error::ProtocolError;

/// Playback speed multiplier applied when replaying captured sessions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ReplaySpeed {
    /// Emit all records immediately with zero inter-record delay.
    Instant,
    /// Scale captured inter-record intervals by `1.0 / factor` (e.g., `2.0` is 2x faster).
    Factor(f64),
}

impl ReplaySpeed {
    /// Validates and constructs a [`ReplaySpeed::Factor`] from a finite positive multiplier.
    pub fn from_factor(factor: f64) -> Result<Self, ProtocolError> {
        if !factor.is_finite() || factor <= 0.0 {
            return Err(ProtocolError::InvalidReplaySpeed(factor));
        }
        Ok(Self::Factor(factor))
    }
}

/// Computes the scaled delay between `prev` and `next` elapsed timestamps.
pub fn compute_replay_delay(
    prev: ElapsedMicros,
    next: ElapsedMicros,
    speed: ReplaySpeed,
) -> Duration {
    let delta_micros = next.as_micros().saturating_sub(prev.as_micros());
    if delta_micros == 0 {
        return Duration::ZERO;
    }
    match speed {
        ReplaySpeed::Instant => Duration::ZERO,
        ReplaySpeed::Factor(factor) => scale_duration(delta_micros, factor),
    }
}

fn scale_duration(delta_micros: u64, factor: f64) -> Duration {
    if !factor.is_finite() || factor <= 0.0 {
        return Duration::ZERO;
    }
    let base = Duration::from_micros(delta_micros);
    if (factor - 1.0).abs() <= f64::EPSILON {
        return base;
    }
    Duration::try_from_secs_f64(base.as_secs_f64() / factor).unwrap_or(Duration::MAX)
}

/// Async stream that yields [`CaptureRecord`] values paced by [`ReplaySpeed`].
#[derive(Debug, Clone)]
pub struct ReplayStream {
    records: VecDeque<CaptureRecord>,
    speed: ReplaySpeed,
    prev_elapsed: Option<ElapsedMicros>,
}

impl ReplayStream {
    /// Creates a [`ReplayStream`] over `records` paced according to `speed`.
    pub fn new(records: impl Into<VecDeque<CaptureRecord>>, speed: ReplaySpeed) -> Self {
        Self {
            records: records.into(),
            speed,
            prev_elapsed: None,
        }
    }

    /// Returns the configured [`ReplaySpeed`].
    pub const fn speed(&self) -> ReplaySpeed {
        self.speed
    }

    /// Returns the number of remaining unconsumed records.
    pub fn remaining(&self) -> usize {
        self.records.len()
    }

    /// Sleeps for the computed inter-record interval and yields the next [`CaptureRecord`].
    pub async fn next_record(&mut self) -> Option<CaptureRecord> {
        let record = self.records.pop_front()?;
        let delay = self.prev_elapsed.map_or(Duration::ZERO, |prev| {
            compute_replay_delay(prev, record.elapsed_us, self.speed)
        });
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        self.prev_elapsed = Some(record.elapsed_us);
        Some(record)
    }
}
