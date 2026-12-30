#!/usr/bin/env python3
"""Gate times on mains power and on battery, from the gate log and UPower's battery history (about a week is kept)."""
import bisect, collections, glob, os, re, statistics

history = []
for path in glob.glob("/var/lib/upower/history-charge-L*.dat") + glob.glob("/var/lib/upower/history-rate-L*.dat"):
    for line in open(path):
        part = line.split()
        if len(part) == 3 and part[2] != "unknown":
            history.append((int(part[0]), "battery" if part[2] == "discharging" else "mains"))
history.sort()
times = [t for t, _ in history]


def source(start, end):
    """The one power source seen from the reading before the gate to the one after it, else None."""
    near = history[max(0, bisect.bisect_right(times, start) - 1):bisect.bisect_right(times, end) + 1]
    seen = {s for t, s in near if start - 1800 <= t <= end + 1800}
    return seen.pop() if len(seen) == 1 else None


gates = collections.defaultdict(lambda: collections.defaultdict(list))
for line in open(os.path.expanduser("~/.cache/ninox/ruru/gate-logs/durations.log")):
    m = re.match(r"(\d+) tree-\d+ (\S+) (\d+)s", line)
    if m:
        end, took = int(m[1]), int(m[3])
        gates[m[2]][source(end - took, end)].append(took)
total = collections.Counter()
for gate in ("check", "determinism", "sanitize", "smoke", "audit", "verify", "matrix"):
    row = []
    for power in ("mains", "battery"):
        took = gates[gate][power]
        row.append(f"{power} n={len(took)} median={statistics.median(took):g}s range={min(took)}-{max(took)}" if took else f"{power} n=0")
        if gate in ("check", "determinism", "sanitize", "smoke") and took:
            total[power] += statistics.median(took)
    print(f"{gate:12}", " | ".join(row), "| power unknown:", len(gates[gate][None]))
print(f"Four gates every PR runs, sum of medians: mains {total['mains'] / 60:.1f} min, battery {total['battery'] / 60:.1f} min")
