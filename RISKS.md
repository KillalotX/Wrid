# Smart Cube Timer & Analysis — Risk Register

**Revision:** 0.2 — 2026-12-15  
**Status:** Initial risks retained. The local Rust starter and physical facelet verification are the current focus.

Companion to `PROJECT_PLAN.md` (originally `smartcube_project_plan.md`) and `DECISIONS.md`.

## 1. Review process

Review at each major milestone and before relying on the application for real solve history. Use the actual code, requirements, test results and Git commit as review inputs. AI findings are hypotheses until checked against evidence.

Severity: **Critical** — potential permanent data loss, corruption or serious security exposure; **High** — incorrect core functionality or significant reliability issue; **Medium** — limited functionality or maintainability impact; **Low** — minor inconvenience. Initial severities are provisional impact estimates, not measured likelihoods.

Status: Open, Mitigated (implementation exists but verification pending), Verified, Accepted (residual risk explicitly accepted), Closed. All initial entries are Open.

## 2. Risk register

| ID | Phase | Severity | Risk | Proposed mitigation / verification | Status |
|---|---|---|---|---|---|
| R-001 | 1 | Critical | Browser storage eviction or failed local write loses unsynced solves | IndexedDB transactions; persistent storage request; pending export; explicit local write failure; test offline restart and storage errors | Open |
| R-002 | 1 | Critical | Upload interrupted or acknowledgment lost | Stable UUID; durable server acknowledgment; idempotent retry; inject disconnect before and after commit | Open |
| R-003 | 1 | Critical | Concurrent edits/deletions silently overwrite records | Revision checks, tombstones and explicit conflict policy; test conflicting changes from two clients | Open |
| R-004 | 1 | High | VPN unavailable or browser closed prevents retry | Check backend reachability; foreground retries, manual sync, visible pending count; test reopen and reconnect | Open |
| R-005 | 1 | High | HTTPS/origin changes break offline storage or future BLE | Stable trusted HTTPS origin; test on actual devices; plan migration/export before changing origin | Open |
| R-006 | 1 | Critical | NAS failure, container recreation or inconsistent backup loses history | Persistent volume, SQLite-consistent backups, restore drill and migration tests | Open |
| R-007 | 1 | Critical | Unauthorized access or accidental public exposure | Private LAN/VPN by default; define authentication, authorization and network restrictions; verify deployment | Open |
| R-008 | 1 | High | Database concurrency or migrations corrupt or block operations | Transactions, constraints, busy handling and migration fixtures; concurrent write and restart tests | Open |
| R-009 | 1 | High | Timer state errors, event latency or incorrect averages | Monotonic client clock; explicit state machine; reference fixtures for penalties and averages; input tests | Open |
| R-010 | 3–4 | High | BLE packet loss, counter wrap or incorrect timing semantics | Preserve original fields; detect gaps and duplicates; validate against physical cube; replay packet fixtures | Open |
| R-011 | 3 | High | Browser BLE incompatibility or unsafe protocol commands | Verify actual hardware/browser combination; use documented commands; avoid firmware updates; consider native fallback | Open |
| R-012 | 4–6 | High | Incorrect CFOP classification or misleading training recommendations | Version analysis; retain raw data; label estimates and incomplete solves; validate against manually annotated cases | Open |
| R-013 | 2 | High | csTimer import duplicates or changes historical records | Repeatable import identity strategy; preserve original fields; compare counts, penalties and averages against source | Open |
| R-014 | 1 | High | Offline app cannot reopen or runs out of scrambles | Cache versioned app shell and required data; local generator or sufficient cache; test cold offline launch | Open |

## 3. Phase 1 corner-case checklist

- [ ] Disconnect VPN during a solve, before upload and after server commit but before acknowledgment.
- [ ] Retry the same UUID multiple times, including concurrent submissions.
- [ ] Submit different data with the same UUID; reject or report conflict, never silently overwrite.
- [ ] Close/reopen browser offline; restart phone; reconnect and verify pending records.
- [ ] Simulate storage quota/write failure; do not report the solve as safely saved.
- [ ] Simulate server error and verify manual retry, pending count and actionable error message.
- [ ] Edit or delete the same solve from two devices, including offline changes.
- [ ] Restart backend and recreate container; verify committed records remain.
- [ ] Restore a backup and compare record counts and representative raw data.
- [ ] Test schema migration on a populated database.
- [ ] Test repeated keydown, touch cancellation, focus loss and accidental double stop.
- [ ] Adjust system wall clock during timing; elapsed duration remains unaffected.
- [ ] Verify insufficient samples, ties, +2, DNF and rolling-window boundaries against reference calculations.
- [ ] Verify trusted HTTPS, private access and offline behavior on Windows and Android.

## 4. Review checkpoints

| Milestone | Review focus | Result / evidence |
|---|---|---|
| 1.1–1.2 Backend/API/database | Boundaries, validation, transactions, migrations | Pending |
| 1.3–1.4 Timer/statistics | State machine, timing, penalties, reference fixtures | Pending |
| 1.5 Offline/sync | Data loss, idempotency, conflicts, recovery | Pending |
| 1.6–1.7 Deployment | HTTPS, access control, backups, real-device tests | Pending |
| Phase 2 Import | Fidelity and deduplication | Pending |
| Phase 3–4 BLE/state | Packet handling, timestamps, reconstruction | Pending |
| Phase 5–6 Analysis | Classification accuracy, uncertainty, regression tests | Pending |

## 5. Review report template

```markdown
### Review — YYYY-MM-DD — Milestone

- Reviewer / model:
- Git commit:
- Scope and requirements:
- Files inspected:
- Tests executed and results:
- Limitations / unverified assumptions:

#### Findings
| ID | Severity | Evidence (file/line or test) | Failure scenario | Proposed mitigation | Verification |
|---|---|---|---|---|---|

#### Missing tests and corner cases
- [ ]

#### Technical debt / design trade-offs

#### Prioritized actions
- [ ]

#### Residual risks and release decision
```

## 6. Individual risk update template

```markdown
### R-XXX — Title
- Date / phase:
- Severity / likelihood:
- Status:
- Trigger and failure scenario:
- Impact:
- Mitigation:
- Verification procedure:
- Evidence / commit:
- Residual risk:
- Related ADR:
```

## 7. Review history

| Date | Scope | Outcome |
|---|---|---|
| 2026-12-14 | Initial planning | Seed risks and review templates; no findings verified against code. |
| 2026-12-15 | Cube-first milestone | Python hardware capture confirmed move and gyro packets. WinRT replaces browser Bluetooth for the local Rust starter. R-010 and R-011 remain open for physical move and facelet comparisons in Rust. |
| 2026-12-15 | Rust starter verification | Captured-packet replay, facelet fixtures, SQLite reopen and duplicate saves, and Chrome timer and save retry checks passed. The Windows BLE scan received no advertisement from the configured cube during the hardware check. |
