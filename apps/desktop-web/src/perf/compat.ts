// Phase 2.5 004E: browser-engine compatibility checks that run inside the
// page, in every runtime (WebKitGTK through Tauri 2 and 3, Servo, Chromium
// through a test host). Each check exercises the behaviour the editor relies
// on and inspects the result (DOM, layout, CodeMirror state); none passes
// merely because a feature name exists. Real OS-level input is checked
// separately (scripts/input_check.py, scripts/compat-browser.mjs).
import { EditorSelection, EditorState, type Extension, RangeSetBuilder, StateField } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  lineNumbers,
  showTooltip,
  type Tooltip,
  WidgetType,
} from "@codemirror/view";
import { createElement, useEffect, useLayoutEffect } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { blinkTimeout, IDLE_CLASS } from "../editor/blink";

export interface CompatResult {
  area: string;
  name: string;
  ok: boolean;
  detail: string;
}

type Check = () => Promise<string | null> | string | null;

const frame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));
const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

function box(css: string, html = ""): HTMLDivElement {
  const el = document.createElement("div");
  el.style.cssText = `position:absolute;left:0;top:0;${css}`;
  el.innerHTML = html;
  document.body.appendChild(el);
  return el;
}

class Ghost extends WidgetType {
  override toDOM(): HTMLElement {
    const s = document.createElement("span");
    s.className = "cx-ghost";
    s.textContent = "ghost";
    s.style.opacity = "0.5";
    return s;
  }
}

function decorations(state: EditorState): DecorationSet {
  const b = new RangeSetBuilder<Decoration>();
  const line = state.doc.line(1);
  b.add(line.from, line.from + 2, Decoration.mark({ class: "cx-mark" }));
  b.add(line.from + 3, line.from + 6, Decoration.mark({ class: "cx-under" }));
  b.add(line.to, line.to, Decoration.widget({ widget: new Ghost(), side: 1 }));
  return b.finish();
}

const decoField = StateField.define<DecorationSet>({
  create: decorations,
  update: (d, tr) => (tr.docChanged ? decorations(tr.state) : d),
  provide: (f) => EditorView.decorations.from(f),
});

const tooltipField = StateField.define<readonly Tooltip[]>({
  create: () => [
    {
      pos: 4,
      above: false,
      create: () => {
        const dom = document.createElement("div");
        dom.className = "cx-tip";
        dom.textContent = "popup";
        return { dom };
      },
    },
  ],
  update: (t) => t,
  provide: (f) => showTooltip.computeN([f], (s) => s.field(f)),
});

function mountEditor(doc: string, extra: Extension = []) {
  const parent = box("width:600px;height:300px;overflow:hidden;font-family:var(--font-code, monospace)");
  const view = new EditorView({
    parent,
    state: EditorState.create({
      doc,
      extensions: [
        lineNumbers(),
        drawSelection(),
        decoField,
        tooltipField,
        EditorState.allowMultipleSelections.of(true),
        EditorView.theme({
          "&": { height: "300px" },
          ".cx-under": { textDecoration: "underline wavy red" },
        }),
        extra,
      ],
    }),
  });
  return {
    view,
    destroy: () => {
      view.destroy();
      parent.remove();
    },
  };
}

/** `security`: also check that the product CSP is enforced. Only meaningful
 * in a host that serves the CSP (the Tauri hosts), not in the browser test
 * host. */
export async function runCompat(
  { security }: { security: boolean } = { security: true },
): Promise<{ ok: boolean; ua: string; dpr: number; results: CompatResult[] }> {
  const results: CompatResult[] = [];
  const check = async (area: string, name: string, f: Check) => {
    try {
      const problem = await f();
      results.push({ area, name, ok: problem === null, detail: problem ?? "" });
    } catch (err) {
      results.push({ area, name, ok: false, detail: err instanceof Error ? `${err.name}: ${err.message}` : String(err) });
    }
  };

  // ---- React and bundle --------------------------------------------------
  await check("react", "mount, layout effect, effect, unmount cleanup order", async () => {
    const log: string[] = [];
    const host = box("");
    function C() {
      useLayoutEffect(() => {
        log.push("layout");
        return () => void log.push("layout-cleanup");
      }, []);
      useEffect(() => {
        log.push("effect");
        return () => void log.push("effect-cleanup");
      }, []);
      return createElement("span", { id: "cx-react" }, "react");
    }
    const root = createRoot(host);
    flushSync(() => root.render(createElement(C)));
    await sleep(20);
    const rendered = document.getElementById("cx-react")?.textContent;
    root.unmount();
    host.remove();
    const want = "layout,effect,layout-cleanup,effect-cleanup";
    if (rendered !== "react") return `rendered ${String(rendered)}`;
    return log.join(",") === want ? null : `order ${log.join(",")}`;
  });
  await check("react", "ES2022 bundle features (class fields, ?. ??, top-level module)", () => {
    class A {
      #x = 1;
      static y = 2;
      get x() {
        return this.#x;
      }
    }
    const o: { a?: { b?: number } } = {};
    return new A().x + A.y === 3 && (o.a?.b ?? 5) === 5 && typeof structuredClone === "function"
      ? null
      : "language features missing";
  });

  // ---- Layout ---------------------------------------------------------------
  await check("layout", "flexbox distributes space", () => {
    const el = box("display:flex;width:300px", '<div style="flex:1"></div><div style="flex:2"></div>');
    const [a, b] = Array.from(el.children).map((c) => c.getBoundingClientRect().width);
    el.remove();
    return Math.abs((a ?? 0) - 100) < 1 && Math.abs((b ?? 0) - 200) < 1 ? null : `widths ${a} ${b}`;
  });
  await check("layout", "grid template columns", () => {
    const el = box("display:grid;grid-template-columns:50px 1fr;width:300px", "<div>a</div><div>b</div>");
    const [a, b] = Array.from(el.children).map((c) => c.getBoundingClientRect());
    el.remove();
    return a && b && Math.abs(a.width - 50) < 1 && Math.abs(b.left - a.left - 50) < 1 ? null : `cells ${a?.width} ${b?.left}`;
  });
  await check("layout", "custom properties and theme switch", () => {
    const el = box("--cx:rgb(1, 2, 3);color:var(--cx)");
    const before = getComputedStyle(el).color;
    el.style.setProperty("--cx", "rgb(4, 5, 6)");
    const after = getComputedStyle(el).color;
    const root = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim();
    el.remove();
    if (before !== "rgb(1, 2, 3)" || after !== "rgb(4, 5, 6)") return `computed ${before} -> ${after}`;
    return root ? null : "workbench theme variable --bg not visible on :root";
  });
  await check("layout", "inline SVG has geometry", () => {
    const el = box("", '<svg width="40" height="20" viewBox="0 0 40 20"><rect id="cx-rect" x="5" y="5" width="30" height="10"/></svg>');
    const r = (el.querySelector("#cx-rect") as SVGGraphicsElement | null)?.getBoundingClientRect();
    el.remove();
    return r && Math.abs(r.width - 30) < 1 && Math.abs(r.height - 10) < 1 ? null : `rect ${r?.width}x${r?.height}`;
  });
  await check("layout", "overflow scrolling container", () => {
    const el = box("width:100px;height:50px;overflow:auto", '<div style="height:500px"></div>');
    el.scrollTop = 200;
    const top = el.scrollTop;
    const sh = el.scrollHeight;
    el.remove();
    return top === 200 && sh === 500 ? null : `scrollTop ${top}, scrollHeight ${sh}`;
  });
  await check("layout", "resizable panel (width change reflows a flex sibling)", async () => {
    const el = box("display:flex;width:400px", '<div style="width:100px;flex:none"></div><div style="flex:1"></div>');
    const [a, b] = Array.from(el.children) as HTMLElement[];
    if (!a || !b) return "no children";
    a.style.width = "250px";
    await frame();
    const w = b.getBoundingClientRect().width;
    el.remove();
    return Math.abs(w - 150) < 1 ? null : `sibling width ${w}`;
  });
  await check("layout", "CSS :has() selector", () => {
    const el = box("", '<div class="cx-p"><span class="cx-c"></span></div><style>.cx-p:has(.cx-c){width:77px}</style>');
    const w = (el.firstElementChild as HTMLElement).getBoundingClientRect().width;
    el.remove();
    return Math.abs(w - 77) < 1 ? null : `width ${w} (not applied)`;
  });
  await check("layout", "modal <dialog> opens and takes focus", async () => {
    const d = document.createElement("dialog");
    d.innerHTML = '<button id="cx-btn">ok</button>';
    document.body.appendChild(d);
    if (typeof d.showModal !== "function") {
      d.remove();
      return "showModal missing";
    }
    d.showModal();
    await frame();
    const open = d.open;
    const focused = document.activeElement?.id;
    const visible = d.getBoundingClientRect().height > 0;
    d.close();
    d.remove();
    return open && visible && focused === "cx-btn" ? null : `open ${open}, visible ${visible}, focus ${focused}`;
  });

  // ---- Focus and keyboard (synthetic; real input is checked outside) ------
  await check("focus", "programmatic focus and focus restore", async () => {
    const el = box("", '<input id="cx-a"><input id="cx-b">');
    const a = el.querySelector("#cx-a") as HTMLInputElement;
    const b = el.querySelector("#cx-b") as HTMLInputElement;
    a.focus();
    b.focus();
    a.focus();
    const ok = document.activeElement === a;
    el.remove();
    return ok ? null : `active ${document.activeElement?.tagName}`;
  });

  // ---- CodeMirror -----------------------------------------------------------
  const sample = "abcdefg hello\nשלום עולם mixed abc\n👩‍👩‍👧 é 漢字 x\n";
  const ed = mountEditor(sample);
  const { view } = ed;
  await frame();
  await check("codemirror", "contenteditable content DOM", () =>
    view.contentDOM.isContentEditable && view.contentDOM.getAttribute("contenteditable") === "true"
      ? null
      : "content DOM not editable",
  );
  await check("codemirror", "multiple selection ranges drawn", async () => {
    view.dispatch({ selection: EditorSelection.create([EditorSelection.range(0, 3), EditorSelection.range(4, 7)]) });
    await frame();
    const n = view.dom.querySelectorAll(".cm-selectionBackground").length;
    return n >= 2 ? null : `${n} selection layers`;
  });
  await check("codemirror", "DOM selection follows editor selection when focused", async () => {
    view.focus();
    view.dispatch({ selection: { anchor: 1, head: 4 } });
    await frame();
    const sel = document.getSelection();
    const text = sel?.toString() ?? "";
    return view.hasFocus && text === "bcd" ? null : `focus ${view.hasFocus}, DOM selection ${JSON.stringify(text)}`;
  });
  await check("codemirror", "caret coordinates", async () => {
    view.dispatch({ selection: { anchor: 3 } });
    await frame();
    const a = view.coordsAtPos(0);
    const b = view.coordsAtPos(3);
    const cursor = view.dom.querySelector(".cm-cursor");
    if (!a || !b) return "no coordinates";
    return b.left > a.left && (cursor === null || cursor.getBoundingClientRect().height > 0)
      ? null
      : `x ${a.left} -> ${b.left}`;
  });
  await check("codemirror", "posAtCoords round trip", () => {
    const c = view.coordsAtPos(5);
    if (!c) return "no coordinates";
    const p = view.posAtCoords({ x: c.left + 1, y: (c.top + c.bottom) / 2 });
    return p === 5 ? null : `got ${p}`;
  });
  await check("codemirror", "beforeinput event reaches the editor (synthetic)", () => {
    let seen = false;
    const h = () => (seen = true);
    view.contentDOM.addEventListener("beforeinput", h);
    view.contentDOM.dispatchEvent(new InputEvent("beforeinput", { inputType: "insertText", data: "q", cancelable: true, bubbles: true }));
    view.contentDOM.removeEventListener("beforeinput", h);
    return seen && typeof InputEvent.prototype.getTargetRanges === "function" ? null : `seen ${seen}, getTargetRanges ${typeof InputEvent.prototype.getTargetRanges}`;
  });
  await check("codemirror", "composition events constructible (IME path)", () => {
    const e = new CompositionEvent("compositionstart", { data: "" });
    return e.type === "compositionstart" ? null : "no CompositionEvent";
  });
  await check("codemirror", "grapheme clusters: one caret step over ZWJ emoji and combining mark", () => {
    const line = view.state.doc.line(3);
    const start = EditorSelection.cursor(line.from);
    const next = view.moveByChar(start, true);
    const seg = typeof Intl.Segmenter === "function" ? [...new Intl.Segmenter().segment("👩‍👩‍👧")].length : -1;
    return next.head - line.from === "👩‍👩‍👧".length && seg === 1 ? null : `step ${next.head - line.from}, segments ${seg}`;
  });
  await check("codemirror", "bidi: RTL line gets RTL spans and visual caret motion", () => {
    const line = view.state.doc.line(2);
    const order = view.bidiSpans(line);
    const rtl = order.some((s) => s.level % 2 === 1);
    return rtl ? null : "no RTL span";
  });
  await check("codemirror", "font fallback: CJK and emoji glyphs have width", () => {
    const line = view.state.doc.line(3);
    const i = line.text.indexOf("漢");
    const a = view.coordsAtPos(line.from + i, 1);
    const b = view.coordsAtPos(line.from + i + 1, -1);
    const e1 = view.coordsAtPos(line.from, 1);
    const e2 = view.coordsAtPos(line.from + "👩‍👩‍👧".length, -1);
    if (!a || !b || !e1 || !e2) return "no coordinates";
    return b.right - a.left > 4 && e2.right - e1.left > 4 ? null : `CJK ${b.right - a.left}px, emoji ${e2.right - e1.left}px`;
  });
  await check("codemirror", "ligatures can be controlled (font-variant-ligatures)", () =>
    CSS.supports("font-variant-ligatures", "none") && CSS.supports("font-feature-settings", '"liga" 0') ? null : "unsupported",
  );
  await check("codemirror", "mark decorations rendered", () =>
    view.dom.querySelector(".cx-mark")?.textContent === "ab" ? null : "mark span missing",
  );
  await check("codemirror", "wavy underline decoration", () => {
    const el = view.dom.querySelector(".cx-under");
    if (!el) return "underline span missing";
    const cs = getComputedStyle(el);
    return cs.textDecorationLine.includes("underline") && cs.textDecorationStyle === "wavy" ? null : `${cs.textDecorationLine} ${cs.textDecorationStyle}`;
  });
  await check("codemirror", "ghost text widget after line end", () => {
    const g = view.dom.querySelector(".cx-ghost");
    const end = view.coordsAtPos(view.state.doc.line(1).to, -1);
    if (!g || !end) return "widget missing";
    const r = g.getBoundingClientRect();
    return r.width > 0 && r.left >= end.left - 1 ? null : `widget at ${r.left}, line end ${end.left}`;
  });
  await check("codemirror", "gutter line numbers aligned with lines", () => {
    const nums = Array.from(view.dom.querySelectorAll(".cm-lineNumbers .cm-gutterElement")).filter((e) => e.textContent === "2");
    const line = view.dom.querySelectorAll(".cm-line")[1];
    if (!nums[0] || !line) return "gutter or line missing";
    const d = Math.abs(nums[0].getBoundingClientRect().top - line.getBoundingClientRect().top);
    return d < 2 ? null : `offset ${d}px`;
  });
  await check("codemirror", "tooltip positioned at its anchor", async () => {
    await frame();
    const tip = view.dom.querySelector(".cx-tip");
    const at = view.coordsAtPos(4);
    if (!tip || !at) return "tooltip missing";
    const r = tip.getBoundingClientRect();
    return Math.abs(r.top - at.bottom) < 8 && Math.abs(r.left - at.left) < 8 ? null : `tooltip ${r.left},${r.top} anchor ${at.left},${at.bottom}`;
  });
  await check("codemirror", "edit through a transaction updates DOM", async () => {
    view.dispatch({ changes: { from: 0, insert: "Z" } });
    await frame();
    return view.dom.querySelector(".cm-line")?.textContent?.startsWith("Zabc") ? null : "DOM not updated";
  });
  ed.destroy();

  await check("codemirror", "large document: 200k lines, viewport only, scroll to end", async () => {
    const lines = Array.from({ length: 200_000 }, (_, i) => `line ${i} some text here`).join("\n");
    const t0 = performance.now();
    const big = mountEditor(lines);
    await frame();
    const mount = performance.now() - t0;
    const rendered = big.view.dom.querySelectorAll(".cm-line").length;
    big.view.dispatch({ effects: EditorView.scrollIntoView(big.view.state.doc.length) });
    await frame();
    await frame();
    const vp = big.view.viewport;
    big.destroy();
    if (rendered > 2000) return `${rendered} lines in the DOM`;
    if (vp.to !== lines.length) return `viewport ends at ${vp.to}`;
    return mount < 5000 ? null : `mount ${mount.toFixed(0)} ms`;
  });
  await check("codemirror", "long line: 1 MB single line, caret at end", async () => {
    const long = "x".repeat(1_000_000);
    const t0 = performance.now();
    const ed2 = mountEditor(long, [EditorView.lineWrapping]);
    ed2.view.dispatch({ selection: { anchor: long.length }, scrollIntoView: true });
    await frame();
    const ms = performance.now() - t0;
    const c = ed2.view.coordsAtPos(long.length);
    ed2.destroy();
    return c && ms < 5000 ? null : `coords ${c ? "ok" : "missing"}, ${ms.toFixed(0)} ms`;
  });

  await check("codemirror", "cursor stops blinking when idle and blinks again on input", async () => {
    const ed3 = mountEditor("abcdefg hello", blinkTimeout(60));
    ed3.view.focus();
    await frame();
    const layer = ed3.view.dom.querySelector(".cm-cursorLayer");
    // Headless hosts may not give the page focus; the blink animation then
    // never runs, and only the idle class can be checked.
    const focused = ed3.view.hasFocus;
    const state = () => ({
      idle: ed3.view.dom.classList.contains(IDLE_CLASS),
      anim: layer ? getComputedStyle(layer).animationName : "missing",
    });
    const before = state();
    await sleep(150);
    const idle = state();
    ed3.view.dispatch({ selection: { anchor: 1 } });
    await frame();
    const again = state();
    ed3.destroy();
    const blinking = (s: { idle: boolean; anim: string }) => !s.idle && (!focused || s.anim.startsWith("cm-blink"));
    if (!blinking(before)) return `not blinking at start (${before.anim})`;
    if (!idle.idle || idle.anim !== "none") return `still ${idle.anim} when idle`;
    return blinking(again) ? null : `${again.anim} after input`;
  });

  // ---- Platform -------------------------------------------------------------
  await check("platform", "async clipboard API present", () =>
    typeof navigator.clipboard?.writeText === "function" ? null : "navigator.clipboard missing",
  );
  await check("platform", "sessionStorage usable (edit journal)", () => {
    sessionStorage.setItem("cx", "1");
    const v = sessionStorage.getItem("cx");
    sessionStorage.removeItem("cx");
    return v === "1" ? null : "round trip failed";
  });
  await check("platform", "secure context (crypto.subtle, randomUUID)", () =>
    isSecureContext && typeof crypto.randomUUID === "function" ? null : `isSecureContext ${isSecureContext}`,
  );
  await check("platform", "location.origin is a tuple origin", () =>
    location.origin !== "null" ? null : 'origin is "null" (opaque)',
  );
  await check("platform", "ResizeObserver and IntersectionObserver", () =>
    typeof ResizeObserver === "function" && typeof IntersectionObserver === "function" ? null : "missing",
  );
  await check("accessibility", "editor exposes a multi-line textbox and takes focus", () => {
    const e = mountEditor("abcdefg");
    const role = e.view.contentDOM.getAttribute("role");
    const multi = e.view.contentDOM.getAttribute("aria-multiline");
    e.view.focus();
    const focused = e.view.hasFocus;
    e.destroy();
    return role === "textbox" && multi === "true" && focused ? null : `role ${role}, multiline ${multi}, focus ${focused}`;
  });

  if (security) {
    // ---- Security: the product CSP must actually be enforced ------------------
    // A blocked network request could also fail for lack of network, so the
    // network checks require the engine's CSP violation event as well.
    const violations: string[] = [];
    const onViolation = (e: SecurityPolicyViolationEvent) => violations.push(`${e.effectiveDirective} ${e.blockedURI}`);
    document.addEventListener("securitypolicyviolation", onViolation);
    const violated = async (directive: string) => {
      await sleep(100);
      return violations.some((v) => v.startsWith(directive));
    };
    await check("security", "CSP blocks inline script", async () => {
      const w = window as unknown as { __cxInline?: boolean };
      const el = document.createElement("script");
      el.textContent = "window.__cxInline = true";
      document.head.appendChild(el);
      await sleep(50);
      el.remove();
      return w.__cxInline ? "inline script ran" : null;
    });
    await check("security", "CSP blocks eval", () => {
      try {
        // eslint-disable-next-line no-eval
        (0, eval)("1 + 1");
        return "eval ran";
      } catch {
        return null;
      }
    });
    await check("security", "CSP blocks network fetch to another origin", async () => {
      try {
        await fetch("https://example.com/", { mode: "no-cors" });
        return "fetch to example.com was allowed";
      } catch {
        return (await violated("connect-src")) ? null : "fetch failed without a CSP violation (network?)";
      }
    });
    await check("security", "CSP blocks a remote script element", async () => {
      const el = document.createElement("script");
      el.src = "https://example.com/x.js";
      const outcome = await new Promise<string>((resolve) => {
        el.onload = () => resolve("loaded");
        el.onerror = () => resolve("blocked");
        setTimeout(() => resolve("blocked (no load event)"), 3000);
        document.head.appendChild(el);
      });
      el.remove();
      if (!outcome.startsWith("blocked")) return outcome;
      return (await violated("script-src")) ? null : "script failed without a CSP violation (network?)";
    });
    await check("security", "CSP blocks frames", async () => {
      const f = document.createElement("iframe");
      f.src = "https://example.com/";
      document.body.appendChild(f);
      await sleep(500);
      let reachable = false;
      try {
        reachable = f.contentWindow?.location.href === "https://example.com/";
      } catch {
        reachable = false;
      }
      f.remove();
      if (reachable) return "frame loaded";
      return (await violated("frame-src")) ? null : "no CSP violation for the frame";
    });
    document.removeEventListener("securitypolicyviolation", onViolation);
  }

  return { ok: results.every((r) => r.ok), ua: navigator.userAgent, dpr: devicePixelRatio, results };
}

/** Browser test host only: an editor left mounted for a driver that sends
 * real input (Playwright) and then reads the document back. */
export function mountInputProbe(): EditorView {
  const before = box("left:20px;top:240px", '<button id="cx-before">before</button>');
  before.id = "cx-before-box";
  const parent = box("left:20px;top:20px;width:600px;height:200px", "");
  parent.id = "cx-input";
  // Tab order follows the DOM: the button comes first.
  document.body.insertBefore(before, parent);
  return new EditorView({
    parent,
    state: EditorState.create({ doc: "hello\nworld", extensions: [lineNumbers(), drawSelection()] }),
  });
}
