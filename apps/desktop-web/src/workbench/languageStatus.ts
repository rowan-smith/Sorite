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
