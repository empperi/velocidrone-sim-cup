//! Typed domain identifiers and integer-millisecond race times.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Numeric pilot account identifier reported by Velocidrone telemetry (`uid`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, TS,
)]
#[serde(transparent)]
#[ts(export, export_to = "../../../web/src/generated/", type = "number")]
pub struct PilotUid(u64);

impl PilotUid {
    /// Constructs a [`PilotUid`] from a raw Velocidrone numeric `uid`.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// Returns the underlying numeric `u64` identifier.
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

/// Non-negative race or lap duration expressed in integer milliseconds.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, TS,
)]
#[serde(transparent)]
#[ts(export, export_to = "../../../web/src/generated/", type = "number")]
pub struct RaceTimeMs(u64);

impl RaceTimeMs {
    /// Constructs a [`RaceTimeMs`] value from integer milliseconds.
    pub const fn from_millis(ms: u64) -> Self {
        Self(ms)
    }

    /// Returns the underlying duration in milliseconds.
    pub const fn as_millis(self) -> u64 {
        self.0
    }

    /// Parses a Velocidrone decimal seconds string (e.g. `"166.040"`, `"42"`, `"12.5"`)
    /// into integer milliseconds without floating-point rounding drift.
    pub fn parse_seconds_str(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let (whole_str, frac_opt) = match trimmed.split_once('.') {
            Some((whole, frac)) => (whole, Some(frac)),
            None => (trimmed, None),
        };
        let whole_secs = parse_ascii_digits_u64(whole_str)?;
        let frac_ms = match frac_opt {
            Some(frac) => parse_frac_millis(frac)?,
            None => 0,
        };
        whole_secs
            .checked_mul(1_000)
            .and_then(|ms| ms.checked_add(frac_ms))
            .map(Self)
    }
}

fn parse_ascii_digits_u64(digits: &str) -> Option<u64> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn parse_frac_millis(frac: &str) -> Option<u64> {
    if frac.is_empty() || !frac.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let (acc, count) = frac
        .bytes()
        .take(3)
        .fold((0_u64, 0_u32), |(acc, count), byte| {
            let digit = u64::from(byte.saturating_sub(b'0'));
            (acc * 10 + digit, count + 1)
        });
    let scale = 10_u64.pow(3_u32.saturating_sub(count));
    Some(acc * scale)
}

/// Zero-based index of a bump-up Final (`0` = `A-Final`, `1` = `B-Final`, ..., `25` = `Z-Final`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize, TS,
)]
#[serde(transparent)]
#[ts(export, export_to = "../../../web/src/generated/", type = "number")]
pub struct FinalIndex(u8);

impl FinalIndex {
    /// Constructs a [`FinalIndex`] from a raw zero-based index (`0` = `A-Final`).
    pub const fn from_index(index: u8) -> Self {
        Self(index)
    }

    /// Constructs a [`FinalIndex`] only if `index < 26` (`'A'..='Z'`).
    pub const fn new(index: u8) -> Option<Self> {
        if index < 26 { Some(Self(index)) } else { None }
    }

    /// Returns the raw zero-based index (`0` for `A-Final`).
    pub const fn as_u8(self) -> u8 {
        self.0
    }

    /// Returns the uppercase ASCII letter (`'A'..='Z'`) for this Final, clamping out-of-range
    /// values to `'Z'`.
    pub fn letter(self) -> char {
        let clamped = self.0.min(25);
        char::from(b'A' + clamped)
    }

    /// Returns the human-readable Final label (e.g. `"A-Final"`).
    pub fn display_name(self) -> String {
        format!("{}-Final", self.letter())
    }
}
