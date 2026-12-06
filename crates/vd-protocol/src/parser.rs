//! Defensive, pure parser for Velocidrone `WebSocket` JSON telemetry payloads.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use vd_types::{
    PilotTelemetry, PilotUid, RaceAction, RaceTimeMs, RaceTypeInfo, SessionInfo, VelocidroneEvent,
};

use crate::envelope::CaptureEvent;

/// Parses a raw Velocidrone `WebSocket` JSON text payload into a [`VelocidroneEvent`].
///
/// Unrecognized keys, malformed JSON, or unexpected field types fall back defensively
/// to [`VelocidroneEvent::Unknown`] while preserving `raw`.
pub fn parse_velocidrone_json(raw: &str) -> VelocidroneEvent {
    let Ok(Value::Object(root)) = serde_json::from_str::<Value>(raw) else {
        return VelocidroneEvent::Unknown {
            raw: raw.to_owned(),
        };
    };
    dispatch_root_object(&root).unwrap_or_else(|| VelocidroneEvent::Unknown {
        raw: raw.to_owned(),
    })
}

/// Extracts and parses a [`VelocidroneEvent`] from a [`CaptureEvent`] frame.
///
/// Returns `None` for non-frame lifecycle events (`SessionStarted`, `Connected`,
/// `Marker`, `Disconnected`, `SessionEnded`). Both `WsText` and `WsBinary` UTF-8
/// payloads are parsed into [`VelocidroneEvent`], falling back to
/// [`VelocidroneEvent::Unknown`] for non-UTF-8 or invalid binary payloads.
pub fn parse_capture_event(event: &CaptureEvent) -> Option<VelocidroneEvent> {
    match event {
        CaptureEvent::WsText { raw } => Some(parse_velocidrone_json(raw)),
        CaptureEvent::WsBinary { base64 } => Some(parse_binary_frame(event, base64)),
        CaptureEvent::SessionStarted { .. }
        | CaptureEvent::Connected { .. }
        | CaptureEvent::Marker { .. }
        | CaptureEvent::Disconnected { .. }
        | CaptureEvent::SessionEnded { .. } => None,
    }
}

fn parse_binary_frame(event: &CaptureEvent, raw_base64: &str) -> VelocidroneEvent {
    let Ok(Some(bytes)) = event.decode_bytes() else {
        return VelocidroneEvent::Unknown {
            raw: raw_base64.to_owned(),
        };
    };
    match std::str::from_utf8(&bytes) {
        Ok(text) => parse_velocidrone_json(text),
        Err(_) => VelocidroneEvent::Unknown {
            raw: format!("<non-utf8 {} bytes>", bytes.len()),
        },
    }
}

fn dispatch_root_object(root: &Map<String, Value>) -> Option<VelocidroneEvent> {
    if let Some(val) = root.get("session") {
        return parse_session_value(val).map(VelocidroneEvent::Session);
    }
    if let Some(val) = root.get("racetype") {
        return parse_race_type_value(val).map(VelocidroneEvent::RaceType);
    }
    if let Some(val) = root.get("racestatus") {
        return parse_race_status_value(val).map(VelocidroneEvent::RaceStatus);
    }
    if let Some(val) = root.get("countdown") {
        return parse_countdown_value(val);
    }
    if let Some(val) = root.get("FinishGate") {
        return parse_finish_gate_value(val);
    }
    if let Some(val) = root.get("spectatorChange") {
        return parse_spectator_change_value(val);
    }
    if let Some(val) = root.get("racedata") {
        return parse_race_data_value(val);
    }
    None
}

fn parse_session_value(val: &Value) -> Option<SessionInfo> {
    let obj = val.as_object()?;
    if obj.is_empty() {
        return None;
    }
    let track_name = opt_string_field(obj, "trackName")?.replace('+', " ");
    Some(SessionInfo {
        player_name: opt_string_field(obj, "playerName")?,
        session_name: opt_string_field(obj, "sessionName")?,
        scenery_title: opt_string_field(obj, "sceneryTitle")?,
        track_name,
        race_length: opt_string_field(obj, "raceLength")?,
        race_mode: opt_string_field(obj, "RaceMode")?,
        quad_type: opt_string_field(obj, "quadType")?,
        quad_size: opt_string_field(obj, "quadSize")?,
    })
}

fn parse_race_type_value(val: &Value) -> Option<RaceTypeInfo> {
    let obj = val.as_object()?;
    Some(RaceTypeInfo {
        race_mode: opt_string_field(obj, "raceMode")?,
        race_format: opt_string_field(obj, "raceFormat")?,
        race_laps: req_u32_field(obj, "raceLaps")?,
    })
}

fn parse_race_status_value(val: &Value) -> Option<RaceAction> {
    let obj = val.as_object()?;
    let action = req_str_field(obj, "raceAction")?;
    Some(match action {
        "start" => RaceAction::Start,
        "abort" => RaceAction::Abort,
        "race finished" => RaceAction::RaceFinished,
        other => RaceAction::Unknown(other.to_owned()),
    })
}

fn parse_countdown_value(val: &Value) -> Option<VelocidroneEvent> {
    let obj = val.as_object()?;
    let count_value = req_u32_field(obj, "countValue")?;
    Some(VelocidroneEvent::Countdown { count_value })
}

fn parse_finish_gate_value(val: &Value) -> Option<VelocidroneEvent> {
    let obj = val.as_object()?;
    let start_finish_gate = req_bool_field(obj, "StartFinishGate")?;
    Some(VelocidroneEvent::FinishGate { start_finish_gate })
}

fn parse_spectator_change_value(val: &Value) -> Option<VelocidroneEvent> {
    val.as_str().map(|name| VelocidroneEvent::SpectatorChange {
        pilot_name: name.to_owned(),
    })
}

fn parse_race_data_value(val: &Value) -> Option<VelocidroneEvent> {
    let obj = val.as_object()?;
    let pilots: BTreeMap<String, PilotTelemetry> = obj
        .iter()
        .filter_map(|(name, pilot_val)| {
            parse_pilot_telemetry(pilot_val).map(|telemetry| (name.clone(), telemetry))
        })
        .collect();
    if !obj.is_empty() && pilots.is_empty() {
        return None;
    }
    Some(VelocidroneEvent::RaceData { pilots })
}

fn parse_pilot_telemetry(val: &Value) -> Option<PilotTelemetry> {
    let obj = val.as_object()?;
    let time_str = req_str_field(obj, "time")?;
    let time_ms = RaceTimeMs::parse_seconds_str(time_str)?;
    let uid = PilotUid::from_raw(req_u64_field(obj, "uid")?);
    Some(PilotTelemetry {
        position: req_u32_field(obj, "position")?,
        lap: req_u32_field(obj, "lap")?,
        gate: req_u32_field(obj, "gate")?,
        time_ms,
        finished: req_bool_field(obj, "finished")?,
        colour: opt_string_field(obj, "colour")?,
        uid,
    })
}

fn opt_string_field(obj: &Map<String, Value>, key: &str) -> Option<String> {
    match obj.get(key) {
        None | Some(Value::Null) => Some(String::new()),
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => None,
    }
}

fn req_str_field<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    obj.get(key).and_then(Value::as_str)
}

fn req_u32_field(obj: &Map<String, Value>, key: &str) -> Option<u32> {
    obj.get(key).and_then(parse_u32_value)
}

fn req_u64_field(obj: &Map<String, Value>, key: &str) -> Option<u64> {
    obj.get(key).and_then(parse_u64_value)
}

fn req_bool_field(obj: &Map<String, Value>, key: &str) -> Option<bool> {
    obj.get(key).and_then(parse_bool_value)
}

fn parse_u32_value(value: &Value) -> Option<u32> {
    parse_u64_value(value).and_then(|num| u32::try_from(num).ok())
}

fn parse_u64_value(value: &Value) -> Option<u64> {
    match value {
        Value::Number(num) => num.as_u64(),
        Value::String(text) => text.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn parse_bool_value(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(flag) => Some(*flag),
        Value::String(text) => parse_bool_str(text),
        _ => None,
    }
}

fn parse_bool_str(raw: &str) -> Option<bool> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("true") {
        return Some(true);
    }
    if trimmed.eq_ignore_ascii_case("false") {
        return Some(false);
    }
    None
}
