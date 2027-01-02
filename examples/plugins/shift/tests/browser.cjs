// Optional browser integration checks. Run with Playwright available on NODE_PATH.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { resolve } = require("node:path");
const { pathToFileURL } = require("node:url");
const { chromium } = require("playwright");

const web = resolve(__dirname, "../web");
const file = (path) => pathToFileURL(resolve(web, path)).href;
const host = readFileSync(resolve(__dirname, "../../../../crates/moonframe/src/web_view/host.js"), "utf8");
const frame = (page) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => done())));

async function deck(page, directory = web) {
  // Use Moonframe's page bridge with the transport captured at the IPC boundary.
  await page.addInitScript(() => {
    window.outbox = [];
    window.ipc = { postMessage: (body) => window.outbox.push(JSON.parse(body)) };
  });
  await page.route("**/moonframe.js", (route) =>
    route.fulfill({ contentType: "application/javascript", body: host.replaceAll("KEPT", "'{}'") }),
  );
  await page.goto(pathToFileURL(resolve(directory, "index.html")).href);
  const desks = ["a", "b"].map((id) => ({ id, title: id, status: "Idle", canSend: true, agent: "Agent" }));
  const publish = (data) => page.evaluate((value) => moonframe.__give(value), { desks, ...data });
  await publish({});
  return { desks, publish };
}

async function navigation(page) {
  const { desks, publish } = await deck(page);
  assert.equal(await page.locator('[data-chat="a"]').count(), 1, "Shift did not mount its first chat");
  await page.selectOption("#themes", "Lantern Grove");
  await page.mouse.move(250, 460);
  await page.mouse.down();
  await page.mouse.move(470, 350);
  await page.mouse.up();
  await frame(page);
  await page.mouse.click(570, 388);
  assert.equal(await page.textContent("h2"), "a");
  const text = "Keep this draft";
  for (const error of ["Refused", null]) {
    await page.fill("form textarea", text);
    await page.click("#send");
    const sent = await page.evaluate(() => outbox.at(-1).send);
    assert.deepEqual(sent, { action: "send", id: "a", text });
    const key = error ? "1" : "2";
    await publish({ pending: { id: "a", key } });
    await page.click("#close");
    await page.click('[data-chat="b"]');
    await publish({ result: { id: "a", key, error } });
    assert.equal(await page.textContent("#notice"), "");
    assert.equal(await page.inputValue("form textarea"), "");
    await page.click("#close");
    await page.click('[data-chat="a"]');
    assert.equal(await page.textContent("#notice"), error || "Sent as a plugin follow-up");
    assert.equal(await page.inputValue("form textarea"), error ? text : "");
    assert(await page.isEnabled("#send"));
  }
  await page.reload();
  Object.assign(desks[0], { status: "Ended", canSend: false });
  await publish({ result: { id: "a", key: "3", error: "Chat ended" } });
  await page.click('[data-chat="a"]');
  assert.equal(await page.textContent("#notice"), "Chat ended");
  assert(await page.isHidden("form"));
  console.log("Passed station picking, delivery across navigation, retry and ended chat");
}

async function studio(page) {
  await page.goto(file("studio.html"));
  const name = "a".repeat(23) + "🚀";
  await page.click("#build");
  await page.fill("#designName", name);
  await page.click("#save");
  await page.click("#build");
  await page.click("#share");
  await page.click("#export");
  await page.click("#load");
  const copy = await page.inputValue("#designName");
  assert.equal(copy, "a".repeat(23) + " copy");
  await page.click("#save");
  await page.reload();
  assert.equal(await page.inputValue("#themes"), copy);
  await page.click("#build");
  const activate = () => page.locator("#delete").evaluate((button) => button.click());
  await activate();
  await page.fill("#partName", "New part");
  await activate();
  assert(await page.isVisible("#studio"));
  assert.equal(await page.textContent("#delete"), "Confirm delete");
  await activate();
  await page.reload();
  const names = await page.locator("#themes option").allTextContents();
  assert(names.includes(name) && !names.includes(copy));
  console.log("Passed Unicode copy, save, reopening and focus-independent delete confirmation");

  await page.selectOption("#themes", "Beacon Bay");
  const canvas = page.locator("body > canvas");
  const before = await canvas.screenshot();
  await page.evaluate(
    () =>
      new Promise((resolve, reject) => {
        const canvas = document.querySelector("canvas");
        const extension = canvas.getContext("webgl").getExtension("WEBGL_lose_context");
        const timer = setTimeout(() => reject(Error("Context did not recover")), 5000);
        canvas.addEventListener(
          "webglcontextlost",
          (event) => {
            if (!event.defaultPrevented) return reject(Error("Context loss was not handled"));
            requestAnimationFrame(() => extension.restoreContext());
          },
          { once: true },
        );
        canvas.addEventListener(
          "webglcontextrestored",
          () => {
            clearTimeout(timer);
            resolve();
          },
          { once: true },
        );
        extension.loseContext();
      }),
  );
  assert.equal(await page.inputValue("#themes"), "Beacon Bay");
  assert(before.equals(await canvas.screenshot()), "Restored deck differs from the original");
  console.log("Passed WebGL loss and restoration with the active theme");
}

async function benchmark(page, directory) {
  await deck(page, directory);
  const times = await page.evaluate(() => {
    const desks = Array.from({ length: 100 }, (_, i) => ({
      id: String(i),
      title: String(i),
      agent: "Agent",
      status: "Idle",
      canSend: true,
    }));
    const samples = [];
    for (let round = 0; round < 11; round++) {
      const start = performance.now();
      for (let i = 0; i < 100; i++) {
        desks[0].title = String(i);
        moonframe.__give({ desks });
      }
      if (round) samples.push(performance.now() - start);
    }
    return samples.sort((a, b) => a - b);
  });
  console.log(directory, "median ms for 100 title updates with 100 chats", (times[4] + times[5]) / 2);
}

(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROME,
    args: ["--enable-unsafe-swiftshader"],
  });
  try {
    const errors = [];
    const page = await browser.newPage({ viewport: { width: 1050, height: 720 }, reducedMotion: "reduce" });
    page.setDefaultTimeout(8000);
    page.on("pageerror", (error) => errors.push(error.message));
    if (process.argv[2] === "--bench") {
      await benchmark(page, resolve(process.argv[3] || web));
    } else {
      // The WebKit bundled with macOS 13.0 predates this String method.
      await page.addInitScript(() => {
        delete String.prototype.isWellFormed;
      });
      await navigation(page);
      await studio(page);
      await page.goto(file("../tests/labels.html"));
      assert.equal(await page.textContent("output"), "Passed");
      await page.keyboard.press("Enter");
      assert.equal(await page.textContent("output"), "Moonwalk");
      console.log("Passed keyboard focus and activation after label changes");
    }
    assert.deepEqual(errors, []);
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
