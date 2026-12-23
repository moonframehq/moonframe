// Pictures the live windows for the cover, with the site served at URL:
//   npm i --prefix /tmp/cover playwright-core
//   NODE_PATH=/tmp/cover/node_modules node website/tools/simple/cover.mjs URL DIR
import { createRequire } from "node:module";
const { chromium } = createRequire(import.meta.url)("playwright-core");
const [url, dir] = process.argv.slice(2);
const browser = await chromium.launch({ channel: "chrome" });
await Promise.all(["offers", "run", "move", "verbs", "toast"].map(async id => {
  const page = await browser.newPage({ viewport: { width: 1311, height: 1000 }, deviceScaleFactor: 2 });
  await page.goto(`${url}/simple/#${id}`);
  await page.locator("#live .answer").waitFor();
  if (id === "run") await page.getByText("W5").click();
  if (id === "verbs") await page.getByText("tuve", { exact: true }).click();
  await page.addStyleTag({ content: "#live .app { height:760px !important; border-radius:0 !important }" });
  await page.waitForTimeout(500);
  await page.locator("#live .app").screenshot({ path: `${dir}/${id}.png` });
}));
await browser.close();
