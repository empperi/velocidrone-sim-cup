#!/usr/bin/env python3
"""Live mock Velocidrone WebSocket server synced with `vd-cli /api/snapshot`."""

from __future__ import annotations

import argparse
import asyncio
import json
import random
import sys
import threading
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable
from dataclasses import dataclass

from sim_common import (
    WS_OP_BINARY,
    WS_OP_CLOSE,
    WS_OP_PING,
    WS_OP_PONG,
    LiveSyncState,
    PilotProgress,
    SimPilot,
    apply_mismatch_fault,
    build_heat_timeline,
    build_race_type_payload,
    build_session_payload,
    build_ws_handshake_response,
    chunk_pilots,
    decode_ws_frame,
    encode_ws_frame,
    generate_pilots,
    parse_live_snapshot,
    parse_ws_upgrade_key,
    rank_heat_snapshot,
    resolve_heat_roster,
)

HELP_TEXT = (
    "Commands:\n"
    "  <Enter> / next / go  Start next Time Trial or Finals heat\n"
    "  auto [on|off]        Toggle or set auto-advance mode\n"
    "  speed <multiplier>   Set live playback speed (> 0)\n"
    "  abort                Abort the currently running heat mid-flight\n"
    "  mismatch             Arm one-shot Finals roster-mismatch fault for next heat\n"
    "  dnf                  Arm one-shot DNF fault for next heat\n"
    "  disconnect           Drop all active WebSocket connections immediately\n"
    "  nonhost [on|off]     Toggle or set non-host mode (omit racestatus frames)\n"
    "  status               Show current vd-cli sync phase, roster, and faults\n"
    "  help                 Show this command list\n"
    "  quit                 Shut down the simulator"
)


@dataclass(frozen=True)
class ReplCommand:
    """Parsed interactive REPL instruction."""

    kind: str
    arg: object = None


@dataclass(frozen=True)
class SimServerConfig:
    """Runtime configuration for [`SimServer`]."""

    lap_seconds: float = 15.0
    pilots: int = 10
    track: str = "Sim Cup Track"
    group_size: int = 4
    tt_rounds: int = 2
    laps: int = 3
    gates: int = 12
    speed: float = 4.0
    host: str = "127.0.0.1"
    port: int = 60003
    vd_api: str = "http://127.0.0.1:9000/api/snapshot"
    auto: bool = False
    auto_delay: float = 2.0
    seed: int = 42
    poll_interval: float = 0.3
    poll_timeout: float = 1.0


@dataclass
class ClientConnection:
    """Active connected WebSocket client streams."""

    reader: asyncio.StreamReader
    writer: asyncio.StreamWriter
    peer: str
    closed: bool = False


def _parse_toggle_arg(parts: list[str], kind: str) -> ReplCommand:
    if len(parts) == 1:
        return ReplCommand(kind, None)
    flag = parts[1].lower()
    if flag in ("on", "true", "1"):
        return ReplCommand(kind, True)
    if flag in ("off", "false", "0"):
        return ReplCommand(kind, False)
    return ReplCommand("error", f"Usage: {kind} [on|off]")


def _parse_speed_arg(parts: list[str]) -> ReplCommand:
    if len(parts) != 2:
        return ReplCommand("error", "Usage: speed <multiplier>")
    try:
        value = float(parts[1])
    except ValueError:
        return ReplCommand("error", f"Invalid speed value: {parts[1]}")
    if value <= 0.0:
        return ReplCommand("error", "Speed multiplier must be > 0.0")
    return ReplCommand("speed", value)


def parse_repl_command(line: str) -> ReplCommand:
    """Parse one interactive REPL input line into a [`ReplCommand`]."""
    stripped = line.strip()
    if not stripped:
        return ReplCommand("next")
    parts = stripped.split()
    cmd = parts[0].lower()
    if cmd in ("next", "go", "n"):
        return ReplCommand("next")
    if cmd == "auto":
        return _parse_toggle_arg(parts, "auto")
    if cmd == "nonhost":
        return _parse_toggle_arg(parts, "nonhost")
    if cmd == "speed":
        return _parse_speed_arg(parts)
    if cmd in ("abort", "mismatch", "dnf", "disconnect", "status"):
        return ReplCommand(cmd)
    if cmd in ("help", "?"):
        return ReplCommand("help")
    if cmd in ("quit", "exit", "q"):
        return ReplCommand("quit")
    return ReplCommand("error", f"Unknown command '{parts[0]}'. Type 'help' for options.")


def fetch_snapshot_json(url: str, timeout: float = 1.0) -> dict[str, object]:
    """Synchronously fetch and decode JSON from `vd-cli` `/api/snapshot`."""
    parsed = urllib.parse.urlparse(url)
    is_loopback = parsed.hostname in ("127.0.0.1", "localhost", "::1")
    opener = (
        urllib.request.build_opener(urllib.request.ProxyHandler({}))
        if is_loopback
        else urllib.request.build_opener()
    )
    req = urllib.request.Request(url, headers={"Accept": "application/json"})
    with opener.open(req, timeout=timeout) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    if not isinstance(data, dict):
        raise ValueError("snapshot response is not a JSON object")
    return data


async def _read_chunk_safe(reader: asyncio.StreamReader) -> bytes:
    try:
        return await reader.read(4096)
    except (OSError, asyncio.IncompleteReadError):
        return b""


async def _send_raw_safe(conn: ClientConnection, data: bytes) -> bool:
    if conn.closed:
        return False
    try:
        conn.writer.write(data)
        await conn.writer.drain()
        return True
    except OSError:
        conn.closed = True
        return False


async def _close_connection_safe(conn: ClientConnection) -> None:
    if conn.closed:
        return
    conn.closed = True
    try:
        conn.writer.close()
        await conn.writer.wait_closed()
    except OSError:
        pass


async def wait_interruptible(
    seconds: float,
    abort_event: asyncio.Event,
    stop_event: asyncio.Event,
) -> bool:
    """Sleep up to `seconds`, returning `False` immediately if aborted or stopped."""
    if abort_event.is_set() or stop_event.is_set():
        return False
    if seconds <= 0.0:
        await asyncio.sleep(0)
        return not abort_event.is_set() and not stop_event.is_set()
    abort_task = asyncio.create_task(abort_event.wait())
    stop_task = asyncio.create_task(stop_event.wait())
    sleep_task = asyncio.create_task(asyncio.sleep(seconds))
    done, pending = await asyncio.wait(
        {abort_task, stop_task, sleep_task},
        return_when=asyncio.FIRST_COMPLETED,
    )
    for task in pending:
        task.cancel()
    await asyncio.gather(*pending, return_exceptions=True)
    return sleep_task in done and not abort_event.is_set() and not stop_event.is_set()


class SimServer:
    """Async Velocidrone mock WebSocket server synchronized with `vd-cli` `/api/snapshot`."""

    def __init__(
        self,
        config: SimServerConfig,
        *,
        log_fn: Callable[[str], None] = print,
    ) -> None:
        self.config = config
        self._log = log_fn
        self._rng = random.Random(config.seed)
        self.pilots: list[SimPilot] = generate_pilots(config.pilots, config.lap_seconds, self._rng)
        self._tt_groups = chunk_pilots(self.pilots, config.group_size)
        self._total_tt_heats = len(self._tt_groups) * config.tt_rounds
        self._tt_heats_run = 0

        self.speed = config.speed
        self.auto_enabled = config.auto
        self.nonhost = False
        self.armed_mismatch = False
        self.armed_dnf = False

        self.sync_state: LiveSyncState | None = None
        self._api_reachable: bool | None = None
        self._last_logged_summary: str | None = None
        self._poll_seq = 0
        self._min_poll_seq_for_auto = 0

        self._clients: list[ClientConnection] = []
        self._server: asyncio.Server | None = None
        self._bound_port: int = config.port
        self._stop_event = asyncio.Event()
        self._abort_event = asyncio.Event()
        self._heat_task: asyncio.Task[None] | None = None
        self._bg_tasks: list[asyncio.Task[None]] = []
        self._tt_done_notified = False

    @property
    def bound_port(self) -> int:
        """Actual TCP port bound by the WebSocket listener."""
        return self._bound_port

    @property
    def client_count(self) -> int:
        """Number of currently connected WebSocket clients."""
        return len(self._clients)

    @property
    def is_stopped(self) -> bool:
        """Whether server shutdown has been triggered."""
        return self._stop_event.is_set()

    def is_heat_running(self) -> bool:
        """Return `True` while a heat broadcast task is actively running."""
        return self._heat_task is not None and not self._heat_task.done()

    async def start(self) -> None:
        """Bind the WebSocket server and start background polling and auto tasks."""
        self._server = await asyncio.start_server(
            self._handle_client,
            self.config.host,
            self.config.port,
        )
        sockets = self._server.sockets
        if sockets:
            self._bound_port = int(sockets[0].getsockname()[1])
        self._bg_tasks = [
            asyncio.create_task(self._poll_snapshot_loop()),
            asyncio.create_task(self._auto_loop()),
        ]
        self._log(
            f"SimServer listening on ws://{self.config.host}:{self._bound_port}/velocidrone "
            f"(polling {self.config.vd_api}, {len(self.pilots)} pilots, speed={self.speed}x)"
        )

    async def stop(self) -> None:
        """Gracefully shut down active heats, background tasks, and client sockets."""
        self._stop_event.set()
        self._abort_event.set()
        if self._heat_task is not None and not self._heat_task.done():
            await asyncio.gather(self._heat_task, return_exceptions=True)
        for task in self._bg_tasks:
            task.cancel()
        if self._bg_tasks:
            await asyncio.gather(*self._bg_tasks, return_exceptions=True)
        await self.disconnect_all()
        if self._server is not None:
            self._server.close()
            await self._server.wait_closed()

    async def disconnect_all(self) -> int:
        """Close all connected WebSocket clients immediately and return how many closed."""
        clients = list(self._clients)
        self._clients.clear()
        for conn in clients:
            await _send_raw_safe(conn, encode_ws_frame(b"", WS_OP_CLOSE))
            await _close_connection_safe(conn)
        if clients:
            self._log(f"Disconnected {len(clients)} client(s).")
        return len(clients)

    async def broadcast_json(self, payload: dict[str, object]) -> None:
        """Serialize `payload` to compact JSON and broadcast as a binary WebSocket frame."""
        raw = json.dumps(payload, separators=(",", ":")).encode("utf-8")
        frame = encode_ws_frame(raw, WS_OP_BINARY)
        active: list[ClientConnection] = []
        for conn in list(self._clients):
            if await _send_raw_safe(conn, frame):
                active.append(conn)
            else:
                await _close_connection_safe(conn)
        self._clients = active

    async def _handle_client(
        self,
        reader: asyncio.StreamReader,
        writer: asyncio.StreamWriter,
    ) -> None:
        peer_info = writer.get_extra_info("peername")
        peer = f"{peer_info[0]}:{peer_info[1]}" if peer_info else "unknown"
        conn = ClientConnection(reader=reader, writer=writer, peer=peer)
        key = await self._negotiate_ws(reader, writer)
        if key is None:
            await _close_connection_safe(conn)
            return
        self._clients.append(conn)
        self._log(f"Velocidrone client connected: {peer}")
        session_frame = encode_ws_frame(
            json.dumps(
                build_session_payload(self.config.track, self.config.laps),
                separators=(",", ":"),
            ).encode("utf-8"),
            WS_OP_BINARY,
        )
        if await _send_raw_safe(conn, session_frame):
            await self._read_client_loop(conn)
        if conn in self._clients:
            self._clients.remove(conn)
        await _close_connection_safe(conn)
        self._log(f"Velocidrone client disconnected: {peer}")

    async def _negotiate_ws(
        self,
        reader: asyncio.StreamReader,
        writer: asyncio.StreamWriter,
    ) -> str | None:
        try:
            raw_headers = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), timeout=5.0)
        except (OSError, asyncio.TimeoutError, asyncio.IncompleteReadError, asyncio.LimitOverrunError):
            return None
        key = parse_ws_upgrade_key(raw_headers)
        if key is None:
            writer.write(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n")
            await writer.drain()
            return None
        writer.write(build_ws_handshake_response(key))
        await writer.drain()
        return key

    async def _read_client_loop(self, conn: ClientConnection) -> None:
        buffer = bytearray()
        keep_reading = True
        while keep_reading and not self._stop_event.is_set() and not conn.closed:
            chunk = await _read_chunk_safe(conn.reader)
            if not chunk:
                keep_reading = False
            else:
                buffer.extend(chunk)
                keep_reading = await self._drain_client_buffer(conn, buffer)

    async def _drain_client_buffer(self, conn: ClientConnection, buffer: bytearray) -> bool:
        decoded = decode_ws_frame(bytes(buffer))
        if decoded is None:
            return True
        frame, consumed = decoded
        del buffer[:consumed]
        if frame.opcode == WS_OP_CLOSE:
            await _send_raw_safe(conn, encode_ws_frame(b"", WS_OP_CLOSE))
            return False
        if frame.opcode == WS_OP_PING:
            await _send_raw_safe(conn, encode_ws_frame(frame.payload, WS_OP_PONG))
        return await self._drain_client_buffer(conn, buffer)

    async def poll_once(self) -> None:
        """Fetch `/api/snapshot` once and update `sync_state`."""
        try:
            payload = await asyncio.to_thread(
                fetch_snapshot_json,
                self.config.vd_api,
                self.config.poll_timeout,
            )
            self.sync_state = parse_live_snapshot(payload)
            self._poll_seq += 1
            self._record_reachable_transition()
        except (OSError, urllib.error.URLError, ValueError, json.JSONDecodeError):
            self._record_unreachable_transition()

    def _record_unreachable_transition(self) -> None:
        self.sync_state = None
        if self._api_reachable is not False:
            self._api_reachable = False
            self._last_logged_summary = None
            self._log(f"Waiting for vd-cli snapshot at {self.config.vd_api}...")

    def _record_reachable_transition(self) -> None:
        if self._api_reachable is False:
            self._log(f"Connected to vd-cli snapshot API ({self.config.vd_api}).")
        self._api_reachable = True
        summary = self._describe_sync_readiness()
        if summary != self._last_logged_summary:
            self._last_logged_summary = summary
            self._log(summary)

    def _describe_sync_readiness(self) -> str:
        sync = self.sync_state
        if sync is None:
            return "Sync: waiting for vd-cli snapshot"
        if sync.phase == "lobbySetup":
            return "[LobbySetup] Press [P] in vd-cli TUI to start Time Trials."
        if sync.phase == "bracketPreview":
            return "[BracketPreview] Review seeding and press [Enter] in vd-cli TUI to start Finals."
        if sync.phase == "eventCompleted":
            return "[EventCompleted] Tournament finished."
        if sync.heat_pending_commit:
            return f"[{sync.phase}] Heat pending commit in vd-cli — press [Space] (or [D]/[F]) in TUI."
        if sync.phase == "timeTrials":
            next_num = self._tt_heats_run + 1
            group = self._tt_groups[self._tt_heats_run % len(self._tt_groups)]
            names = ", ".join(p.name for p in group)
            return f"[TT {next_num}/{self._total_tt_heats} ready] {names}"
        if sync.phase == "finalsRunning" and sync.active_final is not None:
            af = sync.active_final
            names = ", ".join(p.name for p in af.roster)
            return f"[{af.label} Heat {af.heats_completed + 1}/{af.heats_total} ready] {names}"
        return f"[{sync.phase}] waiting"

    async def _poll_snapshot_loop(self) -> None:
        while not self._stop_event.is_set():
            await self.poll_once()
            await wait_interruptible(self.config.poll_interval, asyncio.Event(), self._stop_event)

    async def _step_auto_once(self) -> None:
        if not self._is_auto_eligible():
            return
        await wait_interruptible(self.config.auto_delay, asyncio.Event(), self._stop_event)
        if self._is_auto_eligible():
            await self.start_next_heat()

    async def _auto_loop(self) -> None:
        while not self._stop_event.is_set():
            await wait_interruptible(self.config.poll_interval, asyncio.Event(), self._stop_event)
            await self._step_auto_once()

    def _check_tt_auto_eligible(self) -> bool:
        if self._tt_heats_run < self._total_tt_heats:
            return True
        if not self._tt_done_notified:
            self._tt_done_notified = True
            self._log(
                "All scheduled TT heats finished — press [E] in vd-cli TUI to close Time Trials "
                "(or press <Enter> here for an extra TT heat)."
            )
        return False

    def _is_auto_eligible(self) -> bool:
        if not self.auto_enabled or self.is_heat_running() or not self._clients:
            return False
        if self._poll_seq < self._min_poll_seq_for_auto:
            return False
        sync = self.sync_state
        if sync is None or not sync.heat_idle or sync.heat_pending_commit:
            return False
        if sync.phase == "timeTrials":
            return self._check_tt_auto_eligible()
        return sync.phase == "finalsRunning" and sync.active_final is not None

    def _resolve_next_heat(self) -> tuple[str, list[SimPilot]] | str:
        if self.is_heat_running():
            return "A heat is already running (use 'abort' to stop it early)."
        if not self._clients:
            return "No Velocidrone client connected yet."
        sync = self.sync_state
        if sync is None:
            return f"Waiting for vd-cli snapshot at {self.config.vd_api}."
        if sync.heat_pending_commit:
            return "Previous heat is pending commit in vd-cli — press [Space]/[D]/[F] in TUI first."
        if sync.phase == "timeTrials":
            group = list(self._tt_groups[self._tt_heats_run % len(self._tt_groups)])
            self._tt_heats_run += 1
            suffix = " (extra)" if self._tt_heats_run > self._total_tt_heats else ""
            return f"TT Heat {self._tt_heats_run}/{self._total_tt_heats}{suffix}", group
        if sync.phase == "finalsRunning" and sync.active_final is not None:
            af = sync.active_final
            roster = resolve_heat_roster(af.roster, self.pilots, self.config.lap_seconds)
            if not roster:
                return f"{af.label} roster is empty."
            return f"{af.label} Heat {af.heats_completed + 1}/{af.heats_total}", roster
        return self._describe_sync_readiness()

    async def start_next_heat(self) -> bool:
        """Start the next TT or Finals heat if `vd-cli` is in an eligible idle state."""
        resolved = self._resolve_next_heat()
        if isinstance(resolved, str):
            self._log(resolved)
            return False
        label, heat_pilots = resolved
        if self.armed_mismatch:
            self.armed_mismatch = False
            heat_pilots = apply_mismatch_fault(heat_pilots, self.pilots, self.config.lap_seconds)
            self._log(f"Injecting roster mismatch in {label}.")
        dnf_pilot = None
        if self.armed_dnf:
            self.armed_dnf = False
            dnf_pilot = heat_pilots[-1].name
            self._log(f"Injecting DNF for {dnf_pilot} in {label}.")
        self._heat_task = asyncio.create_task(
            self._stream_heat(label, heat_pilots, dnf_pilot)
        )
        return True

    async def _emit_racestatus(self, action: str) -> None:
        if not self.nonhost:
            await self.broadcast_json({"racestatus": {"raceAction": action}})

    async def _run_countdown(self) -> bool:
        for count in range(5, -1, -1):
            tick_s = 1.0 / self.speed
            if not await wait_interruptible(tick_s, self._abort_event, self._stop_event):
                return False
            await self.broadcast_json({"countdown": {"countValue": str(count)}})
        return True

    async def _stream_crossings(
        self,
        heat_pilots: list[SimPilot],
        dnf_pilot_name: str | None,
    ) -> bool:
        timeline, _, _ = build_heat_timeline(
            heat_pilots,
            self.config.laps,
            self.config.gates,
            self._rng,
            dnf_pilot_name=dnf_pilot_name,
        )
        progress: dict[str, PilotProgress] = {}
        prev_ms = 0
        for event in timeline:
            delay_s = max(0.005, (event.time_ms - prev_ms) / 1000.0) / self.speed
            if not await wait_interruptible(delay_s, self._abort_event, self._stop_event):
                return False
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
            await self.broadcast_json(
                {"racedata": {key: entry.to_wire() for key, entry in progress.items()}}
            )
        return True

    async def _stream_heat(
        self,
        label: str,
        heat_pilots: list[SimPilot],
        dnf_pilot_name: str | None,
    ) -> None:
        self._abort_event.clear()
        roster_names = ", ".join(p.name for p in heat_pilots)
        self._log(f"Starting {label}: {roster_names}")
        await self._emit_racestatus("start")
        await wait_interruptible(0.02 / self.speed, self._abort_event, self._stop_event)
        await self.broadcast_json(build_race_type_payload(self.config.laps))

        ok = await self._run_countdown()
        if ok:
            await wait_interruptible(0.02 / self.speed, self._abort_event, self._stop_event)
            await self.broadcast_json({"FinishGate": {"StartFinishGate": "True"}})
            ok = await self._stream_crossings(heat_pilots, dnf_pilot_name)

        if self._abort_event.is_set():
            await self._emit_racestatus("abort")
            await asyncio.sleep(min(0.05, 0.2 / self.speed))
            await self._emit_racestatus("race finished")
            self._min_poll_seq_for_auto = self._poll_seq + 1
            self._log(f"Aborted {label}.")
            return

        if ok:
            await asyncio.sleep(min(0.1, 0.25 / self.speed))
            await self._emit_racestatus("race finished")
            self._min_poll_seq_for_auto = self._poll_seq + 1
            self._log(f"Finished {label}.")

    def format_status(self) -> str:
        """Build a concise status summary string for the interactive `status` command."""
        faults = [
            name
            for name, armed in (("mismatch", self.armed_mismatch), ("dnf", self.armed_dnf))
            if armed
        ]
        fault_str = ", ".join(faults) if faults else "none"
        return (
            f"Clients={self.client_count} | Running={self.is_heat_running()} | "
            f"Auto={self.auto_enabled} | Speed={self.speed}x | NonHost={self.nonhost} | "
            f"ArmedFaults={fault_str} | {self._describe_sync_readiness()}"
        )

    async def execute_command(self, cmd: ReplCommand) -> bool:
        """Execute one parsed [`ReplCommand`]; returns `False` when `quit` is requested."""
        if cmd.kind == "next":
            await self.start_next_heat()
        elif cmd.kind == "auto":
            self.auto_enabled = (not self.auto_enabled) if cmd.arg is None else bool(cmd.arg)
            self._log(f"Auto-advance: {'ON' if self.auto_enabled else 'OFF'}")
        elif cmd.kind == "nonhost":
            self.nonhost = (not self.nonhost) if cmd.arg is None else bool(cmd.arg)
            self._log(f"Non-host mode (omit racestatus): {'ON' if self.nonhost else 'OFF'}")
        elif cmd.kind == "speed":
            self.speed = float(cmd.arg)  # type: ignore[arg-type]
            self._log(f"Speed set to {self.speed}x")
        elif cmd.kind == "abort":
            self._trigger_abort()
        elif cmd.kind == "mismatch":
            self.armed_mismatch = True
            self._log("Armed one-shot roster-mismatch fault for next heat.")
        elif cmd.kind == "dnf":
            self.armed_dnf = True
            self._log("Armed one-shot DNF fault for next heat.")
        elif cmd.kind == "disconnect":
            count = await self.disconnect_all()
            if count == 0:
                self._log("No active WebSocket clients to disconnect.")
        elif cmd.kind == "status":
            self._log(self.format_status())
        elif cmd.kind == "help":
            self._log(HELP_TEXT)
        elif cmd.kind == "error":
            self._log(str(cmd.arg))
        elif cmd.kind == "quit":
            return False
        return True

    def _trigger_abort(self) -> None:
        if not self.is_heat_running():
            self._log("No heat is currently running to abort.")
            return
        self._abort_event.set()


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    """Parse CLI arguments for the live mock Velocidrone server."""
    parser = argparse.ArgumentParser(
        description="Live mock Velocidrone WebSocket server synced with vd-cli /api/snapshot.",
    )
    parser.add_argument("-l", "--lap-seconds", type=float, default=15.0, help="Base lap seconds (default: 15.0).")
    parser.add_argument("-p", "--pilots", type=int, default=10, help="Total pilot count (default: 10).")
    parser.add_argument("-t", "--track", type=str, default="Sim Cup Track", help="Track name (default: 'Sim Cup Track').")
    parser.add_argument("-g", "--group-size", type=int, default=4, help="Time Trial heat size (default: 4).")
    parser.add_argument("--tt-rounds", type=int, default=2, help="Scheduled TT heats per group (default: 2).")
    parser.add_argument("--laps", type=int, default=3, help="Laps per heat (default: 3).")
    parser.add_argument("--gates", type=int, default=12, help="Gates per lap (default: 12).")
    parser.add_argument("--speed", type=float, default=4.0, help="Playback speed multiplier (default: 4.0).")
    parser.add_argument("--host", type=str, default="127.0.0.1", help="Bind host (default: 127.0.0.1).")
    parser.add_argument("--port", type=int, default=60003, help="WebSocket port (default: 60003).")
    parser.add_argument(
        "--vd-api",
        type=str,
        default="http://127.0.0.1:9000/api/snapshot",
        help="vd-cli HTTP snapshot URL (default: http://127.0.0.1:9000/api/snapshot).",
    )
    parser.add_argument("--auto", action="store_true", help="Auto-start eligible heats when vd-cli is idle.")
    parser.add_argument("--auto-delay", type=float, default=2.0, help="Delay seconds before auto-starting (default: 2.0).")
    parser.add_argument("--seed", type=int, default=42, help="Deterministic RNG seed (default: 42).")
    return parser.parse_args(argv)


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
    if args.speed <= 0.0:
        raise SystemExit("--speed must be > 0.0")
    if args.port < 0 or args.port > 65535:
        raise SystemExit("--port must be in 0..=65535")
    if args.auto_delay < 0.0:
        raise SystemExit("--auto-delay must be >= 0.0")


def config_from_args(args: argparse.Namespace) -> SimServerConfig:
    """Convert validated CLI args into a [`SimServerConfig`]."""
    return SimServerConfig(
        lap_seconds=args.lap_seconds,
        pilots=args.pilots,
        track=args.track,
        group_size=args.group_size,
        tt_rounds=args.tt_rounds,
        laps=args.laps,
        gates=args.gates,
        speed=args.speed,
        host=args.host,
        port=args.port,
        vd_api=args.vd_api,
        auto=args.auto,
        auto_delay=args.auto_delay,
        seed=args.seed,
    )


def _start_stdin_reader(
    loop: asyncio.AbstractEventLoop,
    queue: asyncio.Queue[str | None],
    stop_event: asyncio.Event,
) -> None:
    def _read_loop() -> None:
        eof = False
        while not eof and not stop_event.is_set():
            line = sys.stdin.readline()
            if not line:
                eof = True
                loop.call_soon_threadsafe(queue.put_nowait, None)
            else:
                loop.call_soon_threadsafe(queue.put_nowait, line)

    thread = threading.Thread(target=_read_loop, name="sim-repl-stdin", daemon=True)
    thread.start()


async def _run_interactive_loop(server: SimServer) -> None:
    queue: asyncio.Queue[str | None] = asyncio.Queue()
    stop_event = asyncio.Event()
    _start_stdin_reader(asyncio.get_running_loop(), queue, stop_event)
    print("Type 'help' for commands, or press <Enter> to run the next heat.")
    running = True
    while running and not server.is_stopped:
        line = await queue.get()
        if line is None:
            running = False
        else:
            running = await server.execute_command(parse_repl_command(line))
    stop_event.set()


async def async_main(config: SimServerConfig) -> None:
    """Start [`SimServer`] and drive the interactive stdin command loop."""
    server = SimServer(config)
    await server.start()
    try:
        await _run_interactive_loop(server)
    finally:
        await server.stop()


def main() -> None:
    """CLI entrypoint for `sim_server.py`."""
    args = parse_args()
    validate_args(args)
    try:
        asyncio.run(async_main(config_from_args(args)))
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
