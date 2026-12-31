// Draws the chart again when a part of its time is enlarged, for `chart.js`. The scale and the labels are those of
// `axis.rs`, so a change of them is needed in both.
"use strict";

window.mydrawersChartView = (() => {
  const LONG = 3 * 24 * 60;

  const clamp = (number, least, most) => Math.min(Math.max(number, least), most);
  const isVisible = (point) => point.x > -0.01 && point.x < 100.01;

  function change(element, attributes) {
    for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  }

  function create(name, attributes, text = "") {
    const element = document.createElementNS("http://www.w3.org/2000/svg", name);
    change(element, attributes);
    element.textContent = text;
    return element;
  }

  function shorten(row, width) {
    const letters = Array.from(row.textContent);
    while (row.getComputedTextLength() > width && letters.length > 1) {
      letters.pop();
      row.textContent = `${letters.join("")}…`;
    }
  }

  function scaleAround(values) {
    const [lowest, highest] = [Math.min(...values), Math.max(...values)];
    const half = highest / 2 - lowest / 2;
    const same = Math.abs(lowest) > 1e-300 ? Math.abs(lowest) / 10 : 1;
    const margin = half > 1e-300 ? half / 10 : same;
    const low = Math.max(lowest - margin, -Number.MAX_VALUE);
    const high = Math.min(highest + margin, Number.MAX_VALUE);
    const range = high / 2 - low / 2;
    // SVG has no room for the places of numbers that are extremely far.
    const down = (number) => clamp(100 - ((number / 2 - low / 2) / range) * 100, -1e5, 1e5);
    return { low, high, range, down };
  }

  function amountsOf({ low, high, range }) {
    const least = range / 2.5;
    const power = Math.floor(Math.log10(least));
    const number = (digits) => Number(`${digits}e${power}`);
    const digit = [1, 2, 5].find((one) => number(one) >= least) ?? 10;
    const first = Math.ceil(low / number(digit));
    const amounts = [0, 1, 2, 3, 4, 5].map((step) => number((first + step) * digit));
    return amounts.filter((amount) => amount <= high);
  }

  function amountLabel(amount) {
    const [plain, short] = [String(amount), amount.toExponential()].map((text) => text.replace("+", ""));
    return plain.length > 8 && short.length < plain.length ? short : plain;
  }

  function dateLabel(minutes, hasTime) {
    const [, day, month, year, time] = new Date(minutes * 60000).toUTCString().split(" ");
    return `${Number(day)} ${month}${hasTime ? `, ${time.slice(0, 5)}` : ` ${year}`}`;
  }

  /** Draws the values between two times, on a scale that fits them. */
  function drawView(svg, points, { start, span }) {
    for (const point of points) point.x = ((point.time - start) / span) * 100;
    const visible = points.filter(isVisible);
    // Between two distant points there is only their line.
    const values = (visible.length ? visible : points).map((point) => point.value);
    const baseline = svg.querySelector("[data-baseline]");
    const scale = scaleAround(baseline ? values.concat(0) : values);
    const zero = `${scale.down(0)}%`;
    if (baseline) change(baseline, { y1: zero, y2: zero });
    for (const point of points) {
      point.y = scale.down(point.value);
      for (const circle of point.circles) change(circle, { cx: `${point.x}%`, cy: `${point.y}%` });
      if (point.bar) change(point.bar, { x1: `${point.x}%`, x2: `${point.x}%`, y1: zero, y2: `${point.y}%` });
      point.element.toggleAttribute("hidden", !isVisible(point));
      point.element.setAttribute("tabindex", point === visible[0] ? 0 : -1);
    }
    for (const line of svg.querySelectorAll("polyline")) {
      const places = line.dataset.line.trim().split(" ").map((index) => points[index]);
      line.setAttribute("points", places.map(({ x, y }) => `${x},${y}`).join(" "));
    }

    const amounts = amountsOf(scale).map((amount) => [`${scale.down(amount)}%`, amountLabel(amount)]);
    const grid = amounts.map(([y]) => create("line", { x2: "100%", y1: y, y2: y }));
    const labels = amounts.map(([y, text]) => create("text", { x: -10, y, dy: "0.32em" }, text));
    svg.querySelector("[data-grid]").replaceChildren(...grid);
    svg.querySelector("[data-amounts]").replaceChildren(...labels);
    Array.from(svg.querySelector("[data-dates]").children).forEach((label, index) => {
      label.textContent = dateLabel(start + (span * index) / 2, span < LONG);
    });

    const band = svg.querySelector("[data-band]");
    if (!band) return;
    const place = (limit, none) => (limit ? clamp(scale.down(Number(limit)), 0, 100) : none);
    const top = place(band.dataset.high, 0);
    change(band, { y: `${top}%`, height: `${place(band.dataset.low, 100) - top}%` });
  }

  return { change, clamp, create, drawView, isVisible, shorten };
})();
