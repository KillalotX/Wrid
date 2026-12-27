const trainerPage = (() => {
  const casesNode = byId("trainer-case-list");
  const knownStatus = byId("trainer-known-status");
  const pendingKnown = new Set();
  const modes = [...document.querySelectorAll("[data-trainer-mode]")];
  const start = byId("trainer-start");
  const cancel = byId("trainer-cancel");
  const message = byId("trainer-message");
  const algorithmSelect = byId("trainer-algorithm-select");
  const addAlgorithm = byId("trainer-add-algorithm");
  const removeAlgorithm = byId("trainer-remove-algorithm");
  const customPanel = byId("trainer-custom-algorithm");
  const algorithmForm = byId("trainer-algorithm-form");
  const algorithmError = byId("trainer-algorithm-error");
  const setupMessage = "Start with the cube solved, white down and green in front.";
  let cases = [];
  let loading = false;
  let selected = "T-perm";
  let mode = "learn";
  let busy = false;
  let error = "";
  let statsRequest = 0;
  let statsCase = null;
  let activePhase = "idle";
  let frame = 0;
  let renderedDiagram;
  let shownChoices;
  let catalogueVersion = 0;

  function caseData() {
    return cases.find(({ case_name: name }) => name === selected);
  }

  function choiceKey() {
    return `wrid.trainer.algorithm.${mode}.${selected}`;
  }

  function selectedAlgorithm(choices) {
    const saved = localStorage.getItem(choiceKey());
    return choices.find(({ id }) => id === saved) ?? choices[0];
  }

  function showAlgorithmError(text) {
    algorithmError.textContent = text;
    algorithmError.hidden = !text;
  }

  function setCustomForm(open) {
    customPanel.hidden = !open;
    addAlgorithm.setAttribute("aria-expanded", String(open));
    if (open) byId("trainer-custom-name").focus();
  }

  function renderChoices(choices, choice, current, active) {
    byId("trainer-algorithm-options").hidden = mode === "random" || !choices.length;
    if (shownChoices !== choices) {
      algorithmSelect.replaceChildren(...choices.map((algorithm) => {
        const option = node("option", null, algorithm.name);
        option.value = algorithm.id;
        return option;
      }));
      shownChoices = choices;
    }
    if (algorithmSelect.value !== current) algorithmSelect.value = current ?? "";
    algorithmSelect.disabled = active || busy;
    removeAlgorithm.hidden = active || !choice?.removable;
    removeAlgorithm.disabled = busy || !backendOnline;
    addAlgorithm.disabled = active || busy || !backendOnline;
    if (active && !customPanel.hidden) setCustomForm(false);
    byId("trainer-save-algorithm").disabled = busy || !backendOnline;
  }

  function node(tag, className, text) {
    const element = document.createElement(tag);
    if (className) element.className = className;
    if (text != null) element.textContent = text;
    return element;
  }

  function chart(values, id, histogram) {
    const container = byId(id);
    if (!values.length) {
      container.replaceChildren(node("p", "hint", "No completed drills yet."));
      return;
    }
    const plot = node("div", histogram ? "trainer-plot histogram" : "trainer-plot");
    const max = Math.max(...values.map((row) => histogram ? row.count : row.execution_ns));
    for (const [index, row] of values.entries()) {
      const column = node("div", "trainer-column");
      const track = node("div", "trainer-bar-track");
      const bar = node("span", "trainer-bar");
      const height = 100 * (histogram ? row.count : row.execution_ns) / max;
      bar.style.height = `${height}%`;
      if (!histogram && index === values.length - 1) bar.classList.add("latest");
      const label = histogram
        ? `${formatAverage(row.start_ns)} to <${formatAverage(row.end_ns)} · ${row.count} drills`
        : `${formatAverage(row.execution_ns)} execution${row.recognition_ns == null ? "" : ` · ${formatAverage(row.recognition_ns)} recognition`}`;
      track.title = label;
      track.tabIndex = 0;
      track.setAttribute("role", "img");
      track.setAttribute("aria-label", label);
      track.append(bar);
      column.append(track);
      if (histogram && (index === 0 || index === values.length - 1 || index % 3 === 0)) {
        column.append(node("span", "trainer-bin-label", String(row.start_ns / 1e9)));
      }
      plot.append(column);
    }
    const axis = histogram ? "Execution time (s)" : "Oldest → latest · Execution time (s)";
    container.replaceChildren(plot, node("p", "hint trainer-axis", axis));
  }

  async function loadStats() {
    const request = ++statsRequest;
    const name = selected;
    statsCase = name;
    byId("trainer-stats-heading").textContent = `${name} stats`;
    const status = byId("trainer-stats-message");
    const metrics = byId("trainer-stats-content");
    status.textContent = "Loading practice stats…";
    status.hidden = false;
    metrics.hidden = true;
    try {
      const stats = await api(`/trainer/cases/${encodeURIComponent(name)}/stats`);
      if (request !== statsRequest) return;
      byId("trainer-best").textContent = formatAverage(stats.best_ns);
      byId("trainer-median").textContent = formatAverage(stats.median_ns);
      byId("trainer-count").textContent = stats.drill_count;
      byId("trainer-learn-count").textContent = stats.learn_count;
      byId("trainer-real").textContent = stats.real_count
        ? `Median execution ${formatAverage(stats.real_median_ns)} · ${stats.real_count} samples`
        : "No recorded execution times.";
      chart([...stats.recent].reverse(), "trainer-recent", false);
      chart(stats.histogram, "trainer-histogram", true);
      metrics.hidden = false;
      status.hidden = true;
    } catch (failure) {
      if (request === statsRequest) {
        status.textContent = failure.message;
      }
    }
  }

  function showKnownStatus(text) {
    knownStatus.textContent = text;
    knownStatus.hidden = !text;
  }

  function saveKnown(name, known, importIfMissing = false) {
    return api(`/trainer/cases/${encodeURIComponent(name)}/known`, {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ known, import_if_missing: importIfMissing }),
    });
  }

  function legacyKnownKey(name) {
    return `wrid.trainer.known.${name}`;
  }

  async function changeKnown(checkbox) {
    const name = checkbox.value;
    const entry = cases.find(({ case_name }) => case_name === name);
    if (!entry || pendingKnown.has(name)) return;
    catalogueVersion += 1;
    pendingKnown.add(name);
    showKnownStatus("");
    render();
    try {
      const { known } = await saveKnown(name, checkbox.checked);
      entry.known = known;
      localStorage.removeItem(legacyKnownKey(name));
    } catch (failure) {
      showKnownStatus(`Could not save ${name}. ${failure.message}`);
    } finally {
      pendingKnown.delete(name);
      render();
    }
  }

  async function loadCases() {
    if (loading || busy || pendingKnown.size) return;
    loading = true;
    const version = catalogueVersion;
    try {
      const received = await api("/trainer/cases");
      if (version !== catalogueVersion || busy) return;
      const imports = await Promise.all(received.map(async (entry) => {
        const key = legacyKnownKey(entry.case_name);
        if (localStorage.getItem(key) !== "true") return true;
        try {
          const { known } = await saveKnown(entry.case_name, true, true);
          entry.known = known;
          localStorage.removeItem(key);
          return true;
        } catch {
          return false;
        }
      }));
      if (version !== catalogueVersion || busy) return;
      const importNotice = "Some browser checkmarks are waiting to be imported.";
      if (imports.includes(false)) showKnownStatus(importNotice);
      else if (knownStatus.textContent === importNotice) showKnownStatus("");
      if (!cases.length) {
        error = "";
        casesNode.replaceChildren(...received.map(({ case_name: name }) => {
          const item = node("li", "trainer-case-entry");
          const button = node("button", null, name);
          button.type = "button";
          button.value = name;
          button.addEventListener("click", () => {
            selected = name;
            error = "";
            showAlgorithmError("");
            setCustomForm(false);
            render();
          });
          const label = node("label", "trainer-case-known");
          const checkbox = node("input");
          checkbox.type = "checkbox";
          checkbox.value = name;
          checkbox.setAttribute("aria-label", `I know ${name}`);
          label.title = `I know ${name}`;
          checkbox.addEventListener("change", () => void changeKnown(checkbox));
          label.append(checkbox);
          item.append(button, label);
          return item;
        }));
      }
      if (JSON.stringify(cases) !== JSON.stringify(received)) cases = received;
    } catch (failure) {
      if (!cases.length) error = failure.message;
    } finally {
      loading = false;
      render();
    }
  }

  function render() {
    cancelAnimationFrame(frame);
    if (pageMode !== "trainer") return;
    const view = cube.trainer;
    const phase = view?.phase ?? "idle";
    const active = trainerAttemptActive(view);
    const justFinished = phase === "done" && activePhase !== "done";
    if (active || justFinished) {
      if (view.mode) mode = view.mode;
      if (view.case_name) selected = view.case_name;
    }
    activePhase = phase;
    for (const button of modes) {
      button.setAttribute("aria-pressed", String(button.dataset.trainerMode === mode));
      button.disabled = active || busy;
    }
    for (const button of casesNode.querySelectorAll("button")) {
      button.setAttribute("aria-pressed", String(button.value === selected));
      button.disabled = active || busy;
    }
    for (const checkbox of casesNode.querySelectorAll("input")) {
      const pending = pendingKnown.has(checkbox.value);
      checkbox.disabled = pending || !backendOnline;
      if (!pending) checkbox.checked = cases.some(({ case_name, known }) => case_name === checkbox.value && known);
    }
    if (cases.length && (statsCase !== selected || justFinished)) void loadStats();
    const ready = backendOnline && cube.phase === "streaming";
    const regularAttempt = !["idle", "finished", "review"].includes(cube.timer.phase);
    start.disabled = !ready || !cases.length || busy || cube.state_pending || regularAttempt;
    start.hidden = active;
    start.textContent = mode === "random" ? "New random setup" : "Start setup";
    cancel.hidden = !active;
    cancel.disabled = !ready || busy;
    byId("trainer-connect").hidden = ready;
    const pane = byId("trainer-card");
    const currentCase = caseData();
    const choices = currentCase?.algorithms ?? [];
    const choice = selectedAlgorithm(choices);
    renderChoices(choices, choice, active ? view.algorithm_id : choice?.id, active);
    const modeMatches = view?.mode === mode && (mode === "random" ||
      (view.case_name === selected && view.algorithm_id === choice?.id));
    const attemptShown = active || (modeMatches && ["done", "review"].includes(phase));
    pane.dataset.phase = attemptShown ? phase : "idle";
    const name = attemptShown ? view.case_name : mode === "random" ? null : selected;
    byId("trainer-case-name").textContent = name ?? (mode === "random" ? "Random PLL" : "");
    const diagram = attemptShown ? view.diagram : mode === "random" ? null : choice?.diagram;
    const diagramNode = byId("trainer-diagram");
    if (renderedDiagram !== diagram) {
      const present = renderPllTiles(diagramNode, diagram);
      diagramNode.hidden = !present;
      renderedDiagram = diagram;
    }
    const algorithm = attemptShown ? view.algorithm : mode === "learn" ? choice?.notation : null;
    const guidingSolution = active && view.mode === "learn" && ["ready", "running", "checking_finish"].includes(phase);
    const solveGuide = byId("trainer-solve-guide");
    const setupGuide = byId("trainer-setup-guide");
    const preview = !attemptShown && mode !== "random" && choice?.setup;
    const steps = attemptShown && active ? view.guide : preview
      ? preview.split(" ").map((notation) => ({ notation, kind: "", current: false }))
      : [];
    const moveTokens = steps.map(({ notation, kind, current }) =>
      moveGuideToken(notation, [kind, current ? "current" : ""].filter(Boolean).join(" ")));
    solveGuide.hidden = !guidingSolution || !moveTokens.length;
    byId("trainer-setup").hidden = guidingSolution || !moveTokens.length;
    solveGuide.replaceChildren(...(guidingSolution ? moveTokens : []));
    setupGuide.replaceChildren(...(guidingSolution ? [] : moveTokens));
    const algorithmNode = byId("trainer-algorithm");
    algorithmNode.hidden = !algorithm || guidingSolution;
    algorithmNode.textContent = algorithm ?? "";
    byId("trainer-fixed-grip").hidden = mode !== "learn" || attemptShown || choice?.notation === choice?.tracked;
    byId("trainer-phase").textContent = attemptShown ? ({
      checking_start: "Checking start", setup: "", checking_setup: "Checking setup", ready: "Ready",
      running: view.mode === "learn" ? "Follow the algorithm" : "Solving",
      checking_finish: "Checking finish", done: "Complete", review: "Review",
    })[phase] : "";
    const clock = byId("trainer-clock");
    clock.hidden = mode === "learn";
    const time = attemptShown ? view.execution_ns ?? 0 : 0;
    byId("trainer-time").textContent = formatAverage(time);
    if (!clock.hidden && attemptShown && phase === "running" && ready) {
      const shownAt = performance.now();
      const tick = (now) => {
        byId("trainer-time").textContent = formatAverage(time + (now - shownAt) * 1e6);
        frame = requestAnimationFrame(tick);
      };
      frame = requestAnimationFrame(tick);
    }
    const recognition = byId("trainer-recognition");
    recognition.hidden = !(attemptShown && phase === "done" && view.recognition_ns != null);
    recognition.textContent = recognition.hidden ? "" : `Recognition ${formatAverage(view.recognition_ns)}`;
    const feedback = error || (!ready ? "Use Connect cube in the sidebar to start training."
      : attemptShown ? view.message
      : regularAttempt ? "Finish or cancel the regular solve in Timer first."
      : setupMessage);
    if (message.textContent !== feedback) message.textContent = feedback;
  }

  async function action(path, options) {
    busy = true;
    error = "";
    render();
    try {
      await api(path, options);
    } catch (failure) {
      error = failure.message;
    } finally {
      busy = false;
      render();
    }
  }

  for (const button of modes) {
    button.addEventListener("click", () => {
      mode = button.dataset.trainerMode;
      error = "";
      showAlgorithmError("");
      setCustomForm(false);
      render();
    });
  }
  algorithmSelect.addEventListener("change", () => {
    localStorage.setItem(choiceKey(), algorithmSelect.value);
    render();
  });
  addAlgorithm.addEventListener("click", () => setCustomForm(customPanel.hidden));
  algorithmForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const currentCase = caseData();
    if (!currentCase || busy) return;
    const preference = choiceKey();
    catalogueVersion += 1;
    busy = true;
    showAlgorithmError("");
    render();
    try {
      const saved = await api(`/trainer/cases/${encodeURIComponent(currentCase.case_name)}/algorithms`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ name: byId("trainer-custom-name").value, notation: byId("trainer-custom-moves").value }),
      });
      if (!currentCase.algorithms.some(({ id }) => id === saved.id)) {
        currentCase.algorithms = [...currentCase.algorithms, saved];
      }
      localStorage.setItem(preference, saved.id);
      algorithmForm.reset();
      setCustomForm(false);
    } catch (failure) {
      showAlgorithmError(failure.message);
    } finally {
      busy = false;
      render();
    }
  });
  removeAlgorithm.addEventListener("click", async () => {
    const currentCase = caseData();
    const choice = selectedAlgorithm(currentCase?.algorithms ?? []);
    if (busy || !choice?.removable || !window.confirm(`Remove “${choice.name}” from the trainer library?`)) return;
    catalogueVersion += 1;
    busy = true;
    error = "";
    render();
    try {
      await api(`/trainer/cases/${encodeURIComponent(currentCase.case_name)}/algorithms/${encodeURIComponent(choice.id)}`, { method: "DELETE" });
      currentCase.algorithms = currentCase.algorithms.filter(({ id }) => id !== choice.id);
    } catch (failure) {
      error = failure.message;
    } finally {
      busy = false;
      render();
    }
  });
  byId("trainer-connect").addEventListener("click", () => showPage("settings"));
  start.addEventListener("click", () => void action("/trainer/start", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      mode, case_name: selected, m_pair_ms: readMPairMs(),
      algorithm_id: mode === "random" ? undefined : selectedAlgorithm(caseData()?.algorithms ?? [])?.id,
    }),
  }));
  cancel.addEventListener("click", () => void action("/trainer/cancel", { method: "POST" }));

  window.setInterval(() => {
    if (pageMode === "trainer" && backendOnline) void loadCases();
  }, 8000);

  function open() {
    void loadCases();
    render();
  }

  return { open, render };
})();
