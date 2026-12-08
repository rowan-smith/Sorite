// The Debug view: what can be debugged, the session's controls and state,
// the call stack, variables, watches, the debug console and predictions.
// The core owns the session (trust, limits, stale-answer checks by suspend
// generation); this view shows the state the workbench last read on
// `debugChanged` and asks for children of the nodes it shows.
import { useEffect, useState } from "react";
import type { ChildrenReply, DebugStateReply, WireDebugAction, WireTargetOption, WireVariable } from "../bridge/protocol";
import type { Host } from "../bridge/host";
import { predictionText, sessionText, watchText } from "./debugModel";
import { countRender } from "../bridge/metering";

type Source = Pick<
  Host,
  | "debugTargets"
  | "debugAction"
  | "debugSelectFrame"
  | "debugExpand"
  | "debugCollapse"
  | "debugChildren"
  | "debugAddWatch"
  | "debugEvaluateWatch"
  | "debugRemoveWatch"
  | "setPrediction"
>;

/** Nesting shown in the variables tree (the core bounds open nodes too). */
const MAX_DEPTH = 8;

export function DebugPanel({
  source,
  state,
  tick,
  doc,
  target,
  selectTarget,
  start,
  fail,
}: {
  source: Source;
  state: DebugStateReply | null;
  /** Moves on `debugChanged`. */
  tick: number;
  /** The active document (its project's programs are offered). */
  doc: string | null;
  target: number;
  selectTarget(index: number): void;
  start(target: WireTargetOption): void;
  fail(what: string, error: unknown): void;
}) {
  countRender("DebugPanel");
  const [targets, setTargets] = useState<WireTargetOption[]>([]);
  const [watch, setWatch] = useState("");
  const session = state?.session ?? null;
  const live = !!session?.live;
  const stopped = live && session?.state.state === "stopped";

  useEffect(() => {
    let current = true;
    source.debugTargets(doc).then((t) => current && setTargets(t), () => current && setTargets([]));
    return () => {
      current = false;
    };
  }, [source, doc, tick]);

  const act = (action: WireDebugAction) => void source.debugAction(action).catch((e) => fail("Debugger", e));
  const chosen = targets[Math.min(target, targets.length - 1)];
  const prediction = state ? predictionText(state.prediction) : null;
  const language = state?.settings.language ?? null;

  const addWatch = () => {
    const expression = watch.trim();
    if (!expression) return;
    source.debugAddWatch(expression).then(() => setWatch(""), (e) => fail("Could not add the watch", e));
  };

  return (
    <div className="debug-view">
      <div className="debug-start">
        <select
          aria-label="Debug target"
          value={chosen ? targets.indexOf(chosen) : ""}
          disabled={targets.length === 0 || live}
          onChange={(e) => selectTarget(Number(e.target.value))}
        >
          {targets.length === 0 && <option value="">Nothing to debug (open a Python file or build first)</option>}
          {targets.map((t, i) => (
            <option key={i} value={i}>
              {t.label}
            </option>
          ))}
        </select>
        <button type="button" disabled={!chosen || live} onClick={() => chosen && start(chosen)} title="Start debugging (F5)">
          Start
        </button>
      </div>
      <div className="debug-toolbar" role="toolbar" aria-label="Debug controls">
        <button type="button" disabled={!stopped} onClick={() => act("continue")} title="Continue (F5)">
          Continue
        </button>
        <button type="button" disabled={!live || stopped} onClick={() => act("pause")} title="Pause">
          Pause
        </button>
        <button type="button" disabled={!stopped} onClick={() => act("stepOver")} title="Step Over (F10)">
          Over
        </button>
        <button type="button" disabled={!stopped} onClick={() => act("stepIn")} title="Step Into (F11)">
          Into
        </button>
        <button type="button" disabled={!stopped} onClick={() => act("stepOut")} title="Step Out (Shift+F11)">
          Out
        </button>
        <button type="button" disabled={!live} onClick={() => act("stop")} title="Stop (Shift+F5)">
          Stop
        </button>
      </div>
      {session && (
        <p className="debug-status" role="status">
          <strong>{session.label}</strong>: {sessionText(session)}
        </p>
      )}
      {session?.exception && <p className="debug-exception">Exception: {session.exception}</p>}
      {session?.position?.sourceChanged && (
        <p className="debug-warning" role="alert">
          The file differs from what is running: {session.position.sourceChanged}
        </p>
      )}
      <div className="debug-prediction">
        <label>
          <input
            type="checkbox"
            checked={state?.settings.enabled ?? true}
            onChange={(e) => void source.setPrediction(e.target.checked, null, null).catch((err) => fail("Prediction", err))}
          />
          Predict while paused
        </label>
        {language && (
          <label title={language.overridden ? "Set for this language" : "Follows the setting above"}>
            <input
              type="checkbox"
              checked={language.enabled}
              onChange={(e) =>
                void source
                  .setPrediction(state?.settings.enabled ?? true, language.id, e.target.checked)
                  .catch((err) => fail("Prediction", err))
              }
            />
            for {language.name}
          </label>
        )}
        {language?.overridden && (
          <button
            type="button"
            className="link"
            onClick={() => void source.setPrediction(state?.settings.enabled ?? true, language.id, null).catch((err) => fail("Prediction", err))}
          >
            Reset
          </button>
        )}
        {prediction && (
          <p className="debug-prediction-status" title={state?.prediction.state === "ready" ? state.prediction.explanation : undefined}>
            {prediction}
          </p>
        )}
      </div>
      {session && live && (
        <>
          <h3>Call stack</h3>
          {session.frames.length === 0 ? (
            <p className="muted">{stopped ? "Loading…" : "Not paused."}</p>
          ) : (
            <ol className="debug-frames">
              {session.frames.map((f) => (
                <li key={f.id}>
                  <button
                    type="button"
                    aria-current={f.selected ? "true" : undefined}
                    onClick={() => void source.debugSelectFrame(f.id).catch((e) => fail("Could not show the frame", e))}
                  >
                    {f.name} <span className="muted">{f.place}</span>
                  </button>
                </li>
              ))}
              {session.moreFrames && (
                <li>
                  <button type="button" className="link" onClick={() => act("moreFrames")}>
                    Load more frames
                  </button>
                </li>
              )}
            </ol>
          )}
          <h3>Variables</h3>
          {session.scopes.length === 0 ? (
            <p className="muted">{stopped ? "Loading…" : "Not paused."}</p>
          ) : (
            <ul className="debug-tree" role="tree" aria-label="Variables">
              {session.scopes.map((s) => (
                <Node
                  key={`${session.suspend}:${s.reference}`}
                  source={source}
                  tick={tick}
                  label={s.expensive ? `${s.name} (may be slow)` : s.name}
                  reference={s.reference}
                  depth={0}
                  fail={fail}
                />
              ))}
            </ul>
          )}
          <h3>Watch</h3>
          <p className="muted small">Evaluating a watch runs code in the program.</p>
          <ul className="debug-watches">
            {session.watches.map((w) => (
              <li key={w.id}>
                <code>{w.expression}</code> = <span>{watchText(w.result)}</span>
                <button type="button" disabled={!stopped} onClick={() => void source.debugEvaluateWatch(w.id).catch((e) => fail("Could not evaluate", e))}>
                  Evaluate
                </button>
                <button type="button" aria-label={`Remove watch ${w.expression}`} onClick={() => void source.debugRemoveWatch(w.id).catch(() => undefined)}>
                  ×
                </button>
              </li>
            ))}
          </ul>
          <input
            aria-label="Add watch expression"
            placeholder="Add expression"
            value={watch}
            maxLength={1024}
            onChange={(e) => setWatch(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") addWatch();
            }}
          />
        </>
      )}
      {session && (
        <>
          <h3>Debug console</h3>
          {session.consoleDropped > 0n && <p className="muted small">{String(session.consoleDropped)} earlier lines not shown.</p>}
          <pre className="debug-console" aria-label="Debug console">
            {session.console.map((l) => l.text).join("")}
          </pre>
        </>
      )}
    </div>
  );
}

/** A scope or value; open nodes are the core's (they stay open per stop). */
function Node({
  source,
  tick,
  label,
  value,
  reference,
  lazy = false,
  depth,
  fail,
}: {
  source: Source;
  tick: number;
  label: string;
  value?: string;
  reference: string | null;
  lazy?: boolean;
  depth: number;
  fail(what: string, error: unknown): void;
}) {
  const [children, setChildren] = useState<ChildrenReply>({ state: "closed" });
  useEffect(() => {
    if (!reference) return;
    let current = true;
    source.debugChildren(reference).then((c) => current && setChildren(c), () => current && setChildren({ state: "closed" }));
    return () => {
      current = false;
    };
  }, [source, reference, tick]);
  const open = children.state !== "closed";
  const toggle = () => {
    if (!reference) return;
    const request = open ? source.debugCollapse(reference) : source.debugExpand(reference);
    request.catch((e) => fail("Could not open the value", e));
  };
  const text = value === undefined ? label : `${label} = ${value}`;
  return (
    <li role="treeitem" aria-expanded={reference ? open : undefined} aria-label={text}>
      {reference && depth < MAX_DEPTH ? (
        <button type="button" className="debug-node" onClick={toggle} title={lazy ? "Opening it runs code (a getter)" : undefined}>
          <span aria-hidden="true">{open ? "−" : "+"}</span> {text}
        </button>
      ) : (
        <span className="debug-node leaf">{text}</span>
      )}
      {open && (
        <ul role="group">
          {children.state === "loading" && <li className="muted">Loading…</li>}
          {children.state === "failed" && <li className="error">{children.message}</li>}
          {children.state === "loaded" &&
            children.items.map((v: WireVariable, i) => (
              <Node
                key={`${i}:${v.name}`}
                source={source}
                tick={tick}
                label={v.name}
                value={v.typeName ? `${v.value} (${v.typeName})` : v.value}
                reference={v.reference}
                lazy={v.lazy}
                depth={depth + 1}
                fail={fail}
              />
            ))}
          {children.state === "loaded" && children.truncated && <li className="muted">More values not shown.</li>}
        </ul>
      )}
    </li>
  );
}
