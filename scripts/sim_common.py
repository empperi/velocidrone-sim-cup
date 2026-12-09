#!/usr/bin/env python3
"""Pure simulation core, snapshot parsing, and RFC 6455 codec shared by simulator scripts."""

from __future__ import annotations

import base64
import hashlib
import random
import struct
from dataclasses import dataclass, replace

CALLSIGNS = (
    "Vortex",
    "Kestrel",
    "Nova",
    "Pulse",
    "Apex",
    "Cipher",
    "Drift",
    "Echo",
    "Flux",
    "Helix",
    "Jolt",
    "Kite",
    "Lynx",
    "Mako",
    "Nitro",
    "Orbit",
    "Pyro",
    "Quasar",
    "Rift",
    "Spark",
    "Talon",
    "Vector",
    "Wasp",
    "Zephyr",
)

COLOURS = (
    "FFA300",
    "00D4FF",
    "FF3B6B",
    "4CE07A",
    "A87BFF",
    "FFD600",
    "FF6E40",
    "26C6DA",
)

WS_MAGIC_GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
WS_OP_TEXT = 0x1
WS_OP_BINARY = 0x2
WS_OP_CLOSE = 0x8
WS_OP_PING = 0x9
WS_OP_PONG = 0xA


@dataclass(frozen=True)
class SimPilot:
    """Simulated pilot identity and baseline lap pace."""

    name: str
    uid: int
    colour: str
    base_lap_ms: int


@dataclass
class PilotProgress:
    """Mutable per-heat telemetry snapshot serialized into `racedata` wire entries."""

    position: int
    lap: int
    gate: int
    time_ms: int
    finished: bool
    colour: str
    uid: int

    def to_wire(self) -> dict[str, object]:
        """Serialize progress into Velocidrone `racedata` JSON fields."""
        return {
            "position": str(self.position),
            "lap": str(self.lap),
            "gate": str(self.gate),
            "time": f"{self.time_ms / 1000.0:.3f}",
            "finished": "True" if self.finished else "False",
            "colour": self.colour,
            "uid": self.uid,
        }


@dataclass(frozen=True)
class CrossingEvent:
    """Single scheduled gate crossing during a simulated heat."""

    time_ms: int
    pilot: SimPilot
    lap: int
    gate: int
    finished: bool


@dataclass(frozen=True)
class SnapshotPilot:
    """Pilot identity read from `vd-cli` `/api/snapshot` Final standings."""

    name: str
    uid: int | None


@dataclass(frozen=True)
class ActiveFinalInfo:
    """Unfinished Final metadata and roster extracted from `/api/snapshot`."""

    final_index: int
    label: str
    heats_completed: int
    heats_total: int
    roster: tuple[SnapshotPilot, ...]


@dataclass(frozen=True)
class LiveSyncState:
    """Parsed `vd-cli` live phase, heat readiness, and active Final state."""

    phase: str
    heat_idle: bool
    heat_pending_commit: bool
    active_final: ActiveFinalInfo | None


@dataclass(frozen=True)
class WsFrame:
    """Decoded RFC 6455 WebSocket frame."""

    fin: bool
    opcode: int
    payload: bytes


def pilot_callsign(index: int) -> str:
    """Return a deterministic callsign for zero-based pilot `index`."""
    if index < len(CALLSIGNS):
        return CALLSIGNS[index]
    return f"Pilot{index + 1}"


def _build_pace_multipliers(count: int) -> list[float]:
    if count == 1:
        return [1.0]
    return [0.92 + (0.26 * i / (count - 1)) for i in range(count)]


def generate_pilots(count: int, lap_seconds: float, rng: random.Random) -> list[SimPilot]:
    """Generate `count` deterministic simulated pilots with spread lap paces."""
    names = [pilot_callsign(i) for i in range(count)]
    pace_multipliers = _build_pace_multipliers(count)
    rng.shuffle(pace_multipliers)
    return [
        SimPilot(
            name=name,
            uid=100001 + idx,
            colour=COLOURS[idx % len(COLOURS)],
            base_lap_ms=max(1000, round(lap_seconds * 1000.0 * pace_multipliers[idx])),
        )
        for idx, name in enumerate(names)
    ]


def chunk_pilots(pilots: list[SimPilot], group_size: int) -> list[list[SimPilot]]:
    """Partition `pilots` into fixed-size Time Trial groups."""
    return [pilots[i : i + group_size] for i in range(0, len(pilots), group_size)]


def rank_heat_snapshot(progress: dict[str, PilotProgress]) -> None:
    """Update `position` (`1`-based) on `progress` entries in place."""
    ordered = sorted(
        progress.values(),
        key=lambda p: (not p.finished, -p.lap, -p.gate, p.time_ms),
    )
    for pos, entry in enumerate(ordered, start=1):
        entry.position = pos


def _build_lap_events(
    pilot: SimPilot,
    lap: int,
    gates: int,
    lap_ms: int,
    cumulative_ms: int,
    is_final_lap: bool,
    rng: random.Random,
) -> list[CrossingEvent]:
    gate_step = lap_ms / gates
    events: list[CrossingEvent] = []
    for gate in range(1, gates + 1):
        gate_jitter = rng.randint(-35, 35) if gate < gates else 0
        crossing_ms = cumulative_ms + max(50, round(gate * gate_step) + gate_jitter)
        is_finish = is_final_lap and gate == gates
        events.append(CrossingEvent(crossing_ms, pilot, lap, gate, is_finish))
    return events


def schedule_pilot_crossings(
    pilot: SimPilot,
    laps: int,
    gates: int,
    rng: random.Random,
    *,
    dnf: bool = False,
) -> tuple[list[CrossingEvent], list[int]]:
    """Pre-compute cumulative gate crossings and completed lap durations in ms."""
    if dnf:
        stop_gate = min(4, max(1, gates - 1))
        lap_ms = max(1000, round(pilot.base_lap_ms * rng.uniform(0.975, 1.035)))
        gate_step = lap_ms / gates
        events = [
            CrossingEvent(max(50, round(gate * gate_step)), pilot, 1, gate, False)
            for gate in range(1, stop_gate + 1)
        ]
        return events, []

    events: list[CrossingEvent] = []
    lap_durations: list[int] = []
    cumulative_ms = 0
    for lap in range(1, laps + 1):
        lap_ms = max(1000, round(pilot.base_lap_ms * rng.uniform(0.975, 1.035)))
        events.extend(
            _build_lap_events(pilot, lap, gates, lap_ms, cumulative_ms, lap == laps, rng)
        )
        lap_durations.append(lap_ms)
        cumulative_ms += lap_ms
    return events, lap_durations


def build_heat_timeline(
    heat_pilots: list[SimPilot],
    laps: int,
    gates: int,
    rng: random.Random,
    *,
    dnf_pilot_name: str | None = None,
) -> tuple[list[CrossingEvent], dict[str, int], dict[str, list[int]]]:
    """Build chronological crossing timeline, finish totals, and per-pilot lap durations."""
    all_events: list[CrossingEvent] = []
    totals_ms: dict[str, int] = {}
    lap_durations: dict[str, list[int]] = {}
    for pilot in heat_pilots:
        is_dnf = dnf_pilot_name is not None and pilot.name == dnf_pilot_name
        crossings, laps_ms = schedule_pilot_crossings(pilot, laps, gates, rng, dnf=is_dnf)
        all_events.extend(crossings)
        lap_durations[pilot.name] = laps_ms
        if crossings and crossings[-1].finished:
            totals_ms[pilot.name] = crossings[-1].time_ms
    all_events.sort(key=lambda ev: (ev.time_ms, ev.pilot.name, ev.lap, ev.gate))
    return all_events, totals_ms, lap_durations


def compute_best_consecutive_ms(lap_durations_ms: list[int], window: int) -> int | None:
    """Return the minimum sum across `window` consecutive laps, or `None` if too few laps."""
    if window <= 0 or len(lap_durations_ms) < window:
        return None
    return min(
        sum(lap_durations_ms[idx : idx + window])
        for idx in range(len(lap_durations_ms) - window + 1)
    )


def _best_window_across_heats(heats: list[list[int]], window: int) -> int | None:
    candidates = [
        best
        for laps in heats
        if (best := compute_best_consecutive_ms(laps, window)) is not None
    ]
    return min(candidates) if candidates else None


def _pilot_tt_sort_key(
    pilot: SimPilot,
    tt_heat_laps: dict[str, list[list[int]]],
) -> tuple[int, int, str]:
    heats = tt_heat_laps.get(pilot.name, [])
    best_three = _best_window_across_heats(heats, 3)
    if best_three is not None:
        return (0, best_three, pilot.name)
    best_two = _best_window_across_heats(heats, 2)
    if best_two is not None:
        return (1, best_two, pilot.name)
    best_one = _best_window_across_heats(heats, 1)
    if best_one is not None:
        return (2, best_one, pilot.name)
    return (3, pilot.base_lap_ms, pilot.name)


def rank_tt_pilots(
    pilots: list[SimPilot],
    tt_heat_laps: dict[str, list[list[int]]],
) -> list[SimPilot]:
    """Order pilots by best simulated TT metric (3-lap -> 2-lap -> 1-lap -> base pace)."""
    return sorted(pilots, key=lambda pilot: _pilot_tt_sort_key(pilot, tt_heat_laps))


def compute_final_sizes(total_pilots: int, max_group_size: int) -> list[int]:
    """Mirror `vd-core` `compute_final_sizes` (remainder rule `R in [K+2, N+1]`)."""
    n = max(4, min(6, max_group_size))
    if total_pilots <= n + 1:
        return [total_pilots]
    k = n // 2
    s = n - k
    upper_finals = (total_pilots - (n + 1) + s - 1) // s
    lowest_size = total_pilots - upper_finals * s
    return [s] * upper_finals + [lowest_size]


def seed_finals_rosters(
    ranked_pilots: list[SimPilot],
    max_group_size: int,
) -> list[list[SimPilot]]:
    """Partition ranked pilots into direct-seed rosters for A-Final down to lowest Final."""
    sizes = compute_final_sizes(len(ranked_pilots), max_group_size)
    rosters: list[list[SimPilot]] = []
    offset = 0
    for size in sizes:
        rosters.append(ranked_pilots[offset : offset + size])
        offset += size
    return rosters


def _opt_int(value: object) -> int | None:
    if isinstance(value, int) and not isinstance(value, bool):
        return value
    return None


def _extract_phase(payload: dict[str, object]) -> str:
    meta = payload.get("meta")
    if not isinstance(meta, dict):
        return "unknown"
    phase = meta.get("phase")
    return phase if isinstance(phase, str) and phase else "unknown"


def _extract_heat_flags(active_heat: object) -> tuple[bool, bool]:
    if not isinstance(active_heat, dict):
        return True, False
    race_active = bool(active_heat.get("raceActive", False))
    pilots = active_heat.get("pilots")
    pilot_count = len(pilots) if isinstance(pilots, list) else 0
    countdown = active_heat.get("countdown")
    heat_idle = not race_active and pilot_count == 0 and countdown is None
    heat_pending_commit = not race_active and pilot_count > 0
    return heat_idle, heat_pending_commit


def _is_unfinished_final(node: object) -> bool:
    return isinstance(node, dict) and not bool(node.get("completed", False))


def _node_final_index(node: dict[str, object]) -> int:
    idx = _opt_int(node.get("finalIndex"))
    return idx if idx is not None else -1


def _match_preferred_final(
    unfinished: list[dict[str, object]],
    preferred_index: object,
) -> dict[str, object] | None:
    pref = _opt_int(preferred_index)
    if pref is None:
        return None
    return next((node for node in unfinished if _node_final_index(node) == pref), None)


def _select_active_final_node(
    finals: object,
    preferred_index: object,
) -> dict[str, object] | None:
    if not isinstance(finals, list):
        return None
    unfinished = [node for node in finals if _is_unfinished_final(node)]
    if not unfinished:
        return None
    matched = _match_preferred_final(unfinished, preferred_index)
    return matched if matched is not None else max(unfinished, key=_node_final_index)


def _parse_single_standing(item: object) -> SnapshotPilot | None:
    if not isinstance(item, dict):
        return None
    name = item.get("pilotName")
    if not isinstance(name, str) or not name:
        return None
    return SnapshotPilot(name=name, uid=_opt_int(item.get("uid")))


def _parse_roster(standings: object) -> tuple[SnapshotPilot, ...]:
    if not isinstance(standings, list):
        return ()
    parsed = [_parse_single_standing(item) for item in standings]
    return tuple(entry for entry in parsed if entry is not None)


def _extract_active_final(
    payload: dict[str, object],
    phase: str,
    active_heat: object,
) -> ActiveFinalInfo | None:
    if phase != "finalsRunning":
        return None
    bracket = payload.get("bracket")
    if not isinstance(bracket, dict):
        return None
    preferred = active_heat.get("finalIndex") if isinstance(active_heat, dict) else None
    node = _select_active_final_node(bracket.get("finals"), preferred)
    if node is None:
        return None
    final_index = _node_final_index(node)
    raw_label = node.get("label")
    label = raw_label if isinstance(raw_label, str) and raw_label else f"Final-{final_index}"
    heats_completed = _opt_int(node.get("heatsCompleted")) or 0
    heats_total = _opt_int(node.get("heatsTotal")) or 0
    roster = _parse_roster(node.get("standings"))
    return ActiveFinalInfo(
        final_index=final_index,
        label=label,
        heats_completed=heats_completed,
        heats_total=heats_total,
        roster=roster,
    )


def parse_live_snapshot(payload: dict[str, object]) -> LiveSyncState:
    """Parse `GET /api/snapshot` JSON into a typed `LiveSyncState`."""
    phase = _extract_phase(payload)
    active_heat = payload.get("activeHeat")
    heat_idle, heat_pending_commit = _extract_heat_flags(active_heat)
    active_final = _extract_active_final(payload, phase, active_heat)
    return LiveSyncState(
        phase=phase,
        heat_idle=heat_idle,
        heat_pending_commit=heat_pending_commit,
        active_final=active_final,
    )


def _resolve_single_pilot(
    snap: SnapshotPilot,
    by_uid: dict[int, SimPilot],
    by_name: dict[str, SimPilot],
    index: int,
    default_lap_ms: int,
) -> SimPilot:
    if snap.uid is not None and snap.uid in by_uid:
        return replace(by_uid[snap.uid], name=snap.name)
    matched = by_name.get(snap.name.lower())
    if matched is not None:
        resolved_uid = snap.uid if snap.uid is not None else matched.uid
        return replace(matched, name=snap.name, uid=resolved_uid)
    return SimPilot(
        name=snap.name,
        uid=snap.uid if snap.uid is not None else 200001 + index,
        colour=COLOURS[index % len(COLOURS)],
        base_lap_ms=default_lap_ms,
    )


def resolve_heat_roster(
    snapshot_roster: tuple[SnapshotPilot, ...],
    known_pilots: list[SimPilot],
    default_lap_seconds: float,
) -> list[SimPilot]:
    """Resolve snapshot roster entries to `SimPilot` profiles, preserving pace and UIDs."""
    by_uid = {pilot.uid: pilot for pilot in known_pilots}
    by_name = {pilot.name.lower(): pilot for pilot in known_pilots}
    default_lap_ms = max(1000, round(default_lap_seconds * 1000.0))
    return [
        _resolve_single_pilot(snap, by_uid, by_name, idx, default_lap_ms)
        for idx, snap in enumerate(snapshot_roster)
    ]


def apply_mismatch_fault(
    roster: list[SimPilot],
    all_pilots: list[SimPilot],
    default_lap_seconds: float,
) -> list[SimPilot]:
    """Swap the last pilot in `roster` for an unexpected pilot to trigger RosterMismatch."""
    if not roster:
        return roster
    roster_names = {pilot.name.lower() for pilot in roster}
    roster_uids = {pilot.uid for pilot in roster}
    outsider = next(
        (
            p
            for p in all_pilots
            if p.name.lower() not in roster_names and p.uid not in roster_uids
        ),
        None,
    )
    if outsider is None:
        outsider = SimPilot(
            name="Intruder99",
            uid=999001,
            colour="FF00FF",
            base_lap_ms=max(1000, round(default_lap_seconds * 1000.0)),
        )
    return [*roster[:-1], outsider]


def parse_ws_upgrade_key(raw_headers: bytes) -> str | None:
    """Extract the `Sec-WebSocket-Key` header value from raw HTTP upgrade headers."""
    text = raw_headers.decode("latin-1", errors="replace")
    lines = text.split("\r\n")
    return next(
        (
            line.split(":", 1)[1].strip()
            for line in lines
            if ":" in line and line.split(":", 1)[0].strip().lower() == "sec-websocket-key"
        ),
        None,
    ) or None


def compute_ws_accept_key(client_key: str) -> str:
    """Compute the RFC 6455 `Sec-WebSocket-Accept` digest for `client_key`."""
    digest = hashlib.sha1((client_key.strip() + WS_MAGIC_GUID).encode("ascii")).digest()
    return base64.b64encode(digest).decode("ascii")


def build_ws_handshake_response(client_key: str) -> bytes:
    """Build an HTTP 101 Switching Protocols response for an RFC 6455 handshake."""
    accept = compute_ws_accept_key(client_key)
    response = (
        "HTTP/1.1 101 Switching Protocols\r\n"
        "Upgrade: websocket\r\n"
        "Connection: Upgrade\r\n"
        f"Sec-WebSocket-Accept: {accept}\r\n"
        "\r\n"
    )
    return response.encode("ascii")


def encode_ws_frame(payload: bytes, opcode: int = WS_OP_BINARY) -> bytes:
    """Encode an unmasked server-to-client RFC 6455 WebSocket frame."""
    length = len(payload)
    first_byte = 0x80 | (opcode & 0x0F)
    if length < 126:
        header = struct.pack("!BB", first_byte, length)
    elif length <= 0xFFFF:
        header = struct.pack("!BBH", first_byte, 126, length)
    else:
        header = struct.pack("!BBQ", first_byte, 127, length)
    return header + payload


def _decode_payload_length(data: bytes, length_code: int) -> tuple[int, int] | None:
    if length_code < 126:
        return length_code, 2
    if length_code == 126:
        if len(data) < 4:
            return None
        return struct.unpack("!H", data[2:4])[0], 4
    if len(data) < 10:
        return None
    return struct.unpack("!Q", data[2:10])[0], 10


def _unmask_payload(raw_payload: bytes, mask_key: bytes | None) -> bytes:
    if mask_key is None:
        return raw_payload
    return bytes(byte ^ mask_key[idx % 4] for idx, byte in enumerate(raw_payload))


def decode_ws_frame(data: bytes) -> tuple[WsFrame, int] | None:
    """Decode one RFC 6455 frame from `data`, returning `(frame, bytes_consumed)` or `None`."""
    if len(data) < 2:
        return None
    first, second = data[0], data[1]
    length_info = _decode_payload_length(data, second & 0x7F)
    if length_info is None:
        return None
    payload_len, offset = length_info
    masked = bool(second & 0x80)
    mask_len = 4 if masked else 0
    total_len = offset + mask_len + payload_len
    if len(data) < total_len:
        return None
    mask_key = data[offset : offset + 4] if masked else None
    raw_payload = data[offset + mask_len : total_len]
    frame = WsFrame(
        fin=bool(first & 0x80),
        opcode=first & 0x0F,
        payload=_unmask_payload(raw_payload, mask_key),
    )
    return frame, total_len


def build_session_payload(track_name: str, laps: int) -> dict[str, object]:
    """Build the initial Velocidrone `session` WebSocket payload."""
    return {
        "session": {
            "playerName": "RaceDirector",
            "sessionName": "SimCup",
            "sceneryTitle": "Football Stadium",
            "trackName": track_name,
            "raceLength": str(laps),
            "RaceMode": "Single Class",
            "quadType": "AUTO",
            "quadSize": "5inch",
        }
    }


def build_race_type_payload(laps: int) -> dict[str, object]:
    """Build the Velocidrone `racetype` WebSocket payload."""
    return {
        "racetype": {
            "raceMode": "THREE_LAP_SINGLE_CLASS",
            "raceFormat": "NORMAL",
            "raceLaps": str(laps),
        }
    }
