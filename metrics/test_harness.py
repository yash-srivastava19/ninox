import datetime as dt, json, os, tempfile, unittest
from pathlib import Path

import harness as h

SINCE, UNTIL = h.day("2026-01-01"), h.day("2026-01-03")


def at(minute, day=1):
    return f"2026-01-0{day}T10:{minute:02d}:00Z"


def call(minute, ident, tokens=100, tool=None, day=1):
    content = [{"type": "tool_use", "name": tool[0], "input": tool[1]}] if tool else []
    return {"type": "assistant", "timestamp": at(minute, day),
            "message": {"id": ident, "model": "m", "content": content, "usage": {"input_tokens": tokens}}}


def codex(minute, total, day=1):
    return {"timestamp": at(minute, day), "payload": {"info": {"total_token_usage": {"input_tokens": total}}}}


class Spans(unittest.TestCase):
    def test_a_silence_over_the_limit_splits_a_span(self):
        t = [h.parse(at(m)) for m in (0, 10, 21)]
        self.assertEqual([[t[0], t[1]], [t[2], t[2]]], h.intervals(t))

    def test_overlap_is_counted_at_two(self):
        t = [h.parse(at(m)) for m in (0, 30, 45, 15)]
        hours = h.hours_at([(t[0], t[1]), (t[3], t[2])])
        self.assertAlmostEqual(0.5, hours[1])
        self.assertAlmostEqual(0.25, hours[2])

    def test_back_to_back_spans_never_overlap(self):
        t = [h.parse(at(m)) for m in (0, 10, 20)]
        self.assertEqual(0, h.hours_at([(t[0], t[1]), (t[1], t[2])])[2])


class Files(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.home = Path(tmp.name)
        self.addCleanup(setattr, h, "HOME", h.HOME)
        self.addCleanup(setattr, h, "CACHE", h.CACHE)
        h.HOME, h.CACHE = tmp.name, tmp.name

    def write(self, path, rows):
        p = self.home / path
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text("\n".join(r if isinstance(r, str) else json.dumps(r) for r in rows) + "\n")

    def agent(self, name, rows):
        self.write(f".claude/projects/x-Projects-ruru/s/subagents/{name}.jsonl", rows)

    def test_a_verifier_that_only_reads_is_not_a_builder(self):
        prompt = {"type": "user", "timestamp": at(0), "message": {"content": "verify " + h.WORK + "rur-1"}}
        self.agent("v", [prompt, call(5, "a", tool=("Bash", {"command": "cargo test"}))])
        spans, _, calls, _ = h.transcripts(SINCE, UNTIL)
        self.assertEqual([], spans)
        self.assertEqual("other", calls["a"][0])

    def test_an_agent_that_edits_the_compiler_is_a_builder(self):
        self.agent("b", [call(0, "a", tool=("Edit", {"file_path": h.HOME + h.WORK + "rur-1/compiler/src/x.rs"})), call(5, "b")])
        spans, _, calls, _ = h.transcripts(SINCE, UNTIL)
        self.assertEqual(1, len(spans))
        self.assertEqual("builder", calls["b"][0])

    def test_a_commit_to_the_docs_is_not_building(self):
        self.agent("d", [call(0, "a", tool=("Bash", {"command": "cd /p/ruru-docs && git commit -m x"}))])
        self.assertEqual([], h.transcripts(SINCE, UNTIL)[0])

    def test_lead_tokens_count_each_message_once(self):
        self.write(".claude/projects/x-Projects-ruru/s.jsonl", [{"customTitle": "ruru-lead"}, call(0, "a", 7), call(0, "a", 7), "broken {"])
        _, lead, calls, _ = h.transcripts(SINCE, UNTIL)
        self.assertEqual({"a": ("lead", 7)}, calls)
        self.assertEqual(2, len(lead))

    def test_codex_totals_are_cumulative_and_start_at_the_range(self):
        cwd = {"payload": {"cwd": h.HOME + h.WORK + "rur-1"}}
        self.write(".codex/sessions/2026/01/01/a.jsonl", [cwd, codex(0, 100), codex(0, 250, day=2), codex(5, 400, day=2)])
        self.assertEqual(300, h.transcripts(h.day("2026-01-02"), UNTIL)[3])

    def test_a_pull_request_that_fails_then_merges_counts_as_failed(self):
        noon = dt.datetime(2026, 1, 1, 12).isoformat(" ")
        self.write("autoland.log", [f"{noon} #1 FAILED: merge clean | check FAIL", f"{noon} #1 MERGED", f"{noon} #2 MERGED", f"{noon} #3 retry (x)",
                                    f"{noon} #4 FAILED: merge CONFLICT a.rs | check skipped", f"{noon} #5 FAILED: ", f"{noon} #6 FAILED: merge clean | check pass | ci pending"])
        self.assertEqual((1, 5, {"gate": 1, "conflict": 1, "setup": 2}), h.autoland(SINCE, UNTIL))

    def test_only_code_commits_after_the_first_ship_count_as_changes(self):
        row = lambda event, pr, head: {"event": event, "pr": pr, "ticket": "A", "ts": at(0), "head": head}
        self.write("ledger.jsonl", [row("ship", n, "a") for n in (1, 2, 3, 4)] + [row("land", 1, "a")] + [row("land", n, "b") for n in (2, 3, 4, 5)])
        commits = {2: ("b", 2, "fix: a merge that names a fix"), 3: ("b", 1, "test: a golden"), 4: ("b", 1, "fix(check): a bug")}
        fetch = lambda pr: [("a", 1, "feat: first"), commits[pr]]
        self.assertEqual((1, 4), h.changed_after_ship(SINCE, UNTIL, fetch))


if __name__ == "__main__":
    unittest.main()
