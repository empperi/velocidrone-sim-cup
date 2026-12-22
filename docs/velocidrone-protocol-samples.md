# Velocidrone Protocol Samples & Wire Specification

This document archives verified WebSocket payloads captured from live Velocidrone sessions on 2026-12-06 via `vd-cli capture` and analyzed via `vd-cli inspect`.

## Archived Ground-Truth Fixtures (`testdata/captures/`)

| Fixture File | Scenario | Frames | Highlights |
| :--- | :--- | ---: | :--- |
| `testdata/captures/solo_race_manager_abort.jsonl` | Solo Race Manager | 120 | `3..0` countdown, `StartFinishGate: "True"`, `lap=1..3`, `abort` + `race finished` |
| `testdata/captures/multiplayer_non_host_3pilots.jsonl` | Non-host 3-pilot multiplayer | 181 | Cumulative `racedata` snapshots (`2Stroke`, `Empperi`, `MRzepa83`), `lap="0"` holeshot |
| `testdata/captures/multiplayer_race_manager_2finishes_1abort.jsonl` | Host multiplayer (2 full 3-lap races + 1 abort) | 379 | `session` lobby metadata, `5..0` countdown, `finished="True"` at `lap=3, gate=57` |

## Verified Wire Protocol Notes

1. **Transport & Endpoint:** Velocidrone binds its WebSocket server to the host's LAN IPv4 interface at `ws://<lan-ip>:60003/velocidrone` (rejecting `/` with `400 Bad Request`) and transmits UTF-8 JSON payloads inside **WebSocket binary frames (`ws_binary`)**.
2. **Lobby Metadata (`session`):** Emitted on lobby setup/updates; `trackName` encodes spaces as `+` (e.g., `"2025+The+World+Games"`).
3. **Race Lifecycle (`racestatus`, `racetype`, `countdown`, `FinishGate`):** Emitted only when the connected simulator is the Race Manager/host:
   - Start: `racestatus.raceAction = "start"`, followed by `racetype`, `countdown` (`"5".."0"` in multiplayer or `"3".."0"` in solo), and `FinishGate.StartFinishGate` (`"True"`/`"False"`).
   - Clean finish: `racedata` flips `"finished": "True"` on the final gate (`lap=3, gate=57` in the 3-lap capture; `lap` does not roll over to `4`), followed by `racestatus.raceAction = "race finished"`.
   - Aborted heat: `racestatus.raceAction = "abort"` immediately followed by `racestatus.raceAction = "race finished"`.
4. **Cumulative `racedata` Snapshots:** Keyed dynamically by pilot name (`colour`, `finished`, `gate`, `lap`, `position`, `time` as JSON strings; `uid` as integer). Every gate pass by any pilot re-emits all pilots who have passed gate 1 so far; `time` is cumulative heat seconds (e.g. `"166.040"`). On tracks with a separate start gate, pilots start at `lap: "0", gate: "1"` before entering `lap: "1"`; when `StartFinishGate == "True"`, gate 1 starts at `lap: "1"`.
5. **80-Second Idle-Client Socket Resets & Keep-Alive:** Velocidrone's WebSocket server resets any client socket that sends nothing for **80.000 seconds** (±1–3 ms) with `Connection reset without closing handshake`, even while `racedata` is actively streaming. To prevent mid-heat reconnect blind spots, `vd-protocol` sends `{"command":"ping"}` text keep-alive frames every **5 seconds** by default (configurable via `[velocidrone].keepalive_ms` or `--keepalive-ms`; `0` disables), and `vd-cli capture` auto-reconnects if a transport drop still occurs. Live-verified on 2026-12-22 (`213.628s`, 1 connection, 0 disconnects, no ping-reply frame emitted).
6. **Additional Optional Payloads (2026-12-22 Update):** Velocidrone also emits `raceinfo` (`{track_id, race_mode}`) and `lapdata` (`{uid, lap, laptime, bestlap, time, finished, crashed}`); both are safely parsed as `VelocidroneEvent::Unknown` and ignored by `vd-core` without affecting race state.

---

# Velocidrone Protocol Inspection Report

## Session Overview

- **Session Start (UTC):** `2026-12-06T14:12:11Z`
- **Duration:** `+06:28.829` (388.829s)
- **Target URL:** `ws://192.168.1.131:60003/velocidrone`
- **CLI Version:** `0.1.0`
- **Connections:** 5 connected, 4 disconnected
- **Text Frames (`ws_text`):** 0 total (379 valid JSON, 0 non-JSON)
- **Binary Frames (`ws_binary`):** 379
- **Valid JSON Payloads (text + binary):** 379
- **Average Frame Rate:** 0.97 Hz
- **Peak 1s Frame Rate:** 5 msg/s

## Operator Markers

_None recorded._

## JSON Message Shapes

### Shape 1 (`count: 336`)

- **Signature:** `{racedata: {Empperi: {colour: string, finished: string, gate: string, lap: string, position: string, time: string, uid: int}}}`

```json
{
  "racedata": {
    "Empperi": {
      "colour": "FFA300",
      "finished": "False",
      "gate": "1",
      "lap": "1",
      "position": "1",
      "time": "2.105",
      "uid": 232247
    }
  }
}
```

### Shape 2 (`count: 18`)

- **Signature:** `{countdown: {countValue: string}}`

```json
{
  "countdown": {
    "countValue": "5"
  }
}
```

### Shape 3 (`count: 10`)

- **Signature:** `{spectatorChange: string}`

```json
{
  "spectatorChange": "Empperi"
}
```

### Shape 4 (`count: 7`)

- **Signature:** `{racestatus: {raceAction: string}}`

```json
{
  "racestatus": {
    "raceAction": "start"
  }
}
```

### Shape 5 (`count: 3`)

- **Signature:** `{FinishGate: {StartFinishGate: string}}`

```json
{
  "FinishGate": {
    "StartFinishGate": "True"
  }
}
```

### Shape 6 (`count: 3`)

- **Signature:** `{racetype: {raceFormat: string, raceLaps: string, raceMode: string}}`

```json
{
  "racetype": {
    "raceFormat": "NORMAL",
    "raceLaps": "3",
    "raceMode": "THREE_LAP_SINGLE_CLASS"
  }
}
```

### Shape 7 (`count: 2`)

- **Signature:** `{session: {RaceMode: string, playerName: string, quadSize: string, quadType: string, raceLength: string, sceneryTitle: string, sessionName: string, trackName: string}}`

```json
{
  "session": {
    "RaceMode": "Single Class",
    "playerName": "Empperi",
    "quadSize": "5inch",
    "quadType": "AUTO",
    "raceLength": "3",
    "sceneryTitle": "Football Stadium",
    "sessionName": "blabla",
    "trackName": "2025+The+World+Games"
  }
}
```

