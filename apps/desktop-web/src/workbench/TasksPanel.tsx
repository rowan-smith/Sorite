// The Tasks panel: the folder's tasks (from project discovery and the
// user's own commands), runs with their output, problems and test results,
// and the toolchain a project uses. Every action goes through the core,
// which checks trust and its limits; output is pulled in bounded chunks
// when the host says something changed.
import { useEffect, useRef, useState } from "react";
import type { RunResultsReply, TaskListReply, ToolchainReply, WireRun, WireStream } from "../bridge/protocol";
import type { Host } from "../bridge/host";
import { appendChunk, EMPTY_OUTPUT, isActive, runStateText, type OutputBuffer } from "./tasksModel";
import { countRender } from "../bridge/metering";

type Tab = "output" | "errors" | "problems" | "tests";
type Source = Pick<
  Host,
  "taskList" | "runTask" | "cancelTask" | "runResults" | "taskOutput" | "openTaskResult" | "taskToolchain" | "selectToolchain"
>;

export function TasksPanel({
  source,
  tick,
  run,
  selectRun,
  task,
  selectTask,
  edit,
  fail,
}: {
  source: Source;
  /** Moves on `tasksChanged`. */
  tick: number;
  /** The run shown (the newest when null). */
  run: string | null;
  selectRun(run: string | null): void;
  /** The task the Run button starts (the first when null). */
  task: string | null;
  selectTask(task: string): void;
  /** Open the editor for a task, or for a new command. */
  edit(task: string | null): void;
  fail(what: string, error: unknown): void;
}) {
  countRender("TasksPanel");
  const [list, setList] = useState<TaskListReply | null>(null);
  const [tab, setTab] = useState<Tab>("output");
  const [results, setResults] = useState<RunResultsReply | null>(null);
  const [toolchain, setToolchain] = useState<ToolchainReply | null>(null);
  const [toolchainTick, setToolchainTick] = useState(0);
  const [output, setOutput] = useState<Record<WireStream, OutputBuffer>>({ stdout: EMPTY_OUTPUT, stderr: EMPTY_OUTPUT });
  const buffers = useRef<{ run: string | null; out: Record<WireStream, OutputBuffer> }>({
    run: null,
    out: { stdout: EMPTY_OUTPUT, stderr: EMPTY_OUTPUT },
  });
  const pulling = useRef(false);
  const again = useRef(false);
  const outputEnd = useRef<HTMLPreElement>(null);

  useEffect(() => {
    let live = true;
    source.taskList().then((l) => live && setList(l), () => undefined);
    return () => {
      live = false;
    };
  }, [source, tick]);

  const tasks = list?.tasks ?? [];
  const runs = list?.runs ?? [];
  const selected = tasks.find((t) => t.id === task) ?? tasks[0] ?? null;
  const shown: WireRun | null = runs.find((r) => r.run === run) ?? runs[runs.length - 1] ?? null;
  const shownRun = shown?.run ?? null;

  // The selected task's project toolchain.
  const project = selected?.project ?? null;
  useEffect(() => {
    if (!project) {
      setToolchain(null);
      return;
    }
    let live = true;
    source.taskToolchain(project).then((t) => live && setToolchain(t), () => live && setToolchain(null));
    return () => {
      live = false;
    };
  }, [source, project, toolchainTick]);

  // Results of the run shown.
  useEffect(() => {
    if (!shownRun) {
      setResults(null);
      return;
    }
    let live = true;
    source.runResults(shownRun).then((r) => live && setResults(r), () => undefined);
    return () => {
      live = false;
    };
  }, [source, shownRun, tick]);

  // Output: new bytes since the last offset, chunk by chunk. One pull at a
  // time; a change during a pull asks for another round.
  useEffect(() => {
    if (buffers.current.run !== shownRun) {
      buffers.current = { run: shownRun, out: { stdout: EMPTY_OUTPUT, stderr: EMPTY_OUTPUT } };
      setOutput(buffers.current.out);
    }
    const once = async () => {
      for (const stream of ["stdout", "stderr"] as const) {
        for (;;) {
          const runNow = buffers.current.run;
          if (!runNow) return;
          const chunk = await source.taskOutput(runNow, stream, buffers.current.out[stream].offset);
          if (buffers.current.run !== runNow) return;
          buffers.current.out = { ...buffers.current.out, [stream]: appendChunk(buffers.current.out[stream], chunk) };
          setOutput(buffers.current.out);
          if (!chunk.more) break;
        }
      }
    };
    const pull = async () => {
      if (pulling.current) {
        again.current = true;
        return;
      }
      pulling.current = true;
      try {
        do {
          again.current = false;
          await once();
        } while (again.current);
      } catch {
        // The run was forgotten (history limit) or the folder changed.
      } finally {
        pulling.current = false;
      }
    };
    void pull();
  }, [source, shownRun, tick]);

  useEffect(() => {
    const el = outputEnd.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [output, tab]);

  const start = (id: string) =>
    void source.runTask(id).then(
      (r) => {
        selectRun(r);
        setTab("output");
      },
      (e: unknown) => fail("Could not run the task", e),
    );

  const discovery = list?.discovery;
  return (
    <div className="tasks">
      <div className="tasks-bar">
        <label>
          Task:{" "}
          <select value={selected?.id ?? ""} onChange={(e) => selectTask(e.target.value)} disabled={tasks.length === 0}>
            {tasks.map((t) => (
              <option key={t.id} value={t.id}>
                {t.label} ({t.action})
              </option>
            ))}
          </select>
        </label>
        <button type="button" disabled={!selected} onClick={() => selected && start(selected.id)}>
          Run
        </button>
        <button type="button" disabled={!selected} onClick={() => selected && edit(selected.id)}>
          Edit…
        </button>
        <button type="button" onClick={() => edit(null)}>
          + Command…
        </button>
        {shown && isActive(shown.state) && (
          <button type="button" onClick={() => void source.cancelTask(shown.run).catch((e: unknown) => fail("Could not cancel", e))}>
            Cancel
          </button>
        )}
        {discovery?.state === "discovering" && <span className="muted">Finding projects…</span>}
        {discovery?.state === "failed" && <span className="dirty">Projects could not be read: {discovery.message}</span>}
        {discovery?.state === "ready" && discovery.failures.length > 0 && (
          <span className="muted" title={discovery.failures.join("\n")}>
            Some projects could not be read
          </span>
        )}
      </div>
      {toolchain && (toolchain.status || toolchain.candidates.length > 0) && (
        <div className="tasks-bar">
          {toolchain.status && <span className="muted">{toolchain.status}</span>}
          {(toolchain.candidates.length > 0 || toolchain.custom) && (
            <label>
              Use:{" "}
              <select
                value={toolchain.selected === null ? (toolchain.custom ? "custom" : "default") : String(toolchain.selected)}
                onChange={(e) => {
                  const v = e.target.value;
                  if (v === "custom" || !project) return;
                  void source
                    .selectToolchain(project, v === "default" ? null : Number(v))
                    .then(() => setToolchainTick((t) => t + 1), (err: unknown) => fail("Could not use that toolchain", err));
                }}
              >
                <option value="default">Default (from PATH)</option>
                {toolchain.custom && <option value="custom">{toolchain.custom}</option>}
                {toolchain.candidates.map((c, i) => (
                  <option key={c.path} value={i} disabled={c.problem !== null} title={c.problem ?? c.path}>
                    {c.label}
                  </option>
                ))}
              </select>
            </label>
          )}
        </div>
      )}
      {tasks.length === 0 && discovery?.state === "ready" && (
        <p className="muted">No tasks yet. Projects offer tasks once their language support provides them; add your own with + Command….</p>
      )}
      {shown && (
        <>
          <div className="tasks-bar">
            {runs.length > 1 && (
              <select aria-label="Run" value={shown.run} onChange={(e) => selectRun(e.target.value)}>
                {[...runs].reverse().map((r) => (
                  <option key={r.run} value={r.run}>
                    Run {r.run}: {r.label} - {runStateText(r.state)}
                  </option>
                ))}
              </select>
            )}
            <span>
              {shown.label}: {runStateText(shown.state)}
              {shown.durationMs !== null && ` in ${(shown.durationMs / 1000).toFixed(1)} s`}
            </span>
            <span className="muted">({shown.provenance})</span>
          </div>
          <div className="panel-tabs" role="tablist" aria-label="Run results">
            {(["output", "errors", "problems", "tests"] as const).map((t) => (
              <button key={t} type="button" role="tab" aria-selected={tab === t} onClick={() => setTab(t)}>
                {t === "output"
                  ? "Output"
                  : t === "errors"
                    ? "Errors"
                    : t === "problems"
                      ? `Problems (${shown.problems})`
                      : `Tests (${shown.passed} passed, ${shown.failed} failed)`}
              </button>
            ))}
          </div>
          {(tab === "output" || tab === "errors") && (
            <pre className="task-output" ref={outputEnd}>
              {output[tab === "output" ? "stdout" : "stderr"].trimmed && "[… showing the newest output …]\n"}
              {output[tab === "output" ? "stdout" : "stderr"].text}
            </pre>
          )}
          {tab === "problems" && results && (
            <ul className="task-results">
              {results.problems.length === 0 && <li className="muted">The tool reported no problems Sorite could read.</li>}
              {results.problems.map((p, i) => (
                <li key={i}>
                  <button
                    type="button"
                    className={`problem sev-${p.severity}`}
                    disabled={!p.navigable}
                    title={p.navigable ? undefined : "Outside the open folder"}
                    onClick={() => void source.openTaskResult(shown.run, "problem", i).catch((e: unknown) => fail("Could not open", e))}
                  >
                    <span className="sev">{p.severity}</span> {p.path}:{p.line}
                    {p.column !== null && `:${p.column}`} {p.message}
                  </button>
                </li>
              ))}
              {results.malformed.map((m, i) => (
                <li key={`m${i}`} className="muted">
                  unreadable: {m}
                </li>
              ))}
              {results.dropped > 0 && <li className="muted">{results.dropped} more results were not kept</li>}
            </ul>
          )}
          {tab === "tests" && results && (
            <ul className="task-results">
              {results.tests.length === 0 && <li className="muted">No test results were reported.</li>}
              {results.tests.map((t, i) => (
                <li key={i}>
                  <button
                    type="button"
                    className={`test test-${t.outcome}`}
                    disabled={!t.navigable}
                    onClick={() => void source.openTaskResult(shown.run, "test", i).catch((e: unknown) => fail("Could not open", e))}
                  >
                    {t.outcome === "passed" ? "PASS" : t.outcome === "failed" ? "FAIL" : "SKIP"} {t.name}
                    {t.message && <span className="muted"> {t.message}</span>}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}
