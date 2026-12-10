// Task 012: accessibility audit of the workbench in Chromium (Playwright).
// Bundles a11y/harness.tsx (the real App on an in-memory host), opens each
// view and dialog with the keyboard or the pointer, and audits the DOM.
// Usage: node scripts/a11y-browser.mjs   (exit status 1 on problems)
import { createRequire } from "node:module";
import { mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL("..", import.meta.url));
const out = mkdtempSync(join(tmpdir(), "a11y-"));
execFileSync("npx", ["rolldown", "a11y/harness.tsx", "-d", out, "-f", "iife", "--jsx", "react-jsx"], { cwd: here, stdio: "inherit" });
const js = readFileSync(join(out, "harness.js"), "utf8");
const css = readFileSync(join(here, "src/workbench/workbench.css"), "utf8");

const { chromium } = createRequire(import.meta.url)("playwright");
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1200, height: 800 } });
const errors = [];
page.on("console", (m) => m.type() === "error" && m.text().startsWith("unhandled") && errors.push(m.text()));
page.on("pageerror", (e) => errors.push(`${e.message} ${e.stack ?? ""}`.slice(0, 400)));
await page.setContent(`<!doctype html><html lang="en"><head><style>${css}</style></head><body><div id="root"></div></body></html>`);
await page.addScriptTag({ content: js });
await page.waitForSelector(".cm-content", { timeout: 20000 });

const results = [];
const audit = async (view) => {
  await page.waitForTimeout(150);
  const problems = await page.evaluate(() => window.__audit());
  results.push({ view, problems });
};
const click = (label) => page.getByRole("button", { name: label, exact: true }).first().click();

await audit("explorer, editor, panel");
await click("Search");
await audit("search view");
await click("Run and Debug");
await audit("run and debug view");
await page.getByRole("tab", { name: "Acme Items" }).click();
await page.waitForSelector('[role="tree"][aria-label="Acme Items"]', { timeout: 5000 });
await page.getByRole("treeitem").first().focus();
await page.keyboard.press("ArrowRight");
await page.waitForSelector('[role="treeitem"][aria-level="2"]', { timeout: 5000 });
await audit("contributed tree view (PF-010)");
await click("AI");
await audit("AI chat");
await page.getByRole("tab", { name: "Agent" }).click();
await audit("AI agent");
await click("Commands…");
await page.waitForSelector("[role=dialog], .palette", { timeout: 5000 });
await audit("command palette");
await page.keyboard.type("Manage Extensions");
await page.keyboard.press("Enter");
await page.waitForSelector('[role="dialog"][aria-label="Extensions"]', { timeout: 5000 }).catch(async (e) => {
  await page.screenshot({ path: join(out, "failed.png") });
  console.error(`no Extensions dialog (screenshot ${join(out, "failed.png")}); results so far: ${JSON.stringify(results)}`);
  throw e;
});
await audit("extensions dialog");

await browser.close();
let failed = errors.length > 0;
for (const e of errors) console.error(`page error: ${e}`);
for (const r of results) {
  console.log(`${r.problems.length ? "FAIL" : "ok  "} ${r.view}`);
  for (const p of r.problems) console.log(`     ${p}`);
  if (r.problems.length) failed = true;
}
process.exit(failed ? 1 : 0);
