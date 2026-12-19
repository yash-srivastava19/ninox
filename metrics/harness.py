#!/usr/bin/env python3
"""Harness metrics for ruru, one JSON line each. Usage: harness.py SINCE [UNTIL] (YYYY-MM-DD, UTC)."""
import collections, datetime as dt, glob, json, os, re, statistics, subprocess, sys, urllib.request

HOME = os.path.expanduser("~")
CACHE = HOME + "/.cache/ninox/ruru"
WORK = "/.cache/ninox/ruru/work/"
IDLE = 600


def parse(s):
    return dt.datetime.fromisoformat(s.replace("Z", "+00:00"))


def day(s):
    return parse(s + "T00:00:00+00:00")


def records(path):
    with open(path, errors="ignore") as f:
        for line in f:
            try:
                yield json.loads(line)
            except ValueError:
                pass


def intervals(times):
    out = []
    for t in sorted(times):
        if out and (t - out[-1][1]).total_seconds() <= IDLE:
            out[-1][1] = t
        else:
            out.append([t, t])
    return out


def hours_at(spans):
    edges = sorted([(a, 1) for a, _ in spans] + [(b, -1) for _, b in spans], key=lambda e: (e[0], -e[1]))
    hours, n, last = collections.Counter(), 0, None
    for t, step in edges:
        if n:
            hours[n] += (t - last).total_seconds() / 3600
        n, last = n + step, t
    return hours


def prompt_text(d):
    c = (d.get("message") or {}).get("content")
    return c if isinstance(c, str) else " ".join(b.get("text", "") for b in c or [] if isinstance(b, dict))


def transcripts(since, until):
    """Returns builder spans, lead activity times, {message id: (role, input tokens)} and codex input tokens."""
    spans, lead, calls, codex = [], [], {}, 0
    root = HOME + "/.claude/projects/"
    files = {f for p in ("*Projects-ruru*", "*Projects-ninox", "*ninox-ruru-work*") for f in glob.glob(root + p + "/**/*.jsonl", recursive=True)}
    for f in files:
        if os.path.getmtime(f) < since.timestamp():
            continue
        sub, title, first, times, mine = "/subagents/" in f, None, None, [], {}
        for d in records(f):
            title = d.get("customTitle") or d.get("agentName") or title
            if d.get("type") not in ("user", "assistant") or not d.get("timestamp"):
                continue
            if first is None and d["type"] == "user":
                first = prompt_text(d)
            t = parse(d["timestamp"])
            if not since <= t < until:
                continue
            times.append(t)
            m = d.get("message") or {}
            u = m.get("usage")
            if d["type"] == "assistant" and u and m.get("model") != "<synthetic>":
                mine[m["id"]] = sum(u.get(k) or 0 for k in ("cache_read_input_tokens", "cache_creation_input_tokens", "input_tokens"))
        is_lead = not sub and title == "ruru-lead"
        builder = sub and WORK in (first or "")
        role = "lead" if is_lead else "builder" if builder else "other"
        for k, v in mine.items():
            calls.setdefault(k, (role, v))
        if is_lead:
            lead += times
        if builder:
            spans += intervals(times)
    for f in glob.glob(HOME + "/.codex/sessions/*/*/*/*.jsonl"):
        if os.path.getmtime(f) < since.timestamp():
            continue
        times, cwd, before, after = [], "", 0, 0
        for d in records(f):
            cwd = cwd or str((d.get("payload") or {}).get("cwd") or "")
            if not d.get("timestamp"):
                continue
            t = parse(d["timestamp"])
            if since <= t < until:
                times.append(t)
            used = (((d.get("payload") or {}).get("info") or {}).get("total_token_usage") or {}).get("input_tokens")
            if used and t < until:
                before, after = (used, used) if t < since else (before, used)
        if WORK in cwd + "/":
            spans += intervals(times)
            codex += after - before
    return spans, lead, calls, codex


def merged(since, until):
    out = subprocess.run(["gh", "pr", "list", "-R", "yash-srivastava19/ruru", "--state", "merged", "--limit", "1000", "--json", "number,mergedAt"],
                         capture_output=True, text=True, check=True).stdout
    return [p["number"] for p in json.loads(out) if since <= parse(p["mergedAt"]) < until]


def autoland(since, until):
    seen, failed = set(), set()
    for line in open(CACHE + "/autoland.log"):
        m = re.match(r"(\S+ \S+) #(\d+) (MERGED|FAILED)", line)
        if m and since <= dt.datetime.fromisoformat(m[1]).astimezone() < until:
            seen.add(m[2])
            if m[3] == "FAILED":
                failed.add(m[2])
    return len(seen) - len(failed), len(seen)


def ready_issues():
    env = open(HOME + "/.config/ruru/env").read()
    key = re.search(r"LINEAR_API_KEY=(\S+)", env)[1].strip("'\"")
    query = '{ issues(first: 250, filter: {team: {key: {eq: "RUR"}}, state: {type: {eq: "unstarted"}}, labels: {name: {eq: "ruru-core"}}}) { nodes { identifier } } }'
    req = urllib.request.Request("https://api.linear.app/graphql", data=json.dumps({"query": query}).encode(),
                                 headers={"Authorization": key, "Content-Type": "application/json"})
    return len(json.load(urllib.request.urlopen(req, timeout=20))["data"]["issues"]["nodes"])


def open_decisions():
    docs = HOME + "/Desktop/Programming/2026_Q4_Projects/ruru-docs"
    text = subprocess.run(["git", "-C", docs, "show", "origin/main:DECISIONS-PENDING.md"], capture_output=True, text=True, check=True).stdout
    ages = []
    for block in re.split(r"\n(?=### D-)", text)[1:]:
        asked = re.search(r"Asked (\d{4}-\d\d-\d\d)", block)
        if asked and re.search(r"\*\*Answer:\*\*[ \t]*$", block, re.M):
            ages.append((dt.date.today() - dt.date.fromisoformat(asked[1])).days)
    return ages


def lock_waits(since, until):
    path = CACHE + "/heavy.lock.log"
    if not os.path.exists(path):
        return None
    rows = [l.split("\t") for l in open(path)]
    return [int(r[1]) for r in rows if since.timestamp() <= int(r[0]) < until.timestamp()]


def emit(name, value, better, **extra):
    print(json.dumps({"name": name, "value": value, "better": better, **extra}))


def main():
    since = day(sys.argv[1])
    now = dt.datetime.now(dt.timezone.utc)
    until = min(day(sys.argv[2]), now) if len(sys.argv) > 2 else now
    spans, lead, calls, codex = transcripts(since, until)
    hours = hours_at(spans)
    busy = sum(hours.values())
    lead_days = len({t.astimezone().date() for t in lead})
    prs = len(merged(since, until))
    ok, tried = autoland(since, until)
    ctx = [v for role, v in calls.values() if role == "lead"]
    built = codex + sum(v for role, v in calls.values() if role == "builder")
    rate = lambda a, b, n=2: round(a / b, n) if b else None
    emit("ruru_prs_merged", prs, "higher")
    emit("prs_per_lead_day", rate(prs, lead_days, 1), "higher", lead_days=lead_days)
    emit("builder_hours_with_2_or_more", rate(sum(h for n, h in hours.items() if n > 1), busy), "higher", builder_hours=round(busy, 1))
    emit("landed_without_failure", rate(ok, tried), "higher", n=f"{ok}/{tried}")
    emit("lead_input_mtok_per_pr", rate(sum(ctx) / 1e6, prs, 1), "lower")
    emit("builder_input_mtok_per_pr", rate(built / 1e6, prs, 1), "lower", codex_mtok=round(codex / 1e6, 1))
    emit("lead_median_context_k", round(statistics.median(ctx) / 1000) if ctx else None, "lower", calls=len(ctx))
    waits = lock_waits(since, until)
    emit("lock_wait_minutes", round(sum(waits) / 60, 1) if waits is not None else None, "lower", jobs=len(waits or []))
    if now - until < dt.timedelta(days=1):
        emit("ready_builder_issues", ready_issues(), "higher")
        ages = open_decisions()
        emit("open_decisions", len(ages), "lower", median_age_days=statistics.median(ages) if ages else 0)


if __name__ == "__main__":
    main()
