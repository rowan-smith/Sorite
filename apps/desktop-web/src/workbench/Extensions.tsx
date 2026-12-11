// Extension management, as in the egui app: the installed extensions with
// an enable switch (persisted; contributions are rebuilt by the core).
// Turning on an extension that asks for permissions shows them in the
// host's native prompt; this page cannot grant anything.
import { useEffect, useState } from "react";
import type { ExtensionsReply } from "../bridge/protocol";
import type { Host } from "../bridge/host";

export function ExtensionsDialog({
  source,
  close,
  changed,
  fail,
}: {
  source: Pick<Host, "extensionsState" | "setExtensionEnabled">;
  close(): void;
  /** Commands, languages or themes may have changed. */
  changed(): void;
  fail(what: string, error: unknown): void;
}) {
  const [state, setState] = useState<ExtensionsReply | null>(null);
  const load = () => source.extensionsState().then(setState, (e) => fail("Extensions", e));
  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [source]);
  const toggle = (id: string, enabled: boolean) =>
    source.setExtensionEnabled(id, enabled).then(
      () => {
        changed();
        void load();
      },
      (e) => fail("Could not change the extension", e),
    );
  return (
    <div
      className="review extensions"
      role="dialog"
      aria-modal="true"
      aria-label="Extensions"
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          close();
        }
      }}
    >
      <h2>Extensions</h2>
      {state && (
        <>
          <p className="muted">User extensions are read from {state.folder}</p>
          <ul className="extension-list">
            {state.items.map((x) => {
              const label = `${x.name} ${x.version}`.trim();
              return (
                <li key={x.id}>
                  {x.state.state === "broken" ? (
                    <span>{label}</span>
                  ) : (
                    <label>
                      <input
                        type="checkbox"
                        checked={x.state.state === "enabled" || x.state.state === "waiting"}
                        onChange={(e) => void toggle(x.id, e.target.checked)}
                      />
                      {label}
                    </label>
                  )}
                  <span className="muted"> {x.id}{x.bundled ? " (built in)" : ""}</span>
                  {x.state.state !== "enabled" && x.state.state !== "disabled" && <div className="warn">{x.state.reason}</div>}
                  {x.capabilities.length > 0 && (
                    <ul className="extension-capabilities" aria-label={`Capabilities of ${label}`}>
                      {x.capabilities.map((c) => (
                        <li key={`${c.contract}:${c.provider}`} className={c.unavailable ? "muted" : undefined}>
                          {c.contract} v{c.version}
                          {c.languages.length > 0 ? ` (${c.languages.join(", ")})` : ""}
                          {c.unavailable ? `: ${c.unavailable}` : ""}
                        </li>
                      ))}
                    </ul>
                  )}
                </li>
              );
            })}
            {state.items.length === 0 && <li className="muted">No extensions are installed.</li>}
          </ul>
        </>
      )}
      <div className="review-actions">
        <button type="button" autoFocus onClick={close}>
          Close
        </button>
      </div>
    </div>
  );
}
