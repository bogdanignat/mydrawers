// The MCP Apps protocol: JSON-RPC messages with the chat around this page.

const PROTOCOL_VERSION = "2026-01-26";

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
