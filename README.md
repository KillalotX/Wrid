# Wrid Cube Timer

**Version 0.2.0-beta** · Testing release

Wrid is a local speedcubing timer for regular cubes and the MoYu WeiLong V10 AI. The app runs on Windows with a Rust backend, a browser interface, and a SQLite database.

## Quick start

With Rust 1.95 and the Windows MSVC build tools installed, run this from the repository root in PowerShell.

```powershell
cd .\cube-app
cargo run --locked
```

Open [Wrid in your browser](http://127.0.0.1:3000). New installations use `cube-app/data/wrid.sqlite3`. An existing `cube-app/data/kaim.sqlite3` remains available after the rename.

## Current status

- **Manual timer** — press Space or use Start and Stop. Completed solves appear in Recent solves and are saved to SQLite.
- **Smart cube stream** — connect the configured MoYu cube to see live turns and read its sticker state. Raw packets and available gyroscope data are recorded locally.
- **Smart timer** — start with the cube solved and apply the displayed scramble. After Wrid verifies it, your first solve turn starts the timer. The final turn stops it, and a fresh state reading confirms the solve before saving.
- **Solve sync** — completed solves are queued locally and synchronized to the Synology Rust server when reachable, with UUID-based duplicate protection and JSON export fallback.
- **Sessions and history** — create sessions, view detailed scrambles and moves, and review server-calculated single/Ao statistics.
- **CFOP splits (beta)** — review Cross, F2L, OLL, PLL, and AUF with a color-coded timeline, estimated recognition gaps, and stage-colored moves.

Live move telemetry, facelet reporting, automatic timing, and NAS synchronization have been verified on the physical cube. CFOP splits have been verified against a recorded solve. csTimer import remains planned.

## Project files

- [Rust app guide](cube-app/README.md) for timer controls, cube checks, and configuration.
- [Synology setup](cube-app/SYNOLOGY.md) for the first Docker Compose deployment.
- [Python Bluetooth diagnostics](moyu_v10_diagnostics/README.md) for the standalone protocol test tool.
- [Project plan](PROJECT_PLAN.md), [decisions](DECISIONS.md), and [risks](RISKS.md) for the roadmap and design history.

The app version is defined in [Cargo.toml](cube-app/Cargo.toml).
