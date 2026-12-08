import "./perf/early";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./workbench/App";
import "./workbench/workbench.css";
import { tauriTransport } from "./bridge/tauri";
import { metered } from "./bridge/metering";

void tauriTransport.call("perf_mark", { name: "script" }).catch(() => undefined);

const root = document.getElementById("root");
if (!("__TAURI_INTERNALS__" in window) && new URLSearchParams(location.search).has("compat")) {
  // 004E test host: a plain browser has no core, so only the in-page
  // compatibility checks run; the result is left for the test driver.
  void import("./perf/compat").then(async ({ runCompat, mountInputProbe }) => {
    const w = window as unknown as { __compat: unknown; __probe: unknown };
    w.__compat = await runCompat({ security: false });
    const view = mountInputProbe();
    w.__probe = () => ({ doc: view.state.doc.toString(), focus: view.hasFocus });
  });
} else if (root) {
  createRoot(root).render(
    <StrictMode>
      <App transport={metered(tauriTransport)} />
    </StrictMode>,
  );
}
