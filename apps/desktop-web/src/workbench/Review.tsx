// Review a change a language server proposed (a code action's edit) before
// anything is written. Each edit can be left out; Apply asks the core to
// apply exactly what was shown (it refuses if a file changed meanwhile).
import { useState } from "react";
import type { WireReview } from "../bridge/generated/contract";

export function ReviewDialog({
  review,
  answer,
}: {
  review: WireReview;
  answer(apply: boolean, rejected: [number, number][]): void;
}) {
  const [rejected, setRejected] = useState<Set<string>>(new Set());
  const key = (f: number, e: number) => `${f}:${e}`;
  const toggle = (f: number, e: number) =>
    setRejected((r) => {
      const next = new Set(r);
      if (!next.delete(key(f, e))) next.add(key(f, e));
      return next;
    });
  const total = review.files.reduce((n, f) => n + f.edits.length, 0);
  const apply = () =>
    answer(
      true,
      [...rejected].map((k) => k.split(":").map(Number) as [number, number]),
    );
  return (
    <div
      className="review"
      role="dialog"
      aria-modal="true"
      aria-label={`Review: ${review.title}`}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          answer(false, []);
        }
      }}
    >
      <h2>{review.title}</h2>
      <p className="muted">{review.explanation}</p>
      {review.evidence.length > 0 && (
        <ul className="review-evidence">
          {review.evidence.map((e, i) => (
            <li key={i}>{e}</li>
          ))}
        </ul>
      )}
      <div className="review-files">
        {review.files.map((f, fi) => (
          <section key={fi} aria-label={f.path}>
            <h3>
              {f.path}
              {f.isNew && <span className="muted"> (new file)</span>}
            </h3>
            {f.edits.map((e, ei) => (
              <label key={ei} className="review-edit">
                <input type="checkbox" checked={!rejected.has(key(fi, ei))} onChange={() => toggle(fi, ei)} />
                <span className="muted">line {e.line + 1}</span>
                <pre className="review-before">{e.before}</pre>
                <pre className="review-after">{e.after}</pre>
              </label>
            ))}
          </section>
        ))}
      </div>
      <div className="review-actions">
        <button type="button" onClick={() => answer(false, [])}>
          Cancel
        </button>
        <button type="button" autoFocus disabled={rejected.size === total} onClick={apply}>
          Apply {total - rejected.size} of {total}
        </button>
      </div>
    </div>
  );
}
