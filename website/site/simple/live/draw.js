// Draws a Moonframe element tree as HTML: the elements and stylesheet keys
// Simple's windows use. Drawing again changes the nodes already there, so
// focus, a drag and transitions live through it. Text only ever goes in as
// text; the icons are ours.

import { map } from "./map.js";

const GAPS = { none: 0, small: 4, normal: 8, large: 16 };
const SIZES = { small: 12, normal: 14, large: 17, title: 21, headline: 24.5, display: 31.5 };
const WEIGHTS = { light: 300, normal: 400, medium: 500, semibold: 600, bold: 700 };
const FLEX = { start: "flex-start", end: "flex-end", center: "center", stretch: "stretch", between: "space-between" };
const px = value => value + "px";

function color(value) {
  const [name, alpha] = value.split("/");
  const base = name.startsWith("#") ? name : name === "muted" ? "var(--muted-foreground)" : `var(--${name})`;
  return alpha ? `color-mix(in srgb, ${base} ${alpha}%, transparent)` : base;
}

function edges(value) {
  if (typeof value === "string") return px(GAPS[value]);
  if (typeof value === "number") return px(value);
  if (Array.isArray(value)) return value.map(px).join(" ");
  const { x = 0, y = 0, top = y, right = x, bottom = y, left = x } = value;
  return [top, right, bottom, left].map(px).join(" ");
}

const LOOKS = {
  background: value => ["background", color(value)],
  border_color: value => ["border-color", color(value)],
  color: value => ["color", color(value)],
  font: value => ["font-family", `var(--${value})`],
  gap: value => ["gap", px(GAPS[value] ?? value)],
  margin: value => ["margin", edges(value)],
  opacity: value => ["opacity", value],
  padding: value => ["padding", edges(value)],
  line_height: value => ["line-height", value],
  radius: value => ["border-radius", edges(value)],
  shadow: value => ["box-shadow", value === "large" ? "0 12px 40px #0005" : value],
  size: value => ["font-size", px(SIZES[value] ?? value)],
  weight: value => ["font-weight", WEIGHTS[value] ?? value],
};

function look(style) {
  const css = [];
  if (style.border) {
    const side = typeof style.border === "string" && !["all", "none"].includes(style.border) ? "-" + style.border : "";
    css.push([`border${side}-style`, style.border === "none" ? "none" : "solid"], [`border${side}-width`, "1px"]);
  }
  if (style.clip) css.push(["overflow", "hidden"]);
  for (const [key, value] of Object.entries(style)) if (LOOKS[key]) css.push(LOOKS[key](value));
  return css;
}

/** The components' own `styles`, as rules under `scope`. */
export function stylesheet(rules, scope) {
  // By name, so `.avatar-circle` comes after the `.avatar` it adds to.
  return Object.entries(rules).sort(([a], [b]) => a < b ? -1 : 1).map(([name, style]) => {
    const selector = name.replace(/:(selected|over)$/, ".is-$1").replace(/^\.[\w-]+(?=:hover$)/, "$&:not(.is-selected)");
    return `${scope} ${selector}{${look(style).map(pair => pair.join(":")).join(";")}}`;
  }).join("\n");
}

function layout(node, parent) {
  const css = [], stack = node.type === "row" || node.type === "column";
  const { width, height, float } = node;
  if (node.align) css.push(["align-items", FLEX[node.align]]);
  if (node.justify) css.push(["justify-content", FLEX[node.justify]]);
  if (width !== undefined) css.push(["width", px(width)]);
  if (height !== undefined && node.type !== "line") css.push(["height", px(height)]);
  if (node.fit) css.push(["object-fit", node.fit]);
  if (node.max_width) css.push(["max-width", px(node.max_width)], ["width", "100%"]);
  if (node.grow) css.push(["flex", parent === "row" ? "1 1 0" : "1 0 auto"]);
  else if (width !== undefined || node.shrink === false) css.push(["flex-shrink", 0]);
  if (node.scroll) css.push(["overflow", "auto"], ["min-height", 0], ...(node.grow ? [["flex-basis", 0]] : []));
  if (node.hug) css.push(["align-self", "flex-start"]);
  if (float) {
    css.push(["position", "absolute"]);
    const corner = (name, inset) => Object.fromEntries(name.split("-").map(side => [side, inset]));
    const at = typeof float === "object" ? float.at ? corner(float.at, float.inset ?? 0) : float : { fill: { inset: 0 }, top: { top: 0, left: 0, right: 0 }, bottom: { bottom: 0, left: 0, right: 0 } }[float] ?? corner(float, 0);
    for (const [side, value] of Object.entries(at)) css.push([side, px(value)]);
  }
  if (node.gap && stack) css.push(["gap", px(GAPS[node.gap])]);
  if (node.padding) css.push(["padding", edges(node.padding)]);
  if (node.size) css.push(["font-size", px(SIZES[node.size] ?? node.size)]);
  if (node.weight) css.push(["font-weight", WEIGHTS[node.weight]]);
  if (node.tone) css.push(["color", color(node.tone)]);
  return css;
}

function patch(old, node, parent, icons, send) {
  if (typeof node === "string") node = { type: "text", text: node, c: [] };
  // An overlay's content is drawn over the window while it is open.
  if (node.type === "overlay") node = { ...node, msg: undefined, width: undefined, height: undefined, class: [node.class ?? [], node.open ? [] : "mf-shut"].flat(), c: node.open ? [{ ...node.content, max_width: node.width, height: undefined }] : [] };
  const tag = node.type === "image" ? "img" : node.type === "input" ? "textarea" : node.type === "button" ? "button" : "div";
  const same = old?.dataset?.kind === node.type;
  const el = same ? old : node.type === "map" ? map(send) : document.createElement(tag);
  el.dataset.kind = node.type;
  el.node = node;

  const names = ["mf-" + node.type, ...[node.class ?? []].flat()];
  if (node.selected) names.push("is-selected");
  if (node.state) names.push("is-" + node.state);
  if (node.truncate) names.push("mf-truncate");
  if (node.wrap === false) names.push("mf-whole");
  if (node.dashed) names.push("mf-dashed");
  if (node.type === "row" && node.c.filter(child => child.width >= 200).length > 1) names.push("mf-wide");
  if (node.spin) names.push("mf-spin");
  if (node.type === "progress" && (node.busy || node.value === undefined)) names.push("is-busy");
  if (node.variant) names.push("is-" + node.variant);
  el.className = names.join(" ");
  const css = [...layout(node, parent), ...look(node.style ?? {})].map(pair => pair.join(":")).join(";");
  if (el.getAttribute("style") !== css) el.setAttribute("style", css);

  const slides = node.pointer && node.range;
  const acts = node.msg !== undefined && tag !== "button";
  const set = (name, value) => value === undefined || value === false ? el.removeAttribute(name) : el.setAttribute(name, value);
  set("role", slides ? "slider" : acts ? "button" : undefined);
  set("tabindex", slides || acts || node.carry ? 0 : undefined);
  set("title", node.tooltip);
  if (slides) for (const [name, value] of [["valuemin", node.range.min], ["valuemax", node.range.max], ["valuenow", node.range.value]]) set("aria-" + name, value);
  if (acts) set("aria-label", node["aria"]);

  if (node.type === "map") el.update(node);
  else if (node.type === "image") { const src = new URL(node.src, import.meta.url).href; if (el.src !== src) el.src = src; el.alt = ""; el.draggable = false; }
  else if (node.type === "text") { if (el.textContent !== node.text) el.textContent = node.text; }
  else if (node.type === "button") el.textContent = node.label;
  else if (node.type === "icon") { if (el.dataset.icon !== node.name) { el.dataset.icon = node.name; el.innerHTML = icons[node.name] ?? ""; } }
  else if (node.type === "input") { set("aria-label", node.placeholder); if (el.value !== node.value) el.value = node.value; }
  else if (node.type === "progress") {
    const busy = node.busy || node.value === undefined;
    const fill = el.firstElementChild ?? el.appendChild(document.createElement("div"));
    fill.className = "mf-progress-fill";
    set("role", "progressbar");
    set("aria-valuemin", 0);
    set("aria-valuemax", 1);
    set("aria-valuenow", busy ? undefined : Math.max(0, Math.min(1, node.value)));
    fill.style.width = busy ? "" : `${Math.max(0, Math.min(1, node.value)) * 100}%`;
  } else {
    node.c.forEach((child, index) => {
      const before = el.childNodes[index];
      const drawn = patch(before, child, node.type, icons, send);
      if (drawn !== before) before ? before.replaceWith(drawn) : el.append(drawn);
    });
    while (el.childNodes.length > node.c.length) el.lastChild.remove();
  }
  return el;
}

/** Draws trees in `root`; `send` gets the messages its controls make. */
export function surface(root, icons, send) {
  const near = (event, test) => {
    for (let el = event.target; el && el !== root; el = el.parentElement) if (el.node && test(el.node)) return el;
  };
  const slide = (el, value, phase) => {
    const { min, max, step = 0 } = el.node.range;
    if (step) value = min + Math.round((value - min) / step) * step;
    send({ ...el.node.pointer, value: Math.min(max, Math.max(min, value)), phase });
  };
  const follow = (move, up) => {
    const end = event => { removeEventListener("pointermove", move); removeEventListener("pointerup", end); removeEventListener("pointercancel", end); up(event); };
    addEventListener("pointermove", move); addEventListener("pointerup", end); addEventListener("pointercancel", end);
  };
  // The next column over, for a key press or a tap: no dragging needed.
  const onward = el => {
    const columns = [...root.querySelectorAll("[data-kind]")].filter(other => other.node.accept);
    const next = columns[(columns.findIndex(column => column.contains(el)) + 1) % columns.length];
    if (next) send({ ...next.node.accept, phase: "drop", carry: el.node.carry, y: 0 });
  };

  root.addEventListener("pointerdown", event => {
    if (event.button) return;
    const slider = near(event, node => node.pointer && node.range);
    if (slider) {
      const box = slider.getBoundingClientRect(), { min, max } = slider.node.range;
      const at = event => min + (event.clientX - box.left) / box.width * (max - min);
      event.preventDefault();
      slider.focus({ preventScroll: true });
      slide(slider, at(event), "down");
      return follow(event => slide(slider, at(event), "move"), event => event.type === "pointerup" && slide(slider, at(event), "up"));
    }
    const card = near(event, node => node.carry);
    if (!card) return;
    const startX = event.clientX, startY = event.clientY, box = card.getBoundingClientRect(), touch = event.pointerType === "touch";
    let ghost, over;
    if (!touch) event.preventDefault();
    follow(event => {
      if (touch || !ghost && Math.hypot(event.clientX - startX, event.clientY - startY) < 5) return;
      if (!ghost) {
        ghost = card.cloneNode(true);
        ghost.classList.add("mf-ghost");
        ghost.style.width = px(box.width);
        root.append(ghost);
        card.classList.add("mf-carried");
      }
      const area = root.getBoundingClientRect();
      ghost.style.left = px(box.left - area.left + event.clientX - startX);
      ghost.style.top = px(box.top - area.top + event.clientY - startY);
      over?.classList.remove("is-over");
      over = near({ target: document.elementFromPoint(event.clientX, event.clientY) }, node => node.accept);
      over?.classList.add("is-over");
    }, event => {
      ghost?.remove();
      card.classList.remove("mf-carried");
      over?.classList.remove("is-over");
      if (event.type !== "pointerup") return;
      if (over) send({ ...over.node.accept, phase: "drop", carry: card.node.carry, y: 0 });
      else if (touch) onward(card);
    });
  });
  root.addEventListener("click", event => {
    if (event.target.node?.type === "overlay") return send(event.target.node.dismiss);
    const el = near(event, node => node.msg !== undefined); if (el) send(el.node.msg);
  });
  root.addEventListener("input", event => { if (event.target.node?.change) send({ ...event.target.node.change, value: event.target.value }); });
  root.addEventListener("keydown", event => {
    const el = event.target, node = el.node, over = root.querySelector(".mf-overlay:not(.mf-shut)");
    if (over && event.key === "Escape") return send(over.node.dismiss);
    if (!node || el.tagName !== "DIV") return;
    const turn = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[event.key];
    if (node.pointer && turn) slide(el, node.range.value + turn * (node.range.step || (node.range.max - node.range.min) / 20), "up");
    else if (event.key === "Enter" || event.key === " ") node.carry ? onward(el) : node.msg !== undefined && send(node.msg);
    else return;
    event.preventDefault();
  });
  return tree => {
    const before = root.firstElementChild, drawn = patch(before, tree, "column", icons, send);
    if (drawn !== before) root.replaceChildren(drawn);
  };
}
