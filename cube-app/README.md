# Wrid Cube Timer

Wrid is a Rust application with a local browser interface and a SQLite database. It supports manual timing, automatic timing with the MoYu WeiLong V10 AI, and CFOP solve analysis.

## Run on Windows

Open PowerShell in the repository root and run the following.

```powershell
cd .\cube-app
cargo run --locked
```

Open [the local Wrid interface](http://127.0.0.1:3000). The project uses Rust 1.95 and the Windows MSVC build tools. Cargo downloads dependencies on the first build. Use `WRID_PORT` to choose another port or `WRID_DB_PATH` to choose another database file. By default, migrations run at startup and create `data/wrid.sqlite3` relative to the application working directory. If `data/kaim.sqlite3` already exists, Wrid continues using it until you choose a different database path or create `data/wrid.sqlite3`.

The app binds to loopback. Windows handles Bluetooth on the same machine as the Rust process, with telemetry sent to the browser over a local event stream. The Python diagnostic is a separate project.

## Check the physical cube

1. Disconnect the cube from other apps, turn a face to wake it, then go to **Settings → Smart cube → Connect cube**. Wrid uses the configured cube `WCU_MY32_7170` at `CF:30:16:01:71:70` and validates its advertisement before initializing.
2. Wait for **Streaming**, then make a known series of single turns. Compare their order and direction with the displayed moves. The first packet can include history from before the connection, so the live count starts after the first packet.
3. Put the physical cube into a solved state and click **Read cube state**. Compare the displayed facelets with the cube. Make one known turn, request state again, and compare the changed facelets. Faces are shown as `F`, `B`, `U`, `D`, `L`, and `R` using the cube's standard orientation with green front and white up.

A parsed facelet response establishes that the cube reported a state. The physical comparison establishes whether that state is correct. The interface tracks move telemetry and state reporting separately.

The Rust codec checks recorded V10 packets and compares its two outgoing requests with independent calculations for the configured cube. Every received notification is stored in SQLite with its original bytes, host UTC and monotonic receive times, and decoded data when available. Cube move intervals are recorded separately from host timestamps. [Packet format](https://github.com/lukeburong/weilong-v10-ai-protocol), [Source capture vectors](https://github.com/aricneto/moyu_v10_rescue/blob/master/tests/test_crypto_vectors.py)

## Time a solve

Choose **Manual** in Settings. Click **Start** or press **Space**, then do the same to stop. Elapsed time is measured in the browser and the solve is queued locally before it is sent to SQLite. A failed save can be retried from the timer. The save endpoint accepts retries with the same ID and data and rejects conflicting reuse of the ID. Solves are saved to the active session, which you can change in Settings.

## Time a smart cube solve

1. Select **Smart cube** in Settings, connect the cube, and solve it physically. In **Timer**, click **New scramble**. Wrid reads a fresh solved snapshot before displaying a 20-move practice scramble.
2. With white up and green facing you, apply the displayed scramble relative to those centers. A wrong-face turn inserts its inverse as the next instruction. Same-face turns combine modulo four, so turning `R'` when `R` is next leaves `R2` to do. The first quarter-turn of a double turn makes its token orange.
3. Hold still while Wrid verifies the scrambled state. If **Track inspection time** was enabled in Settings before this scramble, a 15-second countdown appears. It holds at zero without applying a penalty, and the full inspection interval is still recorded.
4. Begin solving. The first turn starts the timer. Cross, four F2L steps, and OLL check off once reached. The final turn stops the timer and PLL checks off once the solved state is confirmed and saved.

Elapsed time uses the Rust host's monotonic notification timestamps. When several turns arrive together, the cube-reported intervals estimate the earlier turns within that packet. State reply time is excluded. A gap outside the available history, an unknown turn, a mismatched snapshot, or a disconnect leaves the attempt marked for review. The underlying notifications are retained in SQLite, and the attempt does not appear as a verified solve.

## Review solves and stats

Choose a solve in **History** to see its scramble, recorded turns, split times, and estimated recognition gaps. The list loads 50 solves at a time and keeps their session numbers when switching between newest and fastest. Hover over the PLL segment to see the case and sticker pattern. AUF is part of the PLL bar. The move display combines pairs such as `D D` or `D' D'` into `D2` when both turns belong to the same stage.

**Stats** shows up to 30 recent split bars, solve-time distributions with adjustable bins, and stage comparisons. It starts with the current session. Choose another session or **All sessions** to change the scope. Comparisons use the previous 50 eligible samples by default, with a same-case PLL baseline of up to 20 samples. Skipped stages are excluded from the baseline.

The inspection scatter plot highlights the latest tracked solve. Tracking is off by default, and solves without an inspection value still count toward other stats. The cross-to-pair chart measures the interval from cross completion to the next recorded turn. Its dashed line is the adjustable target.

The stats API exposes chart data at `/api/v1/stats/analysis` and per-case averages at `/api/v1/stats/pll`. Eligible older solves are backfilled with PLL results on startup. [Synology setup](SYNOLOGY.md) covers the optional sync server.

## Run tests

```powershell
cargo test --locked
```
