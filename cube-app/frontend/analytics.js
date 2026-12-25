const loadAnalysis = (() => {
  const stages = ["cross", "f2l1", "f2l2", "f2l3", "f2l4", "oll", "pll"];
  const element = (tag, css, label) => {
    const node = document.createElement(tag);
    if (css) node.className = css;
    if (label != null) node.textContent = label;
    return node;
  };
  const empty = (id, message) => byId(id).replaceChildren(element("p", "hint", message));
  const baseline = byId("analysis-baseline");
  const sessionSelect = byId("analysis-session");
  const pllBaseline = byId("analysis-pll-baseline");
  const pllCase = byId("analysis-pll-case");
  const pllMetric = byId("analysis-pll-metric");
  const binWidth = byId("analysis-bin-width");
  const savedBinWidth = localStorage.getItem("wrid.stats.bin_width");
  if ([...binWidth.options].some((option) => option.value === savedBinWidth)) binWidth.value = savedBinWidth;
  const pauseTarget = byId("analysis-pause-target");
  const crossTarget = byId("analysis-cross-target");
  let latestRequest = 0;
  let planning = [];
  let visibleDistribution = null;

  function chartMark(node, title) {
    node.title = title;
    node.tabIndex = 0;
    node.setAttribute("role", "img");
    node.setAttribute("aria-label", title);
    return node;
  }

  function renderStacks(solves) {
    if (!solves.length) {
      empty("analysis-stacked", "Complete a smart-cube solve to see its stage times.");
      return;
    }
    const max = Math.max(...solves.map((solve) => solve.duration_ns));
    byId("analysis-stage-key").replaceChildren(...stages.map((stage) => {
      const item = element("span");
      const color = element("span", "stage-swatch");
      color.dataset.stage = stage;
      item.append(color, splitStageNames[stage]);
      return item;
    }));
    const chart = element("div", "stats-stacked-chart");
    chart.setAttribute("aria-label", "Solves from oldest to newest");
    chart.append(...[...solves].reverse().map((solve) => {
      const column = element("div", "stats-stack-column");
      column.addEventListener("click", () => void openHistorySolve(solve.id, solve.session_id));
      const track = element("div", "stats-stack-track");
      track.style.height = `${86 * solve.duration_ns / max}%`;
      const tenths = Math.floor(solve.duration_ns / 100_000_000) / 10;
      const link = element("button", "stats-stack-label", tenths.toFixed(1));
      link.type = "button";
      link.setAttribute("aria-label", `Open ${formatElapsed(solve.duration_ns)} solve in History`);
      track.append(link);
      solve.stages.forEach((value, index) => {
        if (value.ns <= 0) return;
        const piece = chartMark(element("span", "stats-stack-piece"),
          `${splitStageNames[stages[index]]}: ${formatAverage(value.ns)}${value.skipped ? " (skip)" : ""}`);
        piece.dataset.stage = stages[index];
        piece.style.height = `${100 * value.ns / solve.duration_ns}%`;
        track.append(piece);
      });
      const markers = new Map();
      for (const badge of solve.badges) {
        const index = badge.endsWith("skip") ? 5 : 0;
        const at = solve.stages.slice(0, index + 1).reduce((sum, stage) => sum + stage.ns, 0);
        markers.set(at, [...(markers.get(at) ?? []), badge]);
      }
      for (const [at, badges] of markers) {
        const marker = chartMark(element("span", "stats-stage-marker"), badges.join(" · "));
        marker.style.bottom = `${100 * at / solve.duration_ns}%`;
        track.append(marker);
      }
      column.append(track);
      return column;
    }));
    const container = byId("analysis-stacked");
    const previous = container.querySelector(".stats-stacked-chart");
    const wasAtEnd = !previous || previous.scrollLeft + previous.clientWidth >= previous.scrollWidth - 1;
    container.replaceChildren(chart);
    requestAnimationFrame(() => { chart.scrollLeft = wasAtEnd ? chart.scrollWidth : previous.scrollLeft; });
  }

  function renderSolveBins(values) {
    const secondsPerBin = Number(binWidth.value);
    const step = secondsPerBin * 1_000_000_000;
    const bucket = (time) => Math.floor(time / step);
    const latest = bucket(values[0]);
    const counts = new Map();
    let peak = 0;
    for (const time of values) {
      const index = bucket(time);
      const count = (counts.get(index) ?? 0) + 1;
      counts.set(index, count);
      peak = Math.max(peak, count);
    }

    const chart = element("div", "stats-solve-bins");
    const label = (index) => String(index * secondsPerBin);
    const addBin = (index, count) => {
      const column = element("div", "stats-solve-bin");
      const lower = label(index);
      const upper = label(index + 1);
      const isLatest = index === latest;
      const track = element("div", "stats-solve-bin-track");
      const bar = chartMark(element("span", isLatest ? "stats-bin latest" : "stats-bin"),
        `${lower} to <${upper} s · ${count} attempts${isLatest ? " · Latest" : ""}`);
      bar.style.height = `${100 * count / peak}%`;
      track.append(bar);
      column.append(track, element("span", "stats-bin-label", lower));
      chart.append(column);
    };
    let previous = null;
    for (const index of [...counts.keys()].sort((a, b) => a - b)) {
      if (previous !== null) {
        const emptyBins = index - previous - 1;
        if (emptyBins > 6) {
          chart.append(chartMark(element("span", "stats-bin-gap", "…"),
            `No solves from ${label(previous + 1)} to <${label(index)} s`));
        } else {
          for (let bin = previous + 1; bin < index; bin += 1) addBin(bin, 0);
        }
      }
      addBin(index, counts.get(index));
      previous = index;
    }
    return chart;
  }

  function renderDistribution(data, allTimes) {
    const { values, median_ns: median, attempt_count: attempts } = data;
    if (!values.length) {
      empty("analysis-distribution", attempts ? "No measured times for this selection." : "No solves match this selection.");
      return;
    }
    const min = values.reduce((result, value) => Math.min(result, value));
    const max = values.reduce((result, value) => Math.max(result, value));
    const latest = values[0];
    const plotted = values.length === attempts ? `${attempts} attempts` : `${values.length} measured of ${attempts} attempts`;
    const summary = element("p", "hint", `Median ${formatAverage(median)} · ${plotted} · Latest ${formatAverage(latest)}`);
    if (allTimes) {
      byId("analysis-distribution").replaceChildren(summary, renderSolveBins(values));
      return;
    }
    const chart = element("div", values.length < 10 ? "stats-plot stats-dots" : "stats-plot stats-histogram");
    if (values.length < 10) {
      values.forEach((time, index) => {
        const dot = chartMark(element("span", index === 0 ? "stats-dot latest" : "stats-dot"),
          `${formatAverage(time)}${index === 0 ? " · Latest" : ""}`);
        dot.style.left = `${min === max ? 50 : 100 * (time - min) / (max - min)}%`;
        dot.style.bottom = `${100 * (index + 1) / (values.length + 1)}%`;
        chart.append(dot);
      });
    } else {
      const binCount = min === max ? 1 : Math.min(20, Math.ceil(Math.sqrt(values.length)));
      const bins = Array(binCount).fill(0);
      const bucket = (time) => min === max ? 0 : Math.min(binCount - 1, Math.floor(binCount * (time - min) / (max - min)));
      values.forEach((time) => { bins[bucket(time)] += 1; });
      const peak = Math.max(...bins);
      bins.forEach((count, index) => {
        const low = min + (max - min) * index / binCount;
        const high = min + (max - min) * (index + 1) / binCount;
        const isLatest = index === bucket(latest);
        const bar = chartMark(element("span", isLatest ? "stats-bin latest" : "stats-bin"),
          `${formatAverage(low)} to ${formatAverage(high)} · ${count} attempts${isLatest ? " · Latest" : ""}`);
        bar.style.height = `${100 * count / peak}%`;
        chart.append(bar);
      });
    }
    const scale = element("div", "stats-axis");
    scale.append(element("span", null, formatAverage(min)), element("span", null, formatAverage(max)));
    byId("analysis-distribution").replaceChildren(summary, chart, scale);
  }

  function renderComparison(rows, pllCaseName) {
    if (!rows.length) {
      empty("analysis-comparison", "No recorded splits to compare yet.");
      return;
    }
    const max = rows.reduce((scale, row) => row.median_ns == null ? scale : Math.max(
      scale, Math.abs(row.q1_ns - row.median_ns), Math.abs(row.q3_ns - row.median_ns),
      row.current.skipped ? 0 : Math.abs(row.current.ns - row.median_ns),
    ), 1);
    const position = (ns) => 50 + 50 * ns / max;
    byId("analysis-comparison").replaceChildren(...rows.map((entry, index) => {
      const row = element("div", "stats-comparison-row");
      const stage = splitStageNames[stages[index]];
      row.append(element("strong", null, index === 6 && pllCaseName ? `${stage} · ${pllCaseName}` : stage));
      const track = element("div", "stats-comparison-track");
      row.append(track);
      let label = "No baseline";
      if (entry.current.skipped) label = "Skip";
      else if (entry.median_ns != null) {
        const band = element("span", "stats-comparison-band");
        const left = position(entry.q1_ns - entry.median_ns);
        band.style.left = `${left}%`;
        band.style.width = `${position(entry.q3_ns - entry.median_ns) - left}%`;
        const delta = entry.current.ns - entry.median_ns;
        const deltaPosition = position(delta);
        const bar = element("span", `stats-comparison-delta ${delta > 0 ? "slower" : "faster"}`);
        bar.style.left = `${Math.min(50, deltaPosition)}%`;
        bar.style.width = `${Math.abs(deltaPosition - 50)}%`;
        track.append(band, bar);
        label = `${delta < 0 ? "−" : delta > 0 ? "+" : ""}${formatAverage(Math.abs(delta))}`;
      }
      row.append(element("span", "hint", `${label} · n=${entry.sample_count}`));
      return row;
    }));
  }

  function renderPlanning() {
    if (!planning.length) {
      empty("analysis-inspection", "No eligible inspection samples. Turn on inspection tracking in Settings to collect them.");
      return;
    }
    const target = crossTarget.value === "pair" ? "cross_and_pair_ns" : "cross_ns";
    const targetLabel = target === "cross_ns" ? "Cross" : "Cross + first pair";
    const maxX = Math.max(1, Math.ceil(Math.max(...planning.map((sample) => sample.inspection_ns)) / 1e9)) * 1e9;
    const maxY = Math.max(1, Math.ceil(Math.max(...planning.map((sample) => sample[target])) / 1e9)) * 1e9;
    const chart = element("div", "planning-chart");
    const yTicks = element("div", "planning-y-ticks");
    const graph = element("div", "stats-plot planning-plot");
    const xTicks = element("div", "planning-x-ticks");
    const tick = (ns) => element("span", null, String(ns / 1e9));
    yTicks.append(tick(maxY), tick(maxY / 2), tick(0));
    xTicks.append(tick(0), tick(maxX / 2), tick(maxX));
    planning.forEach((sample, index) => {
      const recent = index === 0;
      const dot = chartMark(element("span", recent ? "stats-dot latest" : "stats-dot"),
        `${recent ? "Latest tracked solve · " : ""}Inspection ${formatElapsed(sample.inspection_ns)} · ${targetLabel} ${formatAverage(sample[target])}`);
      dot.style.left = `${100 * sample.inspection_ns / maxX}%`;
      dot.style.bottom = `${100 * sample[target] / maxY}%`;
      graph.append(dot);
    });
    chart.append(yTicks, graph, xTicks, element("p", "hint planning-x-label", "Inspection time (s)"));
    const latest = planning[0];
    const highlight = `Latest tracked solve · Inspection ${formatElapsed(latest.inspection_ns)} · ${targetLabel} ${formatAverage(latest[target])}`;
    byId("analysis-inspection").replaceChildren(
      element("p", "hint", `Each dot is a solve (${planning.length} total). Farther right means longer inspection. Lower means a faster ${target === "cross_ns" ? "cross" : "cross and first pair"}.`),
      element("p", "planning-y-label", `${targetLabel} time (s)`),
      chart,
      element("p", "hint planning-latest", highlight),
    );
  }

  function renderPauses(samples, under, threshold) {
    if (!samples.length) {
      empty("analysis-pauses", "No recorded cross-to-pair pauses yet.");
      return;
    }
    const chart = element("div", "planning-chart");
    const plot = element("div", "stats-plot planning-plot");
    const thresholdNs = threshold * 1_000_000;
    const interval = 500_000_000;
    const max = Math.max(thresholdNs, ...samples.map((sample) => sample.pause_ns));
    const ceiling = Math.max(interval, Math.ceil(max / interval) * interval);
    const ticks = element("div", "planning-y-ticks");
    [1, .75, .5, .25, 0].forEach((ratio) => {
      ticks.append(element("span", null, Number((ceiling * ratio / 1e9).toFixed(3))));
    });
    const line = element("span", "stats-pause-target");
    line.style.bottom = `${100 * thresholdNs / ceiling}%`;
    plot.append(line);
    [...samples].reverse().forEach((sample, index) => {
      const dot = chartMark(element("span", "stats-dot"),
        `${new Date(sample.created_at).toLocaleString()} · ${formatAverage(sample.pause_ns)}`);
      dot.style.left = `${samples.length === 1 ? 50 : 100 * index / (samples.length - 1)}%`;
      dot.style.bottom = `${100 * sample.pause_ns / ceiling}%`;
      plot.append(dot);
    });
    const summary = element("p", "hint",
      `${under} of ${samples.length} under ${formatAverage(thresholdNs)} (${(100 * under / samples.length).toFixed(0)}%)`);
    const axis = element("div", "planning-x-ticks");
    axis.append(element("span", null, "Older"), element("span", null, "Latest"));
    chart.append(ticks, plot, axis);
    byId("analysis-pauses").replaceChildren(summary, element("p", "planning-y-label", "Pause time (s)"), chart);
  }

  function refreshSessions() {
    const selected = sessionSelect.value;
    const settings = byId("session-select");
    const current = settings.selectedOptions[0];
    const options = [...settings.options].filter((option) => option !== current);
    const currentOption = element("option", null, current ? `Current · ${current.textContent}` : "Current session");
    currentOption.value = "";
    const all = element("option", null, "All sessions");
    all.value = "all";
    sessionSelect.replaceChildren(currentOption, all, ...options.map((session) => {
      const option = element("option", null, session.textContent);
      option.value = session.value;
      return option;
    }));
    sessionSelect.value = selected === "all" || options.some((option) => option.value === selected) ? selected : "";
  }

  async function load() {
    const request = ++latestRequest;
    refreshSessions();
    const status = byId("analysis-status");
    const charts = byId("analysis-charts");
    const selectedCase = pllCase.value;
    const count = baseline.valueAsNumber;
    const targetSeconds = pauseTarget.valueAsNumber;
    const options = new URLSearchParams({
      baseline: Number.isInteger(count) ? Math.min(500, Math.max(30, count)) : 50,
      same_case: pllBaseline.value === "same",
      pll_execution: pllMetric.value === "execution",
      pause_threshold_ms: Number.isFinite(targetSeconds) ? Math.round(1000 * Math.min(10, Math.max(0, targetSeconds))) : 500,
    });
    baseline.value = options.get("baseline");
    pauseTarget.value = (Number(options.get("pause_threshold_ms")) / 1000).toFixed(3);
    if (selectedCase) options.set("pll_case", selectedCase);
    if (sessionSelect.value === "all") options.set("all_sessions", "true");
    else if (sessionSelect.value) options.set("session_id", sessionSelect.value);
    byId("analysis-pll-metric-label").hidden = !selectedCase;
    byId("analysis-bin-width-label").hidden = Boolean(selectedCase);
    status.hidden = false;
    status.textContent = "Loading stats…";
    try {
      const stats = await api(`/stats/analysis?${options}`);
      if (request !== latestRequest) return;
      const caseOptions = stats.pll_cases.map((name) => {
        const option = element("option", null, name);
        option.value = name;
        return option;
      });
      const all = element("option", null, "All solve times");
      all.value = "";
      pllCase.replaceChildren(all, ...caseOptions);
      if (selectedCase && !stats.pll_cases.includes(selectedCase)) {
        void load();
        return;
      }
      pllCase.value = selectedCase;
      renderStacks(stats.recent_splits);
      visibleDistribution = { data: stats.distribution, allTimes: !selectedCase };
      renderDistribution(visibleDistribution.data, visibleDistribution.allTimes);
      renderComparison(stats.comparison, stats.compared_pll_case);
      planning = stats.planning;
      renderPlanning();
      renderPauses(stats.pauses, stats.pauses_under_threshold, stats.pause_threshold_ms);
      charts.hidden = false;
      status.hidden = true;
    } catch (error) {
      if (request !== latestRequest) return;
      charts.hidden = true;
      status.textContent = error.message;
    }
  }

  for (const control of [baseline, pllBaseline, pllCase, pllMetric, pauseTarget]) {
    control.addEventListener("change", () => void load());
  }
  sessionSelect.addEventListener("change", () => void load());
  crossTarget.addEventListener("change", renderPlanning);
  binWidth.addEventListener("change", () => {
    localStorage.setItem("wrid.stats.bin_width", binWidth.value);
    if (visibleDistribution?.allTimes) renderDistribution(visibleDistribution.data, true);
  });
  return load;
})();
