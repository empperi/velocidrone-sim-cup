#!/usr/bin/env python3
"""Generate synthetic Velocidrone .jsonl captures for Time Trials and Finals testing."""

from __future__ import annotations

import argparse
import base64
import heapq
import json
import random
import time
from dataclasses import dataclass
from pathlib import Path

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


@dataclass(frozen=True)
class SimPilot:
    name: str
    uid: int
    colour: str
    base_lap_ms: int


@dataclass
class PilotProgress:
    position: int
    lap: int
    gate: int
    time_ms: int
    finished: bool
    colour: str
    uid: int

    def to_wire(self) -> dict[str, object]:
        return {
            "position": str(self.position),
            "lap": str(self.lap),
            "gate": str(self.gate),
            "time": f"{self.time_ms / 1000.0:.3f}",
            "finished": "True" if self.finished else "False",
            "colour": self.colour,
            "uid": self.uid,
        }


class CaptureStreamBuilder:
    """Builds .jsonl capture lines with monotonic sequence numbers and timestamps."""

    def __init__(self, start_ts_us: int) -> None:
        self._start_ts_us = start_ts_us
        self._now_us = start_ts_us
        self._seq = 0
        self._ws_frames = 0
        self._lines: list[str] = []

    @property
    def now_us(self) -> int:
        return self._now_us

    @property
    def ws_frames(self) -> int:
        return self._ws_frames

    @property
    def lines(self) -> list[str]:
        return self._lines

    def advance_ms(self, millis: int) -> None:
        self._now_us += max(0, millis) * 1000

    def emit_event(self, event: dict[str, object]) -> None:
        record = {
            "v": 1,
            "seq": self._seq,
            "ts_unix_us": self._now_us,
            "elapsed_us": self._now_us - self._start_ts_us,
            "event": event,
        }
        self._lines.append(json.dumps(record, separators=(",", ":")))
        self._seq += 1

    def emit_ws(self, payload: dict[str, object]) -> None:
        raw = json.dumps(payload, separators=(",", ":")).encode("utf-8")
        encoded = base64.b64encode(raw).decode("ascii")
        self.emit_event({"kind": "ws_binary", "base64": encoded})
        self._ws_frames += 1


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Generate Velocidrone WebSocket .jsonl captures for Cup testing.",
    )
    parser.add_argument(
        "-l",
        "--lap-seconds",
        type=float,
        required=True,
        help="Expected single lap duration in seconds (e.g. 16.5).",
    )
    parser.add_argument(
        "-p",
        "--pilots",
        type=int,
        required=True,
        help="Total race participant count (>= 1).",
    )
    parser.add_argument(
        "-t",
        "--track",
        type=str,
        required=True,
        help="Track name recorded in the session frame.",
    )
    parser.add_argument(
        "-o",
        "--output",
        type=str,
        default=None,
        help="Output .jsonl path (default: captures/sim_<pilots>p.jsonl).",
    )
    parser.add_argument(
        "-g",
        "--group-size",
        type=int,
        default=4,
        help="Max pilots per Time Trial heat / Final group (default: 4).",
    )
    parser.add_argument(
        "--tt-rounds",
        type=int,
        default=2,
        help="Time Trial heats per pilot group (default: 2).",
    )
    parser.add_argument(
        "--laps",
        type=int,
        default=3,
        help="Laps per heat (default: 3).",
    )
    parser.add_argument(
        "--gates",
        type=int,
        default=12,
        help="Gates per lap (default: 12).",
    )
    parser.add_argument(
        "--pause-seconds",
        type=float,
        default=4.0,
        help="Idle pause between heats in seconds (default: 4.0).",
    )
    parser.add_argument(
        "--include-finals",
        action="store_true",
        help="Also emit simulated Bump-Up Finals heats after Time Trials.",
    )
    parser.add_argument(
        "--seed",
        type=int,
        default=42,
        help="RNG seed for deterministic pilot skill spread and lap jitter (default: 42).",
    )
    return parser.parse_args()


def validate_args(args: argparse.Namespace) -> None:
    if args.lap_seconds <= 1.0:
        raise SystemExit("--lap-seconds must be > 1.0")
    if args.pilots < 1:
        raise SystemExit("--pilots must be >= 1")
    if args.group_size < 1 or args.group_size > 8:
        raise SystemExit("--group-size must be in 1..=8")
    if args.tt_rounds < 1:
        raise SystemExit("--tt-rounds must be >= 1")
    if args.laps < 1:
        raise SystemExit("--laps must be >= 1")
    if args.gates < 2:
        raise SystemExit("--gates must be >= 2")


def pilot_callsign(index: int) -> str:
    if index < len(CALLSIGNS):
        return CALLSIGNS[index]
    return f"Pilot{index + 1}"


def generate_pilots(count: int, lap_seconds: float, rng: random.Random) -> list[SimPilot]:
    names = [pilot_callsign(i) for i in range(count)]
    pace_multipliers = _build_pace_multipliers(count)
    rng.shuffle(pace_multipliers)
    pilots: list[SimPilot] = []
    for idx, name in enumerate(names):
        base_lap_ms = max(1000, round(lap_seconds * 1000.0 * pace_multipliers[idx]))
        pilots.append(
            SimPilot(
                name=name,
                uid=100001 + idx,
                colour=COLOURS[idx % len(COLOURS)],
                base_lap_ms=base_lap_ms,
            )
        )
    return pilots


def _build_pace_multipliers(count: int) -> list[float]:
    if count == 1:
        return [1.0]
    return [0.92 + (0.26 * i / (count - 1)) for i in range(count)]


def chunk_pilots(pilots: list[SimPilot], group_size: int) -> list[list[SimPilot]]:
    return [pilots[i : i + group_size] for i in range(0, len(pilots), group_size)]


def rank_heat_snapshot(progress: dict[str, PilotProgress]) -> None:
    ordered = sorted(
        progress.values(),
        key=lambda p: (not p.finished, -p.lap, -p.gate, p.time_ms),
    )
    for pos, entry in enumerate(ordered, start=1):
        entry.position = pos


def schedule_pilot_crossings(
    pilot: SimPilot,
    laps: int,
    gates: int,
    rng: random.Random,
) -> list[tuple[int, SimPilot, int, int, bool]]:
    """Pre-computes cumulative gate crossings (time_ms, pilot, lap, gate, finished)."""
    events: list[tuple[int, SimPilot, int, int, bool]] = []
    cumulative_ms = 0
    for lap in range(1, laps + 1):
        jitter = rng.uniform(0.975, 1.035)
        lap_ms = max(1000, round(pilot.base_lap_ms * jitter))
        gate_step = lap_ms / gates
        for gate in range(1, gates + 1):
            gate_jitter = rng.randint(-35, 35) if gate < gates else 0
            crossing_ms = cumulative_ms + max(50, round(gate * gate_step) + gate_jitter)
            is_finish = lap == laps and gate == gates
            events.append((crossing_ms, pilot, lap, gate, is_finish))
        cumulative_ms += lap_ms
    return events


def simulate_heat(
    builder: CaptureStreamBuilder,
    heat_pilots: list[SimPilot],
    laps: int,
    gates: int,
    rng: random.Random,
) -> dict[str, int]:
    """Emits one full heat and returns each pilot's total heat time in ms."""
    builder.emit_ws({"racestatus": {"raceAction": "start"}})
    builder.advance_ms(20)
    builder.emit_ws(
        {
            "racetype": {
                "raceMode": "THREE_LAP_SINGLE_CLASS",
                "raceFormat": "NORMAL",
                "raceLaps": str(laps),
            }
        }
    )
    for count in range(5, -1, -1):
        builder.advance_ms(1000)
        builder.emit_ws({"countdown": {"countValue": str(count)}})
    builder.advance_ms(20)
    builder.emit_ws({"FinishGate": {"StartFinishGate": "True"}})

    race_zero_us = builder.now_us
    timeline: list[tuple[int, str, SimPilot, int, int, bool]] = []
    totals_ms: dict[str, int] = {}
    for pilot in heat_pilots:
        crossings = schedule_pilot_crossings(pilot, laps, gates, rng)
        totals_ms[pilot.name] = crossings[-1][0]
        for time_ms, p, lap, gate, finished in crossings:
            heapq.heappush(timeline, (time_ms, p.name, p, lap, gate, finished))

    progress: dict[str, PilotProgress] = {}
    prev_ms = 0
    while timeline:
        time_ms, name, pilot, lap, gate, finished = heapq.heappop(timeline)
        builder.advance_ms(max(5, time_ms - prev_ms))
        prev_ms = time_ms
        progress[name] = PilotProgress(
            position=1,
            lap=lap,
            gate=gate,
            time_ms=time_ms,
            finished=finished,
            colour=pilot.colour,
            uid=pilot.uid,
        )
        rank_heat_snapshot(progress)
        builder.emit_ws(
            {"racedata": {key: entry.to_wire() for key, entry in progress.items()}}
        )

    builder.advance_ms(250)
    _ = race_zero_us
    builder.emit_ws({"racestatus": {"raceAction": "race finished"}})
    return totals_ms


def compute_final_sizes(total_pilots: int, max_group_size: int) -> list[int]:
    """Mirrors vd-core compute_final_sizes (remainder rule R in [K+2, N+1])."""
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
    sizes = compute_final_sizes(len(ranked_pilots), max_group_size)
    rosters: list[list[SimPilot]] = []
    offset = 0
    for size in sizes:
        rosters.append(ranked_pilots[offset : offset + size])
        offset += size
    return rosters


def simulate_finals(
    builder: CaptureStreamBuilder,
    ranked_pilots: list[SimPilot],
    group_size: int,
    laps: int,
    gates: int,
    pause_ms: int,
    rng: random.Random,
) -> None:
    rosters = seed_finals_rosters(ranked_pilots, group_size)
    advance_k = max(4, min(6, group_size)) // 2
    for final_idx in range(len(rosters) - 1, -1, -1):
        roster = rosters[final_idx]
        points: dict[str, int] = {p.name: 0 for p in roster}
        score_table = (10, 8, 6)
        for _heat in range(2):
            builder.advance_ms(pause_ms)
            totals = simulate_heat(builder, roster, laps, gates, rng)
            ordered = sorted(totals.items(), key=lambda item: (item[1], item[0]))
            for rank_idx, (pilot_name, _) in enumerate(ordered):
                if rank_idx < len(score_table):
                    points[pilot_name] += score_table[rank_idx]
        if final_idx > 0:
            winners = sorted(
                roster,
                key=lambda p: (-points[p.name], p.base_lap_ms, p.name),
            )[:advance_k]
            rosters[final_idx - 1].extend(winners)


def main() -> None:
    args = parse_args()
    validate_args(args)
    rng = random.Random(args.seed)
    pilots = generate_pilots(args.pilots, args.lap_seconds, rng)
    pause_ms = round(args.pause_seconds * 1000.0)

    start_ts_us = int(time.time() * 1_000_000)
    builder = CaptureStreamBuilder(start_ts_us)
    target_url = "ws://127.0.0.1:60003/velocidrone"
    builder.emit_event(
        {"kind": "session_started", "target_url": target_url, "cli_version": "0.1.0"}
    )
    builder.advance_ms(10)
    builder.emit_event({"kind": "connected", "remote_addr": "127.0.0.1:60003"})
    builder.advance_ms(200)
    builder.emit_ws(
        {
            "session": {
                "playerName": "RaceDirector",
                "sessionName": "SimCup",
                "sceneryTitle": "Football Stadium",
                "trackName": args.track,
                "raceLength": str(args.laps),
                "RaceMode": "Single Class",
                "quadType": "AUTO",
                "quadSize": "5inch",
            }
        }
    )

    groups = chunk_pilots(pilots, args.group_size)
    tt_heat_count = 0
    for _round_idx in range(args.tt_rounds):
        for group in groups:
            builder.advance_ms(pause_ms)
            simulate_heat(builder, group, args.laps, args.gates, rng)
            tt_heat_count += 1

    if args.include_finals:
        builder.advance_ms(max(pause_ms, 10_000))
        ranked = sorted(pilots, key=lambda p: (p.base_lap_ms, p.name))
        simulate_finals(builder, ranked, args.group_size, args.laps, args.gates, pause_ms, rng)

    builder.advance_ms(500)
    builder.emit_event({"kind": "session_ended", "total_frames": builder.ws_frames})

    out_path = Path(args.output or f"captures/sim_{args.pilots}p.jsonl")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(builder.lines) + "\n", encoding="utf-8", newline="\n")

    print(f"Generated {out_path} ({len(builder.lines)} records, {tt_heat_count} TT heats)")
    print("Predetermined pace order (fastest -> slowest):")
    for rank, pilot in enumerate(
        sorted(pilots, key=lambda p: (p.base_lap_ms, p.name)), start=1
    ):
        print(
            f"  #{rank:2d}  {pilot.name:<10s}  uid={pilot.uid}  base_lap={pilot.base_lap_ms / 1000.0:.2f}s"
        )


if __name__ == "__main__":
    main()
