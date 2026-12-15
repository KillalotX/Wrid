# Smart Cube Timer & Analysis — Decision Log

**Revision:** 0.2 — 2026-12-15  
**Status:** Local Rust starter application in development.

Companion to `PROJECT_PLAN.md` (originally `smartcube_project_plan.md`) and `RISKS.md`.

## 1. How to maintain this log

Record significant architectural decisions, alternatives and rationale. Keep entries short. Do not silently rewrite superseded decisions; link to their replacements. A decision is not evidence that its implementation works.

Statuses: **Accepted** (agreed direction), **Proposed** (awaiting confirmation), **Superseded**, **Deferred**.

## 2. Decision index

| ID | Decision | Status | Date |
|---|---|---|---|
| ADR-001 | Rust backend on Synology | Accepted | 2026-12-14 |
| ADR-002 | Web frontend first; native clients later | Accepted | 2026-12-14 |
| ADR-003 | Central SQLite database | Proposed | 2026-12-14 |
| ADR-004 | Local-first solve capture and retryable sync | Accepted | 2026-12-14 |
| ADR-005 | Manual and smart cube timing | Accepted | 2026-12-14 |
| ADR-006 | Preserve raw solve data | Accepted | 2026-12-14 |
| ADR-007 | Client-side elapsed timing and BLE | Accepted | 2026-12-14 |
| ADR-008 | Minimal technology stack and incremental development | Proposed | 2026-12-14 |
| ADR-009 | Private network access via WireGuard | Accepted | 2026-12-14 |
| ADR-010 | Build and verify the local Rust cube stream first | Accepted | 2026-12-15 |

## 3. Decision records

### ADR-001 — Rust backend on Synology

- **Context:** Access the same solve history from home, work and phone.
- **Decision:** Host a central Rust backend on the Synology NAS; develop locally first.
- **Alternatives:** Independent desktop databases with Google Drive sync; external cloud hosting.
- **Rationale:** Existing NAS and VPN infrastructure; one authoritative database; fewer initial cloud dependencies.
- **Consequences:** NAS availability and backup strategy matter. Google Drive sync is deferred, not prohibited.
- **Verification:** Confirm NAS architecture, container support and deployment procedure (R-006, R-007).

### ADR-002 — Web frontend first

- **Decision:** Begin with a simple responsive web interface and a versioned API. Keep native Android/Windows clients optional.
- **Rationale:** Rapid iteration and shared interface across devices.
- **Consequences:** Browser persistence and BLE restrictions require testing. Native clients can later use the same API.
- **Verification:** Test actual Windows and Android browsers (R-001, R-005, R-011).

### ADR-003 — Central SQLite database

- **Decision:** Proposed SQLite with SQLx, migrations and a persistent NAS volume.
- **Rationale:** Small personal workload; simple deployment and backups.
- **Consequences:** Verify transaction boundaries, concurrent writes, migrations and consistent backups. Do not synchronize the live database file between clients.
- **Verification:** Restart, container recreation and restore tests (R-006, R-008).

### ADR-004 — Local-first solve capture and retryable sync

- **Decision:** Persist completed solves locally before uploading; use stable UUIDs and retain pending data until durable server acknowledgment. Provide automatic retries, manual Sync Now and visible pending/error status.
- **Proposed mechanism:** IndexedDB and a cached PWA shell; explicit conflict handling for edits/deletions.
- **Rationale:** VPN and network interruptions must not lose or duplicate solves.
- **Consequences:** Browser eviction remains a residual risk; request persistent storage and provide pending-data export. Background retries are not guaranteed when closed.
- **Verification:** Disconnect, lost acknowledgment, concurrent clients and offline reopen tests (R-001–R-004).

### ADR-005 — Manual and smart cube timing

- **Decision:** Manual timing is mandatory. Smart cube connectivity is an optional enhanced data source using the same solve history model.
- **Consequences:** Missing telemetry must remain absent, not zero. Support filtering by session, equipment and timing source.
- **Verification:** Complete a solve without BLE; later verify mixed-mode statistics.

### ADR-006 — Preserve raw solve data

- **Decision:** Keep original timestamped moves and available telemetry separate from derived analysis. Intermediate states must be stored or reconstructable from validated inputs.
- **Rationale:** Reanalyse historical solves when analysis improves.
- **Consequences:** Version raw formats and analysis logic; flag incomplete recordings rather than inventing missing moves.
- **Verification:** Replay fixtures and reanalysis without changing original records (R-010, R-012).

### ADR-007 — Client-side timing and BLE

- **Decision:** Timing and Bluetooth run on the client; NAS latency must not affect measured duration. Use monotonic elapsed time and preserve cube timing fields independently of host reception times.
- **Consequences:** Browser event latency and cube timing semantics require measurement; storage resolution is not measurement accuracy.
- **Verification:** Timer state-machine tests, clock adjustment and network interruption tests; later hardware timestamp validation (R-009, R-010).

### ADR-008 — Minimal stack and incremental development

- **Decision:** Proposed Axum/Tokio/Serde/Tracing, vanilla HTML/CSS/JavaScript, Docker Compose and Git. Add dependencies only when justified.
- **Rationale:** Build, use, evaluate, improve. Keep later phases provisional.
- **Consequences:** Review interfaces and testability at milestones; use higher-reasoning AI for independent critical reviews, not as a substitute for tests.

### ADR-009 — Private network access

- **Decision:** Access via home LAN or WireGuard; do not expose the service publicly by default.
- **Open details:** Trusted HTTPS, stable origin, authentication and authorization policy.
- **Verification:** Actual device access and security review (R-005, R-007).

### ADR-010 — Build and verify the local Rust cube stream first

- **Decision:** Start with a loopback-only Rust application on Windows. The Rust process owns the local WinRT Bluetooth connection and relays telemetry to the browser over a local event stream. The browser continues to measure manual elapsed time with its monotonic clock.
- **Rationale:** The Python diagnostic verified Windows Bluetooth and provided real V10 AI packet captures for Rust verification. A local adapter preserves the timing and Bluetooth boundary in ADR-007 while allowing a browser GUI.
- **Consequences:** The first application is local to the Windows machine with the cube. Hosting a backend on the NAS later will require a client-side Bluetooth adapter. The local SQLite schema includes future solve and telemetry fields, with unavailable data left empty.
- **Verification:** Compare live Rust move data against physical turns and read known solved and turned facelet states before calling the cube fully functional. The initial Rust implementation uses the documented Cube Info and Cube State requests.

## 4. Open decisions

- [ ] HTTPS certificate and stable hostname.
- [ ] Authentication and authorization.
- [ ] Sync revision/conflict policy and history download strategy.
- [ ] Scramble generator, inspection rules and csTimer average compatibility.
- [ ] NAS backup and restore procedure.
- [ ] Smart cube protocol implementation after hardware verification.
- [ ] Native client technology, only if needed.

## 5. Template for new decisions

```markdown
### ADR-XXX — Title

- **Date:** YYYY-MM-DD
- **Status:** Proposed
- **Context:**
- **Decision:**
- **Alternatives considered:**
- **Rationale:**
- **Consequences / trade-offs:**
- **Verification:**
- **Related risks / decisions:**
- **Supersedes / superseded by:**
```
