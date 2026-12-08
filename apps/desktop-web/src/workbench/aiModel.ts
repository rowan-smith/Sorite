// Pure helpers for the AI views: which core command ids are AI requests,
// and the words the panels show. Kept apart from React for tests.
import type { AiStart, WireAgentStep, WireAiCommand, WireRole } from "../bridge/protocol";

/** Core command ids that prepare an AI request (a preview opens). */
export const AI_REQUESTS: Readonly<Record<string, WireAiCommand>> = {
  "ai.explainSelection": "explainSelection",
  "ai.explainSymbol": "explainSymbol",
  "ai.explainDiagnostic": "explainDiagnostic",
  "ai.suggestFix": "suggestFix",
  "ai.generateTests": "generateTests",
  "ai.reviewChanges": "reviewChanges",
  "ai.explainBuildFailure": "explainBuildFailure",
  "ai.explainTestFailure": "explainTestFailure",
  "ai.explainDebuggerState": "explainDebuggerState",
  "ai.explainPrediction": "explainPrediction",
  "ai.suggestDebugFix": "debugFix",
};

/** Commands about the debugger need the separate debugger-sharing consent. */
export function needsDebugger(command: WireAiCommand): boolean {
  return command === "explainDebuggerState" || command === "explainPrediction" || command === "debugFix";
}

export function roleLabel(role: WireRole): string {
  return role === "user" ? "You" : role === "assistant" ? "AI" : "Note";
}

export const ATTACH_KINDS = [
  ["selection", "Selection"],
  ["symbol", "Symbol"],
  ["diagnostics", "Diagnostics"],
  ["search", "Search results"],
] as const;

/** What the agent panel says about the run's step. */
export function stepText(step: WireAgentStep): string {
  switch (step.state) {
    case "working":
      return step.label;
    case "planReady":
      return "Plan ready for approval";
    case "needsApproval":
      return `Waiting for approval: ${step.label}`;
    case "reviewingProposal":
      return "Proposed changes are ready to review";
    case "finished":
      return "Finished";
    case "ended":
      return step.label;
  }
}

/** What to do with a started request. */
export type StartNext = { open: string } | { consent: string[] } | { refused: string };

export function nextAfterStart(start: AiStart): StartNext {
  switch (start.kind) {
    case "preview":
      return { open: start.id };
    case "needsDebuggerConsent":
      return { consent: start.destinations };
    case "refused":
      return { refused: start.message };
  }
}
