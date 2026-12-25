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

## Features

- **Timer.** Use Space or Start/Stop in Manual mode. In Smart cube mode, Wrid verifies the scramble, starts on your first turn, and saves after the cube confirms the solved state.
- **Scramble guidance.** The current move is larger and yellow-green, upcoming moves are white, and completed moves are gray. Wrong turns insert a red correction into the sequence. A half-finished double turn turns orange.
- **Inspection and CFOP.** Optional inspection tracking starts a 15-second countdown after scramble verification. During the solve, Cross through PLL check off as you reach them. History shows the full split timeline, estimated recognition gaps, and the PLL case and sticker pattern. The PLL split includes final alignment (AUF).
- **History.** Browse 50 numbered solves at a time, load more by scrolling, or toggle **Best solves** to sort by fastest time. The recorded-move display combines same-direction quarter-turn pairs such as `D D` into `D2` within a stage. Raw turns and TPS are preserved.
- **Stats.** Review recent stacked splits, time distributions with adjustable bins and a PLL filter, median stage comparisons, and inspection and cross-to-pair charts. Stats defaults to the current session, and clicking a recent split bar opens that solve in History.
- **Storage and sync.** Solves are saved in SQLite and can sync to the Synology server with UUID-based duplicate protection. Pending sync records can also be exported as JSON. Wrid stores PLL execution, estimated recognition, and final alignment separately for per-case averages.

The page header shows the running build version. Database migrations run automatically on startup. For Docker deployment, see the [Synology setup guide](cube-app/SYNOLOGY.md).

## Project files

- [Rust app guide](cube-app/README.md) for timer controls, cube checks, and configuration.
- [Synology setup](cube-app/SYNOLOGY.md) for the first Docker Compose deployment.
- [Python Bluetooth diagnostics](moyu_v10_diagnostics/README.md) for the standalone protocol test tool.
- [Project plan](PROJECT_PLAN.md), [decisions](DECISIONS.md), and [risks](RISKS.md) for the roadmap and design history.

The app version is defined in [Cargo.toml](cube-app/Cargo.toml).
