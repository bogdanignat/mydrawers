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

// The sidebar still marks the list that the search results have replaced.
document.addEventListener("htmx:afterSwap", (event) => {
  if (event.detail.target.id !== "main") return;
  document.querySelector("#sidebar [aria-current]")?.removeAttribute("aria-current");
});

// HTMX shows nothing when a form is refused. The page as it is now says why.
document.addEventListener("htmx:responseError", (event) => {
  if (event.detail.requestConfig.verb === "post") location.reload();
});

// A wide screen always shows the sidebar, which must not stay open there as a dialog over the page.
const wide = matchMedia("(min-width: 64rem)");
wide.addEventListener("change", () => {
  const sidebar = document.getElementById("sidebar");
  if (!wide.matches || !sidebar) return;
  sidebar.close();
  sidebar.hidePopover();
});

// A second click must not send the same form again, unless the first was stopped and nothing came.
document.addEventListener("submit", (event) => {
  const form = event.target;
  if (form.method !== "post") return;
  if (form.ariaBusy === "true") return event.preventDefault();
  form.ariaBusy = "true";
  setTimeout(() => (form.ariaBusy = null), 5000);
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
