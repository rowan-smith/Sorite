// The Problems panel: the folder's diagnostics from the core, most severe
// files first. Choosing a problem opens its file at the position.
import type { ProblemsReply, WireProblem, WireSeverity } from "../bridge/generated/contract";
import { countRender } from "../bridge/metering";

const LABEL: Record<WireSeverity, string> = { error: "Error", warning: "Warning", information: "Info", hint: "Hint" };

export function ProblemsView({
  problems,
  trusted,
  reveal,
  menu,
}: {
  problems: ProblemsReply | null;
  trusted: boolean;
  reveal(path: string, line: number, character: number): void;
  /** The inspection menu for a problem (context menu or menu key). */
  menu?(event: React.MouseEvent | React.KeyboardEvent, path: string, problem: WireProblem): void;
}) {
  countRender("ProblemsView");
  const count = problems?.files.reduce((n, f) => n + f.problems.length, 0) ?? 0;
  if (count === 0) {
    return (
      <p className="muted">
        {trusted ? "No problems have been reported." : "No problems. Language servers run only in a trusted folder."}
      </p>
    );
  }
  return (
    <div className="problems">
      {problems!.files.map((f) => (
        <section key={f.path} aria-label={f.path}>
          <h3>
            {f.path} <span className="muted">{f.problems.length}</span>
          </h3>
          <ul>
            {f.problems.map((p, i) => (
              <li key={i}>
                <button
                  type="button"
                  className={`problem sev-${p.severity}`}
                  onClick={() => reveal(f.path, p.line, p.character)}
                  onContextMenu={(e) => {
                    if (!menu) return;
                    e.preventDefault();
                    menu(e, f.path, p);
                  }}
                  onKeyDown={(e) => {
                    if (menu && (e.key === "ContextMenu" || (e.shiftKey && e.key === "F10"))) {
                      e.preventDefault();
                      menu(e, f.path, p);
                    }
                  }}
                >
                  <span className="sev">{LABEL[p.severity]}</span> {p.message}
                  {(p.source || p.code) && <span className="muted"> {[p.source, p.code].filter(Boolean).join(" ")}</span>}
                  <span className="muted">
                    {" "}
                    [{p.line + 1}:{p.character + 1}]
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      ))}
      {(problems!.truncated || problems!.droppedFiles > 0) && <p className="muted">Not every problem is listed (limit reached).</p>}
    </div>
  );
}
