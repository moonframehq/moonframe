// Run with Node and Playwright. CHROMIUM may point to a local executable.
const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const host = fs.readFileSync(path.join(__dirname,
  "../../../../crates/moonframe-mcp-servers/src/apps/host.html"), "utf8");
const input = { start: 7 };
function packet() {
  const requests = [
    ["initialize", { protocolVersion: "2025-06-18" }],
    ["tools/list", {}],
    ["tools/call", { name: "show_counter", arguments: input }],
    ["resources/read", { uri: "ui://counter/main.html" }],
  ].map(([method, params], id) => JSON.stringify({ jsonrpc: "2.0", method, id, params }));
  const replies = execFileSync("python3", [path.join(__dirname, "counter.py")],
    { input: requests.join("\n") + "\n", encoding: "utf8" });
  const [, list, result, read] = replies.trim().split("\n").map(line => JSON.parse(line).result);
  const [resource] = read.contents;
  assert.equal(resource.uri, list.tools[0]._meta.ui.resourceUri);
  return { html: resource.text, input, result };
}

async function run() {
  const browser = await chromium.launch({ executablePath: process.env.CHROMIUM });
  try {
    const page = await browser.newPage();
    page.setDefaultTimeout(5000);
    await page.addInitScript({path: path.join(__dirname,
      "../../../../crates/moonframe/src/web_view/mcp_app.js")});
    const external = [];
    await page.route("**/*", route => {
      external.push(route.request().url());
      return route.abort();
    });
    const html = process.argv[2] ? fs.readFileSync(process.argv[2], "utf8") :
      host.replace("__MCP_PACKET__", () => JSON.stringify(packet()).replaceAll("<", "\\u003c"));
    await page.setContent(html);
    const view = page.frameLocator("iframe");
    await view.getByRole("button", { name: "+" }).click({ timeout: 3000 });
    assert.equal(await view.locator("output").textContent(), "8");
    const child = page.frames().find(f => f.url() === "about:srcdoc");
    assert(child);
    assert.equal(await child.evaluate(() => window.origin), "null");
    assert.equal(await child.evaluate(() => window.ipc), undefined);
    assert.equal(await child.evaluate(() => window.RTCPeerConnection), undefined);
    for (const expr of ["parent.document", "localStorage", "document.cookie"]) {
      await assert.rejects(child.evaluate(expr), /SecurityError|Blocked a frame/);
    }
    // A child of the app also has a null origin. A matching origin alone
    // must not let it request anything from the host.
    assert.equal(await child.evaluate(async () => {
      const nested = document.createElement("iframe");
      nested.srcdoc = '<script>onmessage = () => parent.postMessage("answered","*");top.postMessage({jsonrpc:"2.0",id:4,method:"ping"},"*");parent.postMessage("sent","*")</script>';
      const heard = new Promise((resolve, reject) => {
        setTimeout(() => reject(Error("Missing nested-frame probe")), 2000);
        addEventListener("message", event => {
          if (event.source === parent && event.data?.id === 4) resolve(true);
          if (event.source !== nested.contentWindow) return;
          if (event.data === "answered") resolve(true);
          if (event.data === "sent") setTimeout(() => resolve(false), 100);
        });
      });
      document.body.append(nested);
      return heard;
    }), false);
    for (const method of ["tools/call", "resources/read", "ui/open-link", "ui/message", "ui/initialize"]) {
      assert.equal(await child.evaluate(name => new Promise((resolve, reject) => {
        setTimeout(() => reject(Error("Missing RPC reply")), 2000);
        const id = "blocked-" + name;
        addEventListener("message", e => {
          if (e.source === parent && e.data.id === id) resolve(e.data.error?.code);
        });
        parent.postMessage({ jsonrpc: "2.0", id, method: name }, "*");
      }), method), -32601);
    }
    assert.equal(await child.evaluate(async () => {
      const url = "https://denied.invalid/";
      const blocked = await fetch(url).then(() => false, () => true);
      const popup = window.open(url);
      document.body.append(Object.assign(new Image(), { src: url }));
      return blocked && !popup;
    }), true);
    await child.evaluate(() => { location.href = "https://denied.invalid/"; });
    await page.waitForTimeout(150);
    assert.deepEqual(external, []);
    assert.equal(page.url(), "about:blank");
    const early = await browser.newPage();
    const probe = {
      html: `<script>
        window.replies = [];
        onmessage = e => replies.push(e.data);
        const send = m => parent.postMessage({jsonrpc: "2.0", ...m}, "*");
        send({method: "ui/notifications/initialized"});
        send({method: "ui/initialize", id: 1, params: {protocolVersion: "unknown"}});
        send({method: "ui/notifications/initialized"});
        send({method: "ping", id: 2});
      </script>`,
      input, result: { content: [] },
    };
    await early.setContent(host.replace("__MCP_PACKET__", () =>
      JSON.stringify(probe).replaceAll("<", "\\u003c")));
    const uninitialized = early.frames().find(f => f.url() === "about:srcdoc");
    await uninitialized.waitForFunction(() => replies.some(r => r.id === 2), null, { timeout: 2500 });
    assert.deepEqual(await uninitialized.evaluate(() => replies.map(r => r.error?.code ?? r.id)), [-32602, 2]);
    assert.equal(await early.locator("iframe").isVisible(), false);
    console.log("Counter, handshake, opaque frame, source check, denied RPC, storage, network and navigation passed");
  } finally {
    await browser.close();
  }
}
run().catch(error => { console.error(error); process.exitCode = 1; });
