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
      // The keys held, and how it was made: `detail` is 0 for a key press
      // on a focused link, else the clicks in a row.
      post({
        kind: "link",
        url: href,
        text: (link.textContent || "").trim().slice(0, 1024),
        shift: event.shiftKey,
        alt: event.altKey,
        ctrl: event.ctrlKey,
        meta: event.metaKey,
        detail: event.detail,
      });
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

  const setFind = startFind(post, settled);

  // Keys handed back to the app (the element's `app_keys`): `{ key, alt,
  // shift }`, the key as the host names it.
  let appKeys = [];
  const NAMED = {
    Escape: "escape",
    Enter: "enter",
    Tab: "tab",
    " ": "space",
    Backspace: "backspace",
    Delete: "delete",
    Insert: "insert",
    ArrowUp: "up",
    ArrowDown: "down",
    ArrowLeft: "left",
    ArrowRight: "right",
    Home: "home",
    End: "end",
    PageUp: "pageup",
    PageDown: "pagedown",
  };
  // The key under the finger, without shift or alt, on a US layout: what
  // `alt-j` or `shift-/` names when alt or shift changed what it types.
  const PLAIN = {
    Slash: "/",
    Backslash: "\\",
    Comma: ",",
    Period: ".",
    Semicolon: ";",
    Quote: "'",
    BracketLeft: "[",
    BracketRight: "]",
    Minus: "-",
    Equal: "=",
    Backquote: "`",
  };
  // The key `event` names as the host does, what it types, and the key
  // under the finger.
  const named = (event) => {
    const key = event.key || "";
    let name = NAMED[key];
    if (!name && /^F([1-9]|1[0-9]|2[0-4])$/.test(key)) name = key.toLowerCase();
    if (!name && [...key].length === 1) name = key.toLowerCase();
    const code = event.code || "";
    let plain = PLAIN[code];
    if (!plain && /^Key[A-Z]$/.test(code)) plain = code.slice(3).toLowerCase();
    if (!plain && /^Digit[0-9]$/.test(code)) plain = code.slice(5);
    return { name, typed: key, plain: plain || name };
  };
  // Where typing goes: a field, or editable text (the whole body while the
  // document is edited).
  const typing = (node) => {
    if (!node || node.nodeType !== 1) return false;
    return node.isContentEditable || !!node.closest("input, textarea, select");
  };
  // Something in the document that Escape closes: a popover, a modal
  // dialog.
  const closable = () => {
    try {
      return !!document.querySelector(":popover-open, dialog:modal");
    } catch (_) {
      return !!document.querySelector("dialog[open]");
    }
  };
  // The key of `appKeys` `event` is, if the app is to take it: never
  // while the document is edited, which keeps every key, even in a part
  // of it that is not editable.
  const appKey = (event) => {
    if (editable) return null;
    if (event.defaultPrevented || event.isComposing || event.keyCode === 229) return null;
    if (event.metaKey || event.ctrlKey) return null;
    if (typing(event.target) || typing(document.activeElement)) return null;
    const { name, typed, plain } = named(event);
    if (!name) return null;
    const found = appKeys.find((key) => {
      if (key.alt !== event.altKey) return false;
      if (key.shift === event.shiftKey && (key.key === name || key.key === plain)) return true;
      // A symbol typed with shift, such as `?`, by what it types.
      return !key.shift && key.key === typed && /^[!-/:-@[-`{-~]$/.test(typed);
    });
    if (!found || (found.key === "escape" && closable())) return null;
    return found;
  };
  window.addEventListener("keydown", (event) => {
    const key = appKey(event);
    if (!key) return;
    event.preventDefault();
    event.stopPropagation();
    post({ kind: "key", key: key.key, alt: key.alt, shift: key.shift });
  });

  Object.defineProperty(window, "__moonframeDocument", {
    value: Object.freeze({
      scrollToY: (y) => window.scrollTo(0, y),
      scrollToId: reveal,
      setFind,
      setAppKeys: (keys) => {
        appKeys = (Array.isArray(keys) ? keys : [])
          .filter((key) => key && typeof key.key === "string")
          .map((key) => ({ key: key.key, alt: !!key.alt, shift: !!key.shift }));
      },
      setEditable: (on) => {
        editable = !!on;
        const body = document.body;
        if (!body) return;
        if (editable) body.setAttribute("contenteditable", "true");
        else body.removeAttribute("contenteditable");
      },
      replace: (payload) => {
        if (!payload || typeof payload !== "object") return;
        if (typeof payload.style === "string") {
          let el = document.getElementById("__moonframe_style");
          if (!el) {
            el = document.createElement("style");
            el.id = "__moonframe_style";
            (document.head || document.documentElement).appendChild(el);
          }
          if (el.textContent !== payload.style) el.textContent = payload.style;
        }
        if (typeof payload.body === "string" && document.body) {
          document.body.innerHTML = payload.body;
          window.scrollTo(0, 0);
        }
      },
    }),
  });
})();
