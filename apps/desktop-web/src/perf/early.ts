// The first module the bundle evaluates (main.tsx imports it first): marks
// when script evaluation begins, so `script - bundle_start` is the time
// spent evaluating the bundle and everything before it is WebView startup,
// page load and parsing (H07). No imports, so nothing is evaluated earlier.
const internals = (window as unknown as { __TAURI_INTERNALS__?: { invoke?: (cmd: string, args: unknown) => Promise<unknown> } })
  .__TAURI_INTERNALS__;
void internals?.invoke?.("perf_mark", { args: { name: "bundle_start" } })?.catch(() => undefined);
export {};
