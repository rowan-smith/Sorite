// The Terminal panel. The core runs the shell in a pseudo-terminal and
// emulates it (vt100 in Rust, as in the egui app); this view draws the
// screen it reports and sends input: keys the core encodes, text from the
// input element (so IME composition works) and pastes. One pull of the
// screen at a time; a change during a pull asks for another.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Host } from "../bridge/host";
import type { WireScreen, WireTermInput, WireTerminal } from "../bridge/protocol";
import { fitCells, terminalInput } from "./terminalKeys";
import { countRender } from "../bridge/metering";

type Source = Pick<
  Host,
  "openTerminal" | "terminalList" | "terminalScreen" | "terminalInput" | "terminalResize" | "terminalScroll" | "closeTerminal"
>;

export function TerminalPanel({
  source,
  listTick,
  screenTicks,
  active,
  setActive,
  fail,
}: {
  source: Source;
  /** Moves on `terminalsChanged`. */
  listTick: number;
  /** Per terminal, moves on `terminalChanged`. */
  screenTicks: Readonly<Record<string, number>>;
  active: string | null;
  setActive(id: string | null): void;
  fail(what: string, error: unknown): void;
}) {
  countRender("TerminalPanel");
  const [list, setList] = useState<WireTerminal[]>([]);
  const [screen, setScreen] = useState<WireScreen | null>(null);
  const [error, setError] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const probe = useRef<HTMLSpanElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const size = useRef<[number, number]>([24, 80]);
  const pulling = useRef(false);
  const again = useRef(false);
  const shown = useRef<string | null>(null);

  useEffect(() => {
    let live = true;
    source.terminalList().then(
      (l) => {
        if (!live) return;
        setList(l);
        if (l.length > 0 && !l.some((t) => t.id === active)) setActive(l[l.length - 1]!.id);
        if (l.length === 0 && active) setActive(null);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [source, listTick, active, setActive]);

  const tick = active ? (screenTicks[active] ?? 0) : 0;
  useEffect(() => {
    shown.current = active;
    if (!active) {
      setScreen(null);
      return;
    }
    const pull = async () => {
      if (pulling.current) {
        again.current = true;
        return;
      }
      pulling.current = true;
      try {
        do {
          again.current = false;
          const id = shown.current;
          if (!id) return;
          const s = await source.terminalScreen(id);
          if (shown.current === id) setScreen(s);
        } while (again.current);
      } catch {
        // Closed meanwhile; terminalsChanged follows.
      } finally {
        pulling.current = false;
      }
    };
    void pull();
  }, [source, active, tick]);

  // Fit the terminal to the panel: measure one cell, resize on change.
  useLayoutEffect(() => {
    const el = box.current;
    const cell = probe.current;
    if (!el || !cell || !active) return;
    const fit = () => {
      const r = cell.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) return;
      const next = fitCells(el.clientWidth - 8, el.clientHeight - 4, { width: r.width / 10, height: r.height });
      if (next[0] === size.current[0] && next[1] === size.current[1] && screen?.size[0] === next[0] && screen?.size[1] === next[1]) return;
      size.current = next;
      void source.terminalResize(active, next[0], next[1]).catch(() => undefined);
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    return () => observer.disconnect();
  }, [source, active, screen?.size[0], screen?.size[1]]);

  const send = (data: WireTermInput) => {
    if (!active) return;
    source.terminalInput(active, data).then(
      () => setError(null),
      (e: unknown) => setError(e instanceof Error ? e.message : String(e)),
    );
  };

  const open = () =>
    void source.openTerminal(size.current[0], size.current[1]).then(
      (t) => {
        setActive(t.id);
        setTimeout(() => input.current?.focus(), 0);
      },
      (e: unknown) => fail("Could not open a terminal", e),
    );

  const current = list.find((t) => t.id === active) ?? null;
  return (
    <div className="terminal">
      <div className="tasks-bar" role="tablist" aria-label="Terminals">
        {list.map((t) => (
          <span key={t.id} className="terminal-tab">
            <button type="button" role="tab" aria-selected={t.id === active} onClick={() => setActive(t.id)}>
              {t.name}
              {t.exit && ` (exited ${t.exit.code})`}
            </button>
            <button
              type="button"
              aria-label={`Close ${t.name}`}
              onClick={() => void source.closeTerminal(t.id).catch((e: unknown) => fail("Could not close the terminal", e))}
            >
              ×
            </button>
          </span>
        ))}
        <button type="button" onClick={open}>
          + Terminal
        </button>
        {error && <span className="dirty">{error}</span>}
      </div>
      {!current && <p className="muted">No terminal is open. Terminals run your shell in this folder (a trusted folder only).</p>}
      <div
        className="terminal-screen"
        ref={box}
        hidden={!current}
        onMouseUp={() => {
          // Clicking focuses the input unless text was selected for copying.
          if (!window.getSelection()?.toString()) input.current?.focus();
        }}
        onWheel={(e) => {
          if (!active || e.deltaY === 0) return;
          void source.terminalScroll(active, e.deltaY < 0 ? 3 : -3).catch(() => undefined);
        }}
      >
        <span className="terminal-probe" ref={probe} aria-hidden="true">
          MMMMMMMMMM
        </span>
        {screen && <Screen screen={screen} />}
        <textarea
          ref={input}
          className="terminal-input"
          aria-label={current ? `Terminal ${current.name}` : "Terminal"}
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          onKeyDown={(e) => {
            const data = terminalInput(e.nativeEvent);
            if (data) {
              e.preventDefault();
              send(data);
            } else if (e.ctrlKey && e.shiftKey && e.code === "KeyC") {
              e.preventDefault();
              const text = window.getSelection()?.toString();
              if (text) void navigator.clipboard.writeText(text).catch(() => undefined);
            }
          }}
          onInput={(e) => {
            const el = e.currentTarget;
            const native = e.nativeEvent as InputEvent;
            if (native.isComposing) return;
            if (el.value) send({ kind: "text", text: el.value });
            el.value = "";
          }}
          onCompositionEnd={(e) => {
            const el = e.currentTarget;
            if (el.value) send({ kind: "text", text: el.value });
            el.value = "";
          }}
          onPaste={(e) => {
            e.preventDefault();
            const text = e.clipboardData.getData("text/plain");
            if (text) send({ kind: "paste", text });
          }}
        />
      </div>
    </div>
  );
}

/** The screen as text rows, with the cursor drawn over its cell. */
function Screen({ screen }: { screen: WireScreen }) {
  const [cursorRow, cursorCol] = screen.cursor;
  return (
    <pre className="terminal-rows" aria-live="off">
      {screen.rows.map((row, i) => {
        if (!screen.cursorVisible || i !== cursorRow) return <div key={i}>{row || " "}</div>;
        const chars = Array.from(row);
        const before = chars.slice(0, cursorCol).join("").padEnd(cursorCol, " ");
        const at = chars[cursorCol] ?? " ";
        return (
          <div key={i}>
            {before}
            <span className="terminal-cursor">{at}</span>
            {chars.slice(cursorCol + 1).join("")}
          </div>
        );
      })}
      {screen.scrolledBack > 0 && <div className="muted">[scrolled back {screen.scrolledBack} lines; type to return]</div>}
      {screen.exit && <div className="muted">[the program exited with code {screen.exit.code}]</div>}
    </pre>
  );
}
