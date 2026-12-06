//! Pure rolling-window frame rate evaluator for detecting accidental IMU telemetry.

use std::collections::VecDeque;
use std::time::Duration;

use vd_types::time::UnixMicros;

/// Configuration thresholds for high-rate `WebSocket` frame warnings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RateMonitorConfig {
    /// Rolling lookback window over which the average frame rate is measured.
    pub window: Duration,
    /// Threshold in hertz (`msg/sec`) above which a warning is triggered.
    pub threshold_hz: f64,
    /// Minimum cooldown duration between consecutive warnings.
    pub cooldown: Duration,
}

impl Default for RateMonitorConfig {
    fn default() -> Self {
        Self {
            window: Duration::from_secs(2),
            threshold_hz: 25.0,
            cooldown: Duration::from_secs(30),
        }
    }
}

/// Immutable rolling timestamp window used by [`evaluate_frame_rate`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RateWindow {
    timestamps: VecDeque<UnixMicros>,
    last_warning_at: Option<UnixMicros>,
}

impl RateWindow {
    /// Returns the number of frame timestamps currently retained inside the window.
    pub fn len(&self) -> usize {
        self.timestamps.len()
    }

    /// Returns `true` if no frame timestamps are currently retained inside the window.
    pub fn is_empty(&self) -> bool {
        self.timestamps.is_empty()
    }

    /// Returns the timestamp of the most recent emitted warning, if any.
    pub const fn last_warning_at(&self) -> Option<UnixMicros> {
        self.last_warning_at
    }
}

/// Evaluates whether a frame arriving at `frame_ts` pushes the sustained rate over threshold.
///
/// Returns the updated [`RateWindow`] alongside `Some(measured_hz)` when `measured_hz` exceeds
/// `config.threshold_hz` and `config.cooldown` has elapsed since the previous warning.
pub fn evaluate_frame_rate(
    window: &RateWindow,
    config: RateMonitorConfig,
    frame_ts: UnixMicros,
) -> (RateWindow, Option<f64>) {
    let mut timestamps: VecDeque<UnixMicros> = window
        .timestamps
        .iter()
        .copied()
        .filter(|&ts| frame_ts.elapsed_since(ts).as_duration() <= config.window)
        .collect();
    timestamps.push_back(frame_ts);

    let window_secs = config.window.as_secs_f64();
    if window_secs <= 0.0 {
        return (
            RateWindow {
                timestamps,
                last_warning_at: window.last_warning_at,
            },
            None,
        );
    }

    let count_f64 = u32::try_from(timestamps.len()).map_or(f64::MAX, f64::from);
    let measured_hz = count_f64 / window_secs;
    let cooldown_elapsed = window
        .last_warning_at
        .is_none_or(|prev| frame_ts.elapsed_since(prev).as_duration() >= config.cooldown);

    if measured_hz > config.threshold_hz && cooldown_elapsed {
        return (
            RateWindow {
                timestamps,
                last_warning_at: Some(frame_ts),
            },
            Some(measured_hz),
        );
    }

    (
        RateWindow {
            timestamps,
            last_warning_at: window.last_warning_at,
        },
        None,
    )
}
