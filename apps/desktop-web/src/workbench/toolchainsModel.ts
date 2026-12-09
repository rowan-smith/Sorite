// Pure helpers for the Toolchains view (Phase 3 tasks 013A–013C): what
// each catalogued tool offers, and jobs in words. The core decides
// everything; these only shape what it reported.
import type { WireCatalogueTool, WireManaged, WireManagedInstall, WireManagedJob } from "../bridge/protocol";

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
