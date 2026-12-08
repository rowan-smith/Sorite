#!/usr/bin/env python3
"""Summarise workloads.py results as a Markdown table (Phase 2.5H).

Usage: workloads_table.py RESULTS.json [MORE.json ...]

One row per workload and frontend: for every step, the median over runs of
each run's median / p95 (and p99 where a run had 100 or more samples) in
ms; CPU seconds between the start and end marks; PSS at start, end and
peak; and for the WebView app the bridge calls and KiB moved per run.
"""
import json
import statistics as st
import sys
from collections import defaultdict


def fmt(x: float) -> str:
    return f"{x:.0f}" if x >= 10 else f"{x:.1f}"


def main() -> int:
    rows = []
    for path in sys.argv[1:]:
        data = json.load(open(path))
        rows += data["workloads"] if isinstance(data, dict) else data
    groups: dict = defaultdict(list)
    order: list = []
    for r in rows:
        key = (r["name"], r.get("app", r["frontend"]))
        if key not in groups:
            order.append(key)
        groups[key].append(r)
    print("| Workload | App | Steps: median / p95 (/ p99) ms | CPU s | PSS start / end / peak MiB | Bridge calls; KiB |")
    print("|---|---|---|---|---|---|")
    for name, frontend in sorted(order, key=lambda k: (order.index((k[0], "egui")) if (k[0], "egui") in order else order.index(k), k[1])):
        rs = groups[(name, frontend)]
        failed = [r for r in rs if not r.get("ok")]
        steps = []
        labels = sorted({k for r in rs for k, v in (r.get("steps") or {}).items() if v})
        for label in labels:
            s = [r["steps"][label] for r in rs if (r.get("steps") or {}).get(label)]
            text = f"{label} {fmt(st.median(x['median_ms'] for x in s))} / {fmt(st.median(x['p95_ms'] for x in s))}"
            p99 = [x["p99_ms"] for x in s if x.get("p99_ms") is not None]
            if p99:
                text += f" / {fmt(st.median(p99))}"
            steps.append(text)
        if name == "ai":
            v = [r["request_to_answer_shown_ms"] for r in rs if "request_to_answer_shown_ms" in r]
            if v:
                steps.append(f"request to answer shown {fmt(st.median(v))}")
        if name == "windows":
            steps.append(f"two windows {st.median(r['total_pss_mib'] for r in rs):.0f} MiB")

        def med(key):
            v = [r[key] for r in rs if r.get(key) is not None]
            return st.median(v) if v else None

        cpu = med("cpu_s")
        pss = [med("pss_mib_start"), med("pss_mib_end"), med("pss_mib_peak")]
        ipc = [r["ipc"] for r in rs if r.get("ipc")]
        bridge = ""
        if ipc:
            calls = st.median(i["calls"] + i["events"] for i in ipc)
            kib = st.median(i["arg_kib"] + i["reply_kib"] + i["event_kib"] for i in ipc)
            bridge = f"{calls:.0f}; {kib:.0f}"
        note = f" ({len(failed)} of {len(rs)} runs failed)" if failed else ""
        print(f"| {name}{note} | {frontend} | {'; '.join(steps)} | {'' if cpu is None else f'{cpu:.2f}'} | "
              f"{' / '.join('' if p is None else f'{p:.0f}' for p in pss)} | {bridge} |")
    return 0


if __name__ == "__main__":
    sys.exit(main())
