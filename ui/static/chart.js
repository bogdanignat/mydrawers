// The server draws the whole chart. This adds what it tells about a value on hover, tap and focus, and zoom in time.
"use strict";

const { change, clamp, create, drawView, isVisible, shorten } = window.mydrawersChartView;

/** How far from a point, in pixels, the pointer still finds it. */
const REACH = 16;
/** The shortest time that fills the chart, in minutes. */
const CLOSEST = 10;

/** The point of an element. Its title becomes a label, because the browser would show it over the tooltip. */
function readPoint(element) {
  const title = element.querySelector("title");
  const about = title.textContent.split("\n");
  title.remove();
  change(element, { role: "img", "aria-label": about.join(", "), tabindex: -1 });
  const [circles, bar] = [element.querySelectorAll("circle"), element.querySelector("[data-bar]")];
  const [x, y] = ["cx", "cy"].map((name) => parseFloat(circles[0].getAttribute(name)));
  const { time, value } = element.dataset;
  return { element, circles, bar, about, x, y, time: Number(time), value: Number(value) };
}

/** Shows what is known about a point, or nothing without one. */
function tooltipOf(svg) {
  const tooltip = svg.querySelector("[data-tooltip]");
  const [line, box] = tooltip.children;
  const [frame, text] = box.children;
  let active = null;

  function show(point) {
    active?.element.removeAttribute("data-active");
    active = point;
    // It comes back together with its point.
    const isShown = active ? isVisible(active) : false;
    tooltip.toggleAttribute("hidden", !isShown);
    if (!isShown) return;
    active.element.setAttribute("data-active", "");
    change(line, { x1: `${active.x}%`, x2: `${active.x}%` });

    const chart = svg.getBoundingClientRect();
    text.replaceChildren(...active.about.map((row) => create("tspan", { x: 10, dy: 16 }, row)));
    const rows = Array.from(text.children);
    for (const row of rows) shorten(row, chart.width - 20);
    const width = Math.max(...rows.map((row) => row.getComputedTextLength())) + 20;
    const height = rows.length * 16 + 12;
    change(frame, { width, height });
    // Above the point or, without room, below it.
    const [x, y] = [(chart.width * active.x) / 100, (chart.height * active.y) / 100];
    const left = clamp(x - width / 2, 0, Math.max(chart.width - width, 0));
    const top = y - height - 12 < 0 ? y + 12 : y - height - 12;
    box.setAttribute("transform", `translate(${left} ${top})`);
  }

  return { show, refresh: () => show(active) };
}

/** Zoom and pan, which are only in time. Returns how to bring a point into view. */
function addZoom(figure, svg, points, tooltip) {
  const times = points.map((point) => point.time);
  const first = Math.min(...times);
  const full = Math.max(...times) - first;
  if (full <= CLOSEST) return () => {};
  const closest = Math.max(full / 1000, CLOSEST);
  const controls = figure.querySelector("[data-zoom]");
  const view = { start: first, span: full };
  const canPan = () => view.span < full;

  function look(start, span) {
    view.span = clamp(span, closest, full);
    view.start = clamp(start, first, first + full - view.span);
    for (const button of controls.children) button.disabled = view.span === (button.value === "in" ? closest : full);
    svg.toggleAttribute("data-zoomed", canPan());
    drawView(svg, points, view);
    tooltip.refresh();
  }

  /** What is at `from`, a part of the width, is then at `to`. */
  function zoom(factor, from = 0.5, to = from) {
    const span = clamp(view.span * factor, closest, full);
    look(view.start + from * view.span - to * span, span);
  }

  controls.hidden = false;
  svg.toggleAttribute("data-zoomable", true);
  const actions = { out: () => zoom(2), in: () => zoom(0.5), reset: () => look(first, full) };
  for (const button of controls.children) button.addEventListener("click", actions[button.value]);
  svg.addEventListener("wheel", (event) => {
    if (!event.ctrlKey) return;
    event.preventDefault();
    const { left, width } = svg.getBoundingClientRect();
    zoom(Math.exp(clamp(event.deltaY, -25, 25) / 100), clamp((event.clientX - left) / width, 0, 1));
  }, { passive: false });
  addDrag(svg, zoom, canPan);
  look(first, full);
  return (point) => isVisible(point) || look(point.time - view.span / 2, view.span);
}

/** One pointer moves the view and two also change the zoom. */
function addDrag(svg, zoom, canPan) {
  const pointers = new Map();
  const place = ({ clientX, clientY }) => ({ x: clientX, y: clientY });
  const grip = () => {
    const [a, b = a] = pointers.values();
    return { x: (a.x + b.x) / 2, size: Math.hypot(a.x - b.x, a.y - b.y) };
  };

  svg.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    if (pointers.size === 0) svg.removeAttribute("data-dragged");
    pointers.set(event.pointerId, place(event));
    svg.setPointerCapture(event.pointerId);
  });
  svg.addEventListener("pointermove", (event) => {
    const held = pointers.get(event.pointerId);
    if (!held) return;
    const now = place(event);
    if (pointers.size === 1 && !canPan()) {
      // A second finger starts from where this one is now.
      pointers.set(event.pointerId, now);
      return;
    }
    // A tap also moves a little.
    if (!svg.hasAttribute("data-dragged") && Math.hypot(now.x - held.x, now.y - held.y) < 4) return;
    svg.toggleAttribute("data-dragged", true);
    const before = grip();
    pointers.set(event.pointerId, now);
    const after = grip();
    const { left, width } = svg.getBoundingClientRect();
    const factor = before.size > 0 && after.size > 0 ? before.size / after.size : 1;
    zoom(factor, (before.x - left) / width, (after.x - left) / width);
  });
  for (const end of ["pointerup", "pointercancel"]) {
    svg.addEventListener(end, (event) => pointers.delete(event.pointerId));
  }
}

function addPointing(svg, points, tooltip) {
  const isBar = svg.dataset.kind === "bar";
  let last = null;

  function nearest({ clientX, clientY }) {
    const chart = svg.getBoundingClientRect();
    let [found, least] = [null, REACH];
    for (const point of points.filter(isVisible)) {
      const x = Math.abs(chart.left + (chart.width * point.x) / 100 - clientX);
      const y = Math.abs(chart.top + (chart.height * point.y) / 100 - clientY);
      // A bar is found at any height. Only those of the same time are told apart by their ends.
      const distance = isBar ? x + y / 1e6 : Math.hypot(x, y);
      if (distance < least) [found, least] = [point, distance];
    }
    return found;
  }

  function show(point) {
    last = point;
    tooltip.show(point);
  }

  svg.addEventListener("pointermove", (event) => {
    if (event.pointerType !== "mouse" || event.buttons !== 0) return;
    const next = nearest(event);
    if (next !== last) show(next);
  });
  svg.addEventListener("pointerleave", (event) => {
    if (event.pointerType === "mouse") show(null);
  });
  svg.addEventListener("click", (event) => {
    if (!svg.hasAttribute("data-dragged")) show(nearest(event));
  });
}

/** Only one point is reached with Tab. The arrows go to the others, of which the first is the newest. */
function addKeyboard(svg, points, tooltip, reveal) {
  const pointOf = (element) => points.findIndex((point) => point.element === element);
  // Not on the SVG: Chromium lets any SVG element that listens to focus events take the focus itself.
  const frame = svg.parentElement;
  frame.addEventListener("focusin", ({ target }) => {
    if (target.matches(":focus-visible")) tooltip.show(points[pointOf(target)]);
  });
  frame.addEventListener("focusout", () => tooltip.show(null));
  svg.addEventListener("keydown", (event) => {
    if (event.key === "Escape") tooltip.show(null);
    const from = pointOf(event.target);
    const places = { ArrowLeft: from + 1, ArrowRight: from - 1, Home: points.length - 1, End: 0 };
    const point = points[places[event.key]];
    if (from < 0 || !point) return;
    event.preventDefault();
    reveal(point);
    point.element.focus();
  });
}

function initChart(figure) {
  const svg = figure.querySelector("svg");
  const points = Array.from(svg.querySelectorAll("[data-time]"), readPoint);
  const tooltip = tooltipOf(svg);
  svg.setAttribute("role", "group");
  points[0].element.setAttribute("tabindex", 0);
  addPointing(svg, points, tooltip);
  addKeyboard(svg, points, tooltip, addZoom(figure, svg, points, tooltip));
  window.addEventListener("resize", tooltip.refresh);
}

// Also for the page that shows charts in a chat, which draws them later.
window.mydrawersChartInit = initChart;
for (const figure of document.querySelectorAll("[data-chart]")) initChart(figure);
