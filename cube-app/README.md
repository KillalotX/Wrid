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

1. Disconnect the cube from other apps, turn a face to wake it, then click **Connect cube** in the sidebar. Wrid uses the configured cube `WCU_MY32_7170` at `CF:30:16:01:71:70` and validates its advertisement before initializing.
2. The sidebar Bluetooth icon turns blue and shows the battery percentage once reported. Under **Settings → Smart cube → Stream details**, compare a known sequence of turns with the displayed moves. The first packet can include history from before the connection, so the live count starts after the first packet.
3. Put the physical cube into a solved state and click **Read cube state**. Compare the displayed facelets with the cube. Make one known turn, request state again, and compare the changed facelets. Faces are shown as `F`, `B`, `U`, `D`, `L`, and `R` using the cube's standard orientation with green front and white up.

A parsed facelet response establishes that the cube reported a state. The physical comparison establishes whether that state is correct. The interface tracks move telemetry and state reporting separately.

The Rust codec checks recorded V10 packets and compares its outgoing requests with independent calculations for the configured cube. Every received notification is stored in SQLite with its original bytes, host UTC and monotonic receive times, and decoded data when available. Cube move intervals are recorded separately from host timestamps. [Packet format](https://github.com/lukeburong/weilong-v10-ai-protocol), [Source capture vectors](https://github.com/aricneto/moyu_v10_rescue/blob/master/tests/test_crypto_vectors.py)

## Time a solve

Choose **Manual** in Settings. Click **Start** or press **Space**, then do the same to stop. Elapsed time is measured in the browser and the solve is queued locally before it is sent to SQLite. A failed save can be retried from the timer. The save endpoint accepts retries with the same ID and data and rejects conflicting reuse of the ID. Solves are saved to the active session, which you can change in Settings.

## Time a smart cube solve

1. Select **Smart cube** in Settings, connect the cube, and solve it physically. In **Timer**, click **New scramble**. Wrid reads a fresh solved snapshot before displaying a 20-move practice scramble.
2. With white up and green facing you, apply the displayed scramble relative to those centers. A wrong-face turn inserts its inverse as the next instruction. Same-face turns combine modulo four, so turning `R'` when `R` is next leaves `R2` to do. The first quarter-turn of a double turn makes its token orange.
3. Hold still while Wrid verifies the scrambled state. If **Track inspection time** was enabled in Settings before this scramble, a 15-second countdown appears. It holds at zero without applying a penalty, and the full inspection interval is still recorded.
4. Begin solving. The first turn starts the timer. Cross, four F2L steps, and OLL check off once reached. The final turn stops the timer and PLL checks off once the solved state is confirmed and saved.

Elapsed time uses the Rust host's monotonic notification timestamps. When several turns arrive together, the cube-reported intervals estimate the earlier turns within that packet. State reply time is excluded. A gap outside the available history, an unknown turn, a mismatched snapshot, or a disconnect leaves the attempt marked for review. The underlying notifications are retained in SQLite, and the attempt does not appear as a verified solve.

## Review solves and stats

Choose a solve in **History** to see its scramble, recorded turns, split times, and estimated recognition gaps. The list keeps session numbers when sorting by fastest time or filtering to favorites. Mark a favorite or add a comment after a solve or in History. Hover over OLL or PLL to see the case, sticker pattern, and timing breakdown. AUF is part of the PLL bar. **Move timings** shows raw turns and cube-reported intervals. The move display combines half turns and inferred M slices within a stage.

**Stats** shows up to 30 recent split bars, solve-time distributions with adjustable bins, and stage comparisons. The OLL and PLL distribution tabs show observed and expected frequencies for each case. Stats starts with the current session. Choose another session or **All sessions** to change the scope. Comparisons use the previous 50 eligible samples by default, with a same-case PLL baseline of up to 20 samples. Skipped stages are excluded from the baseline.

The inspection scatter plot highlights the latest tracked solve. Tracking is off by default, and solves without an inspection value still count toward other stats. The cross-to-pair chart measures the interval from cross completion to the next recorded turn. Its dashed line is the adjustable target.

The stats API exposes chart data at `/api/v1/stats/analysis` and per-case averages at `/api/v1/stats/pll`. Wrid backfills OLL, PLL, and move counts on startup when older solves have the data needed to calculate them. [Synology setup](SYNOLOGY.md) covers the optional sync server.

## PLL trainer

Connect the cube from the sidebar, solve it, then open **Trainer**. Hold it white down and green in front for the setup. The trainer checks the physical cube at the start, after setup, and at the finish.

- **Learn** guides you through a selected case and its algorithm without a clock.
- **Random drill** picks a PLL and a random U alignment. Recognition starts when the setup is verified and ends on the first turn. Execution runs from the first turn to the final turn, including AUF. The case name and algorithm appear after completion.
- **Case drill** repeats a selected case and records execution time.

Use the **Algorithm** picker in Learn or Case drill to choose a variant. Your browser remembers a choice per case and mode. The setup reverses the selected algorithm in Wrid's fixed cube frame. The **+** button saves a named variant to local SQLite after Wrid checks that it produces the chosen PLL. You can paste face turns, M, wide turns, and x/y/z rotations. The move guide converts regrips and wide turns to equivalent turns in the tracked frame. [Standard algorithms](https://cubedojang.com/pdf/en/pll.pdf), [alternative algorithms](https://speedcubing.org/pages/full-pll)

**Remove algorithm** removes the selected saved entry from the picker. Check off cases you know in the case list. Saved algorithms and Known checkmarks sync to and from Synology using the same connection as solve sync, with changes saved locally while the NAS is offline.

The M pairing threshold in **Settings** applies to trainer attempts. A threshold of 0 shows equivalent outer turns in the Learn guide. Completed trainer attempts are saved in their own local SQLite table. Each case shows the latest 15 drill times and a histogram of all its drills. Regular-solve PLL data is displayed separately. [PLL algorithm reference](https://cubedojang.com/pdf/en/pll.pdf)

## Run tests

```powershell
cargo test --locked
```
