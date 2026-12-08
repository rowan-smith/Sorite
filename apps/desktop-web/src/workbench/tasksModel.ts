// Pure helpers for the Tasks panel: run state text and the output buffer
// that grows chunk by chunk from the host's byte offsets.
import type { OutputChunkReply, WireRunState } from "../bridge/protocol";

/** Characters of output kept on screen; the run keeps more (up to its ring). */
export const SHOWN_OUTPUT = 200 * 1024;

export interface OutputBuffer {
  /** Next byte offset to ask for (decimal). */
  offset: string;
  text: string;
  /** The start was cut to keep the view bounded. */
  trimmed: boolean;
}

export const EMPTY_OUTPUT: OutputBuffer = { offset: "0", text: "", trimmed: false };

export function appendChunk(buffer: OutputBuffer, chunk: OutputChunkReply, limit = SHOWN_OUTPUT): OutputBuffer {
  let text = buffer.text;
  if (chunk.skipped !== "0") text += `[… ${chunk.skipped} bytes were dropped …]\n`;
  text += chunk.text;
  let trimmed = buffer.trimmed;
  if (text.length > limit) {
    // Start at a line boundary after the cut, when there is one.
    const cut = text.length - limit;
    const newline = text.indexOf("\n", cut);
    text = text.slice(newline >= 0 && newline - cut < 4096 ? newline + 1 : cut);
    trimmed = true;
  }
  return { offset: chunk.end, text, trimmed };
}

export function isActive(state: WireRunState): boolean {
  return state.state === "queued" || state.state === "starting" || state.state === "running" || state.state === "cancelling";
}

export function runStateText(state: WireRunState): string {
  switch (state.state) {
    case "exited":
      return state.success ? `succeeded (${state.status})` : `failed (${state.status})`;
    case "failed":
      return `could not start: ${state.reason}`;
    default:
      return state.state;
  }
}
