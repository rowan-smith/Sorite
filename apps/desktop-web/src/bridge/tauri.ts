// The only module that imports Tauri. Tauri 2, Tauri 3 and the Servo
// runtime (which routes `invoke` over postMessage) all use this adapter.
import { Channel, invoke } from "@tauri-apps/api/core";
import { isBridgeError, type BridgeEvent } from "./protocol";
import type { ClientError, Command, Commands, Transport } from "./transport";

function normalise(err: unknown): ClientError {
  if (isBridgeError(err)) return err;
  return { kind: "transport", detail: typeof err === "string" ? err : JSON.stringify(err) };
}

export const tauriTransport: Transport = {
  async call<C extends Command>(command: C, args: Commands[C]["args"]): Promise<Commands[C]["reply"]> {
    try {
      // Every command takes one argument object named `args` on the host.
      return await invoke<Commands[C]["reply"]>(command, { args });
    } catch (err) {
      throw normalise(err);
    }
  },
  async subscribe(generation: string, onEvent: (event: BridgeEvent) => void): Promise<void> {
    const channel = new Channel<BridgeEvent>();
    channel.onmessage = onEvent;
    try {
      await invoke("subscribe", { generation, channel });
    } catch (err) {
      throw normalise(err);
    }
  },
  async unchecked(command: string, args: Record<string, unknown>): Promise<unknown> {
    try {
      return await invoke(command, { args });
    } catch (err) {
      throw normalise(err);
    }
  },
};
