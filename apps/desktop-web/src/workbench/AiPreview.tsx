// The exact request an AI action would send, shown before anything leaves
// the machine. "Send…" asks the host, which confirms in a native dialog and
// sends the sealed request it holds under this id: the page never sends
// text of its own and never contacts the provider.
import type { WirePreview } from "../bridge/protocol";

export function AiPreviewDialog({
  preview,
  send,
  dismiss,
}: {
  preview: WirePreview;
  send(id: string): void;
  dismiss(id: string): void;
}) {
  return (
    <div
      className="review ai-preview"
      role="dialog"
      aria-modal="true"
      aria-label={`Preview: ${preview.title}`}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          dismiss(preview.id);
        }
      }}
    >
      <h2>{preview.title}</h2>
      <p className="muted">
        Sent to {preview.destination}
        {preview.history > 0 && ` · ${preview.history} earlier message${preview.history === 1 ? "" : "s"} included`}
        {preview.redactions > 0 && ` · ${preview.redactions} secret-looking value${preview.redactions === 1 ? "" : "s"} redacted`}
      </p>
      <pre className="ai-preview-text" tabIndex={0} aria-label="Request as sent">
        {preview.text}
      </pre>
      <div className="review-actions">
        <button type="button" onClick={() => dismiss(preview.id)}>
          Cancel
        </button>
        <button type="button" autoFocus onClick={() => send(preview.id)}>
          Send…
        </button>
      </div>
    </div>
  );
}
