"use strict";
const $ = (selector) => document.querySelector(selector);
const canvas = $("canvas");
let scene = workshop(canvas);
let theme;
let camera, previousLabels;
const size = 3;
let desks = [],
  stations = [],
  page = 0,
  selected = null,
  sending = null,
  restricted;
let angle, pitch, zoom, frame, drag, previousMesh, lastResult, flight;
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");
function reset() {
  flight = null;
  angle = 0.32;
  pitch = 0.43;
  zoom = 1;
  render();
}
function render() {
  if (!frame) frame = requestAnimationFrame(draw);
}
function draw(now) {
  frame = null;
  const w = innerWidth,
    h = innerHeight;
  const width = Math.max(1, stations.length) * 3.6 + 0.7;
  let focus = selected ? 1 : 0;
  if (flight) {
    const t = Math.min(1, Math.max(0, (now - flight.start) / 450));
    focus = t * t * (3 - 2 * t);
    angle = flight.angle + (-0.27 - flight.angle) * focus;
    pitch = flight.pitch + (0.24 - flight.pitch) * focus;
    zoom = flight.zoom + (flight.target - flight.zoom) * focus;
    if (t < 1) render();
    else flight = null;
  }
  const scale = Math.min(w / (width + 2.4), h / 7.8) * zoom;
  const c = Math.cos(angle),
    slope = Math.sin(angle) * Math.sin(pitch);
  const cx = w / 2 + focus * (w * 0.264 - w / 2 - (selected?.x || 0) * c * scale);
  const cy = h * 0.5 + (1.13 - focus * (0.53 + (selected?.x || 0) * slope)) * scale;
  camera = { angle, pitch, scale, cx, cy };
  scene?.draw(angle, pitch, scale, cx, cy);
  // Keep the labels clear of the header and of one another at oblique angles.
  const cell = w / Math.max(stations.length, 1);
  for (const [i, desk] of stations.entries()) {
    const x = cx + desk.x * c * scale;
    const y = cy + (desk.x * slope - 1.25 * Math.cos(pitch)) * scale;
    const button = desk.button;
    button.hidden = !!selected;
    if (selected) continue;
    const margin = Math.min(cell / 2, Math.min(0.26 * w, 215) / 2 + 4);
    button.style.left = Math.max(i * cell + margin, Math.min((i + 1) * cell - margin, x)) + "px";
    button.style.top = Math.min(h - 60, Math.max(h * 0.05 + 92, y - 1.72 * scale)) + "px";
  }
}
function select(desk) {
  if (selected) selected.draft = $("textarea").value;
  selected = desk;
  $("textarea").value = desk?.draft || "";
  moonframe.send({ action: "select", id: desk?.id });

  if (desk) {
    const target = Math.min(1.8, 1.1 + 0.35 * (stations.length - 1));
    if (reducedMotion.matches) {
      angle = -0.27;
      pitch = 0.24;
      zoom = target;
    } else flight = { start: performance.now(), angle, pitch, zoom, target };
  } else reset();
  panel();
  render();
}
function panel() {
  $("aside").hidden = !selected;
  $("#new").hidden = !!selected;
  $("#count").hidden = !!selected;
  $("#pages").hidden = !!selected || desks.length <= size;
  if (!selected) return;
  $("#agent").textContent = selected.agent + "  /  " + String(desks.indexOf(selected) + 1).padStart(2, "0");
  $("h2").textContent = selected.title;
  $("#status").textContent = selected.status;
  $("#status").style.color = selected.light;
  $("#answer").textContent =
    selected.answer ||
    (restricted
      ? "Open chat to read this conversation."
      : selected.status === "Working"
        ? "Working on your request…"
        : "Open chat to see the full thread.");
  $("#notice").textContent = sending === selected.id ? "Sending…" : selected.notice || "";
  $("form").hidden = !selected.canSend;
  $("#send").disabled = !!sending;
  $("textarea").disabled = sending === selected.id;
}
function showDeck() {
  page = Math.max(0, Math.min(page, Math.ceil(desks.length / size) - 1));
  const start = page * size;
  stations = desks.slice(start, start + size);
  $("#count").textContent =
    desks.length +
    " on deck  ·  " +
    desks.filter((d) => ["Starting", "Working"].includes(d.status)).length +
    " working";
  $("#pages span").textContent = page + 1 + " / " + Math.ceil(desks.length / size);
  $("#prev").disabled = !page;
  $("#next").disabled = start + size >= desks.length;
  $("#empty").hidden = !!desks.length;
  for (const [i, d] of stations.entries()) {
    d.x = (i - (stations.length - 1) / 2) * 3.6;
    d.light = ShiftThemes.lights[d.status];
  }
  const mesh = stations.map((d) => d.status).join("|");
  const labels = JSON.stringify(stations.map((d) => [d.id, d.status, d.title]));
  if (labels !== previousLabels) {
    previousLabels = labels;
    updateLabels($("#labels"), stations, select);
    render();
  }
  if (mesh !== previousMesh) {
    previousMesh = mesh;
    scene?.deck(stations, theme);
    render();
  }
  panel();
}
themeStudio({ kept: moonframe.kept, keep: (values) => moonframe.keep(values) }, shiftPresets, (design) => {
  theme = design;
  previousMesh = null;
  showDeck();
});
moonframe.listen((data) => {
  // Reuse each station for its lifetime. Its unsaved text and feedback leave with it.
  const old = new Map(desks.map((d) => [d.id, d]));
  const result = data.result;
  const delivered = result && result.key !== lastResult;
  desks = (Array.isArray(data.desks) ? data.desks : []).map((d) => {
    const desk = Object.assign(old.get(d.id) || {}, d, { answer: d.answer });
    if (delivered && result.id === d.id) {
      desk.notice = result.error || "Sent as a plugin follow-up";
      if (!result.error) {
        desk.draft = "";
        if (selected === desk) $("textarea").value = "";
      }
    }
    return desk;
  });
  if (delivered && result.id === sending) sending = null;
  if (data.pending) sending = data.pending.id;
  if (result) lastResult = result.key;
  restricted = data.restricted;
  if (selected && !desks.includes(selected)) select(null);
  if (selected) page = Math.floor(desks.indexOf(selected) / size);
  showDeck();
});

$("form").onsubmit = (event) => {
  event.preventDefault();
  const text = $("textarea").value.trim();
  if (!selected?.canSend || sending || !text) return;
  sending = selected.id;
  selected.notice = "";
  panel();
  moonframe.send({ action: "send", id: selected.id, text });
};
$("#open").onclick = () => moonframe.send({ action: "open", id: selected.id, window: selected.window });
$("#new").onclick = () => moonframe.send({ action: "new" });
$("#close").onclick = () => select(null);
$("#reset").onclick = () => select(null);
$("#prev").onclick = () => {
  page--;
  showDeck();
};
$("#next").onclick = () => {
  page++;
  showDeck();
};
function orbit(yaw, elevation) {
  flight = null;
  angle = Math.max(-1, Math.min(1, yaw));
  pitch = Math.max(0.05, Math.min(0.92, elevation));
  render();
}
$("#left").onclick = () => orbit(angle - 0.4, pitch);
$("#right").onclick = () => orbit(angle + 0.4, pitch);
canvas.onpointerdown = (e) => {
  canvas.setPointerCapture(e.pointerId);
  drag = { x: e.clientX, y: e.clientY, angle, pitch, moved: false };
};
canvas.onpointermove = (e) => {
  if (!drag) return;
  const dx = e.clientX - drag.x,
    dy = e.clientY - drag.y;
  if (Math.hypot(dx, dy) > 4) drag.moved = true;
  if (drag.moved) orbit(drag.angle - dx * 0.006, drag.pitch + dy * 0.004);
};
canvas.onpointerup = (e) => {
  if (drag && !drag.moved && !selected && camera && scene) {
    const { cx, cy, scale, angle, pitch } = camera;
    const hit = ShiftThemes.stationAt(
      theme,
      stations,
      (e.clientX - cx) / scale,
      (cy - e.clientY) / scale,
      angle,
      pitch,
    );
    if (hit) select(hit);
  }
  drag = null;
};
canvas.onpointercancel = () => {
  drag = null;
};
canvas.onwheel = (e) => {
  flight = null;
  zoom = Math.max(0.7, Math.min(2.4, zoom * Math.exp(-e.deltaY * 0.002)));
  render();
};
addEventListener("keydown", (e) => {
  if (e.key === "Escape" && !$("#studio").open) select(null);
});
addEventListener("resize", render);
canvas.addEventListener("webglcontextlost", (e) => e.preventDefault());
canvas.addEventListener("webglcontextrestored", () => {
  scene = workshop(canvas);
  previousMesh = null;
  showDeck();
});
if (!scene) $("#hint").textContent = "WebGL unavailable · Select a chat above";
reset();
