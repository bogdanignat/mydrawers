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

// Reload after a refused POST so the page matches the server.
document.addEventListener("htmx:responseError", (event) => {
  if (event.detail.requestConfig.verb === "post") location.reload();
});

// A second click must not send the same form again, unless the first was stopped and nothing came.
document.addEventListener("submit", (event) => {
  const form = event.target;
  if (form.method !== "post") return;
  if (form.ariaBusy === "true") return event.preventDefault();
  form.ariaBusy = "true";
  setTimeout(() => (form.ariaBusy = null), 5000);
});

// The browser can bring a page back as it was left, with its forms already sent or another choice in a select.
window.addEventListener("pageshow", () => {
  for (const form of document.forms) {
    form.ariaBusy = null;
    if ("autosubmit" in form.dataset) form.reset();
  }
});

// The button of the form does the same without this file.
for (const select of document.querySelectorAll("form[data-autosubmit] select")) {
  select.addEventListener("change", () => select.form.requestSubmit());
}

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
