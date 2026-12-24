// What a page of `ui.web_view` includes as `moonframe.js`: how it talks to
// the mod that shows it. The host writes the kept values in place of KEPT.
(() => {
  const tell = (message) => window.ipc.postMessage(JSON.stringify(message));
  const kept = JSON.parse(KEPT);
  let hear = null;
  let leave = null;
  let data;
  let given = false;
  const moonframe = {
    // The values kept so far, by name.
    kept,
    // Keeps each value under its name, and forgets one that is null.
    keep(values) {
      for (const [name, value] of Object.entries(values)) {
        if (value == null) delete kept[name];
        else kept[name] = value;
      }
      tell({ keep: values });
    },
    // Tells the mod: `{ page = id, data = value }` in its `update`.
    send(value) { tell({ send: value ?? null }); },
    // Hears the mod's `data`: what it is now, then each new one.
    listen(heard) {
      hear = heard;
      if (given) hear(data);
    },
    // Calls `fn` as the page is about to go (its window or tab closes, the
    // app quits): what it keeps then is saved, but it must keep it at once.
    leaving(fn) { leave = fn; },
  };
  Object.defineProperty(moonframe, "__give", {
    value(next) {
      data = next;
      given = true;
      hear?.(data);
    },
  });
  Object.defineProperty(moonframe, "__leave", {
    value() {
      try {
        leave?.();
      } finally {
        tell({ settled: true });
      }
    },
  });
  Object.defineProperty(window, "moonframe", { value: Object.freeze(moonframe) });
  // The host hands ⌘Z, ⇧⌘Z and ⌘A over as keys, for a page that undoes or
  // selects by itself. In any other they do what a page's do.
  addEventListener("keydown", (event) => {
    if (event.defaultPrevented || !event.metaKey || event.altKey || event.ctrlKey) return;
    const key = event.key.toLowerCase();
    const command = key === "z" ? (event.shiftKey ? "redo" : "undo") : key === "a" ? "selectAll" : null;
    if (!command) return;
    event.preventDefault();
    document.execCommand(command);
  });
  tell({ ready: true });
})();
