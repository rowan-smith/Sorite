// Phase 2.5H (H08): stop the cursor blinking after a quiet period.
//
// CodeMirror blinks its drawn cursor with an infinite CSS animation. Under
// WebKitGTK every blink phase repaints and recomposites the page, which was
// the largest single part of the idle CPU measured in H08. GTK itself stops
// blinking text cursors after `gtk-cursor-blink-timeout` (10 s by default),
// and so do most native editors; this does the same. Any transaction or a
// focus change starts the blink again, so typing feels unchanged.
import { EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

/** GTK's default `gtk-cursor-blink-timeout`. */
export const BLINK_IDLE_MS = 10_000;

/** The class that holds the cursor steady. Exported for tests. */
export const IDLE_CLASS = "cm-blinkIdle";

const idleTheme = EditorView.baseTheme({
  [`&.${IDLE_CLASS} .cm-cursorLayer`]: { animation: "none !important" },
});

export function blinkTimeout(idleMs: number = BLINK_IDLE_MS) {
  return [idleTheme, ViewPlugin.fromClass(
    class {
      private timer: ReturnType<typeof setTimeout> | null = null;
      constructor(private readonly view: EditorView) {
        this.arm();
      }
      update(update: ViewUpdate) {
        if (update.transactions.length > 0 || update.focusChanged) this.arm();
      }
      arm() {
        this.view.dom.classList.remove(IDLE_CLASS);
        if (this.timer !== null) clearTimeout(this.timer);
        this.timer = idleMs > 0 ? setTimeout(() => this.settle(), idleMs) : null;
      }
      settle() {
        this.timer = null;
        this.view.dom.classList.add(IDLE_CLASS);
      }
      destroy() {
        if (this.timer !== null) clearTimeout(this.timer);
      }
    },
  )];
}

/** `--diag blink-idle-MS` overrides the quiet period (0 = blink forever). */
export function blinkIdleMs(diag: readonly string[]): number {
  for (const d of diag) {
    const m = /^blink-idle-(\d+)$/.exec(d);
    if (m) return Number(m[1]);
  }
  return BLINK_IDLE_MS;
}
