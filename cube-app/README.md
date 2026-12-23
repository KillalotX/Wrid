# Wrid Cube Timer

Wrid is a Rust application with a local browser interface and a SQLite database. The first milestone collects live data from the MoYu WeiLong V10 AI, saves manual solve times, and displays the cube's reported facelet state for comparison with the physical cube.

## Run on Windows

Open PowerShell in the repository root and run the following.

```powershell
cd .\cube-app
cargo run --locked
```

Open [the local Wrid interface](http://127.0.0.1:3000). The project uses Rust 1.95 and the Windows MSVC build tools. Cargo downloads dependencies on the first build. Use `WRID_PORT` to choose another port or `WRID_DB_PATH` to choose another database file. By default, migrations run at startup and create `data/wrid.sqlite3` relative to the application working directory. If `data/kaim.sqlite3` already exists, Wrid continues using it until you choose a different database path or create `data/wrid.sqlite3`.

The app binds to loopback. Windows handles Bluetooth on the same machine as the Rust process, with telemetry sent to the browser over a local event stream. The Python diagnostic is a separate project.

## Check the physical cube

1. Disconnect the cube from other apps, turn a face to wake it, then click **Connect cube**. The first version uses the known cube `WCU_MY32_7170` at `CF:30:16:01:71:70` and validates its advertisement before initializing.
2. Wait for **Streaming**, then make a known series of single turns. Compare their order and direction with the displayed moves. The first packet can include history from before the connection, so the live count starts after the first packet.
3. Put the physical cube into a solved state and click **Read cube state**. Compare the displayed facelets with the cube. Make one known turn, request state again, and compare the changed facelets. Faces are shown as `F`, `B`, `U`, `D`, `L`, and `R` using the cube's standard orientation with green front and white up.

A parsed facelet response establishes that the cube reported a state. The physical comparison establishes whether that state is correct. The interface tracks move telemetry and state reporting separately.

The Rust codec checks recorded V10 packets and compares its two outgoing requests with independent calculations for the configured cube. Every received notification is stored in SQLite with its original bytes, host UTC and monotonic receive times, and decoded data when available. Cube move intervals are recorded separately from host timestamps. [Packet format](https://github.com/lukeburong/weilong-v10-ai-protocol), [Source capture vectors](https://github.com/aricneto/moyu_v10_rescue/blob/master/tests/test_crypto_vectors.py)

## Time a solve

Click **Start** or press **Space**, then do the same to stop. Elapsed time is measured in the browser and the solve is queued locally before it is sent to SQLite. A failed save can be retried from the timer. The save endpoint accepts retries with the same ID and data and rejects conflicting reuse of the ID. Manual and smart solves appear in the **Main** session. Optional solve and telemetry fields are in the migration for later features.

## Time a smart cube solve

1. Connect the cube and solve it physically. In the timer, select **Smart cube** and click **New scramble**. Wrid reads a fresh solved snapshot before displaying a 20-turn practice scramble.
2. With white up and green facing you, apply the displayed scramble. Read every move relative to those centers. Hold still when the matching state is being checked. **Scramble verified** means the cube's fresh snapshot matches the requested position.
3. Begin solving. The first turn starts the timer. The final turn stops it when the reconstructed state is solved. Hold the cube still until the final state is confirmed and the solve appears in **Recent solves**.

Elapsed time uses the Rust host's monotonic notification timestamps. When several turns arrive together, the cube-reported intervals estimate the earlier turns within that packet. State reply time is excluded. A gap outside the available history, an unknown turn, a mismatched snapshot, or a disconnect leaves the attempt marked for review. The underlying notifications are retained in SQLite, and the attempt does not appear as a verified solve.

The cube reports turns, timing fields, and facelets. CFOP splits will be calculated by analyzing intermediate states in Wrid. This requires choosing the cross color and deciding how to handle steps that overlap or are skipped. The automatic timer currently records the solve and its turns.

```powershell
cargo test --locked
```
