// The server already sanitized the HTML. This second barrier does not trust it: nothing runs in a
// document made by DOMParser, and only these elements and attributes get out of it.

const ELEMENTS = new Set(
  ("a blockquote br code del em h1 h2 h3 h4 h5 h6 hr li ol p pre strong " +
    "table tbody td th thead tr ul").split(" "),
);
const LINK_SCHEMES = new Set(["http:", "https:", "mailto:"]);

function safeCopy(html) {
  const copy = document.createDocumentFragment();
  copyChildren(new DOMParser().parseFromString(html, "text/html").body, copy);
  return copy;
}

function copyChildren(source, target) {
  for (const node of source.childNodes) {
    if (node.nodeType === Node.TEXT_NODE) {
      target.append(node.data);
    } else if (ELEMENTS.has(node.localName)) {
      const element = document.createElement(node.localName);
      copyAttributes(node, element);
      copyChildren(node, element);
      target.append(element);
    } else {
      copyChildren(node, target);
    }
  }
}

function copyAttributes(source, element) {
  if (element.localName === "ol" && source.hasAttribute("start")) {
    element.start = source.getAttribute("start");
  }
  if (element.localName === "th" || element.localName === "td") {
    element.align = source.getAttribute("align") ?? "";
  }
  const url = element.localName === "a" && safeUrl(source.getAttribute("href"));
  if (url) {
    element.href = url;
    element.rel = "noopener noreferrer nofollow";
    element.title = source.getAttribute("title") ?? "";
  }
}

function safeUrl(address) {
  try {
    const url = new URL(address);
    return LINK_SCHEMES.has(url.protocol) ? url.href : undefined;
  } catch {
    return undefined;
  }
}
