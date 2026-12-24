// The page the `excalidraw` component shows in a `ui.web_view`: Excalidraw,
// and what passes between it and the component (`window.moonframe`).
//
// - Kept: each element as `e/<id>` and each picture as `f/<id>`, so a change
//   costs what changed, never the whole drawing; `look`, its background and
//   grid; and `given`, what the mod listed last, so the next launch still
//   tells what the user changed from what the mod did.
// - Sent: `{ outline }`, the drawing in words, and `{ link }`, one clicked.
// - Heard: `{ id, elements, remove, show }`, the component's props.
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

const { kept, keep, leaving, listen, send } = window.moonframe;
const list = (value) => (Array.isArray(value) ? value : []);
const make = (items) => convertToExcalidrawElements(items, { regenerateIds: false });

let api = null;
let begun = false;
let given = list(kept.given);
let problems = [];
let waiting = null; // What the mod lists, held while the user is mid-gesture.
let told = "";
const sent = new Map(); // id -> versionNonce the host has
const files = new Set();
let look = "";

const lookOf = (state) => ({
  viewBackgroundColor: state.viewBackgroundColor,
  gridModeEnabled: Boolean(state.gridModeEnabled),
  gridSize: state.gridSize,
});

/** What was kept, as Excalidraw takes it. What the user deleted, and pictures
 * nothing shows, are let go of here: until now they could be undone. */
function scene() {
  const all = (prefix) => Object.entries(kept)
    .filter(([name]) => name.startsWith(prefix))
    .map(([name, value]) => [name.slice(2), value]);
  // Excalidraw's order, a key that sorts as text; none goes last.
  const order = (e) => e.index ?? "~";
  const elements = all("e/").map(([, e]) => e).filter((e) => !e.isDeleted)
    .sort((a, b) => (order(a) < order(b) ? -1 : order(a) > order(b) ? 1 : 0));
  const here = new Set(elements.map((e) => e.id));
  const used = new Set(elements.map((e) => e.fileId));
  const old = [
    ...all("e/").filter(([id]) => !here.has(id)).map(([id]) => `e/${id}`),
    ...all("f/").filter(([id]) => !used.has(id)).map(([id]) => `f/${id}`),
  ];
  if (old.length) keep(Object.fromEntries(old.map((name) => [name, null])));
  const pictures = Object.fromEntries(all("f/"));
  for (const id of Object.keys(pictures)) files.add(id);
  return { elements, appState: kept.look ?? {}, files: pictures, scrollToContent: true };
}
const initialData = scene();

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
  return { later, now };
}

function save(extra) {
  const elements = api.getSceneElementsIncludingDeleted();
  const out = { ...extra };
  const changes = elements.filter((e) => sent.get(e.id) !== e.versionNonce);
  for (const e of changes) out[`e/${e.id}`] = e;
  if (sent.size + changes.length > elements.length) {
    const here = new Set(elements.map((e) => e.id));
    const gone = [...sent.keys()].filter((id) => !here.has(id));
    for (const id of gone) {
      out[`e/${id}`] = null;
      sent.delete(id);
    }
  }
  for (const e of changes) sent.set(e.id, e.versionNonce);
  const fresh = Object.entries(api.getFiles()).filter(([id]) => !files.has(id));
  for (const [id, file] of fresh) {
    out[`f/${id}`] = file;
    files.add(id);
  }
  const state = lookOf(api.getAppState());
  if (JSON.stringify(state) !== look) {
    look = JSON.stringify(state);
    out.look = state;
  }
  if (Object.keys(out).length) keep(out);
}

const saving = settled(() => save(), SETTLE, LONGEST);

const telling = settled(() => {
  const picked = api.getAppState().selectedElementIds;
  const text = outline(api.getSceneElementsIncludingDeleted(), picked, given, problems);
  if (text === told) return;
  told = text;
  send({ outline: text });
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
    if (!before.some((e) => !e.isDeleted)) showAll();
  }
  if (changes) save({ given });
  telling.later();
}

function showAll() {
  setTimeout(() => {
    api.scrollToContent(undefined, { fitToViewport: true, viewportZoomFactor: 0.8, maxZoom: 1 });
  });
}

let rename = null;
let name = "Drawing";
let shown;
let heard = "";
listen((data) => {
  if (data?.id && data.id !== name) {
    name = data.id;
    rename?.(name);
  }
  // Said again when only `show` is new.
  const next = { elements: list(data?.elements), remove: list(data?.remove) };
  const text = JSON.stringify(next);
  if (text !== heard) {
    heard = text;
    waiting = next;
    if (begun) take();
  }
  const show = JSON.stringify(data?.show);
  if (begun && show !== shown) showAll();
  shown = show;
});

/** Excalidraw's first change says it has the scene. (Not a frame: a window
 * that is covered gets none, and an agent draws in it all the same.) */
function begin() {
  begun = true;
  for (const e of api.getSceneElementsIncludingDeleted()) sent.set(e.id, e.versionNonce);
  look = JSON.stringify(lookOf(api.getAppState()));
  take();
}

function onChange(elements, state) {
  if (!api || state.isLoading) return;
  if (!begun) queueMicrotask(() => begun || begin());
  else if (waiting && !busy(state)) queueMicrotask(take);
  // A gesture's many steps gather; what it ends in is kept at once.
  if (begun) busy(state) ? saving.later() : saving.now();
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

leaving(() => {
  if (!begun) return;
  // Words still being typed are the drawing's once their field lets go.
  document.activeElement?.blur();
  saving.now();
});

const dark = matchMedia("(prefers-color-scheme: dark)");

function Page() {
  const [theme, setTheme] = React.useState(dark.matches ? "dark" : "light");
  const [title, setTitle] = React.useState(name);
  React.useEffect(() => {
    rename = setTitle;
    setTitle(name);
  }, []);
  React.useEffect(() => {
    const follow = () => setTheme(dark.matches ? "dark" : "light");
    dark.addEventListener("change", follow);
    return () => dark.removeEventListener("change", follow);
  }, []);
  const menu = MainMenu.DefaultItems;
  return (
    <Excalidraw
      theme={theme}
      name={title}
      initialData={initialData}
      excalidrawAPI={(ready) => { api = ready; }}
      onChange={onChange}
      onLinkOpen={(element, event) => {
        event.preventDefault();
        if (element.link) send({ link: element.link });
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
