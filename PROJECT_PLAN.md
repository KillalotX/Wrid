# Smart Cube Timer & Analysis — Project Plan

**Revision:** 0.2 — 2026-12-15  
**Status:** Local Rust starter application in development.

## 1. Purpose

Build a personal speedcubing timer and analysis platform for regular cubes and Bluetooth smart cubes. Start with a simple usable web interface and a Rust backend hosted on a Synology NAS. Develop incrementally based on actual use rather than locking down every feature upfront.

The long-term goal is to identify which aspects of solving offer the greatest opportunity for improvement, not merely display solve times.

## Current milestone — Cube stream first

1. Connect the MoYu V10 AI from the Windows machine that hosts the local Rust application. Stream and preserve raw packets, move counters, timings and gyroscope data. Expose a separate action to read facelet state.
2. Provide a basic manual Start/Stop timer in the browser, independent of the cube. Save completed solves to the local SQLite database. Include the planned fields now, with optional fields left empty until their features use them.
3. Use a simple browser interface for connection, stream checks, timer and recent solves. Verify actual move data against physical turns and compare reported states against a known solved and turned cube before calling the cube fully functional.

This changes the implementation order in the original Phase 1 plan below. NAS deployment, multi-device synchronization, offline app caching, statistics and analysis remain future milestones. See ADR-010 for the local Bluetooth architecture.

The next local increment adds an opt-in smart timer. Start from a reported solved cube, verify a practice scramble against a fresh snapshot, start on the first solve turn, and stop on the turn that completes the cube. Save the solve after the final snapshot agrees. Derive CFOP splits later from the retained intermediate states and move timings.

## 2. Mandatory requirements

- Fully functional manual timer without a smart cube, on desktop and phone.
- Support the MoYu WeiLong WRM V10 AI as an optional enhanced data source.
- Preserve all available original solve data, including timestamped moves and intermediate states (stored directly or reconstructable).
- Timing and Bluetooth must not depend on network latency or NAS availability.
- Save completed solves locally before attempting upload; retain pending data until durable server acknowledgment.
- Automatic retries, manual Sync Now action, visible pending count and sync status.
- No lost or duplicated solves during normal retries, reconnects or concurrent use across devices.
- Sessions, equipment identification, penalties and historical averages including Ao100, Ao500 and Ao1000.
- Import existing csTimer history in a later phase.
- Keep backend logic independent of the frontend; permit native clients later.
- Preserve raw data independently of derived analysis so historical solves can be reprocessed.

## 3. Proposed architecture

```text
 Windows browser / Android browser (later native clients)
   Local timer + BLE adapter + persistent upload queue
   Cached application, scrambles and selected history
                       |
              HTTPS / REST API
          Home LAN or WireGuard VPN
                       |
              Synology NAS / Docker
             Rust backend (Axum)
       Sessions / statistics / analysis / sync
                       |
             SQLite persistent volume
```

The NAS is the central authoritative store. Google Drive sync is deferred; it is not required for the initial self-hosted design. The browser remains responsible for time-critical input and Bluetooth. Native Android or Windows clients can later use the same API with application-managed local storage.

### Proposed stack

| Component | Choice |
|---|---|
| Backend | Rust, Axum, Tokio |
| Database | SQLite, SQLx, migrations |
| Serialization / logging | Serde / Tracing |
| Identifiers | UUID v4 |
| Frontend | HTML, CSS, vanilla JavaScript |
| Offline storage | IndexedDB |
| Offline application shell | Service worker / PWA |
| Future browser BLE | Web Bluetooth |
| Deployment | Docker Compose, persistent NAS volume |
| Remote access | Existing WireGuard infrastructure |
| Source control | Git |

These are proposed implementation choices, not immutable requirements.

## 4. Phase 1 — Standalone timer and infrastructure

**Objective:** A usable manual timer on Windows and Android browsers, with persistent solve history, basic statistics and reliable offline upload to the NAS.

### 4.1 Functionality

- [ ] Rust HTTP server, configuration, logging and health endpoint.
- [ ] SQLite database with versioned migrations.
- [ ] Responsive timer webpage with keyboard and touchscreen controls.
- [ ] Hold-to-arm, release-to-start and press-to-stop state machine; prevent accidental repeated events.
- [ ] Inspection timer and configurable inspection behavior; support +2 and DNF.
- [ ] 3x3 scramble generation; locally generated or cached scrambles available offline.
- [ ] Basic session creation and selection; optional cube identification.
- [ ] Recent solves, history, comments, penalty changes and deletion.
- [ ] Current Ao5, Ao12, Ao100, Ao500, Ao1000, best single and solve count.
- [ ] IndexedDB local persistence and pending upload queue.
- [ ] Automatic retry and manual Sync Now button; pending count, last successful sync and errors.
- [ ] Cached PWA shell so the timer can reopen offline after initial installation/load.
- [ ] Docker deployment on Synology, HTTPS, LAN and WireGuard access.
- [ ] Backup and restore procedure and automated verification tests.

**Out of scope:** BLE integration, csTimer import, advanced CFOP analysis, polished dashboards, native applications and Google Drive integration.

### 4.2 Milestones

| Milestone | Deliverable | Exit criterion |
|---|---|---|
| 1.1 | Rust foundation | Local server starts; health endpoint responds; logs/config work. |
| 1.2 | Database and API | Submit a solve, restart server, retrieve identical record; duplicate submission safe. |
| 1.3 | Browser timer | Complete a manual solve using keyboard or touch; scramble and penalty recorded. |
| 1.4 | Statistics and history | Rolling averages match reference calculations; history and session filters work. |
| 1.5 | Offline storage and sync | Save offline, close/reopen, reconnect and upload exactly once. |
| 1.6 | NAS deployment | Persistent container storage, HTTPS and remote VPN access verified. |
| 1.7 | Acceptance and daily use | Tests below pass on actual Windows and Android devices. |

### 4.3 First development session

Focus on milestones 1.1 and 1.2 only:

1. Initialize Git and Cargo project locally on Windows.
2. Add Axum, Tokio, SQLx, Serde, UUID and Tracing.
3. Implement configuration and `GET /api/v1/health`.
4. Add SQLite migrations and initial session/solve models.
5. Implement save and retrieve endpoints.
6. Add automated API and persistence tests, including duplicate submission.
7. Restart the executable and verify previously submitted data survives.

No Bluetooth, NAS setup or elaborate GUI is needed for this first checkpoint.

### 4.4 Suggested repository layout

```text
cube-app/
  Cargo.toml
  src/
    main.rs
    config.rs
    api/
    models/
    storage/
    scramble/
    statistics/
  migrations/
  frontend/
    index.html
    style.css
    app.js
    timer.js
    storage.js
    sync.js
    manifest.json
    sw.js
  tests/
  Dockerfile
  compose.yaml
  README.md
  .gitignore
```

Split reusable Rust logic into crates later if warranted.

### 4.5 Initial data model

| Table | Purpose |
|---|---|
| sessions | Session identity, name and settings |
| cubes | Physical cube identity and model |
| solves | Common manual and smart solve metadata |
| solve_moves | Future optional smart cube telemetry; finalize after hardware testing |

Proposed solve fields:

| Field | Type / meaning |
|---|---|
| id | UUID, generated on client |
| session_id | UUID |
| cube_id | Optional UUID |
| created_at | UTC timestamp |
| duration_ns | Integer elapsed duration |
| inspection_ns | Optional integer |
| scramble | Text |
| penalty | None / +2 / DNF |
| timing_source | Manual / smart cube |
| comment | Optional text |
| updated_at | UTC timestamp |
| deleted_at | Optional deletion marker |

Keep raw duration separate from penalty-adjusted duration. Missing telemetry is unknown, not zero. Nanosecond storage does not imply nanosecond measurement accuracy. Add revision metadata for conflict detection before enabling multi-device offline edits.

### 4.6 Proposed REST API

| Method | Endpoint | Purpose |
|---|---|---|
| GET | /api/v1/health | Backend availability |
| GET / POST | /api/v1/sessions | List / create sessions |
| GET | /api/v1/solves | Paginated history, session filters |
| PUT | /api/v1/solves/{id} | Idempotent creation or controlled update |
| DELETE | /api/v1/solves/{id} | Record deletion marker |
| POST | /api/v1/sync | Batch pending changes and acknowledgments |
| GET | /api/v1/statistics | Session statistics |
| GET | /api/v1/scramble | Generate scramble |

Define request/response contracts and error behavior before implementing clients. A repeated UUID with identical content must be safe; conflicting content must not silently overwrite an existing solve. Download changes and reconcile cached history as well as uploading pending records.

### 4.7 Timing and statistics

Use browser `performance.now()` for manual elapsed timing, independently of display refresh and wall-clock adjustments. A future native Rust client can use `std::time::Instant`. Capture input events as early as possible. Display milliseconds; actual accuracy depends on input hardware, browser and OS scheduling.

Use csTimer-compatible trimmed averages as the intended reference: remove the fastest and slowest 5% (rounded up on each side), apply penalties, treat DNF as worse than valid times and return DNF if any remain after trimming. Verify exact behavior against reference fixtures, including insufficient history and ties. Compute averages from chronological solves within the selected session.

### 4.8 Offline storage and synchronization

1. Generate a UUID and commit the complete solve to IndexedDB.
2. Attempt upload to the backend without blocking the next solve.
3. Backend commits the record transactionally and returns acknowledgment.
4. Mark the local record synchronized only after acknowledgment.
5. On failure retain the record and retry with bounded backoff.

Retry after a solve, on application open/resume, connectivity changes, periodic foreground checks and manual Sync Now. Check backend reachability rather than internet status alone. Lost acknowledgments must not create duplicates. Preserve pending edits/deletions and report conflicts rather than silently dropping them.

Cache the app shell, session selection and sufficient scramble data for offline use. Request persistent browser storage where supported; provide export of pending records as a safeguard. Background sync while the browser is closed is not guaranteed. Browser data clearing or eviction can still cause loss of unsynchronized records.

### 4.9 Minimal GUI

```text
Cube Timer                       NAS connected
Session: Main   Cube: DaYan       0 pending [Sync now]

                 R2 U' F2 ...

                    14.827
              Hold space / touch

                  OK  +2  DNF

 Ao5       Ao12      Ao100      Ao500      Ao1000

 Recent solves / history
 Last sync: 17:32:14
```

Show distinct connected, offline, syncing and failed states. Include pending count, last sync, actionable error details and manual retry. A failed local write must be clearly distinguished from a failed upload. Prioritize functionality over visual polish.

### 4.10 Acceptance tests

| Test | Expected result |
|---|---|
| Server restart / container recreation | Committed records retained |
| VPN drops during solve | Timer unaffected |
| VPN drops before upload | Solve remains locally pending |
| Server commits but acknowledgment lost | Retry produces one record only |
| Browser closes while offline | Pending records survive normal reopening |
| App opens offline after initial caching | Timer and scrambles available |
| VPN reconnects | Pending records uploaded automatically |
| Manual sync | Pending records uploaded or clear error shown |
| Two devices submit simultaneously | Both solves retained |
| Conflicting edit / deletion | Conflict handled explicitly; no silent overwrite |
| Local storage write failure | User warned; solve not falsely marked saved |
| System clock adjustment | Elapsed timing unaffected |
| Keyboard / touch / repeated events | Correct timer transitions |
| +2, DNF and rolling averages | Match reference fixtures |
| Backup and restore | Solve records recovered and validated |
| HTTPS and WireGuard access | Works on actual Windows and Android devices |

## 5. Subsequent phases (provisional)

| Phase | Focus | Deliverable |
|---|---|---|
| 2 | csTimer import | Preserve existing history, sessions, timestamps, penalties and available telemetry; repeat imports do not duplicate solves. |
| 3 | Smart cube connectivity | BLE discovery, protocol decoding, move counters, raw timestamped move logging and validation. |
| 4 | Cube state engine | Reconstruct every intermediate state, replay solves, detect missing moves and verify final state. |
| 5 | CFOP analysis | Cross, individual F2L pairs, OLL/PLL case identification, recognition and execution estimates. |
| 6 | Advanced analytics | Trends, percentiles, pauses, move efficiency, TPS, equipment comparison and personalized training priorities. |
| 7 | Native clients | Optional Android and Windows clients with application-managed storage and the same API. |

Phase 2 and 3 may be reordered once the smart cube is available. Each phase should end with a usable feature and verification, not just code.

## 6. Smart cube data preservation

For the WeiLong WRM V10 AI, preserve the original scramble, initial and final cube state, move sequence, move counters, cube timing fields, host monotonic reception times, UTC solve timestamp, available gyroscope data, packet-loss indicators, device identity and protocol version. Retain raw packet data where useful for debugging and future decoding. Intermediate states may be reconstructed from a validated starting state and complete move sequence.

The protocol is reportedly reverse-engineered; actual BLE packet format, encryption, timing semantics, counter wraparound and recovery of missed moves must be verified against the physical cube. Do not assume the documented millisecond fields are exact physical turn timestamps. Avoid firmware update commands.

Keep analysis versioned and separate from original data. Recognition time and hesitation are estimates inferred from move intervals, not direct measurements of cognitive activity.

## 7. Long-term analytical goals

- Compare fast and slow solves by stage, move count and turning speed.
- Identify cross inefficiency, cross-to-F2L transitions, individual pair completion and unnecessary corrections.
- Track OLL/PLL case frequency, recognition estimates, execution time and actual algorithms.
- Monitor algorithm learning, e.g. H, Z and Nb, and compare custom Ra/F algorithms.
- Quantify pause distributions and distinguish efficiency improvements from faster turning.
- Track Ao100/500/1000, percentiles and consistency across equipment and sessions.
- Rank potential training priorities by estimated time savings, frequency and confidence.

Presentation and recommendation logic should evolve after real-world use. Retain the ability to reanalyse old solves with improved algorithms.

## 8. Open decisions and risks

- [ ] Verify Synology CPU architecture, Docker support, persistent volume path and backup method.
- [ ] Configure trusted HTTPS and stable origin for PWA, IndexedDB and future Web Bluetooth.
- [ ] Decide authentication/access control for private LAN/VPN deployment; do not expose API publicly by default.
- [ ] Verify browser storage persistence and offline behavior on actual devices.
- [ ] Choose scramble generator and validate scramble quality and offline availability.
- [ ] Finalize inspection rules, timer arming delay and exact csTimer average compatibility.
- [ ] Define sync revisions, conflict handling and history download strategy.
- [ ] Verify actual V10 AI protocol and browser BLE compatibility before Phase 3.
- [ ] Decide native client technology only if practical use warrants it.

## 9. Development principles

Build → use → evaluate → improve. Keep the frontend replaceable, the backend testable and original solve data durable. Prefer small verified milestones over premature complexity. Use Git, schema migrations, versioned APIs and automated tests. Treat this document as a living specification; revise scope and decisions as experience accumulates.

## 10. Revision history

| Revision | Date | Changes |
|---|---|---|
| 0.1 | 2026-12-14 | Initial project plan: Synology-hosted Rust backend, offline-capable web timer, Phase 1 milestones and provisional roadmap. |
| 0.2 | 2026-12-15 | Prioritized the local Rust cube stream, physical state verification, basic timer, SQLite schema and starter interface. |
