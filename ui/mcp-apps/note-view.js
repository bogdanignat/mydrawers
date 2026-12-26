// Shows the result of notes_read. Shares one script with protocol.js and safe-copy.js.

const NOTE_KEY = "mydrawers/note-view";

const messageLine = document.getElementById("message");
const copyButton = document.getElementById("copy");
const refreshButton = document.getElementById("refresh");
const content = document.getElementById("content");

let canCallTools = false;
let toolArguments;
let noteText;

function tell(text) {
  messageLine.textContent = text;
}

function notified(method, params) {
  switch (method) {
    case "ui/notifications/tool-input":
      toolArguments = params.arguments;
      break;
    case "ui/notifications/tool-result":
      if (!showResult(params)) tell("The note could not be opened.");
      break;
    case "ui/notifications/tool-cancelled":
      tell("Opening the note was cancelled.");
      break;
    case "ui/notifications/host-context-changed":
      applyContext(params);
      break;
  }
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

/** Returns false, and keeps what is on the page, if the result has no note. */
function showResult(result) {
  const [details, text] = (result.content ?? []).map((block) => block.text);
  const note = result._meta?.[NOTE_KEY] ?? parsed(details) ?? {};
  const hasHtml = typeof note.html === "string";
  if (result.isError || (text === undefined && !hasHtml)) return false;
  noteText = text;
  toolArguments ??= { id: note.id };

  showDetails(note);
  content.classList.toggle("plain", !hasHtml);
  content.replaceChildren(hasHtml ? safeCopy(note.html) : text);
  document.getElementById("note").hidden = false;
  focusWhatScrolls();
  copyButton.hidden = !text;
  refreshButton.hidden = !canCallTools;
  tell(text === "" ? "This note is empty." : "");
  return true;
}

function showDetails(note) {
  document.getElementById("title").textContent = note.title ?? "Note";
  const facts = [];
  if (note.visibility === "shared") {
    facts.push(`Shared by ${note.owned_by_you ? "you" : note.owner}`);
  }
  if (note.updated_at) {
    const format = { dateStyle: "medium", timeStyle: "short" };
    facts.push(`Edited ${new Date(note.updated_at).toLocaleString(undefined, format)}`);
  }
  if (note.version) facts.push(`Version ${note.version}`);
  document.getElementById("details").textContent = facts.join(" · ");

  const tags = (note.tags ?? []).map((tag) => {
    const item = document.createElement("li");
    item.textContent = `#${tag}`;
    return item;
  });
  const list = document.getElementById("tags");
  list.replaceChildren(...tags);
  list.hidden = tags.length === 0;
  document.getElementById("partial").hidden = !(note.truncated || toolArguments.offset > 0);
}

/** Not every browser lets the keyboard reach a wide table or code block on its own. */
function focusWhatScrolls() {
  for (const area of [content, ...content.querySelectorAll("pre")]) {
    if (area.scrollWidth > area.clientWidth) area.tabIndex = 0;
    else area.removeAttribute("tabindex");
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

content.addEventListener("click", openLink);
// The middle button.
content.addEventListener("auxclick", openLink);

/** Works in most sandboxes where the clipboard API is refused. */
function copyWithSelection(text) {
  const field = document.createElement("textarea");
  field.value = text;
  field.style.position = "fixed";
  document.body.append(field);
  field.select();
  const copied = document.execCommand("copy");
  field.remove();
  copyButton.focus();
  return copied;
}

copyButton.addEventListener("click", async () => {
  try {
    await navigator.clipboard.writeText(noteText);
  } catch {
    if (!copyWithSelection(noteText)) {
      getSelection().selectAllChildren(content);
      tell("Copying is not allowed here. The text is selected: copy it from the keyboard or menu.");
      return;
    }
  }
  tell("Copied");
});

refreshButton.addEventListener("click", async () => {
  tell("Refreshing…");
  try {
    const call = { name: "notes_read", arguments: toolArguments };
    if (!showResult(await request("tools/call", call))) throw new Error("refused");
    if (noteText) tell("Refreshed");
  } catch {
    tell("The note could not be refreshed.");
  }
});

function reportSize() {
  const { height } = document.documentElement.getBoundingClientRect();
  const params = { width: Math.ceil(window.innerWidth), height: Math.ceil(height) };
  send({ method: "ui/notifications/size-changed", params });
}

async function connect() {
  const { hostCapabilities, hostContext } = await request("ui/initialize", {
    appInfo: { name: "mydrawers-note-view", version: "1.0.0" },
    appCapabilities: {},
    protocolVersion: PROTOCOL_VERSION,
  });
  canCallTools = Boolean(hostCapabilities?.serverTools);
  applyContext(hostContext ?? {});
  send({ method: "ui/notifications/initialized", params: {} });
  // Also reports the first size.
  new ResizeObserver(() => {
    focusWhatScrolls();
    reportSize();
  }).observe(document.documentElement);
}

connect().catch((error) => {
  console.error(error);
  tell("This view could not connect to the chat.");
});
