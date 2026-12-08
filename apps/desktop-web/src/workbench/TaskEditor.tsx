// The task editor: a new command, or changes to a task (its name, extra
// arguments, folder and environment). Arguments are one per line and are
// passed exactly as written; nothing goes through a shell. A secret
// variable's value is never sent to the page: leaving it empty keeps it.
import { useState } from "react";
import type { WireTaskAction, WireTaskDraft } from "../bridge/protocol";

const ACTIONS: WireTaskAction[] = ["build", "check", "restore", "run", "test"];

export const NEW_COMMAND: WireTaskDraft = { id: null, label: "", action: "run", program: "", provider: null, args: [], cwd: "", env: [] };

/** Draft rows to the draft sent: blank argument lines at the end dropped. */
export function argsFromText(text: string): string[] {
  const lines = text.split("\n");
  while (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return lines;
}

export function TaskEditor({
  initial,
  save,
  remove,
  close,
}: {
  initial: WireTaskDraft;
  save(draft: WireTaskDraft): Promise<void>;
  remove(id: string): Promise<void>;
  close(): void;
}) {
  const [draft, setDraft] = useState(initial);
  const [args, setArgs] = useState(initial.args.join("\n"));
  const [error, setError] = useState<string | null>(null);
  const provider = draft.provider !== null;
  const patch = (p: Partial<WireTaskDraft>) => setDraft((d) => ({ ...d, ...p }));
  const submit = async () => {
    try {
      await save({ ...draft, args: argsFromText(args) });
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };
  return (
    <form
      className="review task-editor"
      role="dialog"
      aria-modal="true"
      aria-label={draft.id ? "Edit task" : "New command"}
      onSubmit={(e) => {
        e.preventDefault();
        void submit();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") close();
      }}
    >
      <h2>{draft.id ? "Edit Task" : "New Command"}</h2>
      <div className="task-grid">
        <label htmlFor="task-name">Name</label>
        <input id="task-name" value={draft.label} onChange={(e) => patch({ label: e.target.value })} autoFocus spellCheck={false} />
        <label htmlFor="task-kind">Kind</label>
        <select id="task-kind" value={draft.action} disabled={provider} onChange={(e) => patch({ action: e.target.value as WireTaskAction })}>
          {ACTIONS.map((a) => (
            <option key={a} value={a}>
              {a[0]!.toUpperCase() + a.slice(1)}
            </option>
          ))}
        </select>
        <label htmlFor="task-program">Program</label>
        {provider ? (
          <span id="task-program" className="muted">
            provided by {draft.provider}
          </span>
        ) : (
          <input
            id="task-program"
            value={draft.program ?? ""}
            placeholder="a name on PATH, or a path"
            onChange={(e) => patch({ program: e.target.value })}
            spellCheck={false}
          />
        )}
        <label htmlFor="task-args">{provider ? "Extra arguments (one per line)" : "Arguments (one per line)"}</label>
        <textarea id="task-args" rows={3} value={args} onChange={(e) => setArgs(e.target.value)} spellCheck={false} />
        <label htmlFor="task-cwd">Folder</label>
        <input id="task-cwd" value={draft.cwd} placeholder="inside the workspace; empty for the default" onChange={(e) => patch({ cwd: e.target.value })} spellCheck={false} />
      </div>
      <h3>Environment</h3>
      <table className="task-env">
        <tbody>
          {draft.env.map((v, i) => (
            <tr key={i}>
              <td>
                <input
                  aria-label="Variable name"
                  value={v.name}
                  spellCheck={false}
                  onChange={(e) => patch({ env: draft.env.map((x, j) => (j === i ? { ...x, name: e.target.value } : x)) })}
                />
              </td>
              <td>
                <input
                  aria-label={`Value of ${v.name || "variable"}`}
                  type={v.secret ? "password" : "text"}
                  value={v.value ?? ""}
                  placeholder={v.secret && v.value === null ? "unchanged" : ""}
                  spellCheck={false}
                  onChange={(e) => patch({ env: draft.env.map((x, j) => (j === i ? { ...x, value: e.target.value } : x)) })}
                />
              </td>
              <td>
                <label>
                  <input
                    type="checkbox"
                    checked={v.secret}
                    onChange={(e) => patch({ env: draft.env.map((x, j) => (j === i ? { ...x, secret: e.target.checked } : x)) })}
                  />{" "}
                  secret
                </label>
              </td>
              <td>
                <button type="button" aria-label={`Remove ${v.name || "variable"}`} onClick={() => patch({ env: draft.env.filter((_, j) => j !== i) })}>
                  ×
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <button type="button" onClick={() => patch({ env: [...draft.env, { name: "", value: "", secret: false }] })}>
        + Variable
      </button>
      {error && <p className="dirty">{error}</p>}
      <div className="task-buttons">
        <button type="submit">Save</button>
        {draft.id && !provider && (
          <button
            type="button"
            onClick={() =>
              void remove(draft.id!).then(close, (e: unknown) => setError(e instanceof Error ? e.message : String(e)))
            }
          >
            Delete
          </button>
        )}
        <button type="button" onClick={close}>
          Cancel
        </button>
      </div>
    </form>
  );
}
