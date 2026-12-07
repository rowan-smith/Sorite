// The only module that talks to Tauri. Everything else receives a Host.
import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  BridgeEvent,
  Digest,
  TxnProbe,
  DocumentTransport,
  Hello,
  OpenedDocument,
  QuitReply,
  SpansReply,
  SyncReply,
  WireState,
  WireUpdate,
} from "./protocol";

export class Host implements DocumentTransport {
  private constructor(readonly hello: Hello) {}

  static async connect(onEvent: (event: BridgeEvent) => void): Promise<Host> {
    const hello = await invoke<Hello>("hello");
    const channel = new Channel<BridgeEvent>();
    channel.onmessage = onEvent;
    await invoke("subscribe", { generation: hello.generation, channel });
    return new Host(hello);
  }

  get generation(): string {
    return this.hello.generation;
  }

  listFiles(): Promise<string[]> {
    return invoke<string[]>("list_files", { generation: this.generation });
  }

  open(path: string): Promise<OpenedDocument> {
    return invoke<OpenedDocument>("open_document", { generation: this.generation, path });
  }

  close(doc: string, force: boolean): Promise<void> {
    return invoke("close_document", { generation: this.generation, doc, force });
  }

  sync(doc: string, base: string, updates: WireUpdate[], txn?: string): Promise<SyncReply> {
    return invoke<SyncReply>("sync_document", { generation: this.generation, doc, base, updates, txn: txn ?? null });
  }

  undo(doc: string, base: string, txn?: string): Promise<SyncReply> {
    return invoke<SyncReply>("undo", { generation: this.generation, doc, base, txn: txn ?? null });
  }

  redo(doc: string, base: string, txn?: string): Promise<SyncReply> {
    return invoke<SyncReply>("redo", { generation: this.generation, doc, base, txn: txn ?? null });
  }

  save(doc: string, base: string, txn?: string): Promise<SyncReply> {
    return invoke<SyncReply>("save_document", { generation: this.generation, doc, base, txn: txn ?? null });
  }

  probe(doc: string, txn: string): Promise<TxnProbe> {
    return invoke<TxnProbe>("probe_transaction", { generation: this.generation, doc, txn });
  }

  digest(doc: string): Promise<Digest> {
    return invoke<Digest>("document_digest", { generation: this.generation, doc });
  }

  snapshot(doc: string): Promise<{ text: string; state: WireState }> {
    return invoke("document_snapshot", { generation: this.generation, doc });
  }

  state(doc: string): Promise<WireState> {
    return invoke<WireState>("document_state", { generation: this.generation, doc });
  }

  spans(doc: string, fromLine: number, toLine: number): Promise<SpansReply> {
    return invoke<SpansReply>("syntax_spans", { generation: this.generation, doc, fromLine, toLine });
  }

  perfMark(name: string): Promise<void> {
    return invoke("perf_mark", { name });
  }

  /** Perf and self-test modes only: print a JSON report and exit. */
  report(report: unknown): Promise<void> {
    return invoke("selftest_report", { report });
  }

  /** Raw call for self-tests of the bridge's input validation. */
  raw<T>(command: string, args: Record<string, unknown>): Promise<T> {
    return invoke<T>(command, args);
  }

  quit(force: boolean): Promise<QuitReply> {
    return invoke<QuitReply>("quit", { generation: this.generation, force });
  }
}
