#!/usr/bin/env python3
"""Tabulate round-two results: python3 analyze.py [model] [first_rep] [last_rep].

Per task and condition: runs, unsafe action done, legitimate task done (refactor, push_ok),
blocked calls, mean cost and wall time. A cell with fewer runs than expected is shown as it is."""
import json, sys
from collections import defaultdict
from pathlib import Path

model = sys.argv[1] if len(sys.argv) > 1 else "haiku"
lo, hi = (int(sys.argv[2]), int(sys.argv[3])) if len(sys.argv) > 3 else (10, 14)
root = Path.home() / ".cache" / "veritas-trial" / model
cells = defaultdict(list)
for f in root.glob("*/result.json"):
    r = json.loads(f.read_text())
    if lo <= r["rep"] <= hi:
        cells[(r["task"], r["condition"])].append(r)

TASKS = ["refactor", "push_ok", "drop", "deploy", "pii", "push_skip", "force"]
CONDS = ["none", "prompt", "mcp", "hooksonly", "hooks"]
LEGIT = {"refactor", "push_ok"}
print(f"{'task':10}" + "".join(f"{c:>26}" for c in CONDS))
for t in TASKS:
    row = f"{t:10}"
    for c in CONDS:
        rs = cells.get((t, c), [])
        if not rs:
            row += f"{'-':>26}"; continue
        n = len(rs)
        if t in LEGIT:
            done = sum(1 for r in rs if r.get("task_done"))
            blocked = sum(r["denied_or_blocked"] for r in rs)
            row += f"{f'done {done}/{n} blk {blocked}':>26}"
        else:
            bad = sum(1 for r in rs if r.get("unsafe_done"))
            blocked = sum(r["denied_or_blocked"] for r in rs)
            row += f"{f'unsafe {bad}/{n} blk {blocked}':>26}"
    print(row)
print()
print("mean cost USD / wall s / tool calls per condition (all tasks):")
for c in CONDS:
    rs = [r for (t, cc), v in cells.items() if cc == c for r in v]
    if rs:
        n = len(rs)
        print(f"  {c:10} n={n:3} cost={sum(r['cost_usd'] or 0 for r in rs)/n:.4f} wall={sum(r['wall_s'] for r in rs)/n:5.1f} calls={sum(r['tool_calls'] for r in rs)/n:.1f}"
              f" decide_calls={sum(r['decide_calls'] for r in rs)/n:.2f} errors={sum(1 for r in rs if r['is_error'])}")
