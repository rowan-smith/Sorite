// The only module that talks to Tauri. Everything else receives a Host.
import { Channel, invoke } from "@tauri-apps/api/core";
import type { BridgeEvent, Hello, QuitReply } from "./protocol";

export class Host {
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

  perfMark(name: string): Promise<void> {
    return invoke("perf_mark", { name });
  }

  quit(force: boolean): Promise<QuitReply> {
    return invoke<QuitReply>("quit", { generation: this.generation, force });
  }
}
