import { useEffect, useState } from "react";
import { Host } from "../bridge/host";
import type { BridgeEvent } from "../bridge/protocol";

export function App() {
  const [host, setHost] = useState<Host | null>(null);
  const [files, setFiles] = useState<string[]>([]);
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    const onEvent = (event: BridgeEvent) => {
      if (event.type === "notice") setNotice(event.text);
      if (event.type === "closeRequested") void host?.quit(true);
    };
    Host.connect(onEvent).then(
      async (h) => {
        if (cancelled) return;
        setHost(h);
        setFiles(h.hello.workspace ? await h.listFiles() : []);
        requestAnimationFrame(() => requestAnimationFrame(() => void h.perfMark("ready")));
      },
      (err: unknown) => setNotice(`could not connect to the core: ${JSON.stringify(err)}`),
    );
    return () => {
      cancelled = true;
    };
  }, []);

  const workspace = host?.hello.workspace;
  return (
    <div className="workbench">
      <nav className="sidebar" aria-label="Files">
        <h2>{workspace?.name ?? "No folder"}</h2>
        {files.map((f) => (
          <button key={f} type="button">
            {f}
          </button>
        ))}
      </nav>
      <main className="main">
        {notice && <div className="banner">{notice}</div>}
        <div className="empty">Open a file</div>
      </main>
      <footer className="status">
        <span>{workspace ? (workspace.trusted ? "Trusted" : "Restricted") : ""}</span>
      </footer>
    </div>
  );
}
