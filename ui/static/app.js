// Everything works without this file; it only makes some things nicer.
"use strict";

// The server writes times in UTC.
function showLocalTimes(root) {
  for (const time of root.querySelectorAll("time[datetime]")) {
    time.textContent = new Date(time.dateTime).toLocaleString("en-GB", {
      dateStyle: "medium",
      timeStyle: "short",
    });
  }
}

showLocalTimes(document);
document.addEventListener("htmx:load", (event) => showLocalTimes(event.detail.elt));

// A second click must not send the same form again.
document.addEventListener("submit", (event) => {
  const form = event.target;
  if (form.method !== "post") return;
  if (form.ariaBusy === "true") event.preventDefault();
  form.ariaBusy = "true";
});

// The browser can bring a page back as it was left, with its forms already sent.
window.addEventListener("pageshow", () => {
  for (const form of document.forms) form.ariaBusy = null;
});

for (const row of document.querySelectorAll("[data-copy]")) {
  row.hidden = false;
  const [button, status] = row.children;
  button.addEventListener("click", async () => {
    const source = document.getElementById(row.dataset.copy);
    status.textContent = "";
    try {
      await navigator.clipboard.writeText(source.textContent);
      status.textContent = "Copied";
    } catch {
      getSelection().selectAllChildren(source);
      status.textContent = "Selected: copy it with your keyboard or the menu";
    }
  });
}
