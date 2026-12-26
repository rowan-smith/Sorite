#!/usr/bin/env python3
"""Reproduce a debug adapter stopping at a breakpoint without Sorite.

Drives a Debug Adapter Protocol server over stdio through the same
requests Sorite sends: initialize, launch, setBreakpoints,
configurationDone, threads, stackTrace, scopes and variables. Prints
each request and whether the adapter answered it.

Used by CI to tell whether a debug adapter (for example lldb-dap on a
Rust program on Windows) fails on its own, which makes the failure an
upstream defect and not Sorite's.

With `threads` as the last argument it asks for the call stack of every
thread instead of the variables, as the call stacks view does.

Usage: dap_scopes_repro.py ADAPTER PROGRAM SOURCE LINE [threads]
Exit 0: every request answered. Exit 1: the adapter exited or did not
answer within the timeout.
"""

import json
import os
import subprocess
import sys
import threading
import queue

TIMEOUT = 60


def main() -> int:
    adapter, program, source, line = sys.argv[1:5]
    proc = subprocess.Popen(
        [adapter],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    messages: "queue.Queue[dict | None]" = queue.Queue()

    def reader() -> None:
        out = proc.stdout
        while True:
            header = b""
            while not header.endswith(b"\r\n\r\n"):
                byte = out.read(1)
                if not byte:
                    messages.put(None)
                    return
                header += byte
            length = 0
            for part in header.decode("ascii", "replace").split("\r\n"):
                if part.lower().startswith("content-length:"):
                    length = int(part.split(":", 1)[1])
            body = out.read(length)
            messages.put(json.loads(body))

    threading.Thread(target=reader, daemon=True).start()
    seq = 0

    def send(command: str, arguments: dict) -> int:
        nonlocal seq
        seq += 1
        body = json.dumps(
            {"seq": seq, "type": "request", "command": command, "arguments": arguments}
        ).encode()
        proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        proc.stdin.flush()
        return seq

    def wait(predicate, what: str):
        while True:
            try:
                msg = messages.get(timeout=TIMEOUT)
            except queue.Empty:
                print(f"no answer to {what} within {TIMEOUT} s")
                return None
            if msg is None:
                code = proc.wait(timeout=10)
                print(f"the adapter exited (code {code}) while waiting for {what}")
                err = proc.stderr.read().decode("utf-8", "replace")
                if err:
                    print("adapter stderr:", err[-2000:])
                return None
            if predicate(msg):
                return msg

    def request(command: str, arguments: dict):
        n = send(command, arguments)
        msg = wait(
            lambda m: m.get("type") == "response" and m.get("request_seq") == n,
            command,
        )
        if msg is not None:
            print(f"{command}: success={msg.get('success')}")
        return msg

    if request("initialize", {"adapterID": "repro", "linesStartAt1": True,
                               "columnsStartAt1": True, "pathFormat": "path"}) is None:
        return 1
    n_launch = send("launch", {"program": program, "args": [],
                               "cwd": os.path.dirname(program), "stopOnEntry": False})
    if wait(lambda m: m.get("event") == "initialized", "initialized") is None:
        return 1
    if request("setBreakpoints", {"source": {"path": source},
                                  "breakpoints": [{"line": int(line)}]}) is None:
        return 1
    if request("configurationDone", {}) is None:
        return 1
    if wait(lambda m: m.get("event") == "stopped", "the stop") is None:
        return 1
    print("stopped")
    del n_launch
    threads = request("threads", {})
    if threads is None:
        return 1
    if sys.argv[5:] == ["threads"]:
        # The list of the first answer can be from before the program ran.
        threads = request("threads", {})
        if threads is None:
            return 1
        for t in threads["body"]["threads"]:
            trace = request("stackTrace", {"threadId": t["id"], "startFrame": 0, "levels": 20})
            if trace is None:
                print(f"  thread {t['id']} ({t.get('name')})")
                return 1
            names = [f.get("name") for f in trace.get("body", {}).get("stackFrames", [])]
            print(f"  {t.get('name')}: {names}")
        request("disconnect", {"terminateDebuggee": True})
        return 0
    thread = threads["body"]["threads"][0]["id"]
    stopped = [t["id"] for t in threads["body"]["threads"] if t.get("name") == "main"]
    thread = stopped[0] if stopped else thread
    trace = request("stackTrace", {"threadId": thread, "startFrame": 0, "levels": 20})
    if trace is None:
        return 1
    frame = trace["body"]["stackFrames"][0]
    print(f"top frame: {frame.get('name')} line {frame.get('line')}")
    scopes = request("scopes", {"frameId": frame["id"]})
    if scopes is None:
        return 1
    for scope in scopes["body"]["scopes"]:
        variables = request("variables", {"variablesReference": scope["variablesReference"]})
        if variables is None:
            return 1
        names = [v["name"] for v in variables["body"]["variables"]][:10]
        print(f"  {scope['name']}: {names}")
    request("disconnect", {"terminateDebuggee": True})
    return 0


if __name__ == "__main__":
    sys.exit(main())
