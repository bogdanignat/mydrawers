// The MCP Apps protocol: JSON-RPC messages with the chat around this page, and what all pages do with them.
// Each page has its own `notified`, for the notifications of the chat.

const PROTOCOL_VERSION = "2026-01-26";

const messageLine = document.getElementById("message");
const waiting = new Map();
let lastId = 0;

// To any origin, because a sandbox does not tell the one of the chat. All that a message says about
// the note is its id and a link that the user opens.
function send(message) {
  window.parent.postMessage({ jsonrpc: "2.0", ...message }, "*");
}

function request(method, params) {
  const id = ++lastId;
  send({ id, method, params });
  return new Promise((resolve, reject) => waiting.set(id, { resolve, reject }));
}

function settle(id, result, error) {
  const promise = waiting.get(id);
  waiting.delete(id);
  if (error) {
    promise?.reject(new Error(error.message));
  } else {
    promise?.resolve(result ?? {});
  }
}

function answer(id, method) {
  if (method === "ping" || method === "ui/resource-teardown") {
    send({ id, result: {} });
  } else {
    send({ id, error: { code: -32601, message: "Method not found" } });
  }
}

function tell(text) {
  messageLine.textContent = text;
}

/** The context may have only what changed. */
function applyContext({ theme, styles, safeAreaInsets }) {
  const style = document.documentElement.style;
  if (theme === "light" || theme === "dark") style.colorScheme = theme;
  for (const [name, value] of Object.entries(styles?.variables ?? {})) {
    if (name.startsWith("--")) style.setProperty(name, value ?? "");
  }
  for (const [side, size] of Object.entries(safeAreaInsets ?? {})) {
    style.setProperty(`--safe-area-${side}`, `${size}px`);
  }
}

function parsed(json) {
  try {
    return JSON.parse(json);
  } catch {
    return undefined;
  }
}

async function openLink(event) {
  const link = event.target.closest("a[href]");
  // The right button opens the context menu.
  if (!link || event.button === 2) return;
  event.preventDefault();
  try {
    const { isError } = await request("ui/open-link", { url: link.href });
    if (isError) throw new Error("refused");
  } catch {
    tell(`The link could not be opened: ${link.href}`);
  }
}

function reportSize() {
  const { height } = document.documentElement.getBoundingClientRect();
  const params = { width: Math.ceil(window.innerWidth), height: Math.ceil(height) };
  send({ method: "ui/notifications/size-changed", params });
}

window.addEventListener("message", (event) => {
  if (event.source !== window.parent || event.data?.jsonrpc !== "2.0") return;
  const { id, method, params, result, error } = event.data;
  if (method === undefined) {
    settle(id, result, error);
  } else if (id !== undefined) {
    answer(id, method);
  } else {
    notified(method, params ?? {});
  }
});
