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
let timerMode = "manual";
let manualMs = 0;
let smartStartedAt = null;
let smartFrame = 0;
let actionPending = false;
let skippedPackets = 0;
let packetCount = 0;
let lastGyroUpdate = 0;
let shownFacelets = null;

function displayTime(ms) {
  const total = Math.floor(ms);
  byId("seconds").textContent = Math.floor(total / 1000);
  byId("fraction").textContent = `.${String(total % 1000).padStart(3, "0")}`;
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
  if (saved > 0) void loadSolves();
}

async function loadSolves() {
  try {
    const rows = await api("/solves");
    byId("solves").replaceChildren(...rows.map((solve) => {
      const item = document.createElement("li");
      const duration = document.createElement("strong");
      duration.textContent = `${(Math.floor(solve.duration_ns / 1_000_000) / 1000).toFixed(3)} s${solve.timing_source === "smart_cube" ? " · Smart" : ""}`;
      const date = document.createElement("time");
      date.dateTime = solve.created_at;
      date.textContent = new Date(solve.created_at).toLocaleString();
      item.append(duration, date);
      return item;
    }));
    byId("history-message").hidden = rows.length > 0;
    byId("history-message").textContent = "No saved solves yet.";
  } catch {
    byId("history-message").hidden = false;
    byId("history-message").textContent = "Could not load saved solves.";
  }
}

retryButton.addEventListener("click", () => void flushSolves());
window.addEventListener("online", () => void flushSolves());

function renderCubeState(state) {
  const net = byId("cube-net");
  const facelets = state?.facelets ?? null;
  if (shownFacelets === facelets) return;
  shownFacelets = facelets;
  net.hidden = !facelets;
  if (!facelets) {
    net.replaceChildren();
    return;
  }
  net.replaceChildren(...Array.from("FBUDLR", (face, i) => {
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

function controls() {
  const active = cube.phase === "streaming" || cube.phase === "connecting";
  connectButton.textContent = active ? "Disconnect" : "Connect cube";
  connectButton.disabled = !backendOnline || actionPending || cube.phase === "disconnecting";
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
  byId("mode-manual").setAttribute("aria-pressed", String(!smart));
  byId("mode-smart").setAttribute("aria-pressed", String(smart));
  byId("mode-manual").disabled = smart && active;
  byId("manual-controls").hidden = smart;
  byId("manual-save-row").hidden = smart;
  byId("smart-controls").hidden = !smart;
  byId("scramble").hidden = !smart || !cube.timer.scramble || cube.timer.phase === "reading_start";
  byId("scramble").textContent = cube.timer.scramble ?? "";
  byId("smart-status").textContent = !backendOnline && active
    ? "Connection to KAIM lost. Waiting for the timer status." : cube.timer.message;
  if (!smart) {
    cancelAnimationFrame(smartFrame);
    smartFrame = 0;
    if (startedAt === null) displayTime(manualMs);
  } else if (backendOnline && cube.timer.phase === "solving" && smartStartedAt !== null) {
    if (!smartFrame) smartFrame = requestAnimationFrame(animateSmart);
  } else {
    cancelAnimationFrame(smartFrame);
    smartFrame = 0;
    displayTime(cube.timer.elapsed_ms);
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
  if (view.timer.phase === "solving" && smartStartedAt === null) {
    smartStartedAt = performance.now() - view.timer.elapsed_ms;
  } else if (view.timer.phase !== "solving") {
    smartStartedAt = null;
  }
  if (view.timer.phase === "finished" && lastTimerPhase !== "finished") void loadSolves();
  const phase = byId("cube-phase");
  phase.textContent = {
    disconnected: "Disconnected", connecting: "Connecting", streaming: "Streaming",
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

async function cubeAction(path) {
  actionPending = true;
  controls();
  try {
    await api(`/cube/${path}`, { method: "POST" });
  } catch (error) {
    byId(path.startsWith("timer/") ? "smart-status" : "cube-message").textContent = error.message;
  } finally {
    actionPending = false;
    controls();
  }
}

connectButton.addEventListener("click", () => void cubeAction(["streaming", "connecting"].includes(cube.phase) ? "disconnect" : "connect"));
stateButton.addEventListener("click", () => void cubeAction("state"));
byId("new-scramble").addEventListener("click", () => void cubeAction("timer/new"));
byId("cancel-smart").addEventListener("click", () => void cubeAction("timer/cancel"));
byId("mode-manual").addEventListener("click", () => { timerMode = "manual"; renderTimer(); });
byId("mode-smart").addEventListener("click", () => {
  if (startedAt !== null) return;
  timerMode = "smart";
  renderTimer();
});

const events = new EventSource("/api/v1/cube/events");
events.onopen = () => {
  backendOnline = true;
  byId("server").textContent = "Local app connected";
  byId("server").dataset.active = "true";
  controls();
  void flushSolves();
  void loadSolves();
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
