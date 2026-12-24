// How an agent's elements and the user's drawing come together, as plain
// functions over Excalidraw's elements (no page, so `node --test` runs them).
//
// The agent (any mod) lists elements by id. What it listed last is kept
// beside the drawing (`given`), and only the fields it changed since are
// written, over the drawing as it is now. So what the user moved, renamed or
// recoloured stays until the agent changes that same field, and what they
// deleted stays deleted.

const SHAPES = new Set(["rectangle", "ellipse", "diamond"]);
const LINES = new Set(["arrow", "line"]);
const PLACE = ["x", "y", "width", "height"];
const LOOK = [
  "angle", "backgroundColor", "endArrowhead", "fillStyle", "opacity",
  "roughness", "startArrowhead", "strokeColor", "strokeStyle", "strokeWidth",
];
// Between an arrow's end and the shape it points at.
const GAP = 6;
// How Excalidraw rounds each shape's corners, where it does.
const ROUND = { rectangle: { type: 3 }, diamond: { type: 2 } };
// Most bytes the outline takes, as `ui.diagram`'s.
const MOST = 16 * 1024;

const same = (a, b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
const pick = (item, fields) =>
  Object.fromEntries(fields.filter((f) => item[f] !== undefined).map((f) => [f, item[f]]));

/** `element` with `fields`, as a new version that Excalidraw takes over the old. */
export function changed(element, fields) {
  return {
    ...element,
    ...fields,
    version: (element.version ?? 0) + 1,
    versionNonce: Math.floor(Math.random() * 2 ** 31),
    updated: Date.now(),
  };
}

const center = (e) => [e.x + e.width / 2, e.y + e.height / 2];

/** Where the line from `shape`'s middle towards `to` leaves it, `GAP` out. */
export function edge(shape, to) {
  const [cx, cy] = center(shape);
  const [dx, dy] = [to[0] - cx, to[1] - cy];
  const length = Math.hypot(dx, dy);
  if (length < 1) return [cx, cy];
  const [w, h] = [Math.max(shape.width / 2, 1), Math.max(shape.height / 2, 1)];
  const [ax, ay] = [Math.abs(dx) / w, Math.abs(dy) / h];
  const t =
    shape.type === "ellipse" ? 1 / Math.hypot(ax, ay)
    : shape.type === "diamond" ? 1 / (ax + ay)
    : 1 / Math.max(ax, ay);
  const reach = Math.min(t + GAP / length, 1);
  return [cx + dx * reach, cy + dy * reach];
}

/** How far a line's points reach. */
function span(points) {
  const [xs, ys] = [points.map((p) => p[0]), points.map((p) => p[1])];
  return { width: Math.max(...xs) - Math.min(...xs), height: Math.max(...ys) - Math.min(...ys) };
}

/** The fields of a straight line between two points. */
function between(a, b) {
  const [dx, dy] = [b[0] - a[0], b[1] - a[1]];
  return {
    x: a[0], y: a[1], width: Math.abs(dx), height: Math.abs(dy), points: [[0, 0], [dx, dy]],
  };
}

const endpoints = (line) => {
  const [first, last] = [line.points[0], line.points[line.points.length - 1]];
  return [
    [line.x + first[0], line.y + first[1]],
    [line.x + last[0], line.y + last[1]],
  ];
};

/** The scene as it is edited: elements by id, in order. */
class Scene {
  constructor(elements) {
    this.order = elements.map((e) => e.id);
    this.by = new Map(elements.map((e) => [e.id, e]));
    this.moved = new Set();
  }

  live(id) {
    const element = this.by.get(id);
    return element && !element.isDeleted ? element : null;
  }

  put(element) {
    const before = this.by.get(element.id);
    if (!before) this.order.push(element.id);
    // Over one of the same id (deleted, say), it has to be the newer.
    this.by.set(element.id, before
      ? changed(element, { version: Math.max(before.version ?? 0, element.version ?? 0) + 1, index: before.index })
      : element);
  }

  patch(id, fields) {
    const element = this.by.get(id);
    if (element && Object.keys(fields).some((f) => !same(element[f], fields[f]))) {
      this.by.set(id, changed(element, fields));
      return true;
    }
    return false;
  }

  label(element) {
    for (const bound of element.boundElements ?? []) {
      const text = bound.type === "text" && this.live(bound.id);
      if (text) return text;
    }
    return null;
  }

  unbind(id, from) {
    const element = this.by.get(from);
    if (element) {
      this.patch(from, { boundElements: (element.boundElements ?? []).filter((b) => b.id !== id) });
    }
  }

  drop(id) {
    const element = this.live(id);
    if (!element) return;
    this.patch(id, { isDeleted: true });
    const label = this.label(element);
    if (label) this.patch(label.id, { isDeleted: true });
    if (element.containerId) this.unbind(id, element.containerId);
    for (const side of ["startBinding", "endBinding"]) {
      if (element[side]) this.unbind(id, element[side].elementId);
    }
    for (const line of [...this.by.values()]) {
      for (const side of ["startBinding", "endBinding"]) {
        if (line[side]?.elementId === id) this.patch(line.id, { [side]: null });
      }
    }
  }

  /** Ties `line`'s ends to the shapes `from` and `to`, and lets others go. */
  bind(id, from, to) {
    for (const [side, target] of [["startBinding", from], ["endBinding", to]]) {
      const line = this.by.get(id);
      const before = line[side]?.elementId;
      if (before === (target ?? undefined)) continue;
      const other = side === "startBinding" ? to : from;
      if (before && before !== other) this.unbind(id, before);
      this.patch(id, { [side]: target ? { elementId: target, focus: 0, gap: GAP } : null });
      const shape = target && this.by.get(target);
      if (shape && !(shape.boundElements ?? []).some((b) => b.id === id)) {
        this.patch(target, { boundElements: [...(shape.boundElements ?? []), { id, type: "arrow" }] });
      }
    }
  }

  /** The ends of lines tied to `id`, for `tie` once it is drawn anew. */
  ties(id) {
    return [...this.by.values()].flatMap((line) =>
      ["startBinding", "endBinding"]
        .filter((side) => !line.isDeleted && line[side]?.elementId === id)
        .map((side) => ({ line: line.id, side, binding: line[side] })));
  }

  tie(id, ties) {
    for (const { line, side, binding } of ties) this.patch(line, { [side]: binding });
    const bound = [...new Set(ties.map((t) => t.line))].map((line) => ({ id: line, type: "arrow" }));
    if (bound.length) {
      this.patch(id, { boundElements: [...(this.by.get(id).boundElements ?? []), ...bound] });
      this.moved.add(id);
    }
  }

  /** Puts the elements `listed` in that order. When the agent `reordered`
   * them they trade places among themselves; if not, only the `fresh` ones
   * move, under the listed one that comes next. The user's stay where they
   * are, and a label goes with what it is on. */
  restack(listed, fresh, reordered) {
    const on = new Map();
    const units = [];
    for (const id of this.order) {
      const { containerId } = this.by.get(id);
      if (containerId && this.by.has(containerId)) {
        on.set(containerId, [...(on.get(containerId) ?? []), id]);
      } else units.push(id);
    }
    let order;
    if (reordered) {
      const ours = new Set(listed);
      let next = 0;
      order = units.map((id) => (ours.has(id) ? listed[next++] : id));
    } else {
      const under = new Map();
      let held = [];
      for (const id of listed) {
        if (fresh.has(id)) held.push(id);
        else {
          under.set(id, held);
          held = [];
        }
      }
      order = units.filter((id) => !fresh.has(id)).flatMap((id) => [...(under.get(id) ?? []), id]);
      order.push(...held);
    }
    this.order = order.flatMap((id) => [id, ...(on.get(id) ?? [])]);
  }

  /** Runs a line to where the shapes at its ends are now. */
  route(id) {
    const line = this.live(id);
    if (!line?.points?.length) return;
    const from = this.live(line.startBinding?.elementId);
    const to = this.live(line.endBinding?.elementId);
    if (!from && !to) return;
    const ends = endpoints(line);
    if (line.points.length === 2) {
      const a = from ? edge(from, to ? center(to) : ends[1]) : ends[0];
      const b = to ? edge(to, from ? center(from) : ends[0]) : ends[1];
      this.patch(id, between(a, b));
    } else {
      // One the user bent keeps its bends: only its ends follow.
      const points = line.points.map((p) => [line.x + p[0], line.y + p[1]]);
      if (from) points[0] = edge(from, points[1]);
      if (to) points[points.length - 1] = edge(to, points[points.length - 2]);
      const [x, y] = points[0];
      this.patch(id, {
        x, y,
        ...span(points),
        points: points.map((p) => [p[0] - x, p[1] - y]),
      });
    }
    this.center(id);
  }

  /** Puts a line's label back on its middle. */
  center(id) {
    const line = this.live(id);
    const label = line && this.label(line);
    if (!label) return;
    const at = Math.floor((line.points.length - 1) / 2);
    const [p, q] = [line.points[at], line.points[at + 1] ?? line.points[at]];
    this.patch(label.id, {
      x: line.x + (p[0] + q[0]) / 2 - label.width / 2,
      y: line.y + (p[1] + q[1]) / 2 - label.height / 2,
    });
  }

  all() {
    return this.order.map((id) => this.by.get(id));
  }
}

/** The text a listed element shows. */
const words = (item) => (item.type === "text" ? item.text : item.label) ?? "";

/** Writes `text` on the shape or line `id`, wrapped to it by `make`. */
function write(scene, id, text, make) {
  const element = scene.live(id);
  const before = scene.label(element);
  if (!text) {
    if (before) scene.drop(before.id);
    return;
  }
  const style = before
    ? pick(before, ["fontSize", "fontFamily", "strokeColor", "textAlign", "verticalAlign"])
    : {};
  const [box, label] = make([{ ...pick(element, ["id", "type", ...PLACE, "points"]), label: { ...style, text } }]);
  if (!label) return;
  // The box grows when its words need it.
  if (SHAPES.has(element.type) && scene.patch(id, pick(box, PLACE))) scene.moved.add(id);
  if (before) {
    scene.patch(before.id, pick(label, ["text", "originalText", "x", "y", "width", "height"]));
  } else {
    const named = { ...label, id: `${id}:label`, containerId: id };
    scene.put(named);
    scene.patch(id, {
      boundElements: [...(scene.by.get(id).boundElements ?? []), { id: named.id, type: "text" }],
    });
  }
}

/** Why `item` can't be drawn, or null. */
function wrong(item, listed, scene) {
  const known = (id) => listed.has(id) || scene.live(id);
  if (typeof item?.id !== "string" || !/^[\w:-]{1,64}$/.test(item.id)) {
    return "an element needs an `id` of letters, digits, - and _";
  }
  // Excalidraw looks ids up in plain objects, where these are always there.
  if (item.id in Object.prototype) return `${item.id}: that id can't be used, take another`;
  if (!SHAPES.has(item.type) && !LINES.has(item.type) && item.type !== "text") {
    return `${item.id}: no type \`${item.type}\``;
  }
  const numbers = [...PLACE, "angle", "opacity", "roughness", "strokeWidth", "fontSize"];
  const bad = numbers.find((f) => item[f] !== undefined && !Number.isFinite(item[f]));
  if (bad) return `${item.id}: \`${bad}\` is not a number`;
  if (LINES.has(item.type)) {
    const missing = [item.from, item.to].find((id) => id !== undefined && !known(id));
    if (missing !== undefined) return `${item.id}: no element \`${missing}\``;
    const points = item.points;
    if (points !== undefined && !(Array.isArray(points) && points.length > 1
      && points.every((p) => Array.isArray(p) && p.length === 2 && p.every(Number.isFinite)))) {
      return `${item.id}: \`points\` is a list of { x, y }`;
    }
    if (item.from === undefined && item.to === undefined && !Number.isFinite(item.x)) {
      return `${item.id}: a line needs \`from\` and \`to\`, or a place`;
    }
    return null;
  }
  return Number.isFinite(item.x) && Number.isFinite(item.y) ? null : `${item.id}: needs \`x\` and \`y\``;
}

function create(scene, item, make) {
  const look = pick(item, LOOK);
  if (item.type === "text") {
    const [text] = make([{ type: "text", id: item.id, x: item.x, y: item.y, text: item.text || " ", ...pick(item, ["fontSize"]), ...look }]);
    scene.put({ ...text, id: item.id });
  } else if (SHAPES.has(item.type)) {
    const [box] = make([{ width: 160, height: 70, ...pick(item, PLACE), ...look, id: item.id, type: item.type }]);
    scene.put({ ...box, id: item.id, boundElements: null });
    if (item.label) write(scene, item.id, item.label, make);
  } else {
    const at = [item.x ?? 0, item.y ?? 0];
    const line = item.points
      ? { x: at[0], y: at[1], points: item.points, ...span(item.points) }
      : between(at, [at[0] + (item.width ?? 100), at[1] + (item.height ?? 0)]);
    const [made] = make([{ ...line, ...look, id: item.id, type: item.type }]);
    scene.put({ ...made, ...line, id: item.id, boundElements: null, startBinding: null, endBinding: null });
    scene.bind(item.id, item.from, item.to);
    scene.route(item.id);
    if (item.label) write(scene, item.id, item.label, make);
  }
}

/** Makes the shape `id` a `type`, keeping its place, words and arrows. */
function reshape(scene, id, type) {
  const { roundness } = scene.live(id);
  scene.patch(id, { type, roundness: roundness ? ROUND[type] ?? null : null });
  scene.moved.add(id);
}

/** Writes the fields of `item` that differ from `last` over the drawing. */
function revise(scene, item, last, make) {
  const { id } = item;
  const differs = (f) => item[f] !== undefined && !same(item[f], last[f]);
  const element = scene.live(id);
  const place = Object.fromEntries(PLACE.filter(differs).map((f) => [f, item[f]]));
  const moves = Object.keys(place).length > 0;
  const [dx, dy] = [(place.x ?? element.x) - element.x, (place.y ?? element.y) - element.y];
  scene.patch(id, { ...place, ...Object.fromEntries(LOOK.filter(differs).map((f) => [f, item[f]])) });
  if (moves) scene.moved.add(id);
  const reworded = words(item) !== words(last);
  if (item.type === "text") {
    if (reworded || differs("fontSize")) {
      const now = scene.live(id);
      const text = reworded ? item.text || " " : now.originalText ?? now.text;
      const [made] = make([{ type: "text", id, x: now.x, y: now.y, text, fontFamily: now.fontFamily, fontSize: item.fontSize ?? now.fontSize }]);
      scene.patch(id, pick(made, ["text", "originalText", "width", "height", "fontSize"]));
    }
    return;
  }
  if (LINES.has(item.type)) {
    if (differs("points")) scene.patch(id, { points: item.points, ...span(item.points) });
    if (!same(item.from, last.from) || !same(item.to, last.to)) {
      scene.bind(id, item.from, item.to);
      scene.route(id);
    }
  }
  const label = scene.label(scene.live(id));
  if (reworded) {
    write(scene, id, item.label, make);
  } else if (label && SHAPES.has(item.type)) {
    if (place.width !== undefined || place.height !== undefined) {
      write(scene, id, label.originalText ?? label.text, make);
    } else if (moves) {
      scene.patch(label.id, { x: label.x + dx, y: label.y + dy });
    }
  }
  if (LINES.has(item.type)) scene.center(id);
}

/**
 * The drawing `elements` once an agent that last listed `given` lists `next`,
 * and drops the user's own elements named in `remove`. The `given` it returns
 * is for the next call.
 * `make` is Excalidraw's `convertToExcalidrawElements`, keeping ids.
 */
export function apply(elements, given, next, remove, make) {
  const scene = new Scene(elements);
  const lasts = new Map(given.map((item) => [item.id, item]));
  const listed = new Set(next.map((item) => item?.id));
  const problems = [];
  const kept = new Map();
  const fresh = new Set();
  for (const id of lasts.keys()) {
    if (!listed.has(id)) scene.drop(id);
  }
  for (const id of remove) scene.drop(id);
  // Lines last: what they join has to be there.
  const lines = (item) => (LINES.has(item?.type) ? 1 : 0);
  for (const item of [...next].sort((a, b) => lines(a) - lines(b))) {
    const last = lasts.get(item?.id);
    const problem = wrong(item, listed, scene) ?? (kept.has(item.id) ? `${item.id}: listed twice` : null);
    if (problem) {
      problems.push(problem);
      if (last && !kept.has(item.id)) kept.set(item.id, last);
      continue;
    }
    const live = scene.live(item.id);
    kept.set(item.id, item);
    if (last && !live) continue; // The user deleted it.
    if (live && SHAPES.has(live.type) && SHAPES.has(item.type)) {
      if (item.type !== live.type && item.type !== last?.type) reshape(scene, item.id, item.type);
      revise(scene, item, last ?? {}, make);
    } else if (live?.type === item.type) {
      revise(scene, item, last ?? {}, make);
    } else {
      const ties = live && !LINES.has(item.type) ? scene.ties(item.id) : [];
      if (live) scene.drop(item.id);
      else fresh.add(item.id);
      create(scene, item, make);
      scene.tie(item.id, ties);
    }
  }
  for (const line of scene.all()) {
    if (LINES.has(line.type) && (scene.moved.has(line.startBinding?.elementId) || scene.moved.has(line.endBinding?.elementId))) {
      scene.route(line.id);
    }
  }
  const order = [...listed].filter((id) => kept.has(id));
  const before = [...lasts.keys()].filter((id) => kept.has(id));
  const reordered = !same(before, order.filter((id) => lasts.has(id)));
  if (fresh.size || reordered) scene.restack(order.filter((id) => scene.live(id)), fresh, reordered);
  return { elements: scene.all(), given: order.map((id) => kept.get(id)), problems };
}

/** What the drawing shows, in words, for an agent: one line an element,
 * bottom first, the selected ones kept first when they are too many. */
export function outline(elements, selected, given, problems = []) {
  const live = elements.filter((e) => !e.isDeleted);
  const by = new Map(live.map((e) => [e.id, e]));
  const ours = new Set(given.map((item) => item.id));
  const label = (e) => {
    const bound = (e.boundElements ?? []).find((b) => b.type === "text" && by.has(b.id));
    const text = bound ? by.get(bound.id) : e.type === "text" ? e : null;
    return text ? ` ${JSON.stringify(text.originalText ?? text.text)}` : "";
  };
  const shown = live.filter((e) => !(e.containerId && by.has(e.containerId)));
  const lines = shown.map((e) => {
    const n = Math.round;
    let line = `${e.id} ${e.type}${label(e)}`;
    const [from, to] = [e.startBinding?.elementId, e.endBinding?.elementId];
    if (from || to) line += ` ${from ?? "?"} -> ${to ?? "?"}`;
    else line += ` at ${n(e.x)},${n(e.y)} size ${n(e.width)}x${n(e.height)}`;
    if (e.backgroundColor && e.backgroundColor !== "transparent") line += ` fill ${e.backgroundColor}`;
    if (!ours.has(e.id)) line += " theirs";
    if (selected[e.id]) line += " selected";
    return line;
  });
  const head = [`${shown.length} elements`, ...problems.slice(0, 20).map((p) => `left out: ${p}`)];
  const size = (text) => new TextEncoder().encode(text).length + 1;
  let room = MOST - 32 - head.reduce((sum, text) => sum + size(text), 0);
  const kept = new Set();
  for (const pass of [true, false]) {
    for (const [at, e] of shown.entries()) {
      if (Boolean(selected[e.id]) !== pass) continue;
      room -= size(lines[at]);
      if (room < 0) break;
      kept.add(at);
    }
  }
  const out = [...head, ...lines.filter((_, at) => kept.has(at))];
  if (kept.size < lines.length) out.push(`… ${lines.length - kept.size} more`);
  return out.join("\n");
}
