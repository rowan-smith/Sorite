"""Paired comparison of recorded trials (P4H-018).

Every trial counts: a failed, timed-out or assisted one is a trial that
did not succeed, and what it cost is part of the cost of a success. The
two arms are compared within pairs (one repetition of one task), and
intervals come from resampling pairs inside their task, so that a task
with many pairs does not stand for the others.
"""

from __future__ import annotations

import math
import random
import statistics

ARMS = ("baseline", "sorite")
RESAMPLES = 5_000
# With fewer pairs a resampled interval says next to nothing.
FEWEST_PAIRS = 6


def wilson(successes: int, trials: int) -> list[float] | None:
    """95% interval of a success rate."""
    if not trials:
        return None
    z = 1.959964
    p, n = successes / trials, trials
    middle = p + z * z / (2 * n)
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n))
    return [round(max(0.0, (middle - half) / (1 + z * z / n)), 3), round(min(1.0, (middle + half) / (1 + z * z / n)), 3)]


def spread(values: list[float | None]) -> dict:
    """Median and quartiles of the known values, and how many are not."""
    known = sorted(v for v in values if v is not None)
    out: dict = {"known": len(known), "unknown": len(values) - len(known)}
    if known:
        low, middle, high = statistics.quantiles(known, n=4, method="inclusive") if len(known) > 1 else known * 3
        out |= {"median": round(middle, 4), "quartiles": [round(low, 4), round(high, 4)], "range": [known[0], known[-1]]}
    return out


def outcome(record: dict) -> str:
    if record["run"].get("interventions"):
        return "assisted"
    if record["run"]["ended"] != "exited":
        return "time limit"
    if record["verification"]["correct"]:
        return "correct"
    return "client error" if (record.get("usage") or {}).get("error") else "not correct"


def total_tokens(record: dict) -> int | None:
    tokens = (record.get("usage") or {}).get("tokens")
    return None if not tokens or None in tokens.values() else sum(tokens.values())


MEASURES = {
    "correct": lambda r: float(outcome(r) == "correct"),
    "seconds": lambda r: r["run"]["seconds"],
    "tokens": total_tokens,
    "cost_usd": lambda r: (r.get("usage") or {}).get("cost_usd"),
    "tool_calls": lambda r: None if (c := (r.get("usage") or {}).get("tool_calls")) is None else sum(c.values()),
    "tool_answer_bytes": lambda r: None if (c := (r.get("usage") or {}).get("tool_answer_bytes")) is None else sum(c.values()),
    "peak_pss_kib": lambda r: r["run"]["resources"]["peak_pss_kib"],
    "cpu_seconds": lambda r: r["run"]["resources"]["cpu_seconds"],
}


# Only the Sorite arm has these; there is nothing to pair them with.
SEMANTIC = ("refused", "opened_for_analysis", "opens_without_use", "provider_wait_ms", "answer_bytes")


def semantic(records: list[dict]) -> dict:
    """Language servers in the Sorite arm, correct and other trials apart:
    a wait that led nowhere and one that led to the solution differ."""
    out = {}
    for name, good in (("correct", True), ("other", False)):
        part = [r for r in records if (outcome(r) == "correct") == good]
        out[name] = {"trials": len(part)} | {
            k: spread([(r.get("sorite_semantic") or {}).get(k) for r in part]) for k in SEMANTIC
        }
    return out


def difference(by_task: dict[str, list[float]], seed: int) -> dict:
    """Mean difference (Sorite minus baseline), every task weighing the
    same, with a 95% interval from resampled pairs."""
    tasks = [d for d in by_task.values() if d]
    pairs = sum(len(d) for d in tasks)
    out: dict = {"pairs": pairs, "tasks": len(tasks)}
    if not pairs:
        return out
    out["mean"] = round(statistics.fmean(statistics.fmean(d) for d in tasks), 4)
    if pairs < FEWEST_PAIRS or min(len(d) for d in tasks) < 2:
        out["interval"] = None
        return out
    rng = random.Random(seed)
    means = sorted(
        statistics.fmean(statistics.fmean(rng.choices(d, k=len(d))) for d in tasks) for _ in range(RESAMPLES)
    )
    out["interval"] = [round(means[int(RESAMPLES * q)], 4) for q in (0.025, 0.975)]
    return out


def arm(records: list[dict]) -> dict:
    outcomes: dict[str, int] = {}
    for r in records:
        outcomes[outcome(r)] = outcomes.get(outcome(r), 0) + 1
    good = outcomes.get("correct", 0)
    costs = [MEASURES["cost_usd"](r) for r in records]
    known = None not in costs and bool(costs)
    return {
        "trials": len(records),
        "outcomes": dict(sorted(outcomes.items())),
        "success_rate": round(good / len(records), 3) if records else None,
        "success_interval": wilson(good, len(records)),
        "cost_usd_all_trials": round(sum(costs), 6) if known else None,
        "cost_usd_per_success": round(sum(costs) / good, 6) if known and good else None,
    } | {name: spread([f(r) for r in records]) for name, f in MEASURES.items() if name != "correct"}


def conditions(record: dict) -> dict:
    """What has to be the same in every trial that is compared."""
    env = record["environment"]
    return {
        "command": record["agent"]["command"],
        "model": record["agent"]["model"],
        "client": record["agent"].get("client"),
        "client_version": (record.get("usage") or {}).get("client_version"),
        "models": (record.get("usage") or {}).get("models"),
        "permission_mode": (record.get("usage") or {}).get("permission_mode"),
        "scripted": record["agent"]["scripted"],
        "container": record["run"].get("container"),
        "manifest": env["manifest"],
        "sorite_revision": env["sorite_revision"],
        "sorite_changes": env["sorite_changes"],
        "system": env["system"],
        "cpus": env["cpus"],
    }


def summary(records: list[dict], seed: int) -> dict:
    """Compare the arms; `ValueError` when the trials are not comparable."""
    if not records:
        raise ValueError("no trials")
    first = conditions(records[0])
    for r in records[1:]:
        for key, value in conditions(r).items():
            if value != first[key]:
                raise ValueError(f"trials with a different {key} are not one experiment: {first[key]!r} and {value!r}")
    transports = {r["transport"] for r in records if r["arm"] == "sorite"}
    if len(transports) > 1:
        raise ValueError(f"MCP and CLI trials are not one experiment: {sorted(transports)}")
    # Older records say nothing about trust: they had none.
    starts = {(r.get("sorite_start"), bool(r.get("sorite_trusts_workspace"))) for r in records if r["arm"] == "sorite"}
    if len(starts) > 1:
        raise ValueError(f"cold and warm, or trusted and not, are not one experiment: {sorted(map(str, starts))}")
    pairs: dict[tuple[str, int], dict[str, dict]] = {}
    for r in records:
        pair = pairs.setdefault((r["task"], r["repetition"]), {})
        if r["arm"] in pair:
            raise ValueError(f"two {r['arm']} trials for {r['task']}, repetition {r['repetition']}")
        pair[r["arm"]] = r
    whole = {k: p for k, p in pairs.items() if len(p) == len(ARMS)}
    differences = {}
    for name, f in MEASURES.items():
        by_task: dict[str, list[float]] = {}
        unknown = 0
        for (task, _), p in sorted(whole.items()):
            base, with_sorite = f(p["baseline"]), f(p["sorite"])
            if base is None or with_sorite is None:
                unknown += 1
            else:
                by_task.setdefault(task, []).append(with_sorite - base)
        differences[name] = difference(by_task, seed) | {"unknown_pairs": unknown}
    tasks = sorted({r["task"] for r in records})
    only = {a: [r for r in records if r["arm"] == a] for a in ARMS}
    notes = []
    if first["scripted"]:
        notes.append("scripted programs: this says nothing about any model")
    if len(whole) < len(pairs):
        notes.append(f"{len(pairs) - len(whole)} pairs are incomplete and left out of the differences")
    if errors := sum(outcome(r) == "client error" for r in records):
        notes.append(f"{errors} trials ended with an error of the client; they count as not successful")
    if differences["correct"].get("interval") is None:
        notes.append("too few pairs for an interval: exploratory, no arm is shown to be better")
    return {
        "conditions": first
        | {"transport": min(transports, default=None)}
        | dict(zip(("sorite_start", "sorite_trusts_workspace"), min(starts, default=(None, None)))),
        "seed": seed,
        "arms": {a: arm(rs) for a, rs in only.items()},
        "tasks": {t: {a: arm([r for r in rs if r["task"] == t]) for a, rs in only.items()} for t in tasks},
        "paired_differences": differences,
        "sorite_semantic": semantic(only["sorite"]),
        "notes": notes,
    }
