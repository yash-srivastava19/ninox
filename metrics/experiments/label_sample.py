#!/usr/bin/env python3
"""Prints 24 random subagents to label by hand, and saves the rule's answers to the file given. Usage: label_sample.py ANSWERS.json"""
import glob, json, random, sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
import harness as h


def text(d):
    c = (d.get("message") or {}).get("content")
    return c if isinstance(c, str) else " ".join(b.get("text", "") for b in c or [] if isinstance(b, dict))


SINCE, DRAWN = h.day("2026-11-23"), h.parse("2026-12-19T04:44:47Z")
files = [f for p in ("*Projects-ruru*", "*Projects-ninox") for f in glob.glob(f"{h.HOME}/.claude/projects/{p}/**/subagents/**/*.jsonl", recursive=True)]
agents = []
for f in sorted(files):
    rows = [d for d in h.records(f) if d.get("type") in ("user", "assistant") and d.get("timestamp")]
    if rows and SINCE <= h.parse(rows[0]["timestamp"]) <= DRAWN:
        agents.append(rows)
random.seed(20261219)
answers = {}
for i, rows in enumerate(random.sample(agents, 24)):
    answers[i] = any(d["type"] == "assistant" and h.changes_code(d) for d in rows)
    said = [text(d) for d in rows if d["type"] == "assistant" and text(d).strip()]
    print(f"--- {i}\nPROMPT {text(rows[0])[:330]!r}\nLAST {(said[-1] if said else '')[:330]!r}")
Path(sys.argv[1]).write_text(json.dumps(answers))
