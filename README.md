# KAIM Cube Timer

**Version 0.1.0** · Early development

KAIM is a local speedcubing timer for regular cubes and the MoYu WeiLong V10 AI. The app runs on Windows with a Rust backend, a browser interface, and a SQLite database.

## Quick start

With Rust 1.95 and the Windows MSVC build tools installed, run this from the repository root in PowerShell.

```powershell
cd .\cube-app
cargo run --locked
```

Open [KAIM in your browser](http://127.0.0.1:3000). The app creates `cube-app/data/kaim.sqlite3` on first run.

## Current status

- **Manual timer** — press Space or use Start and Stop. Completed solves appear in Recent solves and are saved to SQLite.
- **Smart cube stream** — connect the configured MoYu cube to see live turns and read its sticker state. Raw packets and available gyroscope data are recorded locally.
- **Smart timer** — start with the cube solved, choose **Smart cube → New scramble**, and apply the practice scramble. After KAIM verifies the scramble, your first solve turn starts the timer. The final turn stops it, and a fresh state reading confirms the solve before saving.

Live move telemetry and facelet reporting have been observed on the physical cube. The full automatic solve flow has passed replay and browser tests and still needs an end-to-end hardware check. CFOP splits, csTimer import, and NAS sync are planned.

## Project files

- [Rust app guide](cube-app/README.md) for timer controls, cube checks, and configuration.
- [Python Bluetooth diagnostics](moyu_v10_diagnostics/README.md) for the standalone protocol test tool.
- [Project plan](PROJECT_PLAN.md), [decisions](DECISIONS.md), and [risks](RISKS.md) for the roadmap and design history.

The app version is defined in [Cargo.toml](cube-app/Cargo.toml).
