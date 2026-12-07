// Definitions and references from the core's language services. Several
// definitions or any references become a list here; choosing an entry asks
// the core to go there (a `navigate` event follows).
import type { LocationsReply } from "../bridge/generated/contract";

export function LocationsView({ list, open }: { list: LocationsReply | null; open(index: number): void }) {
  if (!list) return <p className="muted">Use Go to Definition (F12) or Find References (Shift+F12) in the editor.</p>;
  if (list.items.length === 0) return <p className="muted">{list.title}: nothing found.</p>;
  return (
    <div className="locations">
      <h3>
        {list.title} <span className="muted">{list.items.length}</span>
      </h3>
      <ul>
        {list.items.map((item, i) => (
          <li key={i}>
            <button type="button" className="problem" onClick={() => open(i)}>
              <span className="loc-path">{item.path}</span>
              <span className="muted">
                {" "}
                [{item.line + 1}:{item.character + 1}]
              </span>{" "}
              {item.preview && <code>{item.preview}</code>}
              {item.outside && <span className="muted"> (outside the folder)</span>}
            </button>
          </li>
        ))}
      </ul>
      {list.truncated && <p className="muted">Not every location is listed (limit reached).</p>}
    </div>
  );
}
