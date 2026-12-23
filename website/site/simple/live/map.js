// `ui.map` for the page: one picture of the coast from San Francisco to San
// Simeon, made of OpenStreetMap's tiles, and Highway 1 along it with its
// driving times, so a visitor's browser asks no other server for anything.

const base = new URL("trip/", import.meta.url);
const road = fetch(new URL("road.json", base)).then(reply => reply.json());

export function map(send) {
  const el = document.createElement("div"), sea = document.createElement("div"), pins = document.createElement("div"), tools = document.createElement("div"), credit = document.createElement("a");
  const picture = new Image(), lines = document.createElementNS("http://www.w3.org/2000/svg", "svg"), path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  sea.className = "map-sea"; pins.className = "map-pins"; tools.className = "map-tools"; credit.className = "map-credit";
  credit.textContent = "© OpenStreetMap contributors"; credit.href = "https://www.openstreetmap.org/copyright"; credit.target = "_blank"; credit.rel = "noopener";
  picture.src = new URL("map.webp", base); picture.alt = ""; picture.draggable = false;
  lines.append(path); sea.append(picture); el.append(sea, lines, pins, tools, credit);
  let data, node, at, framed = "", told = "", size = "";

  const spot = (lat, lon) => {
    const sin = Math.sin(lat * Math.PI / 180), world = 256 * 2 ** data.zoom;
    return [(lon + 180) / 360 * world - data.left, (.5 - Math.log((1 + sin) / (1 - sin)) / 4 / Math.PI) * world - data.top];
  };
  // Where a stop is along the road.
  const near = (lat, lon) => {
    let best = 0, least = Infinity;
    data.road.forEach(([a, b], index) => { const far = (a - lat) ** 2 + ((b - lon) * .8) ** 2; if (far < least) [best, least] = [index, far]; });
    return best;
  };

  function place(glide) {
    if (!at) return;
    const { x, y, scale } = at, { clientWidth: width, clientHeight: height } = el, left = width / 2 - x * scale, top = height / 2 - y * scale;
    el.classList.toggle("map-glide", Boolean(glide));
    sea.style.transform = `translate(${left}px,${top}px) scale(${scale})`;
    path.style.transform = sea.style.transform;
    for (const pin of pins.children) pin.style.transform = `translate(${left + pin.spot[0] * scale}px,${top + pin.spot[1] * scale}px)`;
  }
  // Everything in view, clear of the list that floats at the left.
  function frame(glide) {
    const { clientWidth: width, clientHeight: height } = el;
    if (!width || !height || !node.pins?.length) return;
    const spots = node.pins.map(pin => spot(pin.lat, pin.lon)), xs = spots.map(([x]) => x), ys = spots.map(([, y]) => y);
    const side = width > 640 ? 330 : 0, edge = width > 640 ? 110 : 44, foot = width > 640 ? 0 : 26, room = [width - side - edge, height - edge - foot];
    const scale = Math.max(.18, Math.min(1.2, room[0] / Math.max(1, Math.max(...xs) - Math.min(...xs)), room[1] / Math.max(1, Math.max(...ys) - Math.min(...ys))));
    at = { scale, x: (Math.max(...xs) + Math.min(...xs)) / 2 - side / 2 / scale, y: (Math.max(...ys) + Math.min(...ys)) / 2 + foot / 2 / scale };
    place(glide);
  }
  function zoom(by, x = el.clientWidth / 2, y = el.clientHeight / 2) {
    const scale = Math.max(.18, Math.min(2.5, at.scale * by)), dx = x - el.clientWidth / 2, dy = y - el.clientHeight / 2;
    at = { scale, x: at.x + dx / at.scale - dx / scale, y: at.y + dy / at.scale - dy / scale };
    place(Math.abs(by - 1) > .2);
  }
  for (const [sign, name, by] of [["+", "Zoom in", 1.5], ["−", "Zoom out", 1 / 1.5]]) {
    const button = document.createElement("button");
    button.type = "button"; button.textContent = sign; button.ariaLabel = button.title = name;
    button.onclick = () => zoom(by);
    tools.append(button);
  }
  el.addEventListener("pointerdown", event => {
    if (event.button || event.pointerType === "touch" && !event.isPrimary || event.target.closest("button, a, .map-pin") || !at) return;
    const from = { x: event.clientX, y: event.clientY, at };
    const move = event => { at = { ...from.at, x: from.at.x - (event.clientX - from.x) / at.scale, y: from.at.y - (event.clientY - from.y) / at.scale }; place(); };
    const up = () => { removeEventListener("pointermove", move); removeEventListener("pointerup", up); removeEventListener("pointercancel", up); el.classList.remove("map-held"); };
    addEventListener("pointermove", move); addEventListener("pointerup", up); addEventListener("pointercancel", up);
    el.classList.add("map-held");
    event.preventDefault();
  });
  // A pinch, or the wheel with Control: the wheel alone still scrolls the page.
  el.addEventListener("wheel", event => { if (!event.ctrlKey || !at) return; event.preventDefault(); const box = el.getBoundingClientRect(); zoom(Math.exp(-event.deltaY / 120), event.clientX - box.left, event.clientY - box.top); }, { passive: false });
  el.addEventListener("dblclick", event => { if (!at || event.target.closest("button")) return; const box = el.getBoundingClientRect(); zoom(1.6, event.clientX - box.left, event.clientY - box.top); });
  new ResizeObserver(() => { const now = el.clientWidth + "x" + el.clientHeight; if (data && now !== size) { size = now; frame(); } }).observe(el);

  function draw() {
    const stops = node.pins ?? [];
    while (pins.children.length > stops.length) pins.lastChild.remove();
    stops.forEach((stop, index) => {
      const pin = pins.children[index] ?? pins.appendChild(document.createElement("button"));
      pin.type = "button";
      pin.className = "map-pin" + (stop.selected ? " is-selected" : "");
      pin.textContent = stop.label ?? "";
      pin.ariaLabel = "Stop " + stop.label;
      pin.spot = spot(stop.lat, stop.lon);
      pin.onclick = () => send(stop.msg);
    });
    const legs = (node.routes ?? []).map(({ via: [a, b, c, d] }) => {
      const from = near(a, b), to = near(c, d), part = data.road.slice(Math.min(from, to), Math.max(from, to) + 1);
      return { seconds: Math.abs(data.road[to][2] - data.road[from][2]), points: [[a, b], ...(from > to ? part.reverse() : part), [c, d]] };
    });
    path.setAttribute("d", legs.map(({ points }) => "M" + points.map(([lat, lon]) => spot(lat, lon).map(value => value.toFixed(1)).join()).join("L")).join(""));
    const stopped = JSON.stringify(stops.map(({ lat, lon }) => [lat, lon]));
    if (stopped !== framed) { const first = !framed; framed = stopped; frame(!first); } else place();
    if (stopped !== told) { told = stopped; legs.forEach(({ seconds }, index) => send({ ...node.routed, route: index + 1, seconds })); }
  }
  el.update = async now => { node = now; data ??= await road; if (node === now && el.isConnected) draw(); };
  return el;
}
