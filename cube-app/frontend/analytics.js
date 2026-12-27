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
  const pairToggle = byId("analysis-f2l-pairs");
  const tabs = [...byId("analysis-tabs").querySelectorAll('[role="tab"]')];
  let latestRequest = 0;
  let recentSolves = [];
  let selectedSolveId = null;
  let solveSession = null;
  let recentSplits = [];
  let recentSplitMedian = null;
  let planning = [];
  let visibleDistribution = null;

  function chartMark(node, title) {
    node.title = title;
    node.tabIndex = 0;
    node.setAttribute("role", "img");
    node.setAttribute("aria-label", title);
    return node;
  }

  function legendItem(label, markerClass, stage) {
    const item = element("span", "stats-key-entry");
    const mark = element("span", markerClass);
    if (stage) mark.dataset.stage = stage;
    mark.setAttribute("aria-hidden", "true");
    item.append(mark, label);
    return item;
  }

  function positionStackScroll() {
    const scroll = byId("analysis-stacked").querySelector(".stats-stacked-scroll");
    if (!scroll || !scroll.clientWidth || scroll.dataset.pendingScroll == null) return;
    scroll.scrollLeft = scroll.dataset.pendingScroll === "end" ? scroll.scrollWidth : Number(scroll.dataset.pendingScroll);
    delete scroll.dataset.pendingScroll;
  }

  function selectTab(tab) {
    for (const candidate of tabs) {
      const selected = candidate === tab;
      candidate.setAttribute("aria-selected", String(selected));
      candidate.tabIndex = selected ? 0 : -1;
      byId(candidate.getAttribute("aria-controls")).hidden = !selected;
    }
    positionStackScroll();
  }

  function renderStacks() {
    const solves = recentSplits;
    const key = byId("analysis-stage-key");
    if (!solves.length) {
      key.replaceChildren();
      empty("analysis-stacked", "Complete a smart-cube solve to see its stage times.");
      return;
    }
    const stageOrder = pairToggle.checked ? stages : ["cross", "f2l", "oll", "pll"];
    const name = (stage) => stage === "f2l" ? "F2L" : splitStageNames[stage];
    const max = Math.max(...solves.map((solve) => solve.duration_ns));
    const best = solves.reduce((a, b) => a.duration_ns <= b.duration_ns ? a : b);
    const worst = solves.find((solve) => solve.duration_ns === max);
    const latest = solves[0];
    key.replaceChildren(
      ...stageOrder.map((stage) => legendItem(name(stage), "stage-swatch", stage)),
      legendItem("Latest", "stats-key-outline"),
      legendItem(`Median ${formatElapsed(recentSplitMedian)}`, "stats-key-median"),
    );
    if (solves.some((solve) => solve.badges.length)) {
      key.append(legendItem("Milestone (skip or Xcross)", "stats-key-milestone"));
    }
    const scroll = element("div", "stats-stacked-scroll");
    const chart = element("div", "stats-stacked-chart");
    chart.setAttribute("aria-label", "Solves from oldest to newest");
    chart.style.setProperty("--solve-count", solves.length);
    chart.append(...[...solves].reverse().map((solve) => {
      const column = element("div", "stats-stack-column");
      column.addEventListener("click", () => void openHistorySolve(solve.id, solve.session_id));
      const track = element("div", solve === latest ? "stats-stack-track latest" : "stats-stack-track");
      track.style.height = `${86 * solve.duration_ns / max}%`;
      const tenths = Math.floor(solve.duration_ns / 100_000_000) / 10;
      const highlights = [solve === latest ? "Latest" : "", solve === best ? "Best" : "", solve === worst ? "Worst" : ""].filter(Boolean);
      const total = formatElapsed(solve.duration_ns);
      const link = element("button", "stats-stack-label", highlights.length ? tenths.toFixed(1) : "");
      link.type = "button";
      const label = highlights.length ? `${highlights.join(" · ")} · ${total}` : total;
      link.title = label;
      link.setAttribute("aria-label", `Open solve in History · ${label}`);
      track.append(link);
      const splitTimes = pairToggle.checked ? solve.stages : [
        solve.stages[0],
        { ns: solve.stages.slice(1, 5).reduce((sum, stage) => sum + stage.ns, 0), skipped: false },
        solve.stages[5],
        solve.stages[6],
      ];
      splitTimes.forEach((value, index) => {
        if (value.ns <= 0) return;
        const piece = chartMark(element("span", "stats-stack-piece"),
          `${name(stageOrder[index])}: ${formatAverage(value.ns)}${value.skipped ? " (skip)" : ""} · Total ${total}`);
        piece.dataset.stage = stageOrder[index];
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
    const median = element("span", "stats-median-line horizontal");
    median.style.bottom = `${86 * recentSplitMedian / max}%`;
    chart.append(median);
    scroll.append(chart);
    const container = byId("analysis-stacked");
    const previous = container.querySelector(".stats-stacked-scroll");
    const wasAtEnd = !previous || previous.scrollLeft + previous.clientWidth >= previous.scrollWidth - 1;
    scroll.dataset.pendingScroll = previous?.dataset.pendingScroll ?? (wasAtEnd ? "end" : String(previous.scrollLeft));
    container.replaceChildren(scroll);
    requestAnimationFrame(positionStackScroll);
  }

  function verticalMedian(parent, offset) {
    const line = element("span", "stats-median-line vertical");
    line.style.left = `${100 * offset}%`;
    parent.append(line);
  }

  function renderSolveBins(values, median) {
    const secondsPerBin = Number(binWidth.value);
    const step = secondsPerBin * 1_000_000_000;
    const bucket = (time) => Math.floor(time / step);
    const latest = bucket(values[0]);
    const counts = new Map();
    for (const time of values) {
      const index = bucket(time);
      counts.set(index, (counts.get(index) ?? 0) + 1);
    }
    const chart = element("div", "stats-solve-bins");
    const label = (index) => String(index * secondsPerBin);
    const bins = [];
    const occupied = [...counts.keys()].sort((a, b) => a - b);
    let previous = null;
    let earlierCount = 0;
    for (const index of occupied) {
      if (previous !== null) {
        const emptyBins = index - previous - 1;
        if (emptyBins > 6 && earlierCount > values.length / 2) {
          // A distant slow attempt should only take up one chart column.
          bins.push({ start: previous + 1, end: Infinity, count: values.length - earlierCount });
          break;
        } else if (emptyBins > 6) {
          bins.push({ start: previous + 1, end: index, count: 0, gap: true });
        } else {
          for (let bin = previous + 1; bin < index; bin += 1) bins.push({ start: bin, end: bin + 1, count: 0 });
        }
      }
      const count = counts.get(index);
      bins.push({ start: index, end: index + 1, count });
      earlierCount += count;
      previous = index;
    }

    const peak = bins.reduce((max, bin) => Math.max(max, bin.count), 1);
    for (const { start, end, count, gap } of bins) {
      const column = element("div", "stats-solve-bin");
      const isTail = end === Infinity;
      const lower = label(start);
      const isLatest = latest >= start && latest < end;
      const track = element("div", "stats-solve-bin-track");
      if (count) {
        const range = isTail ? `${lower}+ s` : `${lower} to <${label(end)} s`;
        const bar = chartMark(element("span", isLatest ? "stats-bin latest" : "stats-bin"),
          `${range} · ${count} attempts${isLatest ? " · Latest" : ""}`);
        bar.style.height = `${100 * count / peak}%`;
        track.append(bar);
      }
      if (median != null && median >= start * step && median < end * step) {
        verticalMedian(track, isTail ? 0.5 : (median / step - start) / (end - start));
      }
      const caption = element("span", "stats-bin-label", gap ? "…" : isTail ? `${lower}+` : lower);
      if (gap) caption.title = `No solves from ${lower} to <${label(end)} s`;
      column.append(track, caption);
      chart.append(column);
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
    const summary = element("div", "analysis-stage-key");
    summary.append(
      legendItem(`Median ${formatAverage(median)}`, "stats-key-median"),
      legendItem(`Latest ${formatAverage(latest)}`, "stats-key-outline"),
      element("span", null, plotted),
    );
    if (allTimes) {
      byId("analysis-distribution").replaceChildren(summary, renderSolveBins(values, median));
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
    if (median != null) verticalMedian(chart, min === max ? 0.5 : (median - min) / (max - min));
    const scale = element("div", "stats-axis");
    scale.append(element("span", null, formatAverage(min)), element("span", null, formatAverage(max)));
    byId("analysis-distribution").replaceChildren(summary, chart, scale);
  }

  function renderCaseDistribution(stage, cases) {
    const id = `analysis-${stage.toLowerCase()}-distribution`;
    const total = cases.reduce((sum, entry) => sum + entry.count, 0);
    if (!total) {
      empty(id, `No classified ${stage} cases in this session selection.`);
      return;
    }
    const largestShare = Math.max(...cases.map(({ count, expected_probability = 0 }) =>
      Math.max(100 * count / total, 100 * expected_probability)));
    const scale = Math.ceil(largestShare / 5) * 5;
    const summary = element("p", "hint case-distribution-summary",
      `${total} classified ${total === 1 ? "solve" : "solves"} · Most frequent first · White mark = expected · Bar scale 0–${scale}%`);
    const chart = element("ul", "case-distribution");
    const renderTiles = stage === "OLL" ? renderOllTiles : renderPllTiles;
    for (const { case_name: name, count, diagram, expected_probability: probability } of [...cases].sort((a, b) => b.count - a.count)) {
      const percent = 100 * count / total;
      const value = percent === 100 ? "100%" : percent > 0 && percent < 0.1 ? "<0.1%" : `${percent.toFixed(1)}%`;
      const expected = probability == null ? null : 100 * probability;
      const card = element("li", "case-distribution-card");
      const heading = element("div", "case-distribution-heading");
      const stickers = element("div", "pll-preview-stickers case-distribution-diagram");
      stickers.setAttribute("aria-hidden", "true");
      stickers.hidden = !renderTiles(stickers, diagram);
      const figures = element("div", "case-distribution-figures");
      figures.append(element("strong", null, name), element("span", "case-distribution-percent", value));
      heading.append(stickers, figures);

      const track = element("span", "case-distribution-track");
      const bar = element("span", "case-distribution-bar");
      bar.style.width = `${100 * percent / scale}%`;
      track.setAttribute("aria-hidden", "true");
      track.append(bar);
      if (expected !== null) {
        const mark = element("span", "case-distribution-expected");
        mark.style.left = `${100 * expected / scale}%`;
        track.append(mark);
      }
      const caption = `${count} of ${total}${expected === null ? "" : ` · expected ${expected.toFixed(1)}%`}`;
      card.append(heading, track, element("span", "case-distribution-value", caption));
      chart.append(card);
    }
    byId(id).replaceChildren(summary, chart);
  }

  function signedDelta(ns) {
    return `${ns < 0 ? "−" : ns > 0 ? "+" : ""}${formatAverage(Math.abs(ns))}`;
  }

  function paceClass(ns) {
    return ns < 0 ? "faster" : ns > 0 ? "slower" : "";
  }

  function renderSelectedSolve() {
    const solve = recentSolves.find(({ id }) => id === selectedSolveId) ?? recentSolves[0];
    for (const button of byId("analysis-recent-solves").querySelectorAll("button")) {
      button.setAttribute("aria-pressed", String(button.value === solve?.id));
    }
    const time = solve?.duration_ns;
    const turns = solve?.move_count;
    byId("analysis-last-time").textContent = formatElapsed(time);
    byId("analysis-ao5").textContent = formatAverage(solve?.ao5_ns);
    byId("analysis-ao12").textContent = formatAverage(solve?.ao12_ns);
    byId("analysis-moves").textContent = turns ?? "—";
    byId("analysis-tps").textContent = turns != null && time > 0 ? (turns * 1e9 / time).toFixed(2) : "—";
    byId("analysis-inspection-time").textContent = formatAverage(solve?.inspection_ns);
    const rows = solve?.comparison ?? [];
    const total = rows.find((row) => row.stage === "total");
    const delta = total?.median_ns == null ? null : time - total.median_ns;
    const note = byId("analysis-last-delta");
    note.className = `analysis-last-delta hint ${paceClass(delta)}`;
    note.textContent = delta == null ? (time == null ? "No completed solves" : "No prior median") : `${signedDelta(delta)} vs. median`;
    note.title = delta == null ? "" : `Previous ${total.sample_count} solves · Median ${formatAverage(total.median_ns)}`;
    renderComparison(rows, solve);
  }

  function renderRecentSolves(solves) {
    recentSolves = solves;
    if (!solves.some(({ id }) => id === selectedSolveId)) selectedSolveId = null;
    byId("analysis-recent-solves").replaceChildren(...solves.map((solve, index) => {
      const time = formatElapsed(solve.duration_ns);
      const button = element("button", null, time);
      button.type = "button";
      button.value = solve.id;
      const date = new Date(solve.created_at).toLocaleString();
      button.title = index === 0 ? `Latest · ${date}` : date;
      button.setAttribute("aria-label", `${time} · ${button.title}`);
      button.addEventListener("click", () => {
        selectedSolveId = index === 0 ? null : solve.id;
        renderSelectedSolve();
      });
      const item = element("li");
      item.append(button);
      return item;
    }));
    renderSelectedSolve();
  }

  function renderComparison(rows, solve) {
    if (!rows.length) {
      empty("analysis-comparison", "No completed solves to compare yet.");
      return;
    }
    const max = rows.reduce((scale, row) => row.median_ns == null ? scale : Math.max(
      scale, Math.abs(row.q1_ns - row.median_ns), Math.abs(row.q3_ns - row.median_ns),
      row.current.skipped ? 0 : Math.abs(row.current.ns - row.median_ns),
    ), 1);
    const position = (ns) => 50 + 50 * ns / max;
    const axis = element("div", "stats-comparison-axis");
    const labels = element("div", "stats-comparison-scale");
    labels.append(element("span", null, "Faster"), element("span", null, "Median"), element("span", null, "Slower"));
    labels.title = "Shading marks the middle 50% of previous eligible times.";
    axis.append(element("span", "stats-comparison-moves", "Moves"), labels);
    byId("analysis-comparison").replaceChildren(axis, ...rows.map((entry) => {
      const total = entry.stage === "total";
      const stage = total ? "Total" : splitStageNames[entry.stage];
      const label = entry.stage === "pll" && solve?.pll_case ? `${stage} · ${solve.pll_case}`
        : entry.stage === "oll" ? ollCaseName(solve?.oll_case) || stage : stage;
      const row = element("div", `stats-comparison-row${total ? " total" : ""}${entry.sample_count < 10 ? " low-sample" : ""}`);
      const caption = element("div", "stats-comparison-caption");
      caption.append(element("strong", null, label));
      const track = element("div", "stats-comparison-track");
      let value = "No baseline";
      let delta = 0;
      if (entry.current.skipped) value = "Skip";
      else if (entry.median_ns != null) {
        const band = element("span", "stats-comparison-band");
        const left = position(entry.q1_ns - entry.median_ns);
        band.style.left = `${left}%`;
        band.style.width = `${position(entry.q3_ns - entry.median_ns) - left}%`;
        delta = entry.current.ns - entry.median_ns;
        const deltaPosition = position(delta);
        const bar = element("span", `stats-comparison-delta ${paceClass(delta)}`);
        bar.style.left = `${Math.min(50, deltaPosition)}%`;
        bar.style.width = `${Math.abs(deltaPosition - 50)}%`;
        track.append(band, bar);
        value = signedDelta(delta);
        track.title = `Median ${formatAverage(entry.median_ns)} · Middle 50% ${formatAverage(entry.q1_ns)} to ${formatAverage(entry.q3_ns)}`;
      }
      caption.append(element("span", `stats-delta-value ${paceClass(delta)}`, value));
      const samples = element("small", "hint", `n=${entry.sample_count}`);
      samples.title = entry.sample_count < 10 ? "Fewer than 10 eligible samples" : "Eligible samples";
      caption.append(samples);
      const moves = element("span", "stats-comparison-moves", entry.current.move_count ?? "—");
      if (entry.median_move_count != null) moves.title = `Median ${entry.median_move_count} moves`;
      row.append(caption, moves, track);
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
    const key = element("div", "analysis-stage-key");
    if (planning.length >= 30) {
      const values = planning.map((sample) => sample[target]).sort((a, b) => a - b);
      const middle = Math.floor(values.length / 2);
      const median = values.length % 2 ? values[middle] : (values[middle - 1] + values[middle]) / 2;
      const line = element("span", "stats-median-line horizontal");
      line.style.bottom = `${100 * median / maxY}%`;
      graph.append(line);
      key.append(legendItem(`Median ${formatAverage(median)}`, "stats-key-median"));
    }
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
    const highlight = `Latest ${formatElapsed(latest.inspection_ns)} / ${formatAverage(latest[target])}`;
    const latestKey = legendItem(highlight, "stats-key-outline");
    latestKey.title = `Latest tracked solve · Inspection ${formatElapsed(latest.inspection_ns)} · ${targetLabel} ${formatAverage(latest[target])}`;
    key.prepend(latestKey);
    key.append(element("span", null, `n=${planning.length}`));
    byId("analysis-inspection").replaceChildren(
      element("p", "planning-y-label", `${targetLabel} time (s)`),
      chart,
      key,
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
      const recent = index === samples.length - 1;
      const dot = chartMark(element("span", recent ? "stats-dot latest" : "stats-dot"),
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
    const scope = sessionSelect.value || byId("session-select").value;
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
      recentSplits = stats.recent_splits;
      recentSplitMedian = stats.recent_split_median_ns;
      renderStacks();
      visibleDistribution = { data: stats.distribution, allTimes: !selectedCase };
      renderDistribution(visibleDistribution.data, visibleDistribution.allTimes);
      if (solveSession !== scope) selectedSolveId = null;
      solveSession = scope;
      renderRecentSolves(stats.recent_solves);
      planning = stats.planning;
      renderPlanning();
      renderPauses(stats.pauses, stats.pauses_under_threshold, stats.pause_threshold_ms);
      renderCaseDistribution("OLL", stats.oll_distribution ?? []);
      renderCaseDistribution("PLL", stats.pll_distribution ?? []);
      charts.hidden = false;
      positionStackScroll();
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
  for (const [index, tab] of tabs.entries()) {
    tab.addEventListener("click", () => selectTab(tab));
    tab.addEventListener("keydown", (event) => {
      const target = {
        ArrowLeft: tabs[(index + tabs.length - 1) % tabs.length],
        ArrowRight: tabs[(index + 1) % tabs.length],
        Home: tabs[0],
        End: tabs.at(-1),
      }[event.key];
      if (!target) return;
      event.preventDefault();
      selectTab(target);
      target.focus();
    });
  }
  pairToggle.addEventListener("change", renderStacks);
  crossTarget.addEventListener("change", renderPlanning);
  binWidth.addEventListener("change", () => {
    localStorage.setItem("wrid.stats.bin_width", binWidth.value);
    if (visibleDistribution?.allTimes) renderDistribution(visibleDistribution.data, true);
  });
  return load;
})();
