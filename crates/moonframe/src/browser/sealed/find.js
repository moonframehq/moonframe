// Find in a `ui.document`, part of the host's script: `sealed.rs` puts it
// before `sealed.js` in one block, which starts it with how that script
// posts to the host and waits for calls to settle, and hands the
// function it gives back to the host as `setFind`.
const startFind = (post, settled) => {
  // The text the element's `find` names, marked wherever it shows as
  // shown (ignoring case, a run of spaces one space, never across a line
  // break or a block, nothing hidden; matches never overlapping, at most
  // MOST_FOUND), the `find_index`th marked strongly and, when asked, scrolled
  // to, a closed <details> holding it opened; the number found told as it
  // changes. CSS highlights mark without touching the document, which an edit
  // hands back.
  const MOST_FOUND = 5000;
  // The element's `find` is at most `MAX_FIND` bytes, so as many UTF-16
  // units at most.
  const MAX_FIND = 256;
  let finding = { query: "", index: 0 };
  let counted = -1;
  // Bumped by each edit and resize (a media query may show other text):
  // what was found for a query holds until then.
  let version = 0;
  let cached = null;
  const changed = () => {
    version += 1;
  };
  document.addEventListener("input", changed, true);
  window.addEventListener("resize", changed, { passive: true });
  // Lower case, a final sigma as any other: a whole text lowers `Σ` by
  // where it stands, so a tag inside a word would change it otherwise.
  const lower = (text) => text.toLowerCase().replace(/ς/g, "σ");
  // The white space CSS collapses, as code points.
  const WHITE = new Set([0x20, 0x09, 0x0a, 0x0d, 0x0c]);
  const WHITE_RUN = /[ \t\n\r\f]+/g;
  const UNSEARCHED = new Set([
    // keep-sorted start
    "IFRAME",
    "NOSCRIPT",
    "SCRIPT",
    "SELECT",
    "STYLE",
    "TEMPLATE",
    "TEXTAREA",
    // keep-sorted end
  ]);
  const flowing = (style) => /^(inline|contents|ruby)/.test(style.display);
  // The document's shown text, folded: lower-cased, white space collapsed
  // unless kept (`pre`), a block's edge or a <br> a "\n" no query holds.
  // Each text node is a run of it, `space` whether the text before it ended
  // in a collapsible space (or a block began), as `source` needs.
  const folded = () => {
    const styles = new Map();
    const styleOf = (element) => {
      let style = styles.get(element);
      if (!style) {
        const computed = getComputedStyle(element);
        style = {
          display: computed.display,
          visibility: computed.visibility,
          whiteSpace: computed.whiteSpace,
        };
        styles.set(element, style);
      }
      return style;
    };
    const blocks = new Map();
    const blockOf = (element) => {
      let block = blocks.get(element);
      if (block === undefined) {
        block = element;
        while (block !== document.body && block.parentElement && flowing(styleOf(block))) {
          block = block.parentElement;
        }
        blocks.set(element, block);
      }
      return block;
    };
    const parts = [];
    const runs = [];
    let length = 0;
    let space = true;
    let broken = false;
    let block = null;
    const walker = document.createTreeWalker(
      document.body,
      NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT,
      {
        acceptNode: (node) => {
          if (node.nodeType !== Node.ELEMENT_NODE) return NodeFilter.FILTER_ACCEPT;
          // The host adds nothing to the body, so a `data-moonframe` there is
          // the page's own, searched as the rest.
          return UNSEARCHED.has(node.tagName) || styleOf(node).display === "none"
            ? NodeFilter.FILTER_REJECT
            : NodeFilter.FILTER_ACCEPT;
        },
      },
    );
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      if (node.nodeType === Node.ELEMENT_NODE) {
        if (node.tagName === "BR" || !flowing(styleOf(node))) broken = true;
        continue;
      }
      const parent = node.parentElement;
      if (!parent || !node.data) continue;
      const style = styleOf(parent);
      if (style.visibility !== "visible") continue;
      const within = blockOf(parent);
      if (within !== block) broken = true;
      block = within;
      if (broken) {
        if (length) {
          parts.push("\n");
          length += 1;
        }
        space = true;
        broken = false;
      }
      const kept = /^(pre|break-spaces)/.test(style.whiteSpace);
      let text = lower(node.data);
      if (!kept) {
        text = text.replace(WHITE_RUN, " ");
        if (space && text.startsWith(" ")) text = text.slice(1);
      }
      if (!text) continue;
      runs.push({ node, from: length, kept, space });
      parts.push(text);
      length += text.length;
      space = !kept && text.endsWith(" ");
    }
    return { text: parts.join(""), runs };
  };
  // Where in `run`'s node its folded text's `at`th unit starts or, with
  // `end`, where the one before `at` ends: folding its text again, from
  // where the last call stopped when asked further on, as matches are.
  const sourcer = () => {
    let cursor = null;
    return (run, at, end) => {
      const unit = end ? at - 1 : at;
      if (!cursor || cursor.run !== run || cursor.out > unit) {
        cursor = { run, i: 0, out: 0, space: run.space };
      }
      const text = run.node.data;
      while (cursor.i < text.length) {
        const point = text.codePointAt(cursor.i);
        const size = point > 0xffff ? 2 : 1;
        let width;
        let space;
        if (!run.kept && WHITE.has(point)) {
          width = cursor.space ? 0 : 1;
          space = true;
        } else {
          width = String.fromCodePoint(point).toLowerCase().length;
          space = false;
        }
        if (width && cursor.out + width > unit) return end ? cursor.i + size : cursor.i;
        cursor.out += width;
        cursor.i += size;
        cursor.space = space;
      }
      return text.length;
    };
  };
  // The run holding folded offset `at`.
  const runAt = (runs, at) => {
    let low = 0;
    let high = runs.length - 1;
    while (low < high) {
      const middle = (low + high + 1) >> 1;
      if (runs[middle].from <= at) low = middle;
      else high = middle - 1;
    }
    return runs[low];
  };
  const matches = (query) => {
    // As typed: a `pre` keeps runs of spaces a query may name.
    const needle = lower(query);
    if (!needle || !document.body) return [];
    const { text, runs } = folded();
    const source = sourcer();
    const found = [];
    for (
      let at = text.indexOf(needle);
      at !== -1 && found.length < MOST_FOUND;
      at = text.indexOf(needle, at + needle.length)
    ) {
      const first = runAt(runs, at);
      const last = runAt(runs, at + needle.length - 1);
      const range = document.createRange();
      range.setStart(first.node, source(first, at - first.from, false));
      range.setEnd(last.node, source(last, at + needle.length - last.from, true));
      found.push(range);
    }
    return found;
  };
  // The marks' style, known by itself: the page could hold a look-alike.
  let marks = null;
  const marked = () => {
    if ((marks && marks.isConnected) || !document.head) return;
    const style = document.createElement("style");
    style.setAttribute("data-moonframe", "");
    style.textContent =
      "::highlight(moonframe-find){background-color:rgba(255,200,0,.4)}" +
      "::highlight(moonframe-found){background-color:rgb(255,150,0);color:#000}";
    document.head.appendChild(style);
    marks = style;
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
  // How far to scroll a box of `size` so `from`..`to` (in its own
  // coordinates) shows: none when it does, else a third of the way in.
  const toward = (from, to, size) => (from < 0 || to > size ? from - size / 3 : 0);
  // Scrolls `range` into view: each box scrolling it (on either axis,
  // innermost first), then the window.
  const shown = (range) => {
    const page = document.scrollingElement || document.documentElement;
    for (let at = range.startContainer.parentElement; at && at !== page; at = at.parentElement) {
      const across = at.scrollWidth > at.clientWidth;
      const down = at.scrollHeight > at.clientHeight;
      if (!across && !down) continue;
      const style = getComputedStyle(at);
      if (!/auto|scroll|hidden/.test(style.overflowX + style.overflowY)) continue;
      const box = range.getBoundingClientRect();
      const frame = at.getBoundingClientRect();
      const left = frame.left + at.clientLeft;
      const top = frame.top + at.clientTop;
      if (across) at.scrollLeft += toward(box.left - left, box.right - left, at.clientWidth);
      if (down) at.scrollTop += toward(box.top - top, box.bottom - top, at.clientHeight);
    }
    const box = range.getBoundingClientRect();
    const x = toward(box.left, box.right, window.innerWidth);
    const y = toward(box.top, box.bottom, window.innerHeight);
    if (x || y) window.scrollTo(window.scrollX + x, window.scrollY + y);
  };
  // Marks what `finding` names, searching again only once the query or the
  // text changed; `reveal` scrolls to the current match, as asked by a new
  // query or index (not by an edit, which keeps the caret in view).
  const find = (reveal) => {
    if (!cached || cached.query !== finding.query || cached.version !== version) {
      cached = {
        query: finding.query,
        version,
        found: finding.query ? matches(finding.query) : [],
      };
    }
    const found = cached.found;
    if (typeof Highlight === "function" && CSS.highlights) {
      marked();
      CSS.highlights.set("moonframe-find", new Highlight(...found));
      const current = found[finding.index - 1];
      if (current) {
        CSS.highlights.set("moonframe-found", new Highlight(current));
        if (reveal) {
          opened(current.startContainer);
          shown(current);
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
  // Edited or resized, the text moves: find again, where the reader is.
  const refind = settled(300, () => {
    if (finding.query) find(false);
  });
  document.addEventListener("input", refind, true);
  window.addEventListener("resize", refind, { passive: true });

  return (asked) => {
    const query = asked && typeof asked.query === "string"
      ? asked.query.slice(0, MAX_FIND)
      : "";
    const index = asked && Number.isInteger(asked.index) ? asked.index : 0;
    finding = { query, index };
    find(true);
  };
};
