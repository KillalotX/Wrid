# Wrid Cube Timer

**Version 0.3.0-beta** · Testing release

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
- **Smart cube connection.** Connect from the sidebar and see the cube's battery percentage when it reports one.
- **Inspection and CFOP.** Optional inspection tracking starts a 15-second countdown after scramble verification. During the solve, Cross through PLL check off as you reach them. History shows split times, estimated recognition gaps, and OLL and PLL case diagrams. The PLL split includes final alignment (AUF).
- **History.** Browse numbered solves, sort by fastest time, filter favorites, and add comments. **Move timings** shows the raw turns and cube-reported intervals. TPS counts half turns and recognized M slices as single moves.
- **Stats.** Compare stage times with recent medians, explore timing trends and inspection, and view OLL and PLL case distributions with expected frequencies. The session selector applies to every tab.
- **PLL trainer.** Learn an algorithm with a guided sequence, drill a specific case, or practice random cases. Save alternate algorithms and mark cases you know.
- **Storage and sync.** SQLite stores solves, comments, favorites, and trainer progress. Configured clients upload solves and exchange the trainer library and Known checkmarks with Synology. Pending solves can also be exported as JSON.

The page header shows the running build version. Database migrations run automatically on startup. For Docker deployment, see the [Synology setup guide](cube-app/SYNOLOGY.md).

## Project files

- [Rust app guide](cube-app/README.md) for timer controls, cube checks, and configuration.
- [Synology setup](cube-app/SYNOLOGY.md) for the first Docker Compose deployment.
- [Python Bluetooth diagnostics](moyu_v10_diagnostics/README.md) for the standalone protocol test tool.
- [Project plan](PROJECT_PLAN.md), [decisions](DECISIONS.md), and [risks](RISKS.md) for the roadmap and design history.

The app version is defined in [Cargo.toml](cube-app/Cargo.toml).
