#!/usr/bin/env python3
"""Unit and loopback integration tests for sim_common, generate_sim_capture, and sim_server."""

from __future__ import annotations

import asyncio
import http.server
import json
import random
import struct
import sys
import threading
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from sim_common import (  # noqa: E402
    WS_OP_BINARY,
    WS_OP_CLOSE,
    WS_OP_PING,
    WS_OP_PONG,
    SimPilot,
    SnapshotPilot,
    WsFrame,
    apply_mismatch_fault,
    build_heat_timeline,
    build_ws_handshake_response,
    chunk_pilots,
    compute_final_sizes,
    compute_ws_accept_key,
    decode_ws_frame,
    encode_ws_frame,
    generate_pilots,
    parse_live_snapshot,
    parse_ws_upgrade_key,
    rank_tt_pilots,
    resolve_heat_roster,
    seed_finals_rosters,
)
from sim_server import (  # noqa: E402
    ReplCommand,
    SimServer,
    SimServerConfig,
    parse_repl_command,
)


def _encode_masked_client_frame(payload: bytes, opcode: int, mask: bytes) -> bytes:
    length = len(payload)
    first = 0x80 | opcode
    if length < 126:
        header = struct.pack("!BB", first, 0x80 | length)
    else:
        header = struct.pack("!BBH", first, 0x80 | 126, length)
    masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
    return header + mask + masked


class SimCommonTests(unittest.TestCase):
    def test_generate_chunk_and_bump_up_sizes(self) -> None:
        rng = random.Random(42)
        pilots = generate_pilots(10, 15.0, rng)
        self.assertEqual(len(pilots), 10)
        self.assertEqual([len(g) for g in chunk_pilots(pilots, 4)], [4, 4, 2])
        self.assertEqual(compute_final_sizes(10, 4), [2, 2, 2, 4])
        rosters = seed_finals_rosters(pilots, 4)
        self.assertEqual([len(r) for r in rosters], [2, 2, 2, 4])

    def test_build_heat_timeline_dnf_stops_early(self) -> None:
        p1 = SimPilot("Alpha", 1, "FFA300", 12000)
        p2 = SimPilot("Bravo", 2, "00D4FF", 13000)
        events, totals, laps = build_heat_timeline(
            [p1, p2],
            laps=3,
            gates=12,
            rng=random.Random(7),
            dnf_pilot_name="Bravo",
        )
        self.assertIn("Alpha", totals)
        self.assertNotIn("Bravo", totals)
        self.assertEqual(len(laps["Alpha"]), 3)
        self.assertEqual(laps["Bravo"], [])
        bravo_events = [ev for ev in events if ev.pilot.name == "Bravo"]
        self.assertGreater(len(bravo_events), 0)
        self.assertTrue(all(ev.lap == 1 and ev.gate <= 4 and not ev.finished for ev in bravo_events))

    def test_rank_tt_pilots_uses_actual_rolling_3_lap_times(self) -> None:
        fast_base_slow_run = SimPilot("FastBase", 1, "FFA300", 10000)
        slow_base_fast_run = SimPilot("SlowBase", 2, "00D4FF", 11000)
        ranked = rank_tt_pilots(
            [fast_base_slow_run, slow_base_fast_run],
            {
                "FastBase": [[12000, 12000, 12000]],
                "SlowBase": [[9500, 9600, 9700]],
            },
        )
        self.assertEqual([p.name for p in ranked], ["SlowBase", "FastBase"])

    def test_parse_live_snapshot_phases_and_active_final(self) -> None:
        lobby = parse_live_snapshot({"meta": {"phase": "lobbySetup"}, "activeHeat": None})
        self.assertEqual(lobby.phase, "lobbySetup")
        self.assertTrue(lobby.heat_idle)
        self.assertFalse(lobby.heat_pending_commit)
        self.assertIsNone(lobby.active_final)

        tt_pending = parse_live_snapshot(
            {
                "meta": {"phase": "timeTrials"},
                "activeHeat": {
                    "raceActive": False,
                    "countdown": None,
                    "pilots": [{"pilotName": "Vortex"}],
                },
            }
        )
        self.assertFalse(tt_pending.heat_idle)
        self.assertTrue(tt_pending.heat_pending_commit)

        finals_snap = parse_live_snapshot(
            {
                "meta": {"phase": "finalsRunning"},
                "activeHeat": {
                    "finalIndex": 1,
                    "raceActive": False,
                    "countdown": None,
                    "pilots": [],
                },
                "bracket": {
                    "finals": [
                        {
                            "finalIndex": 0,
                            "label": "A-Final",
                            "heatsCompleted": 0,
                            "heatsTotal": 2,
                            "completed": False,
                            "standings": [{"pilotName": "Vortex", "uid": 100001}],
                        },
                        {
                            "finalIndex": 1,
                            "label": "B-Final",
                            "heatsCompleted": 1,
                            "heatsTotal": 2,
                            "completed": False,
                            "standings": [
                                {"pilotName": "Apex", "uid": 100005},
                                {"pilotName": "Echo", "uid": None},
                            ],
                        },
                    ]
                },
            }
        )
        self.assertTrue(finals_snap.heat_idle)
        self.assertIsNotNone(finals_snap.active_final)
        assert finals_snap.active_final is not None
        self.assertEqual(finals_snap.active_final.label, "B-Final")
        self.assertEqual(finals_snap.active_final.heats_completed, 1)
        self.assertEqual(
            finals_snap.active_final.roster,
            (SnapshotPilot("Apex", 100005), SnapshotPilot("Echo", None)),
        )

    def test_resolve_heat_roster_and_mismatch_fault(self) -> None:
        known = [
            SimPilot("Apex", 100005, "A87BFF", 14200),
            SimPilot("Echo", 100008, "26C6DA", 15800),
        ]
        resolved = resolve_heat_roster(
            (
                SnapshotPilot("ApexRenamed", 100005),
                SnapshotPilot("echo", None),
                SnapshotPilot("Guest", None),
            ),
            known,
            15.0,
        )
        self.assertEqual(resolved[0].name, "ApexRenamed")
        self.assertEqual(resolved[0].base_lap_ms, 14200)
        self.assertEqual(resolved[1].uid, 100008)
        self.assertEqual(resolved[2].name, "Guest")
        self.assertEqual(resolved[2].base_lap_ms, 15000)

        mismatched = apply_mismatch_fault(resolved[:1], known, 15.0)
        self.assertEqual([p.name for p in mismatched], ["Echo"])

        mismatched_intruder = apply_mismatch_fault(resolved[:2], known, 15.0)
        self.assertEqual([p.name for p in mismatched_intruder], ["ApexRenamed", "Intruder99"])

    def test_rfc6455_handshake_and_frame_codec(self) -> None:
        # RFC 6455 Section 1.3 standard test vector
        self.assertEqual(
            compute_ws_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=",
        )
        headers = (
            b"GET /velocidrone HTTP/1.1\r\n"
            b"Host: 127.0.0.1:60003\r\n"
            b"Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
        )
        key = parse_ws_upgrade_key(headers)
        self.assertEqual(key, "dGhlIHNhbXBsZSBub25jZQ==")
        assert key is not None
        resp = build_ws_handshake_response(key)
        self.assertIn(b"Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=", resp)

        small = b'{"racestatus":{"raceAction":"start"}}'
        encoded_small = encode_ws_frame(small, WS_OP_BINARY)
        decoded_small = decode_ws_frame(encoded_small)
        self.assertIsNotNone(decoded_small)
        assert decoded_small is not None
        self.assertEqual(decoded_small[0].opcode, WS_OP_BINARY)
        self.assertEqual(decoded_small[0].payload, small)
        self.assertEqual(decoded_small[1], len(encoded_small))

        medium = b"x" * 300
        encoded_med = encode_ws_frame(medium, WS_OP_BINARY)
        decoded_med = decode_ws_frame(encoded_med)
        self.assertIsNotNone(decoded_med)
        assert decoded_med is not None
        self.assertEqual(decoded_med[0].payload, medium)

        # Masked client ping + incomplete tail check
        masked_ping = _encode_masked_client_frame(b"hi", WS_OP_PING, b"\x12\x34\x56\x78")
        self.assertIsNone(decode_ws_frame(masked_ping[:-1]))
        decoded_ping = decode_ws_frame(masked_ping)
        self.assertIsNotNone(decoded_ping)
        assert decoded_ping is not None
        self.assertEqual(decoded_ping[0].opcode, WS_OP_PING)
        self.assertEqual(decoded_ping[0].payload, b"hi")

        pong = decode_ws_frame(encode_ws_frame(b"hi", WS_OP_PONG))
        self.assertIsNotNone(pong)
        assert pong is not None
        self.assertEqual(pong[0].opcode, WS_OP_PONG)

        close_frame = decode_ws_frame(encode_ws_frame(b"", WS_OP_CLOSE))
        self.assertIsNotNone(close_frame)
        assert close_frame is not None
        self.assertEqual(close_frame[0].opcode, WS_OP_CLOSE)


class ReplCommandTests(unittest.TestCase):
    def test_parse_repl_commands(self) -> None:
        self.assertEqual(parse_repl_command(""), ReplCommand("next"))
        self.assertEqual(parse_repl_command("  next "), ReplCommand("next"))
        self.assertEqual(parse_repl_command("go"), ReplCommand("next"))
        self.assertEqual(parse_repl_command("auto"), ReplCommand("auto", None))
        self.assertEqual(parse_repl_command("auto on"), ReplCommand("auto", True))
        self.assertEqual(parse_repl_command("auto off"), ReplCommand("auto", False))
        self.assertEqual(parse_repl_command("nonhost on"), ReplCommand("nonhost", True))
        self.assertEqual(parse_repl_command("speed 8.5"), ReplCommand("speed", 8.5))
        self.assertEqual(parse_repl_command("speed 0").kind, "error")
        self.assertEqual(parse_repl_command("speed -1").kind, "error")
        self.assertEqual(parse_repl_command("speed abc").kind, "error")
        self.assertEqual(parse_repl_command("abort"), ReplCommand("abort"))
        self.assertEqual(parse_repl_command("mismatch"), ReplCommand("mismatch"))
        self.assertEqual(parse_repl_command("dnf"), ReplCommand("dnf"))
        self.assertEqual(parse_repl_command("disconnect"), ReplCommand("disconnect"))
        self.assertEqual(parse_repl_command("status"), ReplCommand("status"))
        self.assertEqual(parse_repl_command("help"), ReplCommand("help"))
        self.assertEqual(parse_repl_command("quit"), ReplCommand("quit"))
        self.assertEqual(parse_repl_command("bogus").kind, "error")


class _SnapshotBox:
    def __init__(self, initial: dict[str, object]) -> None:
        self.payload = initial


def _start_fake_snapshot_http(box: _SnapshotBox) -> tuple[http.server.ThreadingHTTPServer, str]:
    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            body = json.dumps(box.payload).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, format: str, *args: object) -> None:
            _ = (format, args)

    httpd = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = httpd.server_address[1]
    thread = threading.Thread(target=httpd.serve_forever, daemon=True)
    thread.start()
    return httpd, f"http://127.0.0.1:{port}/api/snapshot"


class _LoopbackWsClient:
    def __init__(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        self._reader = reader
        self._writer = writer
        self._buf = bytearray()

    @classmethod
    async def connect(cls, host: str, port: int) -> _LoopbackWsClient:
        reader, writer = await asyncio.open_connection(host, port)
        req = (
            f"GET /velocidrone HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            "Upgrade: websocket\r\n"
            "Connection: Upgrade\r\n"
            "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
            "Sec-WebSocket-Version: 13\r\n\r\n"
        ).encode("ascii")
        writer.write(req)
        await writer.drain()
        headers = await asyncio.wait_for(reader.readuntil(b"\r\n\r\n"), timeout=3.0)
        assert b"101 Switching Protocols" in headers
        return cls(reader, writer)

    async def send_masked(self, payload: bytes, opcode: int) -> None:
        frame = _encode_masked_client_frame(payload, opcode, b"\x01\x02\x03\x04")
        self._writer.write(frame)
        await self._writer.drain()

    async def read_frame(self, timeout: float = 3.0) -> WsFrame | None:
        decoded = decode_ws_frame(bytes(self._buf))
        while decoded is None:
            chunk = await asyncio.wait_for(self._reader.read(4096), timeout=timeout)
            if not chunk:
                return None
            self._buf.extend(chunk)
            decoded = decode_ws_frame(bytes(self._buf))
        frame, consumed = decoded
        del self._buf[:consumed]
        return frame

    async def read_json_frame(self, timeout: float = 3.0) -> dict[str, object]:
        frame = await self.read_frame(timeout=timeout)
        assert frame is not None and frame.opcode == WS_OP_BINARY
        parsed = json.loads(frame.payload.decode("utf-8"))
        assert isinstance(parsed, dict)
        return parsed

    async def collect_heat_messages(self, timeout: float = 4.0) -> list[dict[str, object]]:
        messages: list[dict[str, object]] = []
        done = False
        while not done:
            msg = await self.read_json_frame(timeout=timeout)
            messages.append(msg)
            racestatus = msg.get("racestatus")
            if isinstance(racestatus, dict) and racestatus.get("raceAction") == "race finished":
                done = True
        return messages

    async def close(self) -> None:
        try:
            self._writer.close()
            await self._writer.wait_closed()
        except OSError:
            pass


def _collect_racedata_pilots(messages: list[dict[str, object]]) -> set[str]:
    names: set[str] = set()
    for msg in messages:
        racedata = msg.get("racedata")
        if isinstance(racedata, dict):
            names.update(racedata.keys())
    return names


def _last_racedata_snapshot(messages: list[dict[str, object]]) -> dict[str, dict[str, object]]:
    last: dict[str, dict[str, object]] = {}
    for msg in messages:
        racedata = msg.get("racedata")
        if isinstance(racedata, dict):
            last = racedata  # type: ignore[assignment]
    return last


class SimServerIntegrationTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self) -> None:
        self._logs: list[str] = []
        self._box = _SnapshotBox(
            {
                "meta": {"phase": "timeTrials"},
                "activeHeat": None,
                "bracket": {"finals": []},
            }
        )
        self._httpd, self._api_url = _start_fake_snapshot_http(self._box)
        self._server: SimServer | None = None
        self._clients: list[_LoopbackWsClient] = []

    async def asyncTearDown(self) -> None:
        for client in self._clients:
            await client.close()
        if self._server is not None:
            await self._server.stop()
        self._httpd.shutdown()
        self._httpd.server_close()

    async def _start_server(self, **overrides: object) -> SimServer:
        options: dict[str, object] = {
            "lap_seconds": 12.0,
            "pilots": 6,
            "track": "Loopback Stadium",
            "group_size": 3,
            "tt_rounds": 1,
            "laps": 2,
            "gates": 3,
            "speed": 800.0,
            "host": "127.0.0.1",
            "port": 0,
            "vd_api": self._api_url,
            "auto": False,
            "auto_delay": 0.02,
            "poll_interval": 0.03,
            "poll_timeout": 1.0,
        }
        options.update(overrides)
        cfg = SimServerConfig(**options)  # type: ignore[arg-type]
        server = SimServer(cfg, log_fn=self._logs.append)
        await server.start()
        self._server = server
        return server

    async def _connect_client(self, server: SimServer) -> _LoopbackWsClient:
        client = await _LoopbackWsClient.connect("127.0.0.1", server.bound_port)
        self._clients.append(client)
        session = await client.read_json_frame()
        self.assertIn("session", session)
        return client

    async def test_tt_bracket_pause_and_dynamic_bump_up_finals(self) -> None:
        server = await self._start_server()
        client = await self._connect_client(server)

        await client.send_masked(b"ping", WS_OP_PING)
        pong = await client.read_frame()
        self.assertIsNotNone(pong)
        assert pong is not None
        self.assertEqual(pong.opcode, WS_OP_PONG)
        self.assertEqual(pong.payload, b"ping")

        await server.poll_once()
        self.assertTrue(await server.start_next_heat())
        tt_msgs = await client.collect_heat_messages()
        self.assertEqual(tt_msgs[0], {"racestatus": {"raceAction": "start"}})
        self.assertIn("racetype", tt_msgs[1])
        self.assertGreater(len(_collect_racedata_pilots(tt_msgs)), 0)

        # Pause in BracketPreview
        self._box.payload = {
            "meta": {"phase": "bracketPreview"},
            "activeHeat": None,
            "bracket": {"finals": []},
        }
        await server.poll_once()
        self.assertFalse(await server.start_next_heat())

        # B-Final roster picked dynamically from /api/snapshot
        self._box.payload = {
            "meta": {"phase": "finalsRunning"},
            "activeHeat": {"finalIndex": 1, "raceActive": False, "countdown": None, "pilots": []},
            "bracket": {
                "finals": [
                    {
                        "finalIndex": 0,
                        "label": "A-Final",
                        "heatsCompleted": 0,
                        "heatsTotal": 2,
                        "completed": False,
                        "standings": [{"pilotName": "Vortex", "uid": 100001}],
                    },
                    {
                        "finalIndex": 1,
                        "label": "B-Final",
                        "heatsCompleted": 0,
                        "heatsTotal": 2,
                        "completed": False,
                        "standings": [
                            {"pilotName": "Apex", "uid": 100005},
                            {"pilotName": "Cipher", "uid": 100006},
                        ],
                    },
                ]
            },
        }
        await server.poll_once()
        self.assertTrue(await server.start_next_heat())
        b_msgs = await client.collect_heat_messages()
        self.assertEqual(_collect_racedata_pilots(b_msgs), {"Apex", "Cipher"})

        # Bump-up into A-Final updates next heat roster automatically
        self._box.payload = {
            "meta": {"phase": "finalsRunning"},
            "activeHeat": {"finalIndex": 0, "raceActive": False, "countdown": None, "pilots": []},
            "bracket": {
                "finals": [
                    {
                        "finalIndex": 0,
                        "label": "A-Final",
                        "heatsCompleted": 0,
                        "heatsTotal": 2,
                        "completed": False,
                        "standings": [
                            {"pilotName": "Vortex", "uid": 100001},
                            {"pilotName": "Apex", "uid": 100005},
                        ],
                    },
                    {
                        "finalIndex": 1,
                        "label": "B-Final",
                        "heatsCompleted": 2,
                        "heatsTotal": 2,
                        "completed": True,
                        "standings": [],
                    },
                ]
            },
        }
        await server.poll_once()
        self.assertTrue(await server.start_next_heat())
        a_msgs = await client.collect_heat_messages()
        self.assertEqual(_collect_racedata_pilots(a_msgs), {"Vortex", "Apex"})

    async def test_auto_mode_pauses_on_pending_commit_and_bracket_preview(self) -> None:
        server = await self._start_server(pilots=2, group_size=2, tt_rounds=1, auto=True)
        client = await self._connect_client(server)

        tt_msgs = await client.collect_heat_messages()
        self.assertGreater(len(_collect_racedata_pilots(tt_msgs)), 0)

        # Pending commit + BracketPreview must pause auto mode
        self._box.payload = {
            "meta": {"phase": "bracketPreview"},
            "activeHeat": None,
            "bracket": {"finals": []},
        }
        await asyncio.sleep(0.12)
        self.assertFalse(server.is_heat_running())

        # Transition to FinalsRunning idle auto-launches the Final heat
        self._box.payload = {
            "meta": {"phase": "finalsRunning"},
            "activeHeat": {"finalIndex": 0, "raceActive": False, "countdown": None, "pilots": []},
            "bracket": {
                "finals": [
                    {
                        "finalIndex": 0,
                        "label": "A-Final",
                        "heatsCompleted": 0,
                        "heatsTotal": 1,
                        "completed": False,
                        "standings": [
                            {"pilotName": "Vortex", "uid": 100001},
                            {"pilotName": "Kestrel", "uid": 100002},
                        ],
                    }
                ]
            },
        }
        finals_msgs = await client.collect_heat_messages()
        self.assertEqual(_collect_racedata_pilots(finals_msgs), {"Vortex", "Kestrel"})

    async def test_fault_injection_mismatch_dnf_abort_nonhost_and_disconnect(self) -> None:
        server = await self._start_server()
        client = await self._connect_client(server)

        self._box.payload = {
            "meta": {"phase": "finalsRunning"},
            "activeHeat": {"finalIndex": 0, "raceActive": False, "countdown": None, "pilots": []},
            "bracket": {
                "finals": [
                    {
                        "finalIndex": 0,
                        "label": "A-Final",
                        "heatsCompleted": 0,
                        "heatsTotal": 3,
                        "completed": False,
                        "standings": [
                            {"pilotName": "Vortex", "uid": 100001},
                            {"pilotName": "Kestrel", "uid": 100002},
                        ],
                    }
                ]
            },
        }
        await server.poll_once()

        # 1. Roster mismatch
        await server.execute_command(ReplCommand("mismatch"))
        await server.execute_command(ReplCommand("next"))
        mismatch_msgs = await client.collect_heat_messages()
        pilots_seen = _collect_racedata_pilots(mismatch_msgs)
        self.assertIn("Vortex", pilots_seen)
        self.assertNotIn("Kestrel", pilots_seen)

        # 2. DNF
        await server.execute_command(ReplCommand("dnf"))
        await server.execute_command(ReplCommand("next"))
        dnf_msgs = await client.collect_heat_messages()
        last_snap = _last_racedata_snapshot(dnf_msgs)
        self.assertEqual(last_snap["Vortex"]["finished"], "True")
        self.assertEqual(last_snap["Kestrel"]["finished"], "False")

        # 3. Mid-heat abort
        await server.execute_command(ReplCommand("speed", 2.0))
        await server.execute_command(ReplCommand("next"))
        first_msg = await client.read_json_frame()
        self.assertEqual(first_msg, {"racestatus": {"raceAction": "start"}})
        await server.execute_command(ReplCommand("abort"))
        abort_msgs = await client.collect_heat_messages(timeout=2.0)
        actions = [
            m["racestatus"]["raceAction"]  # type: ignore[index]
            for m in abort_msgs
            if "racestatus" in m
        ]
        self.assertEqual(actions, ["abort", "race finished"])

        # 4. Non-host mode omits racestatus frames
        await server.execute_command(ReplCommand("speed", 800.0))
        await server.execute_command(ReplCommand("nonhost", True))
        await server.execute_command(ReplCommand("next"))
        # Wait until heat task completes, then drain all streamed frames
        assert server._heat_task is not None
        await asyncio.wait_for(server._heat_task, timeout=3.0)
        nonhost_msgs: list[dict[str, object]] = []
        draining = True
        while draining:
            try:
                nonhost_msgs.append(await client.read_json_frame(timeout=0.05))
            except asyncio.TimeoutError:
                draining = False
        self.assertTrue(any("racedata" in m for m in nonhost_msgs))
        self.assertFalse(any("racestatus" in m for m in nonhost_msgs))

        # 5. Forced disconnect closes socket and allows reconnect
        await server.execute_command(ReplCommand("disconnect"))
        closed_frame = await client.read_frame(timeout=2.0)
        self.assertTrue(closed_frame is None or closed_frame.opcode == WS_OP_CLOSE)
        reconnected = await self._connect_client(server)
        self.assertEqual(server.client_count, 1)
        await reconnected.close()


if __name__ == "__main__":
    unittest.main()
