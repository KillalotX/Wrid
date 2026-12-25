const byId = (id) => document.getElementById(id);
const outboxPrefix = "kaim.solve.";
const inMemory = new Map();
const timerButton = byId("timer-button");
const saveStatus = byId("save-status");
const retryButton = byId("retry");
const connectButton = byId("connect");
const stateButton = byId("read-state");
let startedAt = null;
let timerFrame = 0;
let saving = false;
let backendOnline = false;
let cube = { phase: "disconnected", timer: { phase: "idle", elapsed_ms: 0, message: "Connect the cube and start with it solved." } };
let timerMode = "smart";
let pageMode = "timer";
let precisionDigits = Number(localStorage.getItem("wrid.timer.precision") || "3");
let hideTimerDuringSolve = localStorage.getItem("wrid.timer.hide") === "true";
let manualMs = 0;
let smartStartedAt = null;
let smartFrame = 0;
let inspectionDeadline = null;
let inspectionFrame = 0;
let smartCompletedMs = null;
let lastSavedMs = null;
let actionPending = false;
let skippedPackets = 0;
let packetCount = 0;
let lastGyroUpdate = 0;
let shownFacelets = null;
let scrambleTokens = [];
let scrambleProgress = 0;
let scrambleDetours = [];
let scrambleRequestPending = false;
let pendingQuarterTurns = 0;
let scrambleFacelets = null;
let sessionSolveCount = 0;
let latestQuickSolveId = null;
let selectedSolveId = null;
let solveDetailRequest = 0;
let historySession = null;
let historyPage = null;
let historyFastest = false;
let revealHistorySolve = null;

function showPage(page) {
  pageMode = page;
  byId("timer-card").hidden = page !== "timer";
  byId("cube-card").hidden = page !== "settings";
  byId("settings-card").hidden = page !== "settings";
  byId("history-card").hidden = page !== "history";
  byId("analysis-card").hidden = page !== "analysis";
  if (page === "analysis") void loadAnalysis();
  if (page === "history") ensureHistory();
  renderScrambleState();
  document.querySelectorAll(".tab").forEach((tab) => {
    const active = tab.dataset.page === page;
    tab.classList.toggle("active", active);
    if (active) tab.setAttribute("aria-current", "page");
    else tab.removeAttribute("aria-current");
  });
}

function displayTime(ms) {
  const total = Math.floor(ms);
  byId("seconds").textContent = Math.floor(total / 1000);
  const scale = 10 ** (3 - precisionDigits);
  byId("fraction").textContent = `.${String(Math.floor((total % 1000) / scale)).padStart(precisionDigits, "0")}`;
}

function renderScramble() {
  const element = byId("scramble");
  const items = [];
  const add = (notation, style, hint = "") => {
    const item = document.createElement("span");
    item.textContent = notation;
    item.className = style;
    if (hint) item.title = hint;
    items.push(item);
  };
  for (const token of scrambleTokens.slice(0, scrambleProgress)) add(token, "done");
  const corrections = [...scrambleDetours].reverse().map(({ face, quarterTurns }) => turnNotation(face, 4 - quarterTurns));
  corrections.forEach((move, index) => {
    add(move, index === 0 ? "error current" : "error", `Correct with ${move}`);
  });

  const expected = scrambleTokens[scrambleProgress];
  const target = moveParts(expected);
  if (target) {
    const remaining = turnNotation(target.face, quarterTurnModulo(target.quarterTurns - pendingQuarterTurns));
    const partial = target.quarterTurns === 2 && pendingQuarterTurns !== 0;
    const classes = [corrections.length ? "" : "current", partial ? "partial" : ""].filter(Boolean).join(" ");
    add(partial ? expected : remaining, classes, partial ? `Finish with ${remaining}` : "");
  }
  for (const token of scrambleTokens.slice(scrambleProgress + 1)) add(token, "");

  element.replaceChildren(...items);
  element.hidden = timerMode !== "smart" || scrambleTokens.length === 0;
  const feedback = byId("scramble-feedback");
  feedback.textContent = corrections.length ? `Correct with ${corrections[0]}.` : "";
  feedback.hidden = element.hidden || !feedback.textContent;
}

function resetScrambleProgress(progress = 0) {
  scrambleProgress = progress;
  scrambleDetours = [];
  pendingQuarterTurns = 0;
}

function setScramble(value) {
  const next = (value ?? "").trim();
  const tokens = next ? next.split(/\s+/) : [];
  if (tokens.join(" ") !== scrambleTokens.join(" ")) {
    scrambleTokens = tokens;
    resetScrambleProgress();
  }
  renderScramble();
}

function quarterTurnModulo(turns) {
  return (turns + 4) % 4;
}

function turnNotation(face, quarterTurns) {
  return face + ["", "", "2", "'"][quarterTurns];
}

function moveParts(notation) {
  if (!/^[FBUDLR](?:2|')?$/.test(notation)) return null;
  const suffix = notation.slice(1);
  const quarterTurns = suffix === "2" ? 2 : suffix === "'" ? 3 : 1;
  return { face: notation[0], quarterTurns };
}

function trackScrambleDetour(turn) {
  const last = scrambleDetours.at(-1);
  if (last?.face !== turn.face) {
    scrambleDetours.push(turn);
    return;
  }
  last.quarterTurns = quarterTurnModulo(last.quarterTurns + turn.quarterTurns);
  if (!last.quarterTurns) scrambleDetours.pop();
}

function consumeScrambleMoves(turns) {
  if (!["scrambling", "checking_scramble"].includes(cube.timer.phase)) return;
  for (const turn of turns) {
    const expected = moveParts(scrambleTokens[scrambleProgress]);
    if (!expected) break;
    const move = moveParts(turn.notation);
    if (!move) continue;
    // Keep the partial turn while a detour is undone in reverse order.
    if (scrambleDetours.length || move.face !== expected.face) {
      trackScrambleDetour(move);
      continue;
    }
    pendingQuarterTurns = quarterTurnModulo(pendingQuarterTurns + move.quarterTurns);
    if (pendingQuarterTurns === expected.quarterTurns) {
      scrambleProgress += 1;
      pendingQuarterTurns = 0;
    }
  }
  renderScramble();
}

function renderFaceletNet(element, facelets) {
  element.hidden = !facelets;
  if (!facelets) {
    element.replaceChildren();
    return;
  }
  element.replaceChildren(...Array.from("FBUDLR", (face, i) => {
    const panel = document.createElement("div");
    panel.className = "face";
    panel.dataset.face = face;
    const colors = facelets.slice(9 * i, 9 * (i + 1));
    panel.setAttribute("aria-label", `${face} face: ${colors}`);
    panel.replaceChildren(...Array.from(colors, (color) => {
      const tile = document.createElement("span");
      tile.dataset.color = color;
      tile.textContent = color;
      tile.setAttribute("aria-hidden", "true");
      return tile;
    }));
    return panel;
  }));
}

function renderScrambleState() {
  renderFaceletNet(byId("scramble-state"), scrambleFacelets);
  if (pageMode !== "timer") byId("scramble-state").hidden = true;
}

function animateTimer() {
  if (startedAt === null) return;
  displayTime(performance.now() - startedAt);
  timerFrame = requestAnimationFrame(animateTimer);
}

function toggleTimer() {
  if (timerMode !== "manual") return;
  const now = performance.now();
  if (startedAt === null) {
    startedAt = now;
    displayTime(0);
    timerButton.textContent = "Stop";
    byId("mode-smart").disabled = true;
    timerFrame = requestAnimationFrame(animateTimer);
    return;
  }
  const ms = now - startedAt;
  manualMs = ms;
  startedAt = null;
  cancelAnimationFrame(timerFrame);
  timerButton.textContent = "Start";
  byId("mode-smart").disabled = false;
  displayTime(ms);
  const solve = {
    id: crypto.randomUUID(),
    created_at: new Date().toISOString(),
    duration_ns: Math.max(1, Math.round(ms * 1_000_000)),
  };
  inMemory.set(solve.id, solve);
  try {
    localStorage.setItem(outboxPrefix + solve.id, JSON.stringify(solve));
    inMemory.delete(solve.id);
    saveStatus.textContent = "Solve saved in this browser. Saving to the database…";
  } catch {
    saveStatus.textContent = "Browser storage failed. Keep this tab open until the solve reaches the database.";
  }
  void flushSolves();
}

timerButton.addEventListener("click", toggleTimer);
document.addEventListener("keydown", (event) => {
  if (timerMode !== "manual") return;
  if (event.code !== "Space" || event.altKey || event.ctrlKey || event.metaKey) return;
  if (event.target.closest?.("input, textarea, select, [contenteditable], a, summary, button:not(#timer-button)")) return;
  event.preventDefault();
  if (!event.repeat) toggleTimer();
});

async function api(path, options = {}) {
  const response = await fetch(`/api/v1${path}`, {
    ...options,
    signal: AbortSignal.timeout(8000),
    headers: { "x-kaim-client": "1", ...(options.headers || {}) },
  });
  if (!response.ok) {
    const body = await response.json().catch(() => ({}));
    throw new Error(body.error || `Request failed (${response.status})`);
  }
  if (response.headers.get("content-type")?.includes("application/json")) return response.json();
}

function pendingSolves() {
  const pending = new Map(inMemory);
  try {
    for (const key of Object.keys(localStorage)) {
      if (!key.startsWith(outboxPrefix)) continue;
      const raw = localStorage.getItem(key);
      if (raw === null) continue;
      try {
        const solve = JSON.parse(raw);
        if (solve && outboxPrefix + solve.id === key) pending.set(solve.id, solve);
      } catch {
        saveStatus.textContent = "A pending local solve could not be read.";
      }
    }
  } catch {
    if (pending.size) saveStatus.textContent = "Browser storage is unavailable. Keep this tab open.";
  }
  return pending;
}

async function flushSolves() {
  if (saving) return;
  saving = true;
  let saved = 0;
  const failed = new Set();
  try {
    while (true) {
      const batch = [...pendingSolves().values()].filter((solve) => !failed.has(solve.id));
      if (batch.length === 0) break;
      for (const solve of batch) {
        try {
          await api(`/solves/${solve.id}`, {
            method: "PUT", headers: { "content-type": "application/json" }, body: JSON.stringify(solve),
          });
          inMemory.delete(solve.id);
          saved += 1;
          try {
            localStorage.removeItem(outboxPrefix + solve.id);
          } catch {
            // SQLite committed, so retaining the local copy is safe to retry.
            failed.add(solve.id);
          }
        } catch {
          failed.add(solve.id);
        }
      }
    }
    const remaining = pendingSolves().size;
    retryButton.hidden = remaining === 0;
    if (remaining > 0) {
      saveStatus.textContent = inMemory.size
        ? `${remaining} pending. Keep this tab open and retry saving.`
        : `${remaining} pending in this browser. Retry when the app is available.`;
    } else if (saved > 0) {
      saveStatus.textContent = "Saved to SQLite.";
    }
  } finally {
    saving = false;
  }
  if (saved > 0) {
    void loadSolves();
    void loadSessions(localStorage.getItem("wrid.session"));
    if (pageMode === "analysis") void loadAnalysis();
  }
}

async function loadSolves() {
  try {
    const rows = await api("/solves");
    const latest = rows[0]?.id ?? null;
    if (latest !== latestQuickSolveId && !historySession) {
      historyPage = null;
      if (pageMode === "history") ensureHistory();
    }
    latestQuickSolveId = latest;
    lastSavedMs = rows.length ? rows[0].duration_ns / 1_000_000 : null;
    if (timerMode === "smart" && !cube.timer.phase?.match(/solving|checking_finish/)) {
      displayTime(lastSavedMs ?? 0);
    }
    if (rows.length >= 2) {
      const diff = rows[0].duration_ns - rows[1].duration_ns;
      byId("time-diff").textContent = `${diff >= 0 ? "+" : "−"}${Math.round(Math.abs(diff) / 1_000_000)} ms`;
      byId("time-diff").hidden = false;
    } else {
      byId("time-diff").hidden = true;
    }
    byId("quick-solves").replaceChildren(...rows.slice(0, 12).map((solve, index) => {
      const item = document.createElement("li");
      const main = document.createElement("span");
      main.className = "quick-solve-main";
      const number = document.createElement("small");
      number.textContent = `#${solve.session_number ?? Math.max(1, sessionSolveCount - index)}`;
      const duration = document.createElement("strong");
      duration.textContent = formatElapsed(solve.duration_ns);
      main.append(number, duration);
      const details = document.createElement("span");
      details.className = "quick-solve-details";
      const tps = solve.duration_ns > 0 ? (solve.move_count ?? 0) / (solve.duration_ns / 1_000_000_000) : 0;
      const date = document.createElement("time");
      date.textContent = new Date(solve.created_at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
      details.textContent = `${solve.move_count ?? 0} moves · ${tps.toFixed(2)} TPS · `;
      details.append(date);
      item.append(main, details);
      item.addEventListener("click", () => void openHistorySolve(solve.id));
      return item;
    }));
  } catch {
    // History loads independently of the timer's quick list.
  }
}

function currentSessionId() {
  return byId("session-select").value || localStorage.getItem("wrid.session") || "";
}

function historySessionId() {
  return historySession ?? currentSessionId();
}

function updateHistoryHeader() {
  const id = historySessionId();
  const session = [...byId("session-select").options].find((option) => option.value === id);
  const count = session ? Number(session.dataset.solveCount) : null;
  byId("history-session-name").textContent = `Session: ${session?.textContent ?? "Main session"}`;
  byId("history-session-count").textContent = count == null ? "" : `${count} ${count === 1 ? "solve" : "solves"}`;
  byId("history-current-session").hidden = !historySession;
}

function historyTime(solve) {
  if (solve.penalty === "dnf") return "DNF";
  if (solve.penalty === "+2") return `${formatElapsed(solve.duration_ns + 2_000_000_000)} (+2)`;
  return formatElapsed(solve.duration_ns);
}

function historyRow(solve) {
  const item = document.createElement("li");
  const button = document.createElement("button");
  button.type = "button";
  button.dataset.solveId = solve.id;
  button.setAttribute("aria-controls", "solve-detail");
  const title = document.createElement("span");
  title.className = "history-row-title";
  const number = document.createElement("span");
  number.className = "history-number";
  number.textContent = `#${solve.session_number}`;
  const duration = document.createElement("strong");
  duration.textContent = `${historyTime(solve)}${solve.timing_source === "smart_cube" ? " · Smart" : ""}`;
  title.append(number, duration);
  const date = document.createElement("time");
  date.dateTime = solve.created_at;
  date.textContent = new Date(solve.created_at).toLocaleString();
  button.append(title, date);
  if (solve.badges?.length) {
    const badges = document.createElement("span");
    badges.className = "solve-badges";
    badges.textContent = solve.badges.join(" · ");
    button.append(badges);
  }
  button.addEventListener("click", () => void loadSolveDetail(solve.id));
  item.append(button);
  return item;
}

function ensureHistory() {
  if (historyPage?.sessionId === historySessionId() && historyPage.fastest === historyFastest) return;
  const list = byId("solves");
  list.replaceChildren();
  list.scrollTop = 0;
  historyPage = { sessionId: historySessionId(), fastest: historyFastest, after: null, done: false, loading: false };
  updateHistoryHeader();
  void loadHistoryPage();
}

async function loadHistoryPage() {
  const page = historyPage;
  if (!page || page.loading || page.done) return;
  page.loading = true;
  const list = byId("solves");
  list.setAttribute("aria-busy", "true");
  const more = byId("history-more");
  const status = byId("history-message");
  more.disabled = true;
  more.textContent = "Load 50 more";
  if (page.after === null) more.hidden = true;
  status.hidden = false;
  status.textContent = page.after ? "Loading more solves…" : "Loading solves…";
  try {
    const params = new URLSearchParams({ fastest: page.fastest });
    if (page.sessionId) params.set("session_id", page.sessionId);
    if (page.after) params.set("after", page.after);
    const result = await api(`/solves/history?${params}`);
    if (historyPage !== page) return;
    list.append(...result.solves.map(historyRow));
    page.after = result.next_after;
    page.done = !page.after;
    more.hidden = page.done;
    status.hidden = list.children.length > 0;
    status.textContent = page.fastest ? "No finished solves to rank." : "No saved solves yet.";
    highlightSelectedSolve();
  } catch {
    if (historyPage !== page) return;
    status.textContent = "Could not load solves.";
    more.textContent = "Retry";
    more.hidden = false;
  } finally {
    if (historyPage === page) {
      page.loading = false;
      more.disabled = false;
      list.removeAttribute("aria-busy");
    }
  }
}

function clearHistorySelection() {
  solveDetailRequest += 1;
  selectedSolveId = null;
  revealHistorySolve = null;
  byId("solve-detail").hidden = true;
  const status = byId("history-detail-status");
  status.textContent = "Select a solve to see its details.";
  status.hidden = false;
}

function openHistorySolve(id, sessionId = null) {
  historySession = sessionId && sessionId !== currentSessionId() ? sessionId : null;
  revealHistorySolve = id;
  showPage("history");
  byId("history-card").scrollIntoView({ block: "start" });
  return loadSolveDetail(id, true);
}

function highlightSelectedSolve() {
  byId("solves").querySelectorAll("button").forEach((button) => {
    if (button.dataset.solveId === selectedSolveId) {
      button.setAttribute("aria-current", "true");
      if (button.dataset.solveId === revealHistorySolve) {
        revealHistorySolve = null;
        const list = byId("solves");
        const row = button.getBoundingClientRect();
        const bounds = list.getBoundingClientRect();
        if (row.top < bounds.top) list.scrollTop += row.top - bounds.top;
        else if (row.bottom > bounds.bottom) list.scrollTop += row.bottom - bounds.bottom;
      }
    } else button.removeAttribute("aria-current");
  });
}

async function loadSolveDetail(id, focusDetail = false) {
  const request = ++solveDetailRequest;
  selectedSolveId = id;
  highlightSelectedSolve();
  const status = byId("history-detail-status");
  status.textContent = "Loading solve details…";
  status.hidden = false;
  byId("solve-detail").hidden = true;
  try {
    const sessionId = historySessionId();
    const scope = sessionId ? `?session_id=${encodeURIComponent(sessionId)}` : "";
    const solve = await api(`/solves/${id}${scope}`);
    if (request !== solveDetailRequest) return;
    const moves = solve.moves ?? [];
    const moveCount = moves.length;
    const stages = summarizeSplitStages(solve.splits?.stages ?? []);
    renderSplits(solve.splits, stages, moves, solve.pll);
    byId("detail-pll-case").textContent = solve.pll_case ?? "Unavailable";
    const tps = solve.duration_ns > 0 ? moveCount / (solve.duration_ns / 1_000_000_000) : 0;
    const inspection = solve.inspection_ns == null ? "" : ` · Inspection ${formatElapsed(solve.inspection_ns)}`;
    byId("detail-summary").textContent = `${historyTime(solve)} · ${solve.timing_source} · ${moveCount} moves · ${tps.toFixed(2)} TPS${inspection} · ${new Date(solve.created_at).toLocaleString()}`;
    byId("detail-scramble").textContent = solve.scramble || "No scramble recorded";
    renderRecordedMoves(moves, stages);
    byId("solve-detail").hidden = false;
    status.hidden = true;
    if (focusDetail && pageMode === "history") byId("solve-detail-heading").focus({ preventScroll: true });
  } catch (error) {
    if (request === solveDetailRequest) status.textContent = error.message;
  }
}

const splitStageNames = {
  cross: "Cross", f2l1: "F2L 1", f2l2: "F2L 2", f2l3: "F2L 3", f2l4: "F2L 4",
  oll: "OLL", pll: "PLL",
};

function summarizeSplitStages(stages) {
  const alignmentPause = stages.find((split) => split.stage === "auf_recognition");
  const alignment = stages.find((split) => split.stage === "auf");
  return stages.filter((split) => split.stage in splitStageNames).map((split) => {
    const recognitionNs = split.transition_ns ?? 0;
    if (split.stage !== "pll" || !alignment) return { ...split, recognition_ns: recognitionNs };
    const pauseNs = alignmentPause?.duration_ns ?? 0;
    return {
      ...split,
      duration_ns: split.duration_ns + pauseNs + alignment.duration_ns,
      cumulative_ns: alignment.cumulative_ns,
      move_index: alignment.move_index,
      move_count: split.move_count + alignment.move_count,
      skipped: split.skipped && alignment.skipped && pauseNs === 0,
      recognition_ns: recognitionNs + pauseNs,
    };
  });
}

function compactQuarterTurnPairs(notation) {
  const display = [];
  for (let index = 0; index < notation.length; index += 1) {
    const move = notation[index];
    const turn = moveParts(move);
    if (turn && turn.quarterTurns !== 2 && notation[index + 1] === move) {
      display.push(turnNotation(turn.face, 2));
      index += 1;
    } else {
      display.push(move);
    }
  }
  return display.join(" ");
}

function renderRecordedMoves(moves, stages) {
  const list = byId("detail-moves");
  const notation = moves.map((move) => move.notation || "?");
  const groups = [];
  let start = 0;
  for (const split of stages) {
    if (split.move_count <= 0) continue;
    const end = start + split.move_count;
    if (end > notation.length || end !== split.move_index + 1) break;
    const group = document.createElement("span");
    group.className = "recorded-move-stage";
    group.dataset.stage = split.stage;
    group.title = splitStageNames[split.stage];
    group.textContent = compactQuarterTurnPairs(notation.slice(start, end));
    groups.push(group, " ");
    start = end;
  }
  if (start < notation.length) groups.push(notation.slice(start).join(" "));
  else if (groups.length) groups.pop();
  list.replaceChildren(...(groups.length ? groups : ["No move telemetry recorded"]));
}

function renderPllDiagram(pll) {
  const grid = byId("pll-preview-stickers");
  if (!pll || !/^[FBUDLR]{13}$/.test(pll.diagram)) {
    grid.replaceChildren();
    return false;
  }
  const [top, ...sides] = pll.diagram;
  const [front, right, back, left] = [0, 3, 6, 9].map((start) => sides.slice(start, start + 3));
  const cells = [
    [null, ...back.reverse(), null],
    ...left.map((color, row) => [color, top, top, top, right[2 - row]]),
    [null, ...front, null],
  ];
  grid.replaceChildren(...cells.flat().map((color) => {
    const tile = document.createElement("span");
    if (color) tile.dataset.color = color;
    return tile;
  }));
  byId("pll-preview-case").textContent = pll.case_name;
  return true;
}

function bindSplitTooltip(segment, split, part = "", isRecognition = false, pllCase = "") {
  const name = splitStageNames[split.stage];
  const stage = isRecognition ? `${name} recognition` : name;
  const times = isRecognition ? "" : `Split ${formatAverage(split.duration_ns)} · Cumulative ${formatElapsed(split.cumulative_ns)}`;
  const tps = isRecognition ? "" : `Stage TPS ${formatSplitTps(split)}`;
  const tooltip = byId("split-timeline-tooltip");
  segment.tabIndex = 0;
  segment.setAttribute("role", "img");
  segment.setAttribute("aria-label", [stage, times, tps, part, pllCase].filter(Boolean).join(". "));
  const show = () => {
    byId("split-tooltip-stage").textContent = stage;
    byId("split-tooltip-times").textContent = times;
    byId("split-tooltip-times").hidden = !times;
    byId("split-tooltip-tps").textContent = tps;
    byId("split-tooltip-tps").hidden = !tps;
    byId("split-tooltip-part").textContent = part;
    byId("split-tooltip-part").hidden = !part;
    byId("split-tooltip-pll").hidden = !pllCase;
    tooltip.hidden = false;
    const track = tooltip.parentElement.getBoundingClientRect();
    const target = segment.getBoundingClientRect();
    const width = tooltip.getBoundingClientRect().width;
    const center = target.left - track.left + target.width / 2;
    tooltip.style.left = `${Math.max(0, Math.min(center - width / 2, track.width - width))}px`;
  };
  const hide = () => { tooltip.hidden = true; };
  segment.addEventListener("pointerenter", show);
  segment.addEventListener("pointerleave", () => {
    if (document.activeElement !== segment) hide();
  });
  segment.addEventListener("focus", show);
  segment.addEventListener("blur", hide);
  segment.addEventListener("keydown", (event) => {
    if (event.key === "Escape") hide();
  });
}

function renderSplitTimeline(stages, pll) {
  byId("split-timeline-tooltip").hidden = true;
  const pllCase = renderPllDiagram(pll) ? pll.case_name : "";
  const total = stages.at(-1)?.cumulative_ns ?? 0;
  byId("split-timeline").hidden = total <= 0;
  if (total <= 0) return;
  byId("split-timeline-end").textContent = formatElapsed(total);

  const segments = [];
  const markers = [];
  for (const split of stages) {
    if (split.skipped) continue;
    const caseName = split.stage === "pll" ? pllCase : "";
    if (split.duration_ns <= 0) {
      if (split.move_count > 0) {
        const marker = document.createElement("span");
        marker.className = "split-timeline-marker";
        marker.dataset.stage = split.stage;
        marker.style.left = `${100 * split.cumulative_ns / total}%`;
        bindSplitTooltip(marker, split, "", false, caseName);
        markers.push(marker);
      }
      continue;
    }

    // Hatch the pause before the stage starts. Final alignment stays part of
    // the solid PLL bar, including its pause, which still counts in stats.
    const leadingGap = split.transition_ns ?? 0;
    const addSegment = (duration, isGap) => {
      if (duration <= 0) return;
      const segment = document.createElement("span");
      segment.className = isGap ? "split-segment recognition-gap" : "split-segment";
      segment.dataset.stage = split.stage;
      segment.style.flexBasis = `${100 * duration / total}%`;
      let part = "";
      if (isGap) {
        part = `Estimated gap: ${formatAverage(duration)}`;
      } else if (leadingGap > 0 && split.stage !== "pll") {
        part = `Execution segment ${formatAverage(duration)}`;
      }
      bindSplitTooltip(segment, split, part, isGap, isGap ? "" : caseName);
      segments.push(segment);
    };
    addSegment(leadingGap, true);
    addSegment(split.duration_ns - leadingGap, false);
  }
  byId("split-timeline-segments").replaceChildren(...segments);
  byId("split-timeline-markers").replaceChildren(...markers);
}

function renderSplits(report, stages, moves, pll) {
  byId("detail-splits").hidden = !report;
  if (!report) return;
  const color = report.cross_color;
  byId("split-summary").textContent = `${color[0].toUpperCase()}${color.slice(1)} cross · Split version ${report.split_definition_version}`;
  const total = stages.at(-1)?.cumulative_ns ?? 0;
  const recognition = stages.reduce((sum, split) => sum + split.recognition_ns, 0);
  const share = total > 0 ? ` (${(100 * recognition / total).toFixed(1)}% of solve)` : "";
  byId("split-recognition-total").textContent = formatAverage(recognition) + share;
  renderSplitTimeline(stages, pll);
  byId("split-stages").replaceChildren(...stages.map((split) => {
    const row = document.createElement("tr");
    const name = document.createElement("th");
    name.scope = "row";
    const swatch = document.createElement("span");
    swatch.className = "stage-swatch";
    swatch.dataset.stage = split.stage;
    swatch.setAttribute("aria-hidden", "true");
    name.append(swatch, splitStageNames[split.stage]);
    row.append(name);
    const values = [
      split.skipped ? "Skip" : formatAverage(split.duration_ns),
      formatElapsed(split.cumulative_ns),
      split.move_count,
      formatSplitTps(split),
      formatAverage(split.recognition_ns || null),
    ];
    for (const value of values) {
      const cell = document.createElement("td");
      cell.textContent = value;
      row.append(cell);
    }
    return row;
  }));
  const slotNames = ["Front right", "Front left", "Back left", "Back right"];
  byId("split-slots").replaceChildren(...report.f2l_slots.map((slot, index) => {
    const item = document.createElement("li");
    const reached = slot.move_index == null
      ? "already solved in the scramble" : `turn ${slot.move_index + 1}`;
    item.textContent = `${slotNames[index]} · ${formatElapsed(slot.cumulative_ns)} · ${reached}`;
    return item;
  }));
  const slices = byId("split-slices");
  slices.hidden = report.slice_pairs.length === 0;
  if (!slices.hidden) {
    const groups = new Map(report.slice_pairs.map((pair) => [pair.first_move_index, pair.notation]));
    const logicalMoves = [];
    for (let index = 0; index < moves.length; index += 1) {
      const slice = groups.get(index);
      logicalMoves.push(slice ?? moves[index].notation ?? "?");
      if (slice) index += 1;
    }
    byId("split-slice-summary").textContent = `Moves with inferred M slices (≤ ${report.m_pair_ms} ms)`;
    byId("split-logical-moves").textContent = logicalMoves.join(" ");
  }
}

function formatAverage(ns) {
  return ns === null || ns === undefined ? "—" : `${(ns / 1_000_000_000).toFixed(3)} s`;
}

function formatElapsed(ns) {
  if (ns == null) return "—";
  const milliseconds = Math.floor(ns / 1_000_000);
  return `${(milliseconds / 1000).toFixed(3)} s`;
}

function formatSplitTps(split) {
  return split.move_count > 0 && split.duration_ns > 0
    ? (split.move_count * 1_000_000_000 / split.duration_ns).toFixed(2)
    : "—";
}

async function loadStats() {
  try {
    const stats = await api("/stats");
    byId("single-current").textContent = formatElapsed(stats.current_single_ns);
    byId("best-single").textContent = formatElapsed(stats.best_single_ns);
    for (const name of ["ao5", "ao12", "ao50", "ao100"]) {
      byId(`${name}-current`).textContent = formatAverage(stats[name].current_ns);
      byId(`${name}-best`).textContent = formatAverage(stats[name].best_ns);
    }
  } catch {
    // Statistics are supplementary; the timer remains usable if unavailable.
  }
}

async function loadSessions(selectId = localStorage.getItem("wrid.session")) {
  const sessions = await api("/sessions");
  const select = byId("session-select");
  select.replaceChildren(...sessions.map((session) => {
    const option = document.createElement("option");
    option.value = session.id;
    option.textContent = session.name;
    option.dataset.solveCount = String(session.solve_count ?? 0);
    return option;
  }));
  const chosen = sessions.some((session) => session.id === selectId) ? selectId : sessions[0]?.id;
  if (chosen) {
    select.value = chosen;
    await selectSession(chosen, false);
    await loadSolves();
    await loadStats();
  }
}

async function selectSession(id, reload = true) {
  await api(`/sessions/${id}/select`, { method: "POST" });
  if (id !== localStorage.getItem("wrid.session")) {
    historySession = null;
    historyPage = null;
    clearHistorySelection();
  }
  localStorage.setItem("wrid.session", id);
  const option = byId("session-select").selectedOptions[0];
  const session = option?.textContent ?? "Session";
  sessionSolveCount = Number(option?.dataset.solveCount ?? 0);
  document.querySelector("#timer-card .session-name").textContent = `Session: ${session}`;
  document.querySelector("#timer-card .session-count").textContent = `${sessionSolveCount} ${sessionSolveCount === 1 ? "solve" : "solves"}`;
  updateHistoryHeader();
  if (pageMode === "history") ensureHistory();
  if (reload) {
    await loadSolves();
    await loadStats();
  }
}

retryButton.addEventListener("click", () => void flushSolves());
window.addEventListener("online", () => void flushSolves());

byId("export-pending").addEventListener("click", async () => {
  try {
    const response = await fetch("/api/v1/sync/export", {
      headers: { "x-kaim-client": "1" },
      signal: AbortSignal.timeout(8000),
    });
    if (!response.ok) throw new Error(`Export failed (${response.status})`);
    const blob = await response.blob();
    const link = document.createElement("a");
    link.href = URL.createObjectURL(blob);
    link.download = "wrid-pending-solves.json";
    link.click();
    URL.revokeObjectURL(link.href);
  } catch (error) {
    byId("history-message").textContent = error.message;
    byId("history-message").hidden = false;
  }
});

function renderCubeState(state) {
  const facelets = state?.facelets ?? null;
  if (shownFacelets === facelets) return;
  shownFacelets = facelets;
  renderFaceletNet(byId("cube-net"), facelets);
}

function controls() {
  const active = cube.phase === "streaming" || cube.phase === "connecting";
  connectButton.textContent = active ? "Disconnect" : "Connect cube";
  connectButton.disabled = !backendOnline || actionPending || ["unavailable", "disconnecting"].includes(cube.phase);
  const timerActive = !["idle", "finished", "review"].includes(cube.timer.phase);
  stateButton.disabled = !backendOnline || actionPending || cube.phase !== "streaming" || cube.state_pending || timerActive;
  byId("new-scramble").disabled = stateButton.disabled;
  byId("new-scramble").hidden = timerActive;
  byId("cancel-smart").hidden = !timerActive;
  byId("cancel-smart").disabled = !backendOnline || actionPending || cube.phase !== "streaming";
}

function renderTimer() {
  const smart = timerMode === "smart";
  const active = !["idle", "finished", "review"].includes(cube.timer.phase);
  const hideTimer = hideTimerDuringSolve && smart && ["solving", "checking_finish"].includes(cube.timer.phase);
  const inspecting = smart && backendOnline && cube.timer.phase === "armed" && inspectionDeadline !== null;
  byId("mode-manual").setAttribute("aria-pressed", String(!smart));
  byId("mode-smart").setAttribute("aria-pressed", String(smart));
  byId("mode-manual").disabled = smart && active;
  byId("manual-controls").hidden = smart;
  byId("manual-save-row").hidden = smart;
  byId("smart-controls").hidden = !smart;
  if (smart) renderCfopProgress();
  renderScramble();
  renderScrambleState();
  byId("timer-hidden-label").hidden = !hideTimer;
  byId("seconds").parentElement.hidden = hideTimer || inspecting;
  byId("inspection-countdown").hidden = !inspecting;
  cancelAnimationFrame(inspectionFrame);
  inspectionFrame = 0;
  if (inspecting) animateInspection(performance.now());
  byId("smart-status").textContent = !backendOnline && active
    ? "Connection to Wrid lost. Waiting for the timer status." : cube.timer.message;
  if (!smart) {
    cancelAnimationFrame(smartFrame);
    smartFrame = 0;
    if (startedAt === null) displayTime(manualMs);
  } else if (backendOnline && cube.timer.phase === "solving" && smartStartedAt !== null) {
    if (!smartFrame) smartFrame = requestAnimationFrame(animateSmart);
  } else {
    cancelAnimationFrame(smartFrame);
    smartFrame = 0;
    displayTime(smartCompletedMs ?? lastSavedMs ?? cube.timer.elapsed_ms);
  }
}

function animateInspection(now) {
  const remaining = Math.max(0, inspectionDeadline - now);
  const display = byId("inspection-remaining");
  const label = (Math.ceil(remaining / 100) / 10).toFixed(1);
  if (display.textContent !== label) display.textContent = label;
  display.dataset.expired = String(remaining === 0);
  inspectionFrame = remaining > 0 ? requestAnimationFrame(animateInspection) : 0;
}

function renderCfopProgress() {
  const completed = backendOnline && cube.timer.phase !== "review" ? cube.timer.cfop_completed ?? 0 : 0;
  for (const [index, stage] of [...byId("cfop-progress").children].entries()) {
    const done = index < completed;
    stage.dataset.done = String(done);
    stage.setAttribute("aria-label", `${stage.textContent} ${done ? "complete" : "pending"}`);
  }
}

function animateSmart(now) {
  displayTime(Math.max(0, now - smartStartedAt));
  smartFrame = requestAnimationFrame(animateSmart);
}

function renderCube(view) {
  const lastTimerPhase = cube.timer.phase;
  if (cube.stream_id !== view.stream_id) {
    packetCount = 0;
    skippedPackets = 0;
    byId("moves").replaceChildren();
    byId("gyro").textContent = "";
    byId("packet").textContent = "Awaiting packets";
  }
  cube = view;
  inspectionDeadline = view.timer.phase === "armed" && Number.isFinite(view.inspection_remaining_ms)
    ? performance.now() + view.inspection_remaining_ms
    : null;
  setScramble(view.timer.scramble);
  if (view.timer.phase === "reading_start" && lastTimerPhase !== "reading_start") {
    resetScrambleProgress();
  } else if (["armed", "solving", "checking_finish", "finished"].includes(view.timer.phase)) {
    resetScrambleProgress(scrambleTokens.length);
  }
  if (!scrambleFacelets && view.state?.facelets) scrambleFacelets = view.state.facelets;
  if (["armed", "solving", "checking_finish", "finished"].includes(view.timer.phase) && view.state?.facelets) {
    scrambleFacelets = view.state.facelets;
  }
  if (view.timer.phase === "solving" && lastTimerPhase !== "solving") smartCompletedMs = null;
  if (view.timer.phase === "finished") smartCompletedMs = view.timer.elapsed_ms;
  renderScrambleState();
  if (view.timer.phase === "solving" && smartStartedAt === null) {
    smartStartedAt = performance.now() - view.timer.elapsed_ms;
  } else if (view.timer.phase !== "solving") {
    smartStartedAt = null;
  }
  if (view.timer.phase === "finished" && lastTimerPhase !== "finished") {
    void loadSolves();
    void loadStats();
    if (pageMode === "analysis") void loadAnalysis();
    void loadSessions(localStorage.getItem("wrid.session"));
    if (timerMode === "smart") setTimeout(() => void requestNewScramble(), 400);
  }
  const phase = byId("cube-phase");
  phase.textContent = {
    unavailable: "Windows only", disconnected: "Disconnected", connecting: "Connecting", streaming: "Streaming",
    disconnecting: "Disconnecting", error: "Connection error",
  }[view.phase];
  phase.dataset.active = String(view.phase === "streaming");
  byId("cube-message").textContent = view.message;
  byId("move-status").textContent = view.live_moves > 0
    ? `${view.live_moves} live · ${view.missing_moves} missing from history`
    : view.move_packets > 0 ? "First packet received. Turn another face." : "Awaiting moves";
  byId("state-status").textContent = view.state_pending ? "Reading…" : view.state
    ? `${view.state.solved ? "Reports solved" : "Facelets received"} · compare with cube` : "No snapshot yet";
  renderCubeState(view.state);
  renderTimer();
  controls();
}

async function cubeAction(path, body) {
  actionPending = true;
  controls();
  try {
    const options = { method: "POST" };
    if (body !== undefined) {
      options.headers = { "content-type": "application/json" };
      options.body = JSON.stringify(body);
    }
    await api(`/cube/${path}`, options);
  } catch (error) {
    byId(path.startsWith("timer/") ? "smart-status" : "cube-message").textContent = error.message;
  } finally {
    actionPending = false;
    controls();
  }
}

async function requestNewScramble() {
  if (scrambleRequestPending || timerMode !== "smart" || cube.phase !== "streaming") return;
  scrambleRequestPending = true;
  try {
    await cubeAction("timer/new", {
      cross_color: crossColorSelect.value,
      m_pair_ms: readMPairMs(),
      track_inspection: inspectionSelect.checked,
    });
  } finally {
    scrambleRequestPending = false;
  }
}

connectButton.addEventListener("click", () => void cubeAction(["streaming", "connecting"].includes(cube.phase) ? "disconnect" : "connect"));
stateButton.addEventListener("click", () => void cubeAction("state"));
byId("new-scramble").addEventListener("click", () => void requestNewScramble());
byId("cancel-smart").addEventListener("click", () => void cubeAction("timer/cancel"));
byId("mode-manual").addEventListener("click", () => { timerMode = "manual"; renderTimer(); });
byId("mode-smart").addEventListener("click", () => {
  if (startedAt !== null) return;
  timerMode = "smart";
  renderTimer();
  if (!cube.timer.scramble && cube.phase === "streaming") void requestNewScramble();
});

document.querySelectorAll(".tab").forEach((tab) => {
  tab.addEventListener("click", () => showPage(tab.dataset.page));
});
const precisionSelect = byId("precision");
precisionSelect.value = String(precisionDigits);
precisionSelect.addEventListener("change", () => {
  precisionDigits = Number(precisionSelect.value);
  localStorage.setItem("wrid.timer.precision", String(precisionDigits));
  displayTime(smartCompletedMs ?? lastSavedMs ?? cube.timer.elapsed_ms ?? manualMs);
});
const hideTimerSelect = byId("hide-timer");
hideTimerSelect.checked = hideTimerDuringSolve;
hideTimerSelect.addEventListener("change", () => {
  hideTimerDuringSolve = hideTimerSelect.checked;
  localStorage.setItem("wrid.timer.hide", String(hideTimerDuringSolve));
  renderTimer();
});
const crossColorSelect = byId("cross-color");
const inspectionSelect = byId("track-inspection");
inspectionSelect.checked = localStorage.getItem("wrid.timer.inspection") === "true";
inspectionSelect.addEventListener("change", () => {
  localStorage.setItem("wrid.timer.inspection", String(inspectionSelect.checked));
});
const savedCrossColor = localStorage.getItem("wrid.splits.cross");
if ([...crossColorSelect.options].some((option) => option.value === savedCrossColor)) {
  crossColorSelect.value = savedCrossColor;
}
crossColorSelect.addEventListener("change", () => {
  localStorage.setItem("wrid.splits.cross", crossColorSelect.value);
});
const mPairInput = byId("m-pair-ms");
function readMPairMs() {
  const threshold = mPairInput.valueAsNumber;
  return Number.isInteger(threshold) && threshold >= 0 && threshold <= 500 ? threshold : 80;
}
mPairInput.value = localStorage.getItem("wrid.splits.m_pair_ms") ?? "80";
mPairInput.value = String(readMPairMs());
mPairInput.addEventListener("change", () => {
  mPairInput.value = String(readMPairMs());
  localStorage.setItem("wrid.splits.m_pair_ms", mPairInput.value);
});
byId("session-select").addEventListener("change", () => void selectSession(byId("session-select").value));
byId("history-best").addEventListener("click", () => {
  historyFastest = !historyFastest;
  byId("history-best").setAttribute("aria-pressed", String(historyFastest));
  ensureHistory();
});
byId("history-more").addEventListener("click", () => void loadHistoryPage());
byId("solves").addEventListener("scroll", (event) => {
  const list = event.currentTarget;
  if (historyPage?.after && list.scrollHeight - list.scrollTop - list.clientHeight < 120) {
    void loadHistoryPage();
  }
}, { passive: true });
byId("history-current-session").addEventListener("click", () => {
  historySession = null;
  clearHistorySelection();
  ensureHistory();
});
byId("new-session").addEventListener("click", async () => {
  const input = byId("new-session-name");
  const name = input.value.trim();
  if (!name) return;
  try {
    const session = await api("/sessions", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ name }),
    });
    input.value = "";
    await loadSessions(session.id);
  } catch (error) {
    input.setCustomValidity(error.message);
    input.reportValidity();
  }
});
showPage("timer");

const events = new EventSource("/api/v1/cube/events");
events.onopen = () => {
  backendOnline = true;
  byId("server").textContent = "Local app connected";
  byId("server").dataset.active = "true";
  controls();
  void flushSolves();
  void loadSolves();
  void loadStats();
  void loadSessions();
};
events.onerror = () => {
  backendOnline = false;
  smartStartedAt = null;
  byId("server").textContent = "Local app unavailable";
  byId("server").dataset.active = "false";
  controls();
  renderTimer();
};
events.addEventListener("cube", (event) => renderCube(JSON.parse(event.data)));
events.addEventListener("lag", (event) => { skippedPackets += Number(event.data); });
events.addEventListener("packet", (event) => {
  const packet = JSON.parse(event.data);
  if (cube.stream_id !== packet.stream_id) return;
  packetCount += 1;
  const reading = packet.reading;
  if (reading?.kind === "moves") {
    consumeScrambleMoves(reading.turns);
    const moves = byId("moves");
    for (const turn of reading.turns) {
      const item = document.createElement("li");
      item.textContent = turn.notation ?? `?${turn.code}`;
      item.title = `${turn.interval_ms} ms cube interval${reading.first ? " · first packet" : ""}`;
      moves.append(item);
    }
    while (moves.children.length > 24) moves.firstElementChild.remove();
  }
  const now = performance.now();
  if (reading?.kind === "gyroscope" && now - lastGyroUpdate < 250) return;
  if (reading?.kind === "gyroscope") {
    lastGyroUpdate = now;
    byId("gyro").textContent = `Gyroscope (w, x, −z, y) ${[reading.w, reading.x, reading.minus_z, reading.y].map((n) => n.toFixed(3)).join(", ")}`;
  }
  const versions = cube.info ? `Hardware ${cube.info.hardware} · firmware ${cube.info.firmware} · ` : "";
  const skipped = skippedPackets ? ` · ${skippedPackets} skipped in this browser view` : "";
  byId("stream-info").textContent = `${versions}${packetCount} notifications received${skipped}`;
  byId("packet").textContent = `Raw ${packet.raw_hex}\nDecoded ${packet.plaintext_hex ?? "unavailable"}`;
});

void loadSolves();
void loadStats();
void loadSessions();
