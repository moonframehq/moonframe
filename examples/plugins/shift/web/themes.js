// All presets use the same data format as imported designs. Geometry is local
// to one chat. Only the light color and the visible parts depend on its state.
const ShiftThemes = (() => {
  const lights = {
    "New reply": "#91dfff",
    Working: "#69ffca",
    Starting: "#69ffca",
    Idle: "#ffdb9a",
    Permission: "#ffa770",
    "Needs you": "#ffa770",
    Failed: "#ff8688",
    Ended: "#a9b0c5",
  };
  const limit = 128;
  const hex = (value) => typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value);
  const between = (value, low, high) => Number.isFinite(value) && value >= low && value <= high;
  const validList = (value, length, test) =>
    Array.isArray(value) && value.length === length && value.every(test);
  // With /u, a valid surrogate pair is one code point outside the surrogate range.
  const validName = (name) =>
    typeof name === "string" && name.length <= 32 && !!name.trim() && !/[\x00-\x1f\ud800-\udfff]/u.test(name);
  function copyName(name, catalog) {
    // Leave room for " copy 16" without splitting a UTF-16 pair.
    let prefix = "";
    for (const character of name) {
      if (prefix.length + character.length > 24) break;
      prefix += character;
    }
    const stem = prefix + " copy";
    let candidate = stem;
    for (let i = 2; catalog.has(candidate); i++) candidate = stem + " " + i;
    return candidate;
  }
  function validate(theme) {
    if (theme?.version !== 1) throw Error("Expected a Shift design with version 1.");
    if (!validName(theme.name)) throw Error("Give your theme a name of 1–32 characters.");
    if (!validList(theme.sky, 3, hex) || !validList(theme.paint, 3, hex))
      throw Error("Sky and paint each need three #rrggbb colors.");
    if (!Array.isArray(theme.parts) || !theme.parts.length || theme.parts.length > limit)
      throw Error(`A station needs 1–${limit} parts.`);
    const parts = theme.parts.map((part, i) => {
      if (
        !validList(part?.at, 3, (n) => between(n, -3, 3)) ||
        !validList(part.size, 3, (n) => between(n, 0.01, 4)) ||
        !between(part.bevel, 0, 1) ||
        !(hex(part.color) || ["light", "paint"].includes(part.color)) ||
        !(
          part.when === "Always" ||
          part.when === "Active" ||
          (typeof part.when === "string" && Object.hasOwn(lights, part.when))
        ) ||
        !validName(part.label)
      )
        throw Error(`Check part ${i + 1} for its label, dimensions, color and status.`);
      return {
        label: part.label,
        at: [...part.at],
        size: [...part.size],
        color: part.color,
        bevel: part.bevel,
        when: part.when,
      };
    });
    return { version: 1, name: theme.name.trim(), sky: [...theme.sky], paint: [...theme.paint], parts };
  }
  function parse(text) {
    if (text.length > 65536) throw Error("Keep your design under 64 KiB.");
    return validate(JSON.parse(text));
  }
  function build(name, sky, paint, draw) {
    const parts = [];
    function box(label, x, y, z, w, h, d, color, bevel = 0, when = "Always") {
      parts.push({ label, at: [x, y, z], size: [w, h, d], color, bevel, when });
    }
    draw(box);
    return validate({ version: 1, name, sky, paint, parts });
  }
  function background(theme) {
    const [top, mid, base] = theme.sky;
    return `radial-gradient(ellipse at 30% 120%,${base}90,transparent 70%),linear-gradient(${top},${mid} 65%,${base})`;
  }
  const visible = (part, status) =>
    part.when === "Always" || part.when === status || (part.when === "Active" && status !== "Ended");
  // Intersect the orthographic viewing ray with each visible beveled box.
  // For a chamfer the two diagonal slabs cut the four corners off XY.
  function intersect(theme, status, x, y, yaw, pitch, origin) {
    const c = Math.cos(yaw),
      s = Math.sin(yaw),
      p = Math.sin(pitch),
      q = Math.cos(pitch);
    const eye = [s * q, p, c * q];
    const point = [c * x - s * p * y - origin, q * y, -s * x - c * p * y];
    let nearest = -Infinity,
      hit = -1;
    for (const [index, part] of theme.parts.entries()) {
      if (!visible(part, status)) continue;
      const [dx, dy, dz] = point.map((v, i) => v - part.at[i]);
      const [a, b, d] = part.size.map((v) => v / 2);
      const [u, v, w] = eye;
      const cut = a + b - Math.min(a, b, d, part.bevel);
      let front = Infinity,
        back = -Infinity;
      for (const [offset, speed, span] of [
        [dx, u, a],
        [dy, v, b],
        [dz, w, d],
        [dx + dy, u + v, cut],
        [dx - dy, u - v, cut],
      ]) {
        if (Math.abs(speed) < 1e-8) {
          if (Math.abs(offset) > span) {
            front = -Infinity;
            break;
          }
          continue;
        }
        const middle = -offset / speed,
          extent = span / Math.abs(speed);
        front = Math.min(front, middle + extent);
        back = Math.max(back, middle - extent);
      }
      if (front >= back && front > nearest) {
        nearest = front;
        hit = index;
      }
    }
    return { index: hit, depth: nearest };
  }
  function pick(theme, status, x, y, yaw, pitch) {
    return intersect(theme, status, x, y, yaw, pitch, 0).index;
  }
  function stationAt(theme, stations, x, y, yaw, pitch) {
    // All rays start on the same camera plane, so depth compares across stations.
    let nearest = -Infinity;
    let selected = null;
    for (const station of stations) {
      const { depth } = intersect(theme, station.status, x, y, yaw, pitch, station.x);
      if (depth <= nearest) continue;
      nearest = depth;
      selected = station;
    }
    return selected;
  }
  function draw(theme, index, status, box) {
    for (const part of theme.parts) {
      if (!visible(part, status)) continue;
      const color =
        part.color === "light"
          ? lights[status]
          : part.color === "paint"
            ? theme.paint[index % 3]
            : part.color;
      box(...part.at, ...part.size, parseInt(color.slice(1), 16), part.bevel);
    }
  }
  return { lights, limit, validate, parse, build, background, draw, pick, stationAt, copyName };
})();
if (typeof module !== "undefined") module.exports = ShiftThemes;
