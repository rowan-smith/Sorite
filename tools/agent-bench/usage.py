"""What an agent client reported about its own run (P4H-018).

One reader for each client, from the output it wrote. Nothing is
estimated: what a client did not report is ``None``, never zero.

``claude-code`` reads ``claude -p --output-format stream-json --verbose``.
Fields: https://code.claude.com/docs/en/agent-sdk/cost-tracking.md
(read 2026-12-25). ``modelUsage`` and ``total_cost_usd`` count subagents
and are running totals, so the last result counts. The cost is the
client's own estimate from a price table, not a bill.
"""

from __future__ import annotations

import json
from collections import Counter
from collections.abc import Iterable, Iterator

TOKENS = {
    "input": "inputTokens",
    "cache_write": "cacheCreationInputTokens",
    "cache_read": "cacheReadInputTokens",
    "output": "outputTokens",
}
SORITE_SERVER = "sorite-dev"


def messages(lines: Iterable[str]) -> Iterator[dict]:
    """The JSON objects among the lines; other output is not the client's."""
    for line in lines:
        if line.startswith("{"):
            try:
                value = json.loads(line)
            except ValueError:
                continue
            if isinstance(value, dict):
                yield value


def claude_code(lines: Iterable[str]) -> dict:
    start: dict = {}
    result: dict = {}
    # A response can arrive as several messages; a tool use has one id.
    calls: dict[str, str] = {}
    failed: set[str] = set()
    for m in messages(lines):
        kind = m.get("type")
        if kind == "system" and m.get("subtype") == "init":
            start = start or m
        elif kind == "result":
            # A crash can report zeros after a result that had the totals.
            if m.get("modelUsage") or not result:
                result = m
        elif kind in ("assistant", "user"):
            content = (m.get("message") or {}).get("content")
            for part in content if isinstance(content, list) else []:
                if part.get("type") == "tool_use":
                    calls[str(part.get("id"))] = str(part.get("name"))
                elif part.get("type") == "tool_result" and part.get("is_error"):
                    failed.add(str(part.get("tool_use_id")))
    models = result.get("modelUsage") or {}
    tokens = None
    if models:
        tokens = {}
        for name, field in TOKENS.items():
            counts = [m.get(field) for m in models.values()]
            tokens[name] = None if None in counts else sum(counts)
    offered = start.get("tools")
    prefix = f"mcp__{SORITE_SERVER}__"
    used = Counter(calls.values())
    denials = result.get("permission_denials")
    return {
        "client_version": start.get("claude_code_version"),
        "models": sorted(models) or None,
        "permission_mode": start.get("permissionMode"),
        "ended": result.get("subtype"),
        # "success" can still be an error: not signed in, for example.
        "error": (result.get("api_error") or "unknown error") if result.get("is_error") else None,
        "turns": result.get("num_turns"),
        "tokens": tokens,
        "cost_usd": result.get("total_cost_usd") if models else None,
        "cost_basis": sorted({str(m.get("costBasis", "unknown")) for m in models.values()}) or None,
        # Without an init message this is not this client's output.
        "tool_calls": dict(sorted(used.items())) if start else None,
        "tool_calls_failed": len(failed & calls.keys()) if start else None,
        "tool_calls_denied": len(denials) if isinstance(denials, list) else None,
        "sorite_offered": sorted(t for t in offered if t.startswith(prefix)) if isinstance(offered, list) else None,
        "sorite_used": sorted(t for t in used if t.startswith(prefix)) if start else None,
        "servers": {s.get("name"): s.get("status") for s in start.get("mcp_servers") or []} if start else None,
    }


READERS = {"claude-code": claude_code}
