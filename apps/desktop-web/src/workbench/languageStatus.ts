// Status-bar text for a document's language server. Servers start lazily
// (the first document that needs one, in a trusted folder) and stop after
// an idle grace, so "stopped" is normal and not an error.
import type { WireLanguageStatus } from "../bridge/protocol";

export interface LanguageBadge {
  text: string;
  title: string;
  problem: boolean;
}

export function languageBadge(s: WireLanguageStatus): LanguageBadge | null {
  const v = s.service;
  switch (v.state) {
    case "noServer":
    case "outside":
      return null;
    case "disabled":
      return { text: `${v.server}: off`, title: `The profile turns ${v.server} off`, problem: false };
    case "restricted":
      return { text: `${v.server}: restricted`, title: `Trust this folder to start ${v.server} (it may run code from the folder)`, problem: false };
    case "starting":
    case "running":
    case "stopping":
      return { text: `${v.server}: ${v.state}`, title: `Language server ${v.server} is ${v.state}`, problem: false };
    case "stopped":
      return { text: `${v.server}: idle`, title: `${v.server} is not running; it starts when a file needs it`, problem: false };
    case "crashed":
      return { text: `${v.server}: crashed`, title: `${v.message} (restarts while files need it)`, problem: true };
    case "failed":
      return { text: `${v.server}: failed`, title: v.message, problem: true };
  }
}

/** Status-bar text for a structured file's schema (`null`: no schema). */
export interface SchemaBadge extends LanguageBadge {
  /** Clicking downloads the schema (with a native confirmation). */
  download: boolean;
}

export function schemaBadge(s: WireLanguageStatus): SchemaBadge | null {
  const v = s.schema;
  if (!v) return null;
  if (v.downloading) return { text: "Schema: downloading…", title: v.downloadable ?? v.name, problem: false, download: false };
  if (v.problem) {
    const download = v.downloadable !== null && v.problem === "not downloaded";
    return {
      text: download ? "Schema: download" : "Schema: unavailable",
      title: download ? `Download ${v.downloadable} (${v.provenance})` : `${v.name}: ${v.problem}`,
      problem: !download,
      download,
    };
  }
  return { text: `Schema: ${v.name}`, title: `${v.name}, ${v.provenance}`, problem: false, download: false };
}
