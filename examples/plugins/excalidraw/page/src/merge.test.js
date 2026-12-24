import assert from "node:assert/strict";
import { test } from "node:test";
import { apply, changed, edge, outline } from "./merge.js";

// Stands in for Excalidraw's own maker: 10 px a letter, 20 px a line.
const make = (list) => list.flatMap((item) => {
  const base = { version: 1, versionNonce: 1, backgroundColor: "transparent", isDeleted: false, boundElements: null, ...item };
  delete base.label;
  const size = (text) => ({ text, originalText: text, width: text.length * 10, height: 20 });
  if (item.type === "text") return [{ ...base, ...size(item.text) }];
  if (!item.label) return [base];
  const words = size(item.label.text);
  return [{ ...base, width: Math.max(base.width, words.width + 10) }, {
    ...base, ...item.label, ...words, id: "random", type: "text", containerId: item.id, points: undefined,
    x: base.x + (base.width - words.width) / 2, y: base.y + (base.height - 20) / 2,
  }];
});

const CART = { id: "cart", type: "rectangle", x: 0, y: 0, width: 100, height: 40, label: "Cart" };
const TILL = { id: "till", type: "ellipse", x: 300, y: 0, width: 100, height: 40 };
const PAYS = { id: "pays", type: "arrow", from: "cart", to: "till", label: "pays" };
const give = (before, next, remove = []) => apply(before.elements, before.given, next, remove, make);
const EMPTY = { elements: [], given: [] };
const get = (drawing, id) => drawing.elements.find((e) => e.id === id);
const user = (drawing, id, fields) => ({
  ...drawing, elements: drawing.elements.map((e) => (e.id === id ? changed(e, fields) : e)),
});

test("an arrow joins two shapes at their edges, in either order", () => {
  const drawing = give(EMPTY, [PAYS, CART, TILL]);
  const arrow = get(drawing, "pays");
  assert.deepEqual(drawing.problems, []);
  assert.deepEqual([arrow.x, arrow.y, arrow.points[1]], [106, 20, [188, 0]]);
  assert.equal(arrow.startBinding.elementId, "cart");
  assert.ok(get(drawing, "till").boundElements.some((b) => b.id === "pays"));
  assert.equal(get(drawing, "pays:label").containerId, "pays");
});

test("a new colour leaves the place and the name the user gave", () => {
  let drawing = give(EMPTY, [CART]);
  drawing = user(drawing, "cart", { x: 70, y: 90 });
  drawing = user(drawing, "cart:label", { text: "Basket", originalText: "Basket" });
  drawing = give(drawing, [{ ...CART, backgroundColor: "#ffc9c9" }]);
  const cart = get(drawing, "cart");
  assert.deepEqual([cart.x, cart.y, cart.backgroundColor], [70, 90, "#ffc9c9"]);
  assert.equal(get(drawing, "cart:label").text, "Basket");
});

test("the agent's own change to a field wins, and carries label and arrow", () => {
  let drawing = give(EMPTY, [CART, TILL, PAYS]);
  drawing = user(drawing, "cart", { x: 70 });
  const label = get(drawing, "cart:label").y;
  drawing = give(drawing, [{ ...CART, y: 200, label: "Order" }, TILL, PAYS]);
  assert.deepEqual([get(drawing, "cart").x, get(drawing, "cart").y], [70, 200]);
  assert.equal(get(drawing, "cart:label").text, "Order");
  assert.equal(get(drawing, "cart:label").y, label + 200);
  assert.ok(get(drawing, "pays").y > 150);
});

test("the same list again changes nothing", () => {
  const drawing = give(EMPTY, [CART, TILL, PAYS]);
  assert.deepEqual(give(drawing, [CART, TILL, PAYS]).elements, drawing.elements);
});

test("what the user deleted stays deleted; what the agent drops goes with its arrows' ties", () => {
  let drawing = give(EMPTY, [CART, TILL, PAYS]);
  drawing = user(drawing, "till", { isDeleted: true });
  drawing = give(drawing, [CART, { ...TILL, x: 500 }]);
  assert.equal(get(drawing, "till").isDeleted, true);
  assert.equal(get(drawing, "pays").isDeleted, true);
  assert.equal(get(drawing, "pays:label").isDeleted, true);
  assert.ok(!get(drawing, "cart").boundElements.some((b) => b.id === "pays"));
  // A file keeps no deleted elements: gone altogether means the same.
  const saved = { ...drawing, elements: drawing.elements.filter((e) => !e.isDeleted) };
  assert.equal(get(give(saved, [CART, { ...TILL, x: 600 }]), "till"), undefined);
  // Dropped, then listed anew, it is drawn again.
  drawing = give(give(drawing, [CART]), [CART, TILL]);
  assert.equal(get(drawing, "till").isDeleted, false);
});

test("the user's own elements stay, are taken over by id, or removed", () => {
  const theirs = make([{ id: "u1", type: "freedraw", x: 5, y: 5, width: 9, height: 9 }, { ...CART, id: "u2", label: undefined }]);
  let drawing = { elements: theirs, given: [] };
  drawing = give(drawing, [CART, { id: "u2", type: "rectangle", x: 9, y: 0 }]);
  assert.equal(get(drawing, "u1").isDeleted, false);
  assert.equal(get(drawing, "u2").x, 9);
  assert.equal(get(give(drawing, [CART], ["u1"]), "u1").isDeleted, true);
});

test("an arrow the user bent keeps its bend as a shape moves", () => {
  let drawing = give(EMPTY, [CART, TILL, PAYS]);
  drawing = user(drawing, "pays", { points: [[0, 0], [90, -80], [188, 0]] });
  drawing = give(drawing, [{ ...CART, x: -100 }, TILL, PAYS]);
  const arrow = get(drawing, "pays");
  assert.equal(arrow.points.length, 3);
  assert.deepEqual([arrow.x + arrow.points[1][0], arrow.y + arrow.points[1][1]], [196, -60]);
});

test("a bad element is left out and said, the rest is drawn", () => {
  const drawing = give(EMPTY, [CART, { id: "x", type: "arrow", from: "cart", to: "nope" }, { id: "y", type: "star", x: 0, y: 0 }, CART]);
  assert.deepEqual(drawing.problems, ["y: no type `star`", "cart: listed twice", "x: no element `nope`"].sort((a, b) => drawing.problems.indexOf(a) - drawing.problems.indexOf(b)));
  assert.equal(drawing.problems.length, 3);
  assert.equal(drawing.elements.length, 2);
});

test("a line leaves each shape on its outline", () => {
  const at = { x: 0, y: 0, width: 100, height: 100 };
  const out = (type) => edge({ ...at, type }, [150, 150]).map((n) => Math.round(n - 6 * Math.SQRT1_2));
  assert.deepEqual(out("rectangle"), [100, 100]);
  assert.deepEqual(out("ellipse"), [85, 85]);
  assert.deepEqual(out("diamond"), [75, 75]);
});

test("the outline says whose, what is selected, and stays within its bytes", () => {
  const drawing = give(EMPTY, [CART, TILL, PAYS]);
  drawing.elements.push(...make([{ id: "u1", type: "freedraw", x: 5, y: 5, width: 9, height: 9 }]));
  assert.equal(outline(drawing.elements, { u1: true }, drawing.given), [
    "4 elements",
    'cart rectangle "Cart" at 0,0 size 100x40',
    "till ellipse at 300,0 size 100x40",
    'pays arrow "pays" cart -> till',
    "u1 freedraw at 5,5 size 9x9 theirs selected",
  ].join("\n"));
  const many = Array.from({ length: 2000 }, (_, i) => ({ ...drawing.elements[1], id: `é${i}` }));
  const text = outline(many, { é1999: true }, []);
  assert.ok(Buffer.byteLength(text) <= 16 * 1024);
  assert.match(text, /é1999 .* selected\n… \d+ more$/);
});

const order = (drawing) => drawing.elements.filter((e) => !e.isDeleted).map((e) => e.id);

test("a shape of another type keeps its place, its words and its arrows", () => {
  let drawing = user(give(EMPTY, [CART, TILL, PAYS]), "cart", { y: 100, roundness: { type: 3 } });
  drawing = give(drawing, [{ ...CART, type: "diamond" }, TILL, PAYS]);
  const [cart, pays] = [get(drawing, "cart"), get(drawing, "pays")];
  assert.deepEqual([cart.type, cart.y, cart.roundness], ["diamond", 100, { type: 2 }]);
  assert.equal(pays.startBinding.elementId, "cart");
  assert.deepEqual(cart.boundElements.map((b) => b.id), ["cart:label", "pays"]);
  assert.equal(get(drawing, "cart:label").isDeleted, false);
  // One the user made another type stays so.
  drawing = user(drawing, "till", { type: "rectangle" });
  drawing = give(drawing, [{ ...CART, type: "diamond" }, { ...TILL, x: 310 }, PAYS]);
  assert.deepEqual([get(drawing, "till").type, get(drawing, "till").x], ["rectangle", 310]);
  // Words in place of a shape are another element, under the same arrows.
  drawing = give(drawing, [{ id: "cart", type: "text", text: "Cart", x: 0, y: 0 }, TILL, PAYS]);
  assert.equal(get(drawing, "cart").type, "text");
  assert.equal(get(drawing, "cart:label").isDeleted, true);
  assert.equal(get(drawing, "pays").startBinding.elementId, "cart");
  assert.deepEqual(get(drawing, "cart").boundElements.map((b) => b.id), ["pays"]);
});

test("elements stack as listed, around the user's own", () => {
  const theirs = make([{ id: "u1", type: "freedraw", x: 5, y: 5, width: 9, height: 9 }]);
  let drawing = give(EMPTY, [PAYS, CART, TILL]);
  assert.deepEqual(order(drawing), ["pays", "pays:label", "cart", "cart:label", "till"]);
  drawing.elements.splice(4, 0, ...theirs);
  drawing = give(drawing, [TILL, PAYS, CART]);
  assert.deepEqual(order(drawing), ["till", "pays", "pays:label", "u1", "cart", "cart:label"]);
  // A new one goes under the next listed, the last on top.
  const [a, b] = ["a", "b"].map((id) => ({ ...TILL, id }));
  drawing = give(drawing, [TILL, a, PAYS, CART, b]);
  assert.deepEqual(order(drawing), ["till", "a", "pays", "pays:label", "u1", "cart", "cart:label", "b"]);
  // The user's own order stays until the agent changes its own.
  drawing.elements.reverse();
  const reversed = order(drawing);
  drawing = give(drawing, [{ ...TILL, x: 9 }, a, PAYS, CART, b]);
  assert.deepEqual(order(drawing), reversed);
  drawing = give(drawing, [a, TILL, PAYS, CART, b]);
  assert.deepEqual(order(drawing).filter((id) => !id.includes(":")), ["a", "till", "u1", "pays", "cart", "b"]);
});

test("an id every object has is refused, not taken for one listed twice", () => {
  const drawing = give(EMPTY, [CART, { ...TILL, id: "constructor" }]);
  assert.deepEqual(drawing.problems, ["constructor: that id can't be used, take another"]);
  assert.deepEqual(drawing.given, [CART]);
});

test("a line's size follows the points given", () => {
  const line = { id: "l", type: "line", x: 0, y: 0, points: [[0, 0], [100, 0]] };
  const size = (drawing) => [get(drawing, "l").width, get(drawing, "l").height];
  let drawing = give(EMPTY, [line]);
  assert.deepEqual(size(drawing), [100, 0]);
  drawing = give(drawing, [{ ...line, points: [[0, 0], [400, 200], [-50, 20]] }]);
  assert.deepEqual(size(drawing), [450, 200]);
});
