import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// Production build only: the Tauri host embeds dist/. No dev server is
// configured, so no remote or localhost content is ever loaded.
export default defineConfig({
  plugins: [react()],
  build: {
    target: "es2022",
    sourcemap: false,
    assetsInlineLimit: 0,
  },
  test: {
    include: ["tests/**/*.test.ts"],
    environment: "node",
  },
});
