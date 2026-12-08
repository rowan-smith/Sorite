// 004E browser test host: serves dist/ on loopback, runs the in-page
// compatibility checks in Chromium (Playwright), then sends real keyboard and
// pointer input to a CodeMirror editor and reads the document back.
// Usage: node scripts/compat-browser.mjs [--scale 2]
import { createServer } from "node:http";
import { readFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

// Playwright is not a project dependency: use the one installed on the machine.
const { chromium } = createRequire(import.meta.url)("playwright");

const dist = fileURLToPath(new URL("../dist/", import.meta.url));
const scale = Number(process.argv[process.argv.indexOf("--scale") + 1]) || 1;
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const server = createServer(async (req, res) => {
  const path = normalize(new URL(req.url, "http://x").pathname).replace(/^\/+/, "") || "index.html";
  try {
    const body = await readFile(join(dist, path));
    res.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream" });
    res.end(body);
  } catch {
    res.writeHead(404).end();
  }
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const url = `http://127.0.0.1:${server.address().port}/index.html?compat`;

const browser = await chromium.launch();
const page = await browser.newPage({ deviceScaleFactor: scale, viewport: { width: 1200, height: 800 } });
await page.goto(url);
await page.waitForFunction(() => window.__probe, null, { timeout: 60000 });
const compat = await page.evaluate(() => window.__compat);

const input = [];
const step = async (name, f) => {
  try {
    const problem = await f();
    input.push({ area: "input", name, ok: problem === null, detail: problem ?? "" });
  } catch (e) {
    input.push({ area: "input", name, ok: false, detail: String(e) });
  }
};
const doc = () => page.evaluate(() => window.__probe().doc);
await step("pointer click places caret and focuses", async () => {
  await page.click("#cx-input .cm-line >> nth=0", { position: { x: 200, y: 5 } });
  const s = await page.evaluate(() => window.__probe());
  return s.focus ? null : "not focused";
});
await step("typing real keys", async () => {
  await page.keyboard.press("End");
  await page.keyboard.type(" there");
  const d = await doc();
  return d.startsWith("hello there") ? null : JSON.stringify(d);
});
await step("Enter, Backspace, arrow navigation", async () => {
  await page.keyboard.press("Enter");
  await page.keyboard.type("xy");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.type("!");
  const d = await doc();
  // ArrowDown keeps the goal column (after "x"), so "!" lands after "w".
  return d === "hello there\nx\nw!orld" ? null : JSON.stringify(d);
});
await step("select all, copy, paste through the system clipboard", async () => {
  await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+c");
  await page.keyboard.press("End");
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Control+v");
  const d = await doc();
  return d.length > 0 && d.split("hello there").length === 3 ? null : JSON.stringify(d);
});
await step("IME composition (insertText via CDP Input.imeSetComposition)", async () => {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Input.imeSetComposition", { text: "にほ", selectionStart: 2, selectionEnd: 2 });
  await cdp.send("Input.insertText", { text: "日本" });
  const d = await doc();
  return d.includes("日本") && !d.includes("にほ") ? null : JSON.stringify(d.slice(-20));
});
await step("keyboard only: Tab from the previous control focuses the editor", async () => {
  await page.focus("#cx-before");
  await page.keyboard.press("Tab");
  const s = await page.evaluate(() => window.__probe());
  return s.focus ? null : "editor not focused after Tab";
});
await browser.close();
server.close();
const results = [...compat.results, ...input];
console.log(JSON.stringify({ metric: "compat", runtime: `chromium ${browser.version()}`, ua: compat.ua, dpr: compat.dpr, ok: results.every((r) => r.ok), results }));
