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


def answer_text(part: dict) -> str:
    """What a tool answered: a text, or a list of texts."""
    content = part.get("content")
    if isinstance(content, list):
        return "\n".join(str(c.get("text", "")) for c in content if isinstance(c, dict))
    return str(content or "")


def claude_code_answers(lines: Iterable[str]) -> Iterator[tuple[str, str]]:
    """Every tool's answers in order: the tool's name and the text."""
    names: dict[str, str] = {}
    for m in messages(lines):
        content = (m.get("message") or {}).get("content") if m.get("type") in ("assistant", "user") else None
        for part in content if isinstance(content, list) else []:
            if part.get("type") == "tool_use":
                names[str(part.get("id"))] = str(part.get("name"))
            elif part.get("type") == "tool_result" and str(part.get("tool_use_id")) in names:
                yield names[str(part.get("tool_use_id"))], answer_text(part)


def first_named(answers: Iterable[tuple[str, str]], paths: Iterable[str]) -> dict[str, str | None]:
    """For each file the agent changed, the tool whose answer named it
    first; ``None`` when no answer did (a new file, or one the statement
    names). It shows where a file could have been learnt of, not that the
    answer was the reason: that stays a person's reading."""
    out: dict[str, str | None] = dict.fromkeys(paths)
    for tool, text in answers:
        text = text.replace("\\", "/")
        for path in [p for p, by in out.items() if by is None]:
            if path in text:
                out[path] = tool
    return out


def claude_code(lines: Iterable[str]) -> dict:
    start: dict = {}
    result: dict = {}
    # A response can arrive as several messages; a tool use has one id.
    calls: dict[str, str] = {}
    failed: set[str] = set()
    sizes: Counter[str] = Counter()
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
                elif part.get("type") == "tool_result":
                    asked = str(part.get("tool_use_id"))
                    sizes[calls.get(asked, "unknown")] += len(answer_text(part).encode())
                    if part.get("is_error"):
                        failed.add(asked)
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
        # Bytes of text, not tokens: the client reports none for one answer.
        "tool_answer_bytes": dict(sorted(sizes.items())) if start else None,
        "tool_calls_failed": len(failed & calls.keys()) if start else None,
        "tool_calls_denied": len(denials) if isinstance(denials, list) else None,
        "sorite_offered": sorted(t for t in offered if t.startswith(prefix)) if isinstance(offered, list) else None,
        "sorite_used": sorted(t for t in used if t.startswith(prefix)) if start else None,
        "servers": {s.get("name"): s.get("status") for s in start.get("mcp_servers") or []} if start else None,
    }


# What only a language server can answer, and what brings one up.
BY_MEANING = {"definitions", "references", "diagnostics"}
OPENS = "open_for_analysis"
CALL = "sorite-dev-mcp call "


def semantic(lines: Iterable[str]) -> dict:
    """How a trial used language servers, from the adapter's own log of its
    calls. ``opens_without_use`` counts files opened for analysis about
    which no answer by meaning followed: the server was brought up, or
    waited for, for nothing that needed it. Whether a used answer was
    needed is not decided here; the task's outcome stands beside it."""
    calls = []
    for line in lines:
        if line.startswith(CALL):
            try:
                calls.append(json.loads(line[len(CALL):]))
            except ValueError:
                continue
    opened: dict[str, bool] = {}
    for c in calls:
        tool, path = str(c["tool"]).removeprefix("sorite."), str(c.get("path"))
        if c["refused"]:
            continue
        if tool == OPENS:
            opened.setdefault(path, False)
        elif tool in BY_MEANING and path in opened:
            opened[path] = True

    def spent(which) -> float:
        return round(sum(c["ms"] for c in calls if which(str(c["tool"]).removeprefix("sorite."), c)), 1)

    return {
        "calls": len(calls),
        "refused": sum(bool(c["refused"]) for c in calls),
        "opened_for_analysis": len(opened),
        "opens_without_use": sum(not used for used in opened.values()),
        "open_calls": sum(str(c["tool"]).removeprefix("sorite.") == OPENS for c in calls),
        # Waiting for a server to read the project, and for its checks.
        "provider_wait_ms": spent(lambda t, c: t == OPENS or (t in BY_MEANING and c.get("wait"))),
        "answer_ms": spent(lambda t, c: True),
        "answer_bytes": sum(c["bytes"] for c in calls),
    }


READERS = {"claude-code": claude_code}
ANSWERS = {"claude-code": claude_code_answers}
