// Runs every window of the live Simple, and uses every control in it:
//   node website/tools/simple/test.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const live = new URL("../../site/simple/live/", import.meta.url);
const { default: createLuau } = await import(new URL("luau.js", live));
const { start } = await import(new URL("worker.js", live));
const draw = start(await createLuau(), readFileSync(new URL("windows.txt", live), "utf8"));
const { scenes, icons } = JSON.parse(readFileSync(new URL("scenes.json", live)));

const nodes = (tree, found = []) => (found.push(tree), (tree.c || []).forEach(child => typeof child === "object" && nodes(child, found)), found);
const texts = drawn => nodes(drawn.tree).map(node => node.text).filter(Boolean);
const said = (drawn, text) => assert(texts(drawn).some(found => found.includes(text)), `no "${text}" in ${texts(drawn)}`);
const send = message => draw({ send: message });

let controls = 0, slowest = 0;
for (const { id, steps } of scenes) {
  for (let step = 1; step <= steps.length; step++) {
    const drawn = draw({ open: id, step, fresh: step === 1 });
    assert(drawn.tab.title && drawn.styles);
    for (const node of nodes(drawn.tree)) {
      if (node.type === "icon") assert(icons[node.name], `no icon ${node.name}`);
      const message = node.msg ?? (node.pointer && { ...node.pointer, value: node.range.max, phase: "move" })
        ?? (node.accept && { ...node.accept, phase: "drop", carry: { task: "van" }, y: 0 }) ?? (node.change && { ...node.change, value: "Hi" });
      if (message === undefined) continue;
      const from = performance.now();
      assert(send(message).tree);
      slowest = Math.max(slowest, performance.now() - from);
      controls++;
    }
  }
}

// What a visitor changed stays when a later message changes the window.
draw({ open: "run", step: 1, fresh: true });
assert.equal(nodes(send({ week: 4 }).tree).filter(node => node.text === "Week 4").length, 1);
send({ tick: "8-race" });
assert(nodes(draw({ open: "run", step: 2 }).tree).some(node => node.msg?.tick === "8-race" && node.c.some(child => child.name === "check")));
said(draw({ open: "run", step: 3 }), "Race day");
draw({ open: "move", step: 1, fresh: true });
said(send({ drop: "done", phase: "drop", carry: { task: "van" } }), "3 of 9 done");
said(draw({ open: "move", step: 2 }), "3 of 9 done");
draw({ open: "verbs", step: 1, fresh: true });
said(send({ pick: "tuve" }), "1 right");
const before = texts(draw({ open: "offers", step: 1, fresh: true })).filter(text => /^\d+%$/.test(text));
const after = texts(send({ weigh: "time", value: 0 })).filter(text => /^\d+%$/.test(text));
assert.notDeepEqual(before, after);
console.log(`${scenes.length} windows, ${controls} controls used, slowest ${slowest.toFixed(1)} ms; offers ${before} then ${after}`);
