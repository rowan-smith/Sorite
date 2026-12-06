import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./workbench/App";
import "./workbench/workbench.css";
import { invoke } from "@tauri-apps/api/core";

void invoke("perf_mark", { name: "script" }).catch(() => undefined);

const root = document.getElementById("root");
if (root) {
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
