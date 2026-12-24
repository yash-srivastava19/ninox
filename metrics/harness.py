#!/usr/bin/env python3
"""Harness metrics for ruru, one JSON line each. Usage: harness.py SINCE [UNTIL] (YYYY-MM-DD, UTC)."""
import collections, datetime as dt, glob, json, os, re, statistics, subprocess, sys, urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HOME = os.path.expanduser("~")
CACHE = HOME + "/.cache/ninox/ruru"
WORK = "/.cache/ninox/ruru/work/"
IDLE = 600
CODE = re.compile(r"/(compiler|runtime|std|xtask|examples)/")
SHIP = re.compile(r"ninox ruru (ship|checkpoint)")
RURU = re.compile(r"/ruru/work/rur-|Projects/ruru(?![\w-])")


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


def changes_code(d):
    content = (d.get("message") or {}).get("content")
    for b in content if isinstance(content, list) else []:
        if b.get("type") != "tool_use":
            continue
        given = b.get("input") or {}
        path, command = given.get("file_path", ""), given.get("command", "")
        if b["name"] in ("Edit", "Write") and RURU.search(path) and CODE.search(path):
            return True
        if b["name"] == "Bash" and (SHIP.search(command) or "git commit" in command and RURU.search(command + " " + d.get("cwd", ""))):
            return True
    return False


def transcripts(since, until):
    """Returns builder spans, lead activity times, {message id: (role, input tokens)} and codex input tokens."""
    spans, lead, calls, codex = [], [], {}, 0
    root = HOME + "/.claude/projects/"
    files = {f for p in ("*Projects-ruru*", "*Projects-ninox", "*ninox-ruru-work*") for f in glob.glob(root + p + "/**/*.jsonl", recursive=True)}
    for f in files:
        if os.path.getmtime(f) < since.timestamp():
            continue
        sub, title, changed, times, mine = "/subagents/" in f, None, False, [], {}
        for d in records(f):
            title = d.get("customTitle") or d.get("agentName") or title
            if d.get("type") not in ("user", "assistant") or not d.get("timestamp"):
                continue
            changed = changed or (sub and d["type"] == "assistant" and changes_code(d))
            t = parse(d["timestamp"])
            if not since <= t < until:
                continue
            times.append(t)
            m = d.get("message") or {}
            u = m.get("usage")
            if d["type"] == "assistant" and u and m.get("model") != "<synthetic>":
                mine[m["id"]] = sum(u.get(k) or 0 for k in ("cache_read_input_tokens", "cache_creation_input_tokens", "input_tokens"))
        is_lead = not sub and title == "ruru-lead"
        builder = sub and changed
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
    """Returns PRs tried and the kind of every failed attempt."""
    seen, kinds = set(), collections.Counter()
    failed = set()
    for line in Path(CACHE, "autoland.log").read_text().splitlines():
        m = re.match(r"(\S+ \S+) #(\d+) (MERGED|FAILED)(.*)", line)
        if m and since <= dt.datetime.fromisoformat(m[1]).astimezone() < until:
            seen.add(m[2])
            if m[3] == "FAILED":
                failed.add(m[2])
                detail = m[4].strip(": ")
                gate_failed = " FAIL" in detail or "ci fail" in detail or detail and "merge clean" not in detail
                kinds["conflict" if "CONFLICT" in detail else "gate" if gate_failed else "setup"] += 1
    return len(seen) - len(failed), len(seen), kinds


def pull_commits(pr):
    """Returns (sha, number of parents, subject) for each commit on a pull request, oldest first."""
    out = subprocess.run(["gh", "api", f"repos/yash-srivastava19/ruru/pulls/{pr}/commits?per_page=100"], capture_output=True, text=True, check=True).stdout
    return [(c["sha"], len(c["parents"]), c["commit"]["message"].split("\n")[0]) for c in json.loads(out)]


def changed_code_after(head, commits):
    """Whether a fix, feat or perf commit follows the shipped head. Merges from main don't count."""
    shas = [sha for sha, _, _ in commits]
    later = commits[shas.index(head) + 1:]
    return any(parents == 1 and re.match(r"(fix|feat|perf)\b", subject) for _, parents, subject in later)


def changed_after_ship(since, until, fetch=pull_commits):
    """Returns landed PRs whose code changed after the first ship, and all landed PRs that have a ship row."""
    shipped, landed = {}, {}
    for r in records(CACHE + "/ledger.jsonl"):
        if r["event"] == "ship" and r["pr"]:
            shipped.setdefault(r["pr"], r["head"])
        if r["event"] == "land" and since <= parse(r["ts"]) < until:
            landed[r["pr"]] = r["head"]
    known = [pr for pr in landed if shipped.get(pr)]
    moved = [pr for pr in known if shipped[pr] != landed[pr]]
    with ThreadPoolExecutor(8) as pool:
        commits = pool.map(fetch, moved)
    return sum(changed_code_after(shipped[pr], c) for pr, c in zip(moved, commits)), len(known)


def ready_issues():
    env = Path(HOME, ".config/ruru/env").read_text()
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
    rows = [l.split("\t") for l in Path(path).read_text().splitlines()]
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
    ok, tried, kinds = autoland(since, until)
    again, landed = changed_after_ship(since, until)
    ctx = [v for role, v in calls.values() if role == "lead"]
    built = codex + sum(v for role, v in calls.values() if role == "builder")
    rate = lambda a, b, n=2: round(a / b, n) if b else None
    emit("ruru_prs_merged", prs, "higher")
    emit("prs_per_lead_day", rate(prs, lead_days, 1), "higher", lead_days=lead_days)
    emit("builder_hours_with_2_or_more", rate(sum(h for n, h in hours.items() if n > 1), busy), "higher", builder_hours=round(busy, 1))
    emit("landed_without_failure", rate(ok, tried), "higher", n=f"{ok}/{tried}", failed_attempts=dict(kinds))
    emit("prs_code_changed_after_first_ship", rate(again, landed), "lower", n=f"{again}/{landed}")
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
