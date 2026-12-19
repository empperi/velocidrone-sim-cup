//! Typed timestamps, elapsed durations, and injectable clock abstractions.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Microseconds elapsed since the Unix epoch (`1970-01-01T00:00:00Z`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, TS,
)]
#[serde(transparent)]
#[ts(export, export_to = "../../../web/src/generated/", type = "number")]
pub struct UnixMicros(u64);

impl UnixMicros {
    /// Constructs a [`UnixMicros`] timestamp from raw microseconds since `UNIX_EPOCH`.
    pub const fn from_micros(micros: u64) -> Self {
        Self(micros)
    }

    /// Returns the raw microsecond count since `UNIX_EPOCH`.
    pub const fn as_micros(self) -> u64 {
        self.0
    }

    /// Returns the elapsed duration since `start`, saturating at zero if `self < start`.
    pub const fn elapsed_since(self, start: Self) -> ElapsedMicros {
        ElapsedMicros::from_micros(self.0.saturating_sub(start.0))
    }

    /// Adds `duration` to this timestamp, returning `None` on `u64` overflow.
    pub fn checked_add_duration(self, duration: Duration) -> Option<Self> {
        u64::try_from(duration.as_micros())
            .ok()
            .and_then(|delta| self.0.checked_add(delta))
            .map(Self)
    }

    /// Adds `duration` to this timestamp, saturating at `u64::MAX` on overflow.
    #[must_use]
    pub fn saturating_add(self, duration: Duration) -> Self {
        let delta = duration_to_micros_saturating(duration);
        Self(self.0.saturating_add(delta))
    }
}

/// Non-negative elapsed duration expressed in microseconds.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, TS,
)]
#[serde(transparent)]
#[ts(export, export_to = "../../../web/src/generated/", type = "number")]
pub struct ElapsedMicros(u64);

impl ElapsedMicros {
    /// Constructs an [`ElapsedMicros`] value from raw microseconds.
    pub const fn from_micros(micros: u64) -> Self {
        Self(micros)
    }

    /// Returns the raw elapsed microsecond count.
    pub const fn as_micros(self) -> u64 {
        self.0
    }

    /// Converts this microsecond count into a [`Duration`].
    pub const fn as_duration(self) -> Duration {
        Duration::from_micros(self.0)
    }
}

/// Source of current wall-clock timestamps as [`UnixMicros`].
pub trait Clock: Send + Sync {
    /// Samples the current timestamp from this clock.
    fn now(&self) -> UnixMicros;
}

/// Production [`Clock`] backed by [`SystemTime::now`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    #[expect(
        clippy::disallowed_methods,
        reason = "SystemClock is the sole wall-clock implementation"
    )]
    fn now(&self) -> UnixMicros {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        UnixMicros::from_micros(duration_to_micros_saturating(since_epoch))
    }
}

/// Deterministic, thread-safe [`Clock`] for tests and offline simulations.
#[derive(Debug)]
pub struct FakeClock {
    now_micros: AtomicU64,
}

impl FakeClock {
    /// Creates a [`FakeClock`] initialized to `initial`.
    pub const fn new(initial: UnixMicros) -> Self {
        Self {
            now_micros: AtomicU64::new(initial.as_micros()),
        }
    }

    /// Sets the current clock value to `ts`.
    pub fn set(&self, ts: UnixMicros) {
        self.now_micros.store(ts.as_micros(), Ordering::SeqCst);
    }

    /// Advances the clock forward by `delta`, saturating at `u64::MAX`.
    pub fn advance(&self, delta: Duration) {
        let delta_micros = duration_to_micros_saturating(delta);
        let mut current = self.now_micros.load(Ordering::SeqCst);
        while let Err(observed) = self.now_micros.compare_exchange_weak(
            current,
            current.saturating_add(delta_micros),
            Ordering::SeqCst,
            Ordering::SeqCst,
        ) {
            current = observed;
        }
    }
}

impl Clock for FakeClock {
    fn now(&self) -> UnixMicros {
        UnixMicros::from_micros(self.now_micros.load(Ordering::SeqCst))
    }
}

fn duration_to_micros_saturating(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}
