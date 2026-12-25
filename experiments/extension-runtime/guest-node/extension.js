// The prototype extension in JavaScript: the same work, no library.
"use strict";
let buffer = Buffer.alloc(0);
let next = 0;
const waiting = new Map();

function send(message) {
  const body = Buffer.from(JSON.stringify(message));
  process.stdout.write(`Content-Length: ${body.length}\r\n\r\n`);
  process.stdout.write(body);
}

function readText(path) {
  const id = ++next;
  send({ type: "read_text", id, path });
  return new Promise((ok, bad) => waiting.set(id, { ok, bad }));
}

const work = {
  contract: () => ({ answer: "contract", major: 0, minor: 1 }),
  symbols: async ({ path }) => {
    const symbols = [];
    (await readText(path)).split("\n").forEach((text, line) => {
      const m = /^\s*fn ([^(<]+)/.exec(text);
      if (m) symbols.push({ name: m[1].trim(), line });
    });
    return { answer: "symbols", symbols };
  },
  organise: ({ text }) => ({
    answer: "text",
    text: [...new Set(text.replace(/\n$/, "").split("\n"))].sort().join("\n") + "\n",
  }),
  decorate: ({ first_line, text }) => {
    const spans = [];
    text.split("\n").forEach((l, i) => {
      for (let at = l.indexOf("TODO"); at >= 0; at = l.indexOf("TODO", at + 4))
        spans.push({ line: first_line + i, start: at, end: at + 4 });
    });
    return { answer: "spans", spans };
  },
  echo: ({ data }) => ({ answer: "text", text: data }),
  misbehave: ({ how }) => {
    if (how === "loop") for (;;);
    if (how === "crash") process.abort();
    throw new Error(`no such way: ${how}`);
  },
};

async function handle(message) {
  if (message.type === "host") {
    const w = waiting.get(message.id);
    waiting.delete(message.id);
    if (w) "Ok" in message.result ? w.ok(message.result.Ok) : w.bad(new Error(message.result.Err));
    return;
  }
  let result;
  try {
    result = { Ok: await work[message.call](message) };
  } catch (e) {
    result = { Err: String(e.message) };
  }
  send({ type: "reply", id: message.id, result });
}

process.stdin.on("data", (chunk) => {
  buffer = Buffer.concat([buffer, chunk]);
  for (;;) {
    const end = buffer.indexOf("\r\n\r\n");
    if (end < 0) return;
    const length = Number(/Content-Length: (\d+)/.exec(buffer.toString("latin1", 0, end))[1]);
    if (buffer.length < end + 4 + length) return;
    const body = buffer.subarray(end + 4, end + 4 + length);
    buffer = buffer.subarray(end + 4 + length);
    handle(JSON.parse(body.toString()));
  }
});
process.stdin.on("end", () => process.exit(0));
