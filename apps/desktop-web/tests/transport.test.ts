// 004F: transport independence. The client works over any Transport, and
// only the Tauri adapter may import Tauri.
import { describe, expect, it } from "vitest";
import { Host } from "../src/bridge/host";
import { MemoryTransport } from "../src/bridge/memory";
import type { BridgeEvent, Hello, SyncReply } from "../src/bridge/protocol";
import { CONTRACT_DIGEST } from "../src/bridge/generated/contract";

// Every frontend source file, as text (Vite glob: no Node APIs needed).
const SOURCES = import.meta.glob<string>("../src/**/*.{ts,tsx}", { query: "?raw", import: "default", eager: true });
const sources = () => Object.entries(SOURCES).map(([path, text]) => ({ path: path.replace("../src/", ""), text }));
const ALLOWED = new Set(["bridge/tauri.ts"]);

const hello = (over: Partial<Hello> = {}): Hello => ({
  protocol: 1,
  capabilities: ["documents", "syntaxSpans"],
  generation: "g1",
  workspace: null,
  notices: [],
  initialFile: null,
  perfStartup: false,
  perfTyping: null,
  selftest: false,
  compat: false,
  perfBridge: false,
  perfCycles: null, perfWorkload: null, diag: [], engine: { sandbox: "notApplicable", renderer: { software: false, reason: "", probe: false } },
  contract: null,
  contracts: [],
  ...over,
});

const state = { revision: "1", lenUtf16: 1, dirty: true, selection: [1, 1] as [number, number], secondary: [] };

describe("transport independence", () => {
  it("only the Tauri adapter imports @tauri-apps", () => {
    const all = sources();
    expect(all.length).toBeGreaterThan(10);
    const offenders = all
      .filter((f) => /from\s+["']@tauri-apps\/|import\(\s*["']@tauri-apps\//.test(f.text))
      .map((f) => f.path)
      .filter((p) => !ALLOWED.has(p));
    expect(offenders).toEqual([]);
  });

  it("components and the editor depend on the Transport interface, not on an adapter", () => {
    const offenders = sources()
      .filter((f) => f.path !== "main.tsx" && !f.path.startsWith("bridge/"))
      .filter((f) => /from\s+["'][./]*\/?bridge\/tauri["']/.test(f.text))
      .map((f) => f.path);
    expect(offenders).toEqual([]);
  });

  it("connects, checks the protocol and subscribes with the session generation", async () => {
    const t = new MemoryTransport({ hello: () => hello() });
    const host = await Host.connect(() => undefined, t);
    expect(host.generation).toBe("g1");
    expect(t.subscribedGeneration).toBe("g1");
    expect(host.has("syntaxSpans")).toBe(true);
    expect(host.has("contentDigest")).toBe(false);
  });

  it("refuses a host with an unknown protocol version", async () => {
    const t = new MemoryTransport({ hello: () => hello({ protocol: 99 }) });
    await expect(Host.connect(() => undefined, t)).rejects.toEqual({ kind: "unsupported", detail: "protocol 99" });
    expect(t.subscribedGeneration).toBeNull();
  });

  it("refuses a host built from another command contract", async () => {
    const t = new MemoryTransport({ hello: () => hello({ contract: "0000000000000000" }) });
    await expect(Host.connect(() => undefined, t)).rejects.toMatchObject({ kind: "unsupported" });
    expect(t.subscribedGeneration).toBeNull();
    const same = new MemoryTransport({ hello: () => hello({ contract: CONTRACT_DIGEST }) });
    expect((await Host.connect(() => undefined, same)).generation).toBe("g1");
  });

  it("sends where a command was invoked from", async () => {
    let seen: unknown = null;
    const t = new MemoryTransport({
      hello: () => hello(),
      execute_command: (args: unknown) => {
        seen = args;
        return "done";
      },
    });
    const host = await Host.connect(() => undefined, t);
    await host.executeCommand("ext.run", "1", { selection: true, explorerFile: false, explorerFolder: false });
    expect(seen).toEqual({ generation: "g1", id: "ext.run", doc: "1", invocation: { selection: true, explorerFile: false, explorerFolder: false } });
    await host.executeCommand("ext.run", null);
    expect((seen as { invocation: unknown }).invocation).toBeNull();
  });

  it("sends typed commands with session identity and transaction id", async () => {
    const reply: SyncReply = { status: "applied", state };
    const t = new MemoryTransport({ hello: () => hello(), sync_document: () => reply });
    const host = await Host.connect(() => undefined, t);
    await expect(host.sync("d1", "0", [{ changes: [{ from: 0, to: 0, insert: "x" }], hint: "typing", seal: false, selection: null, secondary: null }], "c:1")).resolves.toEqual(reply);
    expect(t.calls.at(-1)).toEqual({
      command: "sync_document",
      args: { generation: "g1", doc: "d1", base: "0", updates: [{ changes: [{ from: 0, to: 0, insert: "x" }], hint: "typing", seal: false, selection: null, secondary: null }], txn: "c:1" },
    });
  });

  it("passes the host's structured errors through unchanged", async () => {
    const t = new MemoryTransport({
      hello: () => hello(),
      open_document: () => {
        throw { kind: "notFound", detail: "nope.txt" };
      },
    });
    const host = await Host.connect(() => undefined, t);
    await expect(host.open("nope.txt")).rejects.toEqual({ kind: "notFound", detail: "nope.txt" });
    await expect(host.listFiles()).rejects.toMatchObject({ kind: "refused" });
  });

  it("delivers host events in order", async () => {
    const t = new MemoryTransport({ hello: () => hello() });
    const seen: BridgeEvent[] = [];
    await Host.connect((e) => seen.push(e), t);
    t.emit({ type: "documentChanged", doc: "d1", revision: "2" });
    t.emit({ type: "documentChanged", doc: "d1", revision: "3" });
    t.emit({ type: "saved", doc: "d1", state: null });
    expect(seen.map((e) => ("revision" in e ? e.revision : e.type))).toEqual(["2", "3", "saved"]);
  });

  it("cancellation rejects the caller without waiting for the host", async () => {
    let release: (v: string[]) => void = () => undefined;
    const t = new MemoryTransport({ hello: () => hello(), list_files: () => new Promise<string[]>((r) => (release = r)) });
    const host = await Host.connect(() => undefined, t);
    const abort = new AbortController();
    const pending = host.listFiles(abort.signal);
    abort.abort();
    await expect(pending).rejects.toEqual({ kind: "cancelled" });
    release(["late.txt"]); // the late reply is ignored
    const already = new AbortController();
    already.abort();
    await expect(host.listFiles(already.signal)).rejects.toEqual({ kind: "cancelled" });
  });

  it("aborting an open withdraws it on the host by request id", async () => {
    let release: (v: never) => void = () => undefined;
    const t = new MemoryTransport({
      hello: () => hello(),
      open_document: () => new Promise((r) => (release = r as (v: never) => void)),
      cancel_request: () => ({ cancelled: true }),
    });
    const host = await Host.connect(() => undefined, t);
    const abort = new AbortController();
    const pending = host.open("big.txt", abort.signal);
    abort.abort();
    await expect(pending).rejects.toEqual({ kind: "cancelled" });
    await Promise.resolve();
    const open = t.calls.find((c) => c.command === "open_document")!.args as { request: string | null };
    const cancel = t.calls.find((c) => c.command === "cancel_request")!.args as { request: string; generation: string };
    expect(open.request).toMatch(/^r\d+$/);
    expect(cancel).toEqual({ generation: "g1", request: open.request });
    release(undefined as never);
    // Without a signal there is nothing to withdraw: no request id is sent.
    const t2 = new MemoryTransport({ hello: () => hello(), open_document: () => ({ doc: "1", path: "a", language: "text", text: "", state }) });
    const host2 = await Host.connect(() => undefined, t2);
    await host2.open("a");
    expect((t2.calls.find((c) => c.command === "open_document")!.args as { request: unknown }).request).toBeNull();
  });
});
