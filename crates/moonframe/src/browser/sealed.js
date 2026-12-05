// The host's script in a `ui.document`, the only one that runs there: the
// page's own are off. It tells the host of link clicks, scrolling, the
// selection and, while editable, the HTML, through `window.ipc`, and takes
// the host's calls on `window.__moonframeDocument`.
(() => {
  if (window.__moonframeDocument) return;
  const post = (message) => {
    try {
      window.ipc.postMessage(JSON.stringify(message));
    } catch (_) {}
  };
  // At most once every `wait` ms, the last call always arriving.
  const throttled = (wait, run) => {
    let timer = null;
    let last = 0;
    return () => {
      const now = Date.now();
      if (timer) return;
      const due = Math.max(0, last + wait - now);
      timer = setTimeout(() => {
        timer = null;
        last = Date.now();
        run();
      }, due);
    };
  };
  // Once calls stop for `wait` ms.
  const settled = (wait, run) => {
    let timer = null;
    return () => {
      clearTimeout(timer);
      timer = setTimeout(run, wait);
    };
  };
  const MAX_TEXT = 65536;
  // What `html` takes back, in bytes (`MAX_HTML`).
  const MAX_HTML = 8 * 1024 * 1024;
  let editable = false;

  // The document as the mod gave it, edits included: without what the host
  // added (marked `data-moonframe`) or the editing switch.
  const html = () => {
    const root = document.documentElement.cloneNode(true);
    root.querySelectorAll("[data-moonframe]").forEach((node) => node.remove());
    const body = root.querySelector("body");
    if (body) body.removeAttribute("contenteditable");
    return "<!doctype html>\n" + root.outerHTML;
  };

  const scrolled = throttled(100, () => {
    const page = document.scrollingElement || document.documentElement;
    post({
      kind: "scroll",
      y: page.scrollTop,
      height: window.innerHeight,
      content: page.scrollHeight,
    });
  });

  const selected = settled(150, () => {
    const selection = document.getSelection();
    const text = selection ? selection.toString().slice(0, MAX_TEXT) : "";
    let rect = { x: 0, y: 0, width: 0, height: 0 };
    if (text && selection.rangeCount > 0) {
      const box = selection.getRangeAt(0).getBoundingClientRect();
      rect = { x: box.left, y: box.top, width: box.width, height: box.height };
    }
    post({ kind: "select", text, ...rect });
  });

  // An edit, or that the document grew past what the mod can give back;
  // `more` goes with it.
  const report = (kind, more) => {
    const text = html();
    if (new TextEncoder().encode(text).length > MAX_HTML) post({ kind, large: true, ...more });
    else post({ kind, html: text, ...more });
  };
  const edited = settled(500, () => {
    if (editable) report("change");
  });
  // Typed into since the last `done` (or the load): what `done` tells.
  let typed = false;
  document.addEventListener("input", () => {
    typed = true;
  }, true);

  const reveal = (id) => {
    const target = document.getElementById(id);
    if (target) target.scrollIntoView({ block: "start" });
  };

  document.addEventListener(
    "click",
    (event) => {
      const link = event.target && event.target.closest && event.target.closest("a[href]");
      if (!link) return;
      event.preventDefault();
      // Edited, a link is text to place the caret in; with the command (or
      // control) key it opens, as editors do.
      if (editable && !(event.metaKey || event.ctrlKey)) return;
      const href = link.getAttribute("href") || "";
      if (href.startsWith("#")) {
        reveal(decodeURIComponent(href.slice(1)));
        return;
      }
      post({ kind: "link", url: href, text: (link.textContent || "").trim().slice(0, 1024) });
    },
    true,
  );
  // Nothing dropped on it is opened: a dropped file would leave the document.
  document.addEventListener("dragover", (event) => event.preventDefault(), true);
  document.addEventListener("drop", (event) => {
    if (!editable) event.preventDefault();
  }, true);
  window.addEventListener("scroll", scrolled, { passive: true });
  window.addEventListener("resize", scrolled, { passive: true });
  document.addEventListener("selectionchange", selected);
  document.addEventListener("input", edited, true);
  window.addEventListener("blur", () => {
    if (!editable) return;
    report("done", { edited: typed });
    typed = false;
  });
  document.addEventListener("DOMContentLoaded", scrolled);

  // Find: the text the element's `find` names, marked wherever it shows
  // (ignoring case, matches never overlapping, at most MOST_FOUND), the
  // `find_index`th marked strongly and scrolled to, a closed <details>
  // holding it opened; the number found told as it changes. CSS highlights
  // mark without touching the document, which an edit hands back.
  const MOST_FOUND = 5000;
  let finding = { query: "", index: 0 };
  let counted = -1;
  const searched = (node) => {
    const parent = node.parentElement;
    return !parent || !parent.closest("script, style, noscript, template, [data-moonframe]");
  };
  const matches = (query) => {
    const needle = [];
    for (const c of query) needle.push(...c.toLowerCase());
    if (!needle.length || !document.body) return [];
    // Each lower-cased character with where its source character is: a
    // lower case may be longer than the character it comes from.
    const folded = [];
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (!searched(node)) continue;
      const text = node.data;
      for (let at = 0; at < text.length; ) {
        const c = String.fromCodePoint(text.codePointAt(at));
        for (const lower of c.toLowerCase()) folded.push([lower, node, at, at + c.length]);
        at += c.length;
      }
    }
    const found = [];
    for (let at = 0; at + needle.length <= folded.length && found.length < MOST_FOUND; ) {
      let same = true;
      for (let k = 0; k < needle.length; k++) {
        if (folded[at + k][0] !== needle[k]) {
          same = false;
          break;
        }
      }
      if (!same) {
        at += 1;
        continue;
      }
      const first = folded[at];
      const last = folded[at + needle.length - 1];
      const range = document.createRange();
      range.setStart(first[1], first[2]);
      range.setEnd(last[1], last[3]);
      found.push(range);
      at += needle.length;
    }
    return found;
  };
  const marked = () => {
    if (document.querySelector("style[data-moonframe-find]") || !document.head) return;
    const style = document.createElement("style");
    style.setAttribute("data-moonframe", "");
    style.setAttribute("data-moonframe-find", "");
    style.textContent =
      "::highlight(moonframe-find){background-color:rgba(255,200,0,.4)}" +
      "::highlight(moonframe-found){background-color:rgb(255,150,0);color:#000}";
    document.head.appendChild(style);
  };
  // Each closed <details> holding `node` opens, unless `node` is in its
  // own <summary>, which shows anyway.
  const opened = (node) => {
    for (let at = node.parentElement; at; at = at.parentElement) {
      if (at.tagName !== "DETAILS" || at.open) continue;
      const summary = at.querySelector(":scope > summary");
      if (!(summary && summary.contains(node))) at.open = true;
    }
  };
  const find = () => {
    const found = finding.query ? matches(finding.query) : [];
    if (typeof Highlight === "function" && CSS.highlights) {
      marked();
      CSS.highlights.set("moonframe-find", new Highlight(...found));
      const current = found[finding.index - 1];
      if (current) {
        opened(current.startContainer);
        CSS.highlights.set("moonframe-found", new Highlight(current));
        const box = current.getBoundingClientRect();
        if (box.top < 0 || box.bottom > window.innerHeight) {
          window.scrollTo(0, window.scrollY + box.top - window.innerHeight / 3);
        }
      } else {
        CSS.highlights.delete("moonframe-found");
      }
    }
    if (found.length !== counted) {
      counted = found.length;
      post({ kind: "found", count: counted });
    }
  };
  // Edited, the text moves: find again.
  document.addEventListener("input", settled(300, () => {
    if (finding.query) find();
  }), true);

  Object.defineProperty(window, "__moonframeDocument", {
    value: Object.freeze({
      scrollToY: (y) => window.scrollTo(0, y),
      scrollToId: reveal,
      setFind: (asked) => {
        const query = asked && typeof asked.query === "string" ? asked.query : "";
        const index = asked && Number.isInteger(asked.index) ? asked.index : 0;
        finding = { query, index };
        find();
      },
      setEditable: (on) => {
        editable = !!on;
        const body = document.body;
        if (!body) return;
        if (editable) body.setAttribute("contenteditable", "true");
        else body.removeAttribute("contenteditable");
      },
    }),
  });
})();
