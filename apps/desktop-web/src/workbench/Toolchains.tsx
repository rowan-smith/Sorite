// Development Environment (Phase 3 tasks 013A–013D): what each project
// needs and what it resolves to, what discovery found, the user's
// overrides, and the tools Sorite can install. One data-driven view for
// every ecosystem. Installing, repairing, removing and picking an
// override's path go to the native host (its own confirmation and file
// picker); this view cannot confirm for the user or name a path. Nothing
// here runs a tool, and nothing is fetched while the view is hidden.
import { useEffect, useRef, useState } from "react";
import type {
  WireManaged,
  WireProjectToolchains,
  WireRequirements,
  WireRequirement,
  WireTaskEnvironment,
  WireToolchains,
} from "../bridge/protocol";
import {
  byEcosystem,
  candidateText,
  installedOf,
  jobText,
  offerFor,
  requirementStatus,
  runningJobs,
} from "./toolchainsModel";

export interface ToolchainsSource {
  toolchainList(): Promise<WireToolchains>;
  toolchainRediscover(): Promise<void>;
  toolchainManaged(): Promise<WireManaged>;
  toolchainInstall(tool: string, version: string | null, repair: boolean, remember: boolean): Promise<number>;
  toolchainRemove(folder: string): Promise<number>;
  toolchainManage(action: { kind: "cancel"; job: bigint } | { kind: "forgetSource"; source: string }): Promise<void>;
  toolchainRequirements(): Promise<WireRequirements>;
  toolchainSelect(project: string, tool: string, choice: { index: number; executable: string } | null): Promise<void>;
  toolchainOverride(tool: string, clear: boolean): Promise<void>;
  toolchainEnvironment(project: string | null): Promise<WireTaskEnvironment>;
}

export interface ProjectActions {
  select(project: string, tool: string, choice: { index: number; executable: string } | null): void;
  install(tool: string): void;
  override(tool: string): void;
  environment(project: string): void;
}

/** One requirement: what is asked, what it resolves to, why, and the
 * actions that fix it. */
export function RequirementRow({
  project,
  r,
  installable,
  actions,
}: {
  project: string;
  r: WireRequirement;
  installable: boolean;
  actions: ProjectActions;
}) {
  const status = requirementStatus(r);
  const chosenIndex = r.chosen ? r.candidates.findIndex((c) => c.executable === r.chosen?.executable) : -1;
  return (
    <li className={`requirement ${status.state}`} data-tool={r.tool}>
      <div>
        <strong>{r.tool}</strong> {r.wanted}
        {r.file ? (
          <span className="muted">
            {" "}
            from {r.file}
            {r.line != null ? `:${r.line}` : ""}
          </span>
        ) : null}
      </div>
      <div>{r.chosen ? <span title={r.chosen.executable}>{candidateText(r.chosen, r.tool)}</span> : <span>not resolved</span>}</div>
      <div className={status.state === "ok" ? "muted" : undefined} role={status.state === "ok" ? undefined : "status"}>
        {status.text}
      </div>
      {r.deciding ? (
        <div className="actions">
          {r.candidates.length > 0 ? (
            <select
              aria-label={`Installation of ${r.tool} for this project`}
              value={chosenIndex >= 0 ? String(chosenIndex) : ""}
              onChange={(e) => {
                const i = e.target.value === "" ? -1 : Number(e.target.value);
                const c = r.candidates[i];
                actions.select(project, r.tool, c ? { index: i, executable: c.executable } : null);
              }}
            >
              <option value="">Automatic</option>
              {r.candidates.map((c, i) => (
                <option key={c.executable} value={String(i)} title={c.executable}>
                  {candidateText(c, r.tool)}
                </option>
              ))}
            </select>
          ) : null}{" "}
          {installable && status.state !== "ok" ? (
            <button type="button" onClick={() => actions.install(r.tool)}>
              Install {r.tool}…
            </button>
          ) : null}{" "}
          <button type="button" onClick={() => actions.override(r.tool)}>
            Override…
          </button>
        </div>
      ) : null}
    </li>
  );
}

/** A project's requirements and, on request, its task environment. */
export function ProjectSection({
  project,
  managed,
  env,
  actions,
}: {
  project: WireProjectToolchains;
  managed: WireManaged | null;
  env: WireTaskEnvironment | undefined;
  actions: ProjectActions;
}) {
  const installable = (tool: string) => !!managed?.catalogue.some((t) => t.tool === tool && t.class === "download");
  return (
    <section className="dev-project" aria-label={`${project.language} project ${project.root}`}>
      <h4>
        {project.language} · <span className="selectable">{project.root}</span>
      </h4>
      {project.requirements.length === 0 ? <p className="muted">Its files name no tool versions.</p> : null}
      <ul>
        {project.requirements.map((r, i) => (
          <RequirementRow key={`${r.tool}:${i}`} project={project.project} r={r} installable={installable(r.tool)} actions={actions} />
        ))}
      </ul>
      {project.fileProblems.map((f) => (
        <p key={f.file} role="status">
          {f.file}: {f.message}
        </p>
      ))}
      <button type="button" aria-expanded={!!env} onClick={() => actions.environment(project.project)}>
        {env ? "Hide task environment" : "Show task environment"}
      </button>
      {env ? (
        <div aria-label="Task environment">
          {env.quick ? <p className="muted">Discovery is still running; this is what is known so far.</p> : null}
          <ul>
            {env.toolDirs.map((d) => (
              <li key={d.dir}>
                {d.tool}: <code className="selectable">{d.dir}</code>
              </li>
            ))}
          </ul>
          <details>
            <summary>PATH ({env.path.length} folders)</summary>
            <ol>
              {env.path.map((p, i) => (
                <li key={`${i}:${p}`}>
                  <code className="selectable">{p}</code>
                </li>
              ))}
            </ol>
          </details>
        </div>
      ) : null}
    </section>
  );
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
  const [requirements, setRequirements] = useState<WireRequirements | null>(null);
  const [envs, setEnvs] = useState<Record<string, WireTaskEnvironment>>({});
  const [overrideTool, setOverrideTool] = useState("");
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
    source.toolchainRequirements().then(
      (r) => live && setRequirements(r),
      (e) => failRef.current("Project requirements", e),
    );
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
  const actions: ProjectActions = {
    select: (project, tool, choice) => act("Choose installation", () => source.toolchainSelect(project, tool, choice)),
    install: (tool) => {
      const t = managed?.catalogue.find((c) => c.tool === tool);
      const offer = t && managed ? offerFor(t, managed) : null;
      act("Install", () => source.toolchainInstall(tool, offer?.kind === "install" ? offer.version : null, false, remember));
    },
    override: (tool) => act("Override", () => source.toolchainOverride(tool, false)),
    environment: (project) => {
      if (envs[project]) {
        setEnvs(({ [project]: _, ...rest }) => rest);
        return;
      }
      act("Task environment", () =>
        source.toolchainEnvironment(project).then((env) => setEnvs((all) => ({ ...all, [project]: env }))),
      );
    },
  };

  return (
    <div className="toolchains" aria-label="Development Environment">
      <section>
        <h3>Projects</h3>
        {!requirements ? (
          <p>Reading project files…</p>
        ) : requirements.projects.length === 0 ? (
          <p className="muted">{requirements.reading ? "Reading project files…" : "No projects found."}</p>
        ) : (
          requirements.projects.map((p) => (
            <ProjectSection key={p.project} project={p} managed={managed} env={envs[p.project]} actions={actions} />
          ))
        )}
      </section>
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
          <>
            {byEcosystem(found.installations).map(([ecosystem, list]) => (
              <div key={ecosystem}>
                <h4>{ecosystem}</h4>
                <ul>
                  {list.map((i) => (
                    <li key={`${i.tool}:${i.executable}`} title={i.executable}>
                      <strong>{i.tool}</strong> {i.version ?? "unknown version"} · {i.origin}
                      {i.archs.length > 0 ? ` · ${i.archs.join(", ")}` : ""}
                      {i.health !== "ok" ? ` · ${i.health}${i.healthDetail ? `: ${i.healthDetail}` : ""}` : ""}
                    </li>
                  ))}
                </ul>
              </div>
            ))}
            {found.discovering ? <p>Still looking…</p> : null}
          </>
        )}
      </section>
      {found ? (
        <section>
          <h3>Overrides</h3>
          <ul>
            {found.overrides.map((o) => (
              <li key={`${o.tool}:${o.path}`}>
                <strong>{o.tool}</strong> <code className="selectable">{o.path}</code>{" "}
                {o.fromView ? (
                  <button type="button" onClick={() => act("Clear override", () => source.toolchainOverride(o.tool, true))}>
                    Clear
                  </button>
                ) : (
                  <span className="muted">in settings.toml</span>
                )}
              </li>
            ))}
          </ul>
          <label>
            Tool{" "}
            <select aria-label="Tool to override" value={overrideTool} onChange={(e) => setOverrideTool(e.target.value)}>
              <option value="">Choose…</option>
              {found.tools.map((t) => (
                <option key={t} value={t}>
                  {t}
                </option>
              ))}
            </select>
          </label>{" "}
          <button type="button" disabled={!overrideTool} onClick={() => act("Override", () => source.toolchainOverride(overrideTool, false))}>
            Set override…
          </button>
        </section>
      ) : null}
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
