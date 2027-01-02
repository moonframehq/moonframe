const test = require("node:test");
const assert = require("node:assert/strict");
const themes = require("../web/themes.js");
global.ShiftThemes = themes;
const presets = require("../web/presets.js");

test("every shipped design round-trips and renders across all stations and states", () => {
  const names = new Set();
  for (const preset of presets) {
    assert(!names.has(preset.name));
    names.add(preset.name);
    const theme = themes.parse(JSON.stringify(preset));
    assert.deepEqual(theme, preset);
    for (const [status, light] of Object.entries(themes.lights)) {
      for (const [index, color] of theme.paint.entries()) {
        const colors = new Set();
        themes.draw(theme, index, status, (...args) => {
          assert(args.every(Number.isFinite));
          colors.add(args[6]);
        });
        assert(colors.has(parseInt(color.slice(1), 16)));
        assert(colors.has(parseInt(light.slice(1), 16)));
      }
    }
  }
  for (const name of ["Orbit", "Lantern Grove", "Beacon Bay"]) assert(names.has(name));
});

test("invalid edits cannot inject CSS, invalid geometry or unbounded meshes", () => {
  const [base] = presets;
  const invalid = [
    { sky: ["#005599", "#00ff00", "url(https://example.org)"] },
    { paint: [] },
    { name: " " },
    { version: 2 },
    { parts: [] },
    { parts: Array(themes.limit + 1).fill(base.parts[0]) },
  ];
  for (const change of [
    { color: "javascript:alert(1)" },
    { size: [1, 0, 2] },
    { at: [0, 0, 4] },
    { when: "constructor" },
    { bevel: Infinity },
  ])
    invalid.push({ parts: [{ ...base.parts[0], ...change }] });
  for (const change of invalid) assert.throws(() => themes.validate({ ...base, ...change }));
  assert.throws(() => themes.parse(" ".repeat(65537)));
  assert.throws(() => themes.parse("{"));
  const clean = themes.validate({
    ...base,
    answer: "private",
    parts: base.parts.map((p) => ({ ...p, onclick: "no" })),
  });
  assert.deepEqual(clean, base);
  clean.parts[0].at[0] = 9;
  assert.notEqual(base.parts[0].at[0], 9);
});

test("picking follows the camera, occlusion, chamfers and visible status", () => {
  const theme = themes.build("Example", presets[0].sky, presets[0].paint, (box) => {
    box("Behind", 0, 0, -1, 1, 1, 1, "paint", 0.2);
    box("Front", 0, 0, 1, 1, 1, 1, "light", 0.2, "Working");
  });
  assert.equal(themes.pick(theme, "Working", 0, 0, 0, 0), 1);
  assert.equal(themes.pick(theme, "Idle", 0, 0, 0, 0), 0);
  assert.equal(themes.pick(theme, "Working", 0, 0, Math.PI, 0), 0);
  assert.equal(themes.pick(theme, "Working", 0.48, 0.48, 0, 0), -1);
  assert.equal(
    themes.pick(theme, "Working", -0.5, -Math.sin(0.3) * Math.cos(Math.PI / 6), Math.PI / 6, 0.3),
    1,
  );
});

test("deck selection hits the foreground part, including geometry beyond a station center", () => {
  const left = { x: -1.8, status: "Working" };
  const right = { x: 1.8, status: "Idle" };
  const stations = [left, right];
  function hit(theme, name, station, yaw, pitch) {
    const part = theme.parts.find((part) => part.label === name);
    const [dx, y, z] = part.at;
    const x = station.x + dx;
    const horizontal = x * Math.cos(yaw) - z * Math.sin(yaw);
    const vertical = y * Math.cos(pitch) - (x * Math.sin(yaw) + z * Math.cos(yaw)) * Math.sin(pitch);
    return themes.stationAt(theme, stations, horizontal, vertical, yaw, pitch);
  }
  const grove = presets.find((theme) => theme.name === "Lantern Grove");
  const bay = presets.find((theme) => theme.name === "Beacon Bay");
  assert.equal(hit(grove, "Lantern", left, -1, 0.05), left);
  assert.equal(hit(bay, "Boat", right, 0.32, 0.43), right);
  assert.equal(themes.stationAt(grove, stations, 0, 8, 0, 0), null);

  const custom = themes.build("Overlapping", grove.sky, grove.paint, (box) => {
    box("Offset", 3, 1, 1, 1, 1, 1, "light", 0, "Working");
    box("Behind", -0.6, 1, -1, 1, 1, 1, "paint");
  });
  assert.equal(hit(custom, "Offset", left, 0, 0), left);
  assert.equal(themes.stationAt(custom, [right, left], 1.2, 1, 0, 0), left);
  left.status = "Ended";
  assert.equal(hit(custom, "Behind", right, 0, 0), right);
});

test("copy names and imported part labels stay valid Unicode within the input limit", () => {
  const [base] = presets;
  const name = "a".repeat(23) + "🚀";
  const catalog = new Set([name]);
  for (let i = 1; i < 16; i++) {
    const copy = themes.copyName(name, catalog);
    assert(copy.length <= 32 && !catalog.has(copy));
    assert.equal(copy, "a".repeat(23) + " copy" + (i === 1 ? "" : " " + i));
    assert.equal(themes.parse(JSON.stringify({ ...base, name: copy })).name, copy);
    catalog.add(copy);
  }
  assert.equal(themes.copyName("🚀".repeat(16), catalog), "🚀".repeat(12) + " copy");
  const label = "a".repeat(30) + "🚀";
  const valid = { ...base, name: label, parts: [{ ...base.parts[0], label }] };
  assert.deepEqual(themes.parse(JSON.stringify(valid)), valid);
  for (const invalid of ["\ud83d", "a\ude80", "🚀\ud83d", "\ude80🚀", "a\nb"]) {
    assert.throws(() => themes.parse(JSON.stringify({ ...base, name: invalid })));
    assert.throws(() => themes.validate({ ...base, parts: [{ ...base.parts[0], label: invalid }] }));
  }
});
