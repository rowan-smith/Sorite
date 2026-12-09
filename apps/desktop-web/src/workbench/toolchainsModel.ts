// Pure helpers for the Toolchains view (Phase 3 tasks 013A–013C): what
// each catalogued tool offers, and jobs in words. The core decides
// everything; these only shape what it reported.
import type {
  WireCatalogueTool,
  WireInstallation,
  WireManaged,
  WireManagedInstall,
  WireManagedJob,
  WireProjectToolchains,
  WireRequirement,
} from "../bridge/protocol";

export type Offer =
  /** Downloadable now (its source is enabled in settings). */
  | { kind: "install"; version: string }
  /** Downloadable, but its source is off (settings: [toolchains] sources). */
  | { kind: "sourceOff"; source: string }
  /** The vendor's installer is needed: open its page, then rediscover. */
  | { kind: "guided"; url: string }
  /** Sorite only finds existing installations. */
  | { kind: "discoverOnly" };

export function offerFor(tool: WireCatalogueTool, managed: WireManaged): Offer {
  if (tool.class === "guided" && tool.guide) return { kind: "guided", url: tool.guide };
  const newest = tool.versions[0];
  if (tool.class !== "download" || newest === undefined) return { kind: "discoverOnly" };
  const source = tool.source ?? "";
  if (!managed.enabledSources.includes(source)) return { kind: "sourceOff", source };
  return { kind: "install", version: newest };
}

export function installedOf(tool: string, managed: WireManaged): WireManagedInstall[] {
  return managed.installed.filter((i) => i.tool === tool);
}

function mb(bytes: number | bigint): string {
  return `${(Number(bytes) / 1_000_000).toFixed(1)} MB`;
}

/** A job in words: "downloading 12.0 of 63.9 MB", "failed: …". */
export function jobText(job: WireManagedJob): string {
  const what = `${job.action} ${job.tool} ${job.version}`;
  if (job.done) return job.failed ? `${what} failed: ${job.message ?? ""}` : `${what}: ${job.message ?? "done"}`;
  if (job.stage === "downloading" && Number(job.total) > 0) {
    return `${what}: downloading ${mb(job.bytes)} of ${mb(job.total)}`;
  }
  return `${what}: ${job.stage ?? "starting"}…`;
}

/** Jobs still running. */
export function runningJobs(managed: WireManaged): WireManagedJob[] {
  return managed.jobs.filter((j) => !j.done);
}

// ---- Development Environment (013D) -------------------------------------


export type RequirementState = "ok" | "missing" | "ambiguous" | "problem";

/** How a requirement stands, and the sentence shown for it (the same text
 * goes to notifications and the Problems view). */
export function requirementStatus(r: WireRequirement): { state: RequirementState; text: string } {
  if (r.outcome === "none") {
    return { state: "missing", text: `${r.tool} ${r.wanted} was not found. ${r.explanation}`.trim() };
  }
  if (r.outcome === "ambiguous") {
    return { state: "ambiguous", text: `Several ${r.tool} installations fit ${r.wanted}; choose one. ${r.explanation}`.trim() };
  }
  if (r.problems.length > 0) return { state: "problem", text: r.problems.join("; ") };
  return { state: "ok", text: r.explanation };
}

export interface ToolProblem {
  project: string;
  tool: string;
  state: RequirementState;
  text: string;
  /** Workspace path of the file that asks for the tool, and its line. */
  file: string | null;
  line: number | null;
  /** The catalogue can install it (from an enabled source or not). */
  installable: boolean;
}

/** Missing or incompatible tools across projects, one per project and
 * tool (the deciding requirement), bounded. */
export function toolProblems(projects: WireProjectToolchains[], managed: WireManaged | null, max = 200): ToolProblem[] {
  const out: ToolProblem[] = [];
  for (const p of projects) {
    for (const r of p.requirements) {
      if (!r.deciding) continue;
      const { state, text } = requirementStatus(r);
      if (state === "ok") continue;
      const tool = managed?.catalogue.find((t) => t.tool === r.tool);
      out.push({
        project: p.project,
        tool: r.tool,
        state,
        text,
        file: r.file,
        line: r.line,
        installable: !!tool && tool.class === "download",
      });
      if (out.length >= max) return out;
    }
  }
  return out;
}

/** The installations discovery prefers, grouped by ecosystem (sorted). */
export function byEcosystem(installations: WireInstallation[]): [string, WireInstallation[]][] {
  const groups = new Map<string, WireInstallation[]>();
  for (const i of installations) {
    if (!i.preferred && i.health === "ok") continue;
    const list = groups.get(i.ecosystem) ?? [];
    list.push(i);
    groups.set(i.ecosystem, list);
  }
  return [...groups.entries()].sort(([a], [b]) => a.localeCompare(b));
}

/** "rustc 1.97.0 · rustup" for a chosen candidate. */
export function candidateText(c: { version: string | null; origin: string }, tool: string): string {
  return `${tool} ${c.version ?? "unknown version"} · ${c.origin}`;
}
