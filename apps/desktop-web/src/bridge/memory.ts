// In-memory transport for tests: the given handlers play the session host.
// Unhandled commands answer `refused`, as the real host does for commands
// outside a capability.
import type { BridgeEvent } from "./protocol";
import type { Command, Commands, Transport } from "./transport";

export type Handlers = { [C in Command]?: (args: Commands[C]["args"]) => Commands[C]["reply"] | Promise<Commands[C]["reply"]> };

export class MemoryTransport implements Transport {
  readonly calls: { command: Command; args: unknown }[] = [];
  private listeners: ((event: BridgeEvent) => void)[] = [];
  subscribedGeneration: string | null = null;

  constructor(private readonly handlers: Handlers) {}

  async call<C extends Command>(command: C, args: Commands[C]["args"]): Promise<Commands[C]["reply"]> {
    this.calls.push({ command, args });
    const handler = this.handlers[command] as ((a: Commands[C]["args"]) => Commands[C]["reply"]) | undefined;
    if (!handler) throw { kind: "refused", detail: `no handler for ${command}` };
    // Replies are asynchronous on every real transport.
    await Promise.resolve();
    return handler(args);
  }

  async subscribe(generation: string, onEvent: (event: BridgeEvent) => void): Promise<void> {
    this.subscribedGeneration = generation;
    this.listeners.push(onEvent);
  }

  /** Deliver a host event to every subscriber, in order. */
  emit(event: BridgeEvent): void {
    for (const l of this.listeners) l(event);
  }
}
