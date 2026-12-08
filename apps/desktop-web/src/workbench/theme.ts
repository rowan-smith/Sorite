// The core's theme as CSS custom properties. Application and editor colours
// are separate variables, so an extension theme that changes only editor
// colours repaints the editor alone; nothing is reopened. Only `#rrggbbaa`
// values and known names are written: theme files never reach the page as
// CSS text (the host formats the colours from parsed values).
import type { Appearance } from "../bridge/protocol";

const COLOUR = /^#[0-9a-f]{8}$/i;
const SYNTAX_KEY = /^[a-z][a-z-]{0,31}$/;

/** The variables an appearance sets, by name (for tests and for clearing). */
export function themeVariables(a: Appearance): Map<string, string> {
  const vars = new Map<string, string>();
  const put = (name: string, value: string) => {
    if (COLOUR.test(value)) vars.set(name, value);
  };
  const { app, editor } = a;
  put("--bg", app.surface);
  put("--panel", app.panel);
  put("--border", app.border);
  put("--fg", app.text);
  put("--muted", app.textMuted);
  put("--accent", app.accent);
  put("--tab-active", app.tabActive);
  put("--tab-inactive", app.tabInactive);
  put("--status-bar", app.statusBar);
  put("--status-text", app.statusText);
  put("--warning-banner", app.warningBanner);
  put("--error", app.error);
  put("--ed-bg", editor.background);
  put("--ed-fg", editor.foreground);
  put("--ed-gutter-bg", editor.gutterBackground);
  put("--ed-gutter-fg", editor.gutterForeground);
  put("--ed-line", editor.lineHighlight);
  put("--ed-selection", editor.selection);
  put("--ed-caret", editor.caret);
  put("--info", editor.info);
  put("--warning", editor.warning);
  put("--ed-error", editor.error);
  put("--ed-highlight", editor.highlight);
  for (const [key, value] of Object.entries(editor.syntax)) {
    if (SYNTAX_KEY.test(key)) put(`--tok-${key}`, value);
  }
  return vars;
}

let applied: string[] = [];

/** Apply an appearance to the document root (replacing the last one). */
export function applyAppearance(a: Appearance, root: HTMLElement = document.documentElement): void {
  const vars = themeVariables(a);
  for (const name of applied) if (!vars.has(name)) root.style.removeProperty(name);
  for (const [name, value] of vars) root.style.setProperty(name, value);
  applied = [...vars.keys()];
  root.dataset.theme = a.theme.dark ? "dark" : "light";
}

/** `view.toggleTheme`: the built-in theme of the other kind (as the core's
 * `toggle_theme`), or the first theme of that kind. */
export function toggledTheme(a: Appearance): string | null {
  const want = !a.theme.dark;
  const builtin = want ? "builtin.dark" : "builtin.light";
  const pick = a.themes.find((t) => t.id === builtin) ?? a.themes.find((t) => t.dark === want);
  return pick?.id ?? null;
}
