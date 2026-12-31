// Shows the result of drawer_charts_read. Shares one script with protocol.js and with the scripts that draw the
// charts of the web app, so the elements of a figure are those of chart_figure.html.

const CHARTS_KEY = "mydrawers/chart-view";
const ZOOM = [["out", "Zoom out", "−"], ["in", "Zoom in", "+"], ["reset", "Reset zoom", "Reset"]];

const chartsArea = document.getElementById("charts");

function notified(method, params) {
  switch (method) {
    case "ui/notifications/tool-result":
      showResult(params);
      break;
    case "ui/notifications/tool-cancelled":
      tell("Opening the charts was cancelled.");
      break;
    case "ui/notifications/host-context-changed":
      applyContext(params);
      break;
  }
}

/** Without the figures, shows the summary that the model has. */
function showResult({ content, _meta, isError }) {
  const view = _meta?.[CHARTS_KEY];
  const summary = view ?? parsed(content?.[0]?.text);
  if (isError || !summary) {
    tell("The charts could not be opened.");
    return;
  }
  document.getElementById("title").textContent = summary.drawer_name;
  document.getElementById("open").replaceChildren(linkTo(summary.web_url, "Open the drawer"));
  document.getElementById("drawer").hidden = false;
  if (view) {
    chartsArea.replaceChildren(...view.figures.map(figureOf));
    for (const figure of chartsArea.children) window.mydrawersChartInit(figure);
    tell("");
    return;
  }
  const charts = summary.charts ?? [];
  chartsArea.replaceChildren(...charts.map(summaryOf));
  const isEmpty = charts.length === 0;
  tell(isEmpty ? "This drawer has no charts with values." : "The charts cannot be drawn here. This is their summary.");
}

/** The children can be elements or texts, which stay texts. */
function html(name, className, ...children) {
  const element = document.createElement(name);
  element.className = className;
  element.append(...children);
  return element;
}

function group(attributes, ...children) {
  const element = create("g", attributes);
  element.append(...children);
  return element;
}

function linkTo(address, text) {
  const link = html("a", "", text);
  if (/^https?:/.test(address)) link.href = address;
  return link;
}

function summaryOf({ label, unit, count, first_at, last_at, lowest, highest, outside, web_url }) {
  const [first, last] = [first_at, last_at].map((time) => time.replace("T", " "));
  const range = first === last ? `on ${first}` : `from ${first} to ${last}`;
  const limits = outside ? ` Outside their limits: ${outside}.` : "";
  const text = `: ${count} values ${range}. Lowest ${lowest}, highest ${highest}.${limits}`;
  return html("p", "", linkTo(web_url, label), unit && `, in ${unit}`, text);
}

function figureOf(one) {
  const { points, legend } = one.chart;
  const figure = html("figure", "", captionOf(one), html("div", "plot", svgOf(one)));
  figure.toggleAttribute("data-chart", true);
  if (legend.length) figure.append(legendOf(legend));
  if (one.has_more) figure.append(html("p", "", `Only the newest ${points.length} values are shown.`));
  return figure;
}

function captionOf({ label, unit, normal, series_url, chart }) {
  const name = html("span", "name", series_url ? linkTo(series_url, label) : label, unit && `, in ${unit}`);
  if (normal) {
    name.append(html("small", "", `${chart.band.height > 0 ? "Shaded: normal values," : "Normal:"} ${normal}`));
  }
  const zoom = html("span", "zoom", ...ZOOM.map(([action, title, text]) => {
    const button = html("button", "", text);
    change(button, { type: "button", value: action, "aria-label": title });
    return button;
  }));
  zoom.toggleAttribute("data-zoom", true);
  zoom.hidden = true;
  return html("figcaption", "", name, zoom);
}

function legendOf(legend) {
  const items = legend.map(({ label, color }) => html("li", "", html("span", `dot chart-${color}`), label));
  const list = html("ul", "legend", ...items);
  list.setAttribute("aria-label", "Colors of the items");
  return list;
}

function svgOf({ unit, kind, first_label, last_label, chart }) {
  const { points, lines, amounts, dates, band, baseline, lowest, highest, outside } = chart;
  const isBar = kind === "bar";
  const about = `${isBar ? "Bar" : "Line"} chart from ${first_label} to ${last_label}. Lowest ${lowest}, ` +
    `highest ${highest}, last ${points[0].value}${unit && ` ${unit}`}.` +
    (outside ? ` Outside their limits: ${outside}.` : "");
  const svg = create("svg", { fill: "none", role: "img", "aria-label": about });
  if (isBar) svg.dataset.kind = "bar";
  if (band) svg.append(bandOf(band));

  const grid = amounts.map(([y]) => create("line", { x2: "100%", y1: `${y}%`, y2: `${y}%` }));
  svg.append(group({ "data-grid": "" }, ...grid));
  if (isBar) {
    svg.append(create("line", { x2: "100%", y1: `${baseline}%`, y2: `${baseline}%`, "data-baseline": "" }));
  }
  const labels = amounts.map(([y, text]) => create("text", { x: -10, y: `${y}%`, dy: "0.32em" }, text));
  svg.append(group({ "text-anchor": "end", "data-amounts": "" }, ...labels));
  const days = dates.map(([x, anchor, text]) =>
    create("text", { x: `${x}%`, y: "100%", dy: 20, "text-anchor": anchor }, text));
  svg.append(group({ "data-dates": "" }, ...days));

  // Lines cannot have percentages, so they are stretched.
  const stretched = { width: "100%", height: "100%", viewBox: "0 0 100 100", preserveAspectRatio: "none" };
  const history = create("svg", { class: "lines", ...stretched });
  history.append(...lines.map((line) => lineOf(line, points)));
  const places = points.map((point) => pointOf(point, isBar ? baseline : null));
  svg.append(history, group({ class: isBar ? "points bars" : "points", fill: "currentColor" }, ...places), tooltip());
  return svg;
}

function bandOf({ top, height, low, high }) {
  const rect = create("rect", { width: "100%", y: `${top}%`, height: `${height}%`, "data-band": "" });
  if (low !== null) rect.dataset.low = low;
  if (high !== null) rect.dataset.high = high;
  return rect;
}

function lineOf([color, indexes], points) {
  return create("polyline", {
    class: color ? `chart-${color}` : "",
    points: indexes.map((index) => `${points[index].x},${points[index].y}`).join(" "),
    "data-line": indexes.join(" "),
    "vector-effect": "non-scaling-stroke",
  });
}

/** Only a bar has a baseline. */
function pointOf({ x, y, time, value, is_outside, color, about }, baseline) {
  const place = { cx: `${x}%`, cy: `${y}%` };
  const colored = color ? `chart-${color}` : "";
  const point = group(
    { class: is_outside ? "outside" : colored, "data-time": time, "data-value": value },
    create("title", {}, about),
    create("circle", { ...place, r: 12, fill: "transparent", stroke: "none" }),
  );
  if (baseline === null) {
    point.append(create("circle", { ...place, r: is_outside ? 4 : 3.5 }));
    return point;
  }
  const ends = { x1: place.cx, x2: place.cx, y1: `${baseline}%`, y2: place.cy };
  // The circle is all that is seen of a bar without a height.
  point.append(create("line", { ...ends, "data-bar": "" }), create("circle", { ...place, r: 2, stroke: "none" }));
  return point;
}

function tooltip() {
  return group(
    { "aria-hidden": true, "data-tooltip": "", hidden: "" },
    create("line", { y2: "100%", "stroke-dasharray": "3 3" }),
    group({}, create("rect", { rx: 6 }), create("text", { y: 3 })),
  );
}

document.addEventListener("click", openLink);
// The middle button.
document.addEventListener("auxclick", openLink);

async function connect() {
  const { hostContext } = await request("ui/initialize", {
    appInfo: { name: "mydrawers-chart-view", version: "1.0.0" },
    appCapabilities: {},
    protocolVersion: PROTOCOL_VERSION,
  });
  applyContext(hostContext ?? {});
  send({ method: "ui/notifications/initialized", params: {} });
  // Also reports the first size.
  new ResizeObserver(reportSize).observe(document.documentElement);
}

connect().catch((error) => {
  console.error(error);
  tell("This view could not connect to the chat.");
});
