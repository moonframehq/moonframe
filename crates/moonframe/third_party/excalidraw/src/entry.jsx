// The page `ui.excalidraw` shows: Excalidraw, and what passes between it and
// the host (crates/moonframe/src/excalidraw.rs).
//
// - scene.js, served by the host, holds the drawing kept for it.
// - Out, over `window.ipc`: `ready`; the elements that changed, never the
//   whole drawing; the outline an agent reads; a link the user clicked.
// - In: `window.__moonframeExcalidraw.give`, what the mod lists.
import React from "react";
import { createRoot } from "react-dom/client";
import {
  CaptureUpdateAction, Excalidraw, MainMenu, convertToExcalidrawElements,
} from "@excalidraw/excalidraw";
import "@excalidraw/excalidraw/index.css";
import "./page.css";
import { apply, outline } from "./merge.js";

// Changes gather this long, so a drag costs a few messages, not one a move.
const SETTLE = 120;
const LONGEST = 1000;
const OUTLINE = 300;

const scene = window.__moonframeScene ?? {};
const tell = (message) => window.ipc.postMessage(JSON.stringify(message));
const make = (list) => convertToExcalidrawElements(list, { regenerateIds: false });

let api = null;
let begun = false;
let given = scene.given ?? {};
let problems = [];
let waiting = null; // What the mod lists, held while the user is mid-gesture.
let told = "";
const sent = new Map(); // id -> versionNonce the host has
const files = new Set(Object.keys(scene.files ?? {}));
let look = "";

const lookOf = (state) => ({
  viewBackgroundColor: state.viewBackgroundColor,
  gridModeEnabled: Boolean(state.gridModeEnabled),
  gridSize: state.gridSize,
});

/** Runs `run` once calls stop for `wait`, or `longest` after the first. */
function settled(run, wait, longest = Infinity) {
  let timer = 0;
  let first = 0;
  const now = () => {
    clearTimeout(timer);
    timer = first = 0;
    run();
  };
  const later = () => {
    const at = performance.now();
    first ||= at;
    clearTimeout(timer);
    timer = setTimeout(now, Math.max(0, Math.min(wait, first + longest - at)));
  };
  return { later, flush: () => timer && now() };
}

function save(extra) {
  const elements = api.getSceneElementsIncludingDeleted();
  const out = { ...extra };
  const changes = elements.filter((e) => sent.get(e.id) !== e.versionNonce);
  if (changes.length) out.elements = changes;
  if (sent.size + changes.length > elements.length) {
    const here = new Set(elements.map((e) => e.id));
    const gone = [...sent.keys()].filter((id) => !here.has(id));
    if (gone.length) out.gone = gone;
    for (const id of gone) sent.delete(id);
  }
  for (const e of changes) sent.set(e.id, e.versionNonce);
  const fresh = Object.entries(api.getFiles()).filter(([id]) => !files.has(id));
  if (fresh.length) out.files = Object.fromEntries(fresh);
  for (const [id] of fresh) files.add(id);
  const state = lookOf(api.getAppState());
  if (JSON.stringify(state) !== look) {
    look = JSON.stringify(state);
    out.look = state;
  }
  if (Object.keys(out).length) tell(out);
}

const saving = settled(() => save(), SETTLE, LONGEST);

const telling = settled(() => {
  const picked = api.getAppState().selectedElementIds;
  const text = outline(api.getSceneElementsIncludingDeleted(), picked, given, problems);
  if (text === told) return;
  told = text;
  tell({ outline: text });
}, OUTLINE);

const busy = (state) =>
  state.cursorButton === "down" || state.newElement || state.multiElement
  || state.editingTextElement || state.resizingElement || state.selectedElementsAreBeingDragged;

function take() {
  if (!waiting || !begun || busy(api.getAppState())) return;
  const { elements = [], remove = [] } = waiting;
  waiting = null;
  const before = api.getSceneElementsIncludingDeleted();
  const done = apply(before, given, elements, remove, make);
  const changes = JSON.stringify(done.given) !== JSON.stringify(given);
  given = done.given;
  problems = done.problems;
  if (done.elements.length !== before.length || done.elements.some((e, at) => e !== before[at])) {
    // Not the user's doing, so not theirs to undo.
    api.updateScene({ elements: done.elements, captureUpdate: CaptureUpdateAction.NEVER });
    if (!before.some((e) => !e.isDeleted)) show();
  }
  if (changes) save({ given });
  telling.later();
}

function show() {
  setTimeout(() => {
    api.scrollToContent(undefined, { fitToViewport: true, viewportZoomFactor: 0.8, maxZoom: 1 });
  });
}

window.__moonframeExcalidraw = {
  give(next) {
    waiting = next;
    if (begun) take();
  },
  show,
};

/** Excalidraw's first change says it has the scene. (Not a frame: a window
 * that is covered gets none, and an agent draws in it all the same.) */
function begin() {
  begun = true;
  for (const e of api.getSceneElementsIncludingDeleted()) sent.set(e.id, e.versionNonce);
  look = JSON.stringify(lookOf(api.getAppState()));
  tell({ ready: true });
  take();
}

function onChange(elements, state) {
  if (!api || state.isLoading) return;
  if (!begun) queueMicrotask(() => begun || begin());
  else if (waiting && !busy(state)) queueMicrotask(take);
  if (begun) saving.later();
  telling.later();
}

// The host hands ⌘Z, ⇧⌘Z and ⌘A over as keys, which Excalidraw reads on the
// canvas; in a field of its own they are the field's.
addEventListener("keydown", (event) => {
  const field = event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement;
  if (!field || !event.metaKey || event.altKey || event.ctrlKey) return;
  const key = event.key.toLowerCase();
  const command = key === "z" ? (event.shiftKey ? "redo" : "undo") : key === "a" ? "selectAll" : null;
  if (!command) return;
  event.preventDefault();
  event.stopPropagation();
  document.execCommand(command);
}, true);

addEventListener("pagehide", () => saving.flush());

const dark = matchMedia("(prefers-color-scheme: dark)");

function Page() {
  const [theme, setTheme] = React.useState(dark.matches ? "dark" : "light");
  React.useEffect(() => {
    const follow = () => setTheme(dark.matches ? "dark" : "light");
    dark.addEventListener("change", follow);
    return () => dark.removeEventListener("change", follow);
  }, []);
  const menu = MainMenu.DefaultItems;
  return (
    <Excalidraw
      theme={theme}
      name={scene.name ?? "Drawing"}
      initialData={{ elements: scene.elements ?? [], appState: scene.appState ?? {}, files: scene.files ?? {}, scrollToContent: true }}
      excalidrawAPI={(ready) => { api = ready; }}
      onChange={onChange}
      onLinkOpen={(element, event) => {
        event.preventDefault();
        if (element.link) tell({ link: element.link });
      }}
      handleKeyboardGlobally
      validateEmbeddable={false}
      aiEnabled={false}
      UIOptions={{ canvasActions: { toggleTheme: false } }}
    >
      <MainMenu>
        <menu.LoadScene />
        <menu.Export />
        <menu.SaveAsImage />
        <menu.SearchMenu />
        <menu.ClearCanvas />
        <MainMenu.Separator />
        <menu.ChangeCanvasBackground />
      </MainMenu>
    </Excalidraw>
  );
}

createRoot(document.getElementById("root")).render(<Page />);
