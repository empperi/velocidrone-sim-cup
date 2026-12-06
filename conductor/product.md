# Product Overview — Velocidrone Simulator Racing Cup Tracker

## Vision
Provide a reliable, zero-friction race management, live spectator tracking, broadcast overlay, and season standings suite for multiplayer **Velocidrone** FPV drone racing cups—at effectively zero cloud infrastructure cost.

## Target Users
1. **Race Director (RD):** Hosts multiplayer Velocidrone race nights. Needs an intuitive, keyboard-driven Terminal UI (TUI) that tracks multi-attempt Time Trials, computes bump-up ("Christmas Tree") Finals brackets automatically, alerts on wrong-pilot lobby spawns, recovers cleanly from crashes/disconnects, and exports final event results without touching spreadsheets mid-race.
2. **Live Spectators:** Follow ongoing race nights in real time via a lightweight web page showing active heat laps/splits, Time Trial leaderboards, and Finals progression brackets.
3. **Cup Competitors & Community:** Browse season-long Cup Standings and drill into historical race brackets via fast, purely static web pages.
4. **Stream Broadcasters (Future Phase):** Add clean, low-latency live race overlays into OBS Studio using an OBS Browser Source backed by the local CLI's WebSocket server.

## Core Capabilities
- **Lossless Telemetry Recording & Deterministic Replay:** Every Velocidrone WebSocket session is recorded verbatim to append-only `.jsonl` files, enabling post-race recovery and deterministic offline testing.
- **Live Multi-Pilot Time Trials:** Tracks rolling best 3-consecutive-lap times across unlimited heats until closed by the Race Director, with inclusive fallback seeding (`2-lap` → `1-lap` → `gate count`) so beginners still enter Finals.
- **Automated Bump-Up Finals ("Christmas Tree"):** Seeds pilots into A–Z Finals (configurable group size `N = 4..6`, `floor(N/2)` bump-up advancement, automatic lowest-final oversizing so no final eliminates just 1 pilot), scores `1..5` heats per Final, handles cut-short heats by gate count, and breaks ties strictly by Time Trial rank.
- **Environment-Agnostic Single-Event CLI:** Runs on Windows, Linux, macOS, or headless SSH servers with zero coupling to GitHub or Firebase Hosting.
- **Near-Zero-Cost Cloud & Static Web Frontend:** Vue 3 app serving live updates via Firebase Realtime Database subtree `PATCH` writes and compiling season-wide Cup Standings into pure static HTML via GitHub Actions + Firebase Hosting.
