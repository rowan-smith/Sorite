// Toolchains (Phase 3 tasks 013A–013C): what discovery found, and the
// tools Sorite can install for the user. Installing, repairing and
// removing go to the native host, which shows the plan (host, size,
// licence, destination, verification) in its own confirmation; this view
// cannot confirm for the user. Downloads run in Rust; hiding the view
// does not stop them.
import { useEffect, useRef, useState } from "react";
import type { WireManaged, WireToolchains } from "../bridge/protocol";
import { installedOf, jobText, offerFor, runningJobs } from "./toolchainsModel";

export interface ToolchainsSource {
  toolchainList(): Promise<WireToolchains>;
  toolchainRediscover(): Promise<void>;
  toolchainManaged(): Promise<WireManaged>;
  toolchainInstall(tool: string, version: string | null, repair: boolean, remember: boolean): Promise<number>;
  toolchainRemove(folder: string): Promise<number>;
  toolchainManage(action: { kind: "cancel"; job: bigint } | { kind: "forgetSource"; source: string }): Promise<void>;
}

export function ToolchainsView({
  source,
  tick,
  managedTick,
  fail,
}: {
  source: ToolchainsSource;
  /** Moves on `toolchainsChanged`. */
  tick: number;
  /** Moves on `managedToolchainsChanged`. */
  managedTick: number;
  fail(what: string, err: unknown): void;
}) {
  const [found, setFound] = useState<WireToolchains | null>(null);
  const [managed, setManaged] = useState<WireManaged | null>(null);
  const [remember, setRemember] = useState(false);
  const failRef = useRef(fail);
  failRef.current = fail;

  useEffect(() => {
    let live = true;
    source.toolchainList().then((t) => live && setFound(t), (e) => failRef.current("Toolchains", e));
    return () => {
      live = false;
    };
  }, [source, tick]);

  useEffect(() => {
    let live = true;
    source.toolchainManaged().then((m) => live && setManaged(m), (e) => failRef.current("Managed tools", e));
    return () => {
      live = false;
    };
  }, [source, managedTick]);

  const act = (what: string, run: () => Promise<unknown>) => void run().catch((e) => fail(what, e));

  return (
    <div className="toolchains" aria-label="Toolchains">
      <section>
        <h3>
          Found on this machine{" "}
          <button type="button" onClick={() => act("Rediscover", () => source.toolchainRediscover())}>
            Rediscover
          </button>
        </h3>
        {!found ? (
          <p>Looking…</p>
        ) : (
          <ul>
            {found.installations
              .filter((i) => i.preferred)
              .map((i) => (
                <li key={`${i.tool}:${i.executable}`} title={i.executable}>
                  <strong>{i.tool}</strong> {i.version ?? "unknown version"} · {i.origin}
                  {i.health !== "ok" ? ` · ${i.health}` : ""}
                </li>
              ))}
            {found.discovering ? <li>Still looking…</li> : null}
          </ul>
        )}
      </section>
      {managed ? (
        <section>
          <h3>Installed by Sorite</h3>
          {runningJobs(managed).length > 0 || managed.jobs.length > 0 ? (
            <ul aria-label="Jobs">
              {managed.jobs.map((j) => (
                <li key={String(j.id)} className={j.failed ? "failed" : undefined}>
                  {jobText(j)}{" "}
                  {!j.done ? (
                    <button type="button" onClick={() => act("Cancel", () => source.toolchainManage({ kind: "cancel", job: j.id }))}>
                      Cancel
                    </button>
                  ) : null}
                </li>
              ))}
            </ul>
          ) : null}
          <ul aria-label="Catalogue">
            {managed.catalogue.map((t) => {
              const offer = offerFor(t, managed);
              const have = installedOf(t.tool, managed);
              return (
                <li key={t.tool}>
                  <strong>{t.tool}</strong> <span className="muted">{t.licence}</span>
                  {have.map((i) => (
                    <div key={i.folder} title={`${i.url}\nSHA-256 ${i.sha256}\n${i.verification}`}>
                      {i.version} ({i.arch}){" "}
                      <button type="button" onClick={() => act("Repair", () => source.toolchainInstall(t.tool, i.version, true, remember))}>
                        Repair
                      </button>{" "}
                      <button type="button" onClick={() => act("Remove", () => source.toolchainRemove(i.folder))}>
                        Remove
                      </button>
                    </div>
                  ))}
                  {offer.kind === "install" && !have.some((i) => i.version === offer.version) ? (
                    <div>
                      <button type="button" onClick={() => act("Install", () => source.toolchainInstall(t.tool, offer.version, false, remember))}>
                        Install {offer.version}…
                      </button>
                    </div>
                  ) : offer.kind === "sourceOff" ? (
                    <div className="muted">Downloads from {offer.source} are off (settings: [toolchains] sources).</div>
                  ) : offer.kind === "guided" ? (
                    <div>
                      Install it with the vendor's installer from <code className="selectable">{offer.url}</code>, then
                      Rediscover.
                    </div>
                  ) : offer.kind === "discoverOnly" ? (
                    <div className="muted">Found when installed; Sorite does not install it.</div>
                  ) : null}
                </li>
              );
            })}
          </ul>
          <label>
            <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} /> Don't ask again for
            this source
          </label>
          {managed.rememberedSources.map((s) => (
            <div key={s}>
              Not asking for {s}{" "}
              <button type="button" onClick={() => act("Forget", () => source.toolchainManage({ kind: "forgetSource", source: s }))}>
                Ask again
              </button>
            </div>
          ))}
          <p className="muted">Installed under {managed.root}</p>
        </section>
      ) : null}
    </div>
  );
}
