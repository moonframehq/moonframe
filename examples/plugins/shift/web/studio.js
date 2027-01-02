// The editor runs on designs alone. It receives no sessions or chat actions.
/** @param {{kept: {theme?: string, designs?: object[]}, keep: (values: object) => void}} host
 * keep updates the local snapshot synchronously. Simple saves asynchronously,
 * while the standalone adapter reports storage failures in its footer.
 */
function themeStudio(host, presets, change) {
  const $ = (selector) => document.querySelector(selector);
  const picker = $("#themes");
  const catalog = new Map(presets.map((theme) => [theme.name, theme]));
  const builtIn = (name) => presets.some((theme) => theme.name === name);
  const maxCustom = 16;
  const saved = host.kept.designs;
  if (Array.isArray(saved))
    for (const item of saved.slice(0, maxCustom)) {
      try {
        const theme = ShiftThemes.validate(item);
        if (!builtIn(theme.name)) catalog.set(theme.name, theme);
      } catch {
        /* A broken saved design must not hide the others. */
      }
    }
  function choose(name, persist = true) {
    picker.replaceChildren(...Array.from(catalog.keys(), (key) => new Option(key, key)));
    picker.value = catalog.has(name) ? name : presets[0].name;
    const theme = catalog.get(picker.value);
    document.body.style.background = ShiftThemes.background(theme);
    if (persist) host.keep({ theme: theme.name });
    change(theme);
  }
  function store(name) {
    const designs = Array.from(catalog.values()).filter((t) => !builtIn(t.name));
    host.keep({ designs, theme: name });
    choose(name, false);
  }
  picker.onchange = () => choose(picker.value);
  const modal = document.createElement("dialog");
  modal.id = "studio";
  modal.setAttribute("aria-label", "Theme studio");
  modal.innerHTML = `
    <div class="preview">
      <div class="bar"><strong>Theme studio</strong><select aria-label="Preview state" id="simulate"></select></div>
      <canvas aria-label="Sample station. Drag to rotate."></canvas>
      <div class="bar"><small id="previewHint">Click a part · Drag to orbit</small><button id="resetCamera">Reset</button></div>
    </div>
    <div class="controls">
      <div class="bar"><strong>Design</strong><button id="blank">Start blank</button><button id="cancel">Cancel</button></div>
      <div class="fields">
        <input id="designName" maxlength="32" aria-label="Theme name" placeholder="Theme name">
        <div class="swatches"></div>
        <div class="bar"><strong>Parts</strong><button id="addPart">＋ Add</button><button id="duplicate">Duplicate</button><button id="removePart">Remove</button></div>
        <select aria-label="Selected part" id="part"></select>
        <input id="partName" maxlength="32" aria-label="Part name" placeholder="Part name">
        <div id="properties"></div>
        <div class="bar"><label for="material">Color</label>
          <select id="material"><option value="paint">Station paint</option><option value="light">Status light</option><option value="fixed">Custom</option></select>
          <input type="color" aria-label="Custom color" id="fixed">
        </div>
        <div class="bar"><label for="when">Visible</label><select id="when"></select></div>
        <details><summary>Import or share JSON</summary>
          <textarea id="json" spellcheck="false" aria-label="Design JSON" placeholder="Paste a theme here" rows="5"></textarea>
          <div class="bar"><button id="load">Preview JSON</button><button id="export">Select JSON to copy</button></div>
        </details>
      </div>
      <div role="status" id="studioError"></div>
      <div class="bar"><button id="share">Share / Import</button><button id="delete">Delete theme</button><button id="save">Save theme</button></div>
    </div>`;
  document.body.append(modal);
  const field = (selector) => modal.querySelector(selector);
  const states = Object.keys(ShiftThemes.lights);
  field("#when").replaceChildren(...["Always", "Active", ...states].map((value) => new Option(value, value)));
  field("#simulate").replaceChildren(...states.map((value) => new Option(value, value)));
  field("#simulate").value = "Working";
  const preview = field("canvas");
  let renderer, draft, editing, index, yaw, pitch, dragging, frame;
  const error = (message) => (field("#studioError").textContent = message);
  let meshDirty = false;
  function redraw() {
    if (frame || !modal.open) return;
    frame = requestAnimationFrame(() => {
      frame = null;
      if (!modal.open) return;
      if (meshDirty) {
        renderer?.deck([{ x: 0, status: field("#simulate").value }], draft);
        meshDirty = false;
      }
      const w = preview.clientWidth,
        h = preview.clientHeight;
      renderer?.draw(yaw, pitch, Math.min(w, h) / 5.6, w * 0.5, h * 0.64);
    });
  }
  function sky() {
    field(".preview").style.background = ShiftThemes.background(draft);
  }
  function refresh() {
    meshDirty = true;
    redraw();
  }
  function reset() {
    yaw = 0.34;
    pitch = 0.35;
    redraw();
  }
  new ResizeObserver(redraw).observe(preview);
  preview.onpointerdown = (e) => {
    preview.setPointerCapture(e.pointerId);
    dragging = { x: e.clientX, y: e.clientY, yaw, pitch };
  };
  preview.onpointermove = (e) => {
    if (!dragging) return;
    yaw = dragging.yaw - (e.clientX - dragging.x) * 0.01;
    pitch = Math.max(-0.5, Math.min(1.3, dragging.pitch + (e.clientY - dragging.y) * 0.008));
    redraw();
  };
  preview.onpointerup = (e) => {
    if (!dragging || Math.hypot(e.clientX - dragging.x, e.clientY - dragging.y) > 4) return;
    const rect = preview.getBoundingClientRect();
    const scale = Math.min(rect.width, rect.height) / 5.6;
    const x = (e.clientX - rect.left - rect.width * 0.5) / scale;
    const y = (rect.height * 0.64 - e.clientY + rect.top) / scale;
    const hit = ShiftThemes.pick(draft, field("#simulate").value, x, y, yaw, pitch);
    if (hit < 0) return;
    editPart(hit);
    field("#part").scrollIntoView({ block: "nearest" });
    field("#part").focus();
  };
  preview.onlostpointercapture = () => {
    dragging = null;
  };
  preview.addEventListener("webglcontextlost", (e) => e.preventDefault());
  preview.addEventListener("webglcontextrestored", () => {
    renderer = workshop(preview);
    refresh();
  });
  field("#resetCamera").onclick = reset;
  field("#simulate").onchange = refresh;
  const swatches = [];
  for (const key of ["sky", "paint"]) {
    const group = document.createElement("div");
    group.textContent = key === "sky" ? "Sky" : "Station paint";
    for (let i = 0; i < 3; i++) {
      const color = document.createElement("input");
      color.type = "color";
      color.setAttribute("aria-label", key + " " + (i + 1));
      color.oninput = () => {
        draft[key][i] = color.value;
        if (key === "sky") sky();
        else refresh();
      };
      swatches.push(() => (color.value = draft[key][i]));
      group.append(color);
    }
    field(".swatches").append(group);
  }
  const part = () => draft.parts[index];
  const sliders = [];
  for (const [key, labels, min, max] of [
    ["at", ["X", "Y", "Z"], -3, 3],
    ["size", ["Width", "Height", "Depth"], 0.01, 4],
    ["bevel", ["Bevel"], 0, 1],
  ]) {
    for (const [axis, label] of labels.entries()) {
      const row = document.createElement("label");
      row.innerHTML = `<span>${label}</span><input type="range" min="${min}" max="${max}" step=".01"><output></output>`;
      const slider = row.querySelector("input"),
        out = row.querySelector("output");
      slider.oninput = () => {
        const value = slider.valueAsNumber;
        if (key === "bevel") part().bevel = value;
        else part()[key][axis] = value;
        out.value = value.toFixed(2);
        refresh();
      };
      sliders.push(() => {
        const value = key === "bevel" ? part().bevel : part()[key][axis];
        slider.value = value;
        out.value = value.toFixed(2);
      });
      field("#properties").append(row);
    }
  }
  function editPart(i) {
    index = i;
    const picker = field("#part");
    if (states.includes(part().when)) field("#simulate").value = part().when;
    if (part().when === "Active" && field("#simulate").value === "Ended") field("#simulate").value = "Idle";
    picker.replaceChildren(...draft.parts.map((p, n) => new Option(`${n + 1} · ${p.label}`, n)));
    picker.selectedIndex = i;
    field("#partName").value = part().label;
    field("#when").value = part().when;
    const fixed = part().color.startsWith("#");
    field("#material").value = fixed ? "fixed" : part().color;
    field("#fixed").hidden = !fixed;
    field("#fixed").value = fixed ? part().color : "#f9dd9e";
    field("#removePart").disabled = draft.parts.length === 1;
    field("#addPart").disabled = field("#duplicate").disabled = draft.parts.length >= ShiftThemes.limit;
    for (const update of sliders) update();
    refresh();
  }
  field("#part").onchange = (e) => editPart(e.target.selectedIndex);
  field("#partName").oninput = (e) => {
    part().label = e.target.value;
    field("#part").selectedOptions[0].textContent = `${index + 1} · ${part().label}`;
  };
  field("#when").onchange = (e) => {
    part().when = e.target.value;
    editPart(index);
  };
  field("#fixed").oninput = (e) => {
    part().color = e.target.value;
    refresh();
  };
  field("#material").onchange = (e) => {
    const fixed = e.target.value === "fixed";
    field("#fixed").hidden = !fixed;
    part().color = fixed ? field("#fixed").value : e.target.value;
    refresh();
  };
  function append(block) {
    draft.parts.push(block);
    editPart(draft.parts.length - 1);
  }
  field("#addPart").onclick = () =>
    append({
      label: "Block",
      at: [0, 1.2, 1.2],
      size: [0.6, 0.6, 0.6],
      color: "paint",
      bevel: 0.04,
      when: "Always",
    });
  field("#duplicate").onclick = () => {
    const copy = structuredClone(part());
    copy.at[1] = Math.min(3, copy.at[1] + 0.25);
    append(copy);
  };
  field("#removePart").onclick = () => {
    draft.parts.splice(index, 1);
    editPart(Math.max(0, index - 1));
  };
  function edit(theme, original = null) {
    editing = original;
    draft = structuredClone(theme);
    field("details").open = false;
    field(".fields").scrollTop = 0;
    if (!editing && catalog.has(draft.name)) draft.name = ShiftThemes.copyName(draft.name, catalog);
    sky();
    field("#designName").value = draft.name;
    field("#json").value = "";
    field("#delete").hidden = !editing;
    disarm();
    error("");
    for (const update of swatches) update();
    editPart(0);
    reset();
  }
  field("#designName").oninput = (e) => {
    draft.name = e.target.value;
  };
  field("#blank").onclick = () =>
    edit(
      ShiftThemes.build("My world", draft.sky, draft.paint, (box) => {
        box("Platform", 0, -0.16, 0, 3, 0.32, 3, "paint", 0.1);
        box("Signal", 0, 0.6, 0, 0.7, 1.2, 0.7, "light", 0.12);
      }),
    );
  field("#share").onclick = () => {
    field("details").open = true;
    field("#json").focus();
    field("details").scrollIntoView({ block: "nearest" });
  };
  field("#export").onclick = () => {
    try {
      field("#json").value = JSON.stringify(ShiftThemes.validate(draft));
      field("#json").focus();
      field("#json").select();
      error("Use ⌘C or Ctrl+C to copy the selected design.");
    } catch (e) {
      error(e.message);
    }
  };
  field("#load").onclick = () => {
    try {
      edit(ShiftThemes.parse(field("#json").value));
    } catch (e) {
      error(e.message);
    }
  };
  const remove = field("#delete");
  let confirming = false;
  function disarm() {
    confirming = false;
    remove.textContent = "Delete";
  }
  // A pointer click need not focus a button in WebKit.
  for (const event of ["pointerdown", "focusin", "input", "change", "click"]) {
    modal.addEventListener(
      event,
      (e) => {
        if (confirming && e.target !== remove) disarm();
      },
      true,
    );
  }
  remove.onblur = disarm;
  remove.onclick = () => {
    if (!editing) return;
    if (!confirming) {
      confirming = true;
      remove.textContent = "Confirm delete";
      return;
    }
    catalog.delete(editing);
    store(presets[0].name);
    modal.close();
  };
  field("#save").onclick = () => {
    try {
      const theme = ShiftThemes.validate(draft);
      if (theme.name !== editing && catalog.has(theme.name))
        throw Error("That name is taken. Try a different name.");
      if (!editing && catalog.size >= presets.length + maxCustom)
        throw Error("Delete a saved theme first. You can keep 16.");
      if (editing) catalog.delete(editing);
      catalog.set(theme.name, theme);
      store(theme.name);
      modal.close();
    } catch (e) {
      error(e.message);
    }
  };
  field("#cancel").onclick = () => modal.close();
  $("#build").onclick = () => {
    modal.showModal();
    renderer ??= workshop(preview);
    if (!renderer) field("#previewHint").textContent = "WebGL unavailable";
    edit(catalog.get(picker.value), builtIn(picker.value) ? null : picker.value);
  };
  choose(host.kept.theme, false);
}
