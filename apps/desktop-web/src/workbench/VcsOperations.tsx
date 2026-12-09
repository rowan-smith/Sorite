// Version control operations (Phase 3 task 008): pick an operation the
// provider offers, fill in its arguments (values come from the provider),
// review the core's plan, run it, and follow its progress. Risky plans are
// confirmed natively by the host when they run; this dialog only shows
// what the core says.
import { useEffect, useRef, useState } from "react";
import type { Host } from "../bridge/host";
import type { WireChoice, WireOperationRun, WireOperationSpec, WireOperationsOffer, WireParam, WirePlan } from "../bridge/protocol";
import {
  dependents,
  formatPlan,
  groupOperations,
  initialArgs,
  missingRequired,
  moveItem,
  planItems,
  planNotes,
  requestArgs,
  runSummary,
  type PlanItem,
} from "./vcsOpsModel";

export type OperationsSource = Pick<
  Host,
  "vcsOperations" | "vcsOperationChoices" | "vcsChoices" | "vcsPlanOperation" | "vcsRunOperation" | "vcsCancelOperation" | "vcsOperationRuns"
>;

type ChoiceState = { id: string; choices: WireChoice[] | null; error: string | null };

export function VcsOperationsDialog({
  source,
  path,
  tick,
  initial,
  close,
  fail,
  openMerge,
  showHistory,
  openFolder,
}: {
  source: OperationsSource;
  /** Workspace-relative path the operations are for. */
  path: string;
  /** Moves on `vcsOperationsChanged`. */
  tick: number;
  /** An operation id to open directly. */
  initial?: string;
  close(): void;
  fail(what: string, error: unknown): void;
  /** Open a conflicted file in the merge editor. */
  openMerge?(path: string): void;
  /** Show the history of a folder an item names (a submodule). */
  showHistory?(path: string): void;
  /** Add a folder outside the workspace an item names (a worktree). */
  openFolder?(folder: string): void;
}) {
  const [offers, setOffers] = useState<WireOperationsOffer[] | null>(null);
  const [offerIndex, setOfferIndex] = useState(0);
  const [query, setQuery] = useState("");
  const [op, setOp] = useState<WireOperationSpec | null>(null);
  const [args, setArgs] = useState<Record<string, string>>({});
  const [choices, setChoices] = useState<Record<string, ChoiceState>>({});
  const [items, setItems] = useState<Record<string, PlanItem[]>>({});
  const [plan, setPlan] = useState<WirePlan | null>(null);
  const [runs, setRuns] = useState<WireOperationRun[]>([]);
  const [busy, setBusy] = useState(false);
  const failRef = useRef(fail);
  failRef.current = fail;
  const offer = offers?.[offerIndex] ?? null;

  const reloadOffers = () =>
    source.vcsOperations(path).then(
      (o) => setOffers(o),
      (e) => failRef.current("Version control operations", e),
    );

  useEffect(() => {
    void reloadOffers();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source, path]);

  // Runs and argument values are re-read on every change.
  useEffect(() => {
    let live = true;
    source.vcsOperationRuns().then((r) => live && setRuns(r), () => undefined);
    for (const [param, state] of Object.entries(choices)) {
      if (state.choices || state.error) continue;
      source.vcsChoices(state.id).then(
        (c) => {
          if (!live || c.state === "loading") return;
          setChoices((all) =>
            all[param]?.id === state.id
              ? { ...all, [param]: { id: state.id, choices: c.state === "ready" ? c.choices : [], error: c.state === "failed" ? c.message : null } }
              : all,
          );
        },
        () => undefined,
      );
    }
    return () => {
      live = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source, tick]);

  // A finished run may change what is offered (continue, abort, bisect).
  const finished = runs.filter((r) => r.state.state !== "running").length;
  useEffect(() => {
    if (finished) void reloadOffers();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [finished]);

  const loadChoices = (spec: WireOperationSpec, param: WireParam, current: Record<string, string>) => {
    if (!offer || (param.kind.kind !== "choice" && param.kind.kind !== "plan")) return;
    if (param.dependsOn.some((d) => !(current[d] ?? "").trim())) return;
    const dependsArgs: Record<string, string> = {};
    for (const d of param.dependsOn) dependsArgs[d] = current[d] ?? "";
    source.vcsOperationChoices(offer.target, param.kind.source, dependsArgs).then(
      (id) => setChoices((all) => ({ ...all, [param.id]: { id, choices: null, error: null } })),
      (e) => setChoices((all) => ({ ...all, [param.id]: { id: "", choices: [], error: String(e) } })),
    );
    void spec;
  };

  const choose = (spec: WireOperationSpec) => {
    const start = initialArgs(spec);
    setQuery("");
    setOp(spec);
    setArgs(start);
    setChoices({});
    setItems({});
    setPlan(null);
    for (const p of spec.params) loadChoices(spec, p, start);
  };

  useEffect(() => {
    if (initial && offer && !op) {
      const spec = offer.operations.find((o) => o.id === initial);
      if (spec) choose(spec);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initial, offer]);

  // Plan items follow their source's values.
  useEffect(() => {
    if (!op) return;
    for (const p of op.params) {
      if (p.kind.kind !== "plan") continue;
      const list = choices[p.id]?.choices;
      if (list && !items[p.id]) {
        const next = planItems(list, p.kind.actions);
        setItems((all) => ({ ...all, [p.id]: next }));
        setArgs((a) => ({ ...a, [p.id]: formatPlan(next) }));
      }
    }
  }, [op, choices, items]);

  const setArg = (param: WireParam, value: string) => {
    if (!op) return;
    const next = { ...args, [param.id]: value };
    setArgs(next);
    setPlan(null);
    for (const d of dependents(op, param.id)) {
      setItems((all) => {
        const copy = { ...all };
        delete copy[d.id];
        return copy;
      });
      loadChoices(op, d, next);
    }
  };

  const setPlanItems = (param: WireParam, next: PlanItem[]) => {
    setItems((all) => ({ ...all, [param.id]: next }));
    setArgs((a) => ({ ...a, [param.id]: formatPlan(next) }));
    setPlan(null);
  };

  const review = () => {
    if (!op || !offer) return;
    setBusy(true);
    source
      .vcsPlanOperation(offer.target, op.id, requestArgs(op, args))
      .then(setPlan, (e) => fail(`Could not plan ${op.label}`, e))
      .finally(() => setBusy(false));
  };

  const run = () => {
    if (!plan) return;
    setBusy(true);
    source
      .vcsRunOperation(plan.id)
      .then(
        () => {
          setPlan(null);
          setOp(null);
          void source.vcsOperationRuns().then(setRuns, () => undefined);
        },
        (e) => {
          // A refused or cancelled run used the plan up: review again.
          setPlan(null);
          fail(`${plan.label} did not run`, e);
        },
      )
      .finally(() => setBusy(false));
  };

  const missing = op ? missingRequired(op, args) : [];

  return (
    <div
      className="review vcs-operations"
      role="dialog"
      aria-modal="true"
      aria-label="Version control operations"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          if (op) setOp(null);
          else close();
        }
      }}
    >
      <h2>Version Control</h2>
      {offers === null && <p className="muted">Reading…</p>}
      {offers && offers.length === 0 && <p className="muted">No version control operations are available for {path || "this folder"}.</p>}
      {offers && offers.length > 1 && (
        <label className="vcs-op-target">
          Target{" "}
          <select
            value={offerIndex}
            onChange={(e) => {
              setOfferIndex(Number(e.target.value));
              setOp(null);
              setPlan(null);
            }}
          >
            {offers.map((o, i) => (
              <option key={`${o.target.provider}:${o.target.path}:${o.target.repository}`} value={i}>
                {o.providerLabel} {o.target.repository ? "repository" : "folder"} {o.target.path || "(workspace)"}
              </option>
            ))}
          </select>
        </label>
      )}
      {offer && (
        <p className="muted">
          {offer.providerLabel} {offer.target.repository ? "repository" : "folder"} {offer.target.path || "(workspace folder)"}
          {offer.revision ? ` · ${offer.revision}` : ""}
        </p>
      )}
      <div className="vcs-op-body">
        {offer && !op && (
          <div className="vcs-op-list">
            <input
              className="vcs-op-filter"
              placeholder="Filter operations"
              aria-label="Filter operations"
              value={query}
              autoFocus
              onChange={(e) => setQuery(e.target.value)}
            />
            {groupOperations(offer.operations, query).map((g) => (
              <section key={g.id} aria-label={g.label}>
                <h3>{g.label}</h3>
                <ul>
                  {g.operations.map((o) => (
                    <li key={o.id}>
                      <button type="button" className="link-button" onClick={() => choose(o)}>
                        {o.label}
                      </button>
                      {(o.impact.destructive || o.impact.rewritesHistory || o.impact.network) && (
                        <span className="muted"> {[o.impact.network && "remote", o.impact.rewritesHistory && "rewrites", o.impact.destructive && "destructive"].filter(Boolean).join(", ")}</span>
                      )}
                    </li>
                  ))}
                </ul>
              </section>
            ))}
          </div>
        )}
        {offer && op && (
          <form
            className="vcs-op-form"
            onSubmit={(e) => {
              e.preventDefault();
              if (plan) run();
              else review();
            }}
            onKeyDown={(e) => {
              // Ctrl+Enter reviews, then runs, from any field (Enter in a
              // message adds a line; Enter on a list picks a value).
              if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                e.preventDefault();
                if (busy) return;
                if (plan) {
                  if (plan.needsPermission === null) run();
                } else if (missing.length === 0) review();
              }
            }}
          >
            <h3>
              {op.label} <span className="muted">Ctrl+Enter to review, then run</span>
            </h3>
            {op.params.map((p, i) => (
              <ParamField
                key={p.id}
                focus={i === 0}
                param={p}
                value={args[p.id] ?? ""}
                choices={choices[p.id] ?? null}
                items={items[p.id] ?? null}
                onChange={(v) => setArg(p, v)}
                onItems={(next) => setPlanItems(p, next)}
              />
            ))}
            {plan && <PlanView plan={plan} />}
            <div className="review-actions">
              <button type="button" onClick={() => (plan ? setPlan(null) : setOp(null))}>
                Back
              </button>
              {plan ? (
                <button type="submit" disabled={busy || plan.needsPermission !== null} className="primary">
                  Run
                </button>
              ) : (
                <button type="submit" disabled={busy || missing.length > 0} title={missing.length ? `Needs ${missing.join(", ")}` : undefined}>
                  Review
                </button>
              )}
            </div>
          </form>
        )}
      </div>
      {runs.length > 0 && (
        <section className="vcs-op-runs" aria-label="Recent operations">
          <h3>Recent</h3>
          <ul>
            {runs
              .slice()
              .reverse()
              .map((r) => (
                <li key={r.id} className={`vcs-run vcs-run-${r.state.state}`}>
                  <span>{runSummary(r)}</span>
                  {r.state.state === "running" && (
                    <button type="button" onClick={() => void source.vcsCancelOperation(r.id).catch((e: unknown) => fail("Could not cancel", e))}>
                      Cancel
                    </button>
                  )}
                  {r.state.state === "done" && r.state.conflicts.length > 0 && (
                    <ul className="vcs-run-conflicts" aria-label="Conflicts">
                      {r.state.conflicts.map((c) => (
                        <li key={c}>
                          {c}{" "}
                          {openMerge && (
                            <button type="button" onClick={() => openMerge(c)}>
                              Open in Merge Editor
                            </button>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                  {r.state.state === "done" && r.state.items.length > 0 && (
                    <ul className="vcs-run-items">
                      {r.state.items.map((i) => (
                        <li key={i.value}>
                          <code>{i.value}</code> {i.label.trim() !== i.value ? i.label : ""} {i.detail ? <span className="muted">{i.detail}</span> : null}
                          {i.path !== null && showHistory && (
                            <button type="button" onClick={() => showHistory(i.path!)}>
                              Show History
                            </button>
                          )}
                          {i.external !== null && openFolder && (
                            <button type="button" onClick={() => openFolder(i.external!)}>
                              Add to Workspace
                            </button>
                          )}
                        </li>
                      ))}
                    </ul>
                  )}
                  {r.state.state === "done" && r.state.output.length > 0 && r.state.items.length === 0 && (
                    <details>
                      <summary>Output</summary>
                      <pre>{r.state.output.join("\n")}</pre>
                    </details>
                  )}
                </li>
              ))}
          </ul>
        </section>
      )}
      {!op && (
        <div className="review-actions">
          <button type="button" onClick={close}>
            Close
          </button>
        </div>
      )}
    </div>
  );
}

function ParamField({
  focus,
  param,
  value,
  choices,
  items,
  onChange,
  onItems,
}: {
  /** The first field takes the focus. */
  focus: boolean;
  param: WireParam;
  value: string;
  choices: ChoiceState | null;
  items: PlanItem[] | null;
  onChange(value: string): void;
  onItems(items: PlanItem[]): void;
}) {
  const label = `${param.label}${param.required ? "" : " (optional)"}`;
  const id = `vcs-param-${param.id}`;
  switch (param.kind.kind) {
    case "flag":
      return (
        <label className="vcs-param vcs-param-flag">
          <input type="checkbox" autoFocus={focus} checked={value === "true"} onChange={(e) => onChange(e.target.checked ? "true" : "false")} /> {param.label}
        </label>
      );
    case "multiline":
      return (
        <label className="vcs-param" htmlFor={id}>
          {label}
          <textarea id={id} autoFocus={focus} rows={4} value={value} onChange={(e) => onChange(e.target.value)} />
        </label>
      );
    case "choice": {
      const list = choices?.choices ?? [];
      const listId = `${id}-values`;
      if (param.kind.custom) {
        return (
          <label className="vcs-param" htmlFor={id}>
            {label}
            <input id={id} autoFocus={focus} list={listId} value={value} onChange={(e) => onChange(e.target.value)} placeholder={choices && !choices.choices ? "reading…" : undefined} />
            <datalist id={listId}>
              {list.map((c) => (
                <option key={c.value} value={c.value}>
                  {c.detail ?? c.label}
                </option>
              ))}
            </datalist>
            {choices?.error && <span className="warn">{choices.error}</span>}
          </label>
        );
      }
      return (
        <label className="vcs-param" htmlFor={id}>
          {label}
          <select id={id} autoFocus={focus} value={value} onChange={(e) => onChange(e.target.value)}>
            <option value="">{choices && !choices.choices ? "reading…" : param.required ? "choose…" : "(default)"}</option>
            {list.map((c) => (
              <option key={c.value} value={c.value}>
                {c.label}
                {c.detail ? ` — ${c.detail}` : ""}
              </option>
            ))}
          </select>
          {choices?.error && <span className="warn">{choices.error}</span>}
        </label>
      );
    }
    case "plan": {
      const actions = param.kind.actions;
      if (!items) return <p className="muted">{param.label}: {choices?.error ?? (param.dependsOn.length ? "fill in the fields above" : "reading…")}</p>;
      return (
        <fieldset className="vcs-param vcs-plan">
          <legend>{param.label}</legend>
          {items.length === 0 && <p className="muted">Nothing to rebase.</p>}
          <ol>
            {items.map((item, i) => (
              <li key={item.value}>
                <select aria-label={`Action for ${item.label}`} value={item.action} onChange={(e) => onItems(items.map((x, j) => (j === i ? { ...x, action: e.target.value } : x)))}>
                  {actions.map((a) => (
                    <option key={a}>{a}</option>
                  ))}
                </select>
                <span className="vcs-plan-label">{item.label}</span>
                <button type="button" aria-label="Move up" disabled={i === 0} onClick={() => onItems(moveItem(items, i, -1))}>
                  ↑
                </button>
                <button type="button" aria-label="Move down" disabled={i === items.length - 1} onClick={() => onItems(moveItem(items, i, 1))}>
                  ↓
                </button>
                {item.action === "reword" && (
                  <input aria-label={`New message for ${item.label}`} value={item.message} onChange={(e) => onItems(items.map((x, j) => (j === i ? { ...x, message: e.target.value } : x)))} />
                )}
              </li>
            ))}
          </ol>
        </fieldset>
      );
    }
    default:
      return (
        <label className="vcs-param" htmlFor={id}>
          {label}
          <input id={id} autoFocus={focus} value={value} onChange={(e) => onChange(e.target.value)} />
        </label>
      );
  }
}

function PlanView({ plan }: { plan: WirePlan }) {
  return (
    <div className="vcs-plan-review" aria-label="Plan">
      <p>
        <strong>{plan.summary}</strong>
      </p>
      <ul className="vcs-plan-notes">
        {planNotes(plan).map((n) => (
          <li key={n.text} className={n.level}>
            {n.text}
          </li>
        ))}
      </ul>
      {plan.affected.length > 0 && <p className="muted">Changes: {plan.affected.join(", ")}</p>}
      <pre className="vcs-plan-commands">{plan.commands.join("\n")}</pre>
    </div>
  );
}
