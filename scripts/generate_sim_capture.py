#!/usr/bin/env python3
"""Generate synthetic Velocidrone .jsonl captures for Time Trials and Finals testing."""

from __future__ import annotations

import argparse
import base64
import json
import random
import time
from pathlib import Path

from sim_common import (
    PilotProgress,
    SimPilot,
    build_heat_timeline,
    build_race_type_payload,
    build_session_payload,
    chunk_pilots,
    generate_pilots,
    rank_heat_snapshot,
    rank_tt_pilots,
    seed_finals_rosters,
)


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
        """Current simulated Unix timestamp in microseconds."""
        return self._now_us

    @property
    def ws_frames(self) -> int:
        """Total WebSocket frames emitted so far."""
        return self._ws_frames

    @property
    def lines(self) -> list[str]:
        """Serialized `.jsonl` record lines."""
        return self._lines

    def advance_ms(self, millis: int) -> None:
        """Advance the simulated stream clock by `millis` milliseconds."""
        self._now_us += max(0, millis) * 1000

    def emit_event(self, event: dict[str, object]) -> None:
        """Append one raw capture record line."""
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
        """Encode `payload` as a base64 `ws_binary` frame."""
        raw = json.dumps(payload, separators=(",", ":")).encode("utf-8")
        encoded = base64.b64encode(raw).decode("ascii")
        self.emit_event({"kind": "ws_binary", "base64": encoded})
        self._ws_frames += 1


def parse_args() -> argparse.Namespace:
    """Parse CLI arguments for synthetic capture generation."""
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
    """Validate CLI bounds and exit on invalid inputs."""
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


def simulate_heat(
    builder: CaptureStreamBuilder,
    heat_pilots: list[SimPilot],
    laps: int,
    gates: int,
    rng: random.Random,
) -> tuple[dict[str, int], dict[str, list[int]]]:
    """Emit one full heat and return `(totals_ms, lap_durations_by_pilot)`."""
    builder.emit_ws({"racestatus": {"raceAction": "start"}})
    builder.advance_ms(20)
    builder.emit_ws(build_race_type_payload(laps))
    for count in range(5, -1, -1):
        builder.advance_ms(1000)
        builder.emit_ws({"countdown": {"countValue": str(count)}})
    builder.advance_ms(20)
    builder.emit_ws({"FinishGate": {"StartFinishGate": "True"}})

    timeline, totals_ms, lap_durations = build_heat_timeline(heat_pilots, laps, gates, rng)
    progress: dict[str, PilotProgress] = {}
    prev_ms = 0
    for event in timeline:
        builder.advance_ms(max(5, event.time_ms - prev_ms))
        prev_ms = event.time_ms
        pilot = event.pilot
        progress[pilot.name] = PilotProgress(
            position=1,
            lap=event.lap,
            gate=event.gate,
            time_ms=event.time_ms,
            finished=event.finished,
            colour=pilot.colour,
            uid=pilot.uid,
        )
        rank_heat_snapshot(progress)
        builder.emit_ws(
            {"racedata": {key: entry.to_wire() for key, entry in progress.items()}}
        )

    builder.advance_ms(250)
    builder.emit_ws({"racestatus": {"raceAction": "race finished"}})
    return totals_ms, lap_durations


def _score_finals_heat(
    ordered_totals: list[tuple[str, int]],
    points: dict[str, int],
    score_table: tuple[int, ...],
) -> None:
    for rank_idx, (pilot_name, _) in enumerate(ordered_totals):
        if rank_idx < len(score_table):
            points[pilot_name] += score_table[rank_idx]


def _run_single_final(
    builder: CaptureStreamBuilder,
    roster: list[SimPilot],
    laps: int,
    gates: int,
    pause_ms: int,
    rng: random.Random,
) -> dict[str, int]:
    points: dict[str, int] = {pilot.name: 0 for pilot in roster}
    score_table = (10, 8, 6)
    for _heat in range(2):
        builder.advance_ms(pause_ms)
        totals, _ = simulate_heat(builder, roster, laps, gates, rng)
        ordered = sorted(totals.items(), key=lambda item: (item[1], item[0]))
        _score_finals_heat(ordered, points, score_table)
    return points


def simulate_finals(
    builder: CaptureStreamBuilder,
    ranked_pilots: list[SimPilot],
    group_size: int,
    laps: int,
    gates: int,
    pause_ms: int,
    rng: random.Random,
) -> None:
    """Emit simulated Bump-Up Finals heats ordered from lowest Final up to A-Final."""
    rosters = seed_finals_rosters(ranked_pilots, group_size)
    advance_k = max(4, min(6, group_size)) // 2
    for final_idx in range(len(rosters) - 1, -1, -1):
        roster = rosters[final_idx]
        points = _run_single_final(builder, roster, laps, gates, pause_ms, rng)
        if final_idx > 0:
            winners = sorted(
                roster,
                key=lambda p: (-points[p.name], p.base_lap_ms, p.name),
            )[:advance_k]
            rosters[final_idx - 1].extend(winners)


def main() -> None:
    """CLI entrypoint for generating a synthetic Velocidrone `.jsonl` capture."""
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
    builder.emit_ws(build_session_payload(args.track, args.laps))

    groups = chunk_pilots(pilots, args.group_size)
    tt_heat_count = 0
    tt_heat_laps: dict[str, list[list[int]]] = {pilot.name: [] for pilot in pilots}
    for _round_idx in range(args.tt_rounds):
        for group in groups:
            builder.advance_ms(pause_ms)
            _, lap_durations = simulate_heat(builder, group, args.laps, args.gates, rng)
            for pilot_name, laps_ms in lap_durations.items():
                tt_heat_laps[pilot_name].append(laps_ms)
            tt_heat_count += 1

    ranked = rank_tt_pilots(pilots, tt_heat_laps)
    if args.include_finals:
        builder.advance_ms(max(pause_ms, 10_000))
        simulate_finals(builder, ranked, args.group_size, args.laps, args.gates, pause_ms, rng)

    builder.advance_ms(500)
    builder.emit_event({"kind": "session_ended", "total_frames": builder.ws_frames})

    out_path = Path(args.output or f"captures/sim_{args.pilots}p.jsonl")
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text("\n".join(builder.lines) + "\n", encoding="utf-8", newline="\n")

    print(f"Generated {out_path} ({len(builder.lines)} records, {tt_heat_count} TT heats)")
    print("Actual simulated TT order (fastest -> slowest):")
    for rank, pilot in enumerate(ranked, start=1):
        print(
            f"  #{rank:2d}  {pilot.name:<10s}  uid={pilot.uid}  base_lap={pilot.base_lap_ms / 1000.0:.2f}s"
        )


if __name__ == "__main__":
    main()
