# Scorecard

| Metric | Baseline 2026-11-09 | Now |
|---|---|---|
| Builders that shipped without hitting the cap | 10 of 14 | not measured yet |
| Bugs caught before landing | 2, by hand | 2 more, by the verifier (replays below) |
| Lands needing an override flag | 5 of the last 9 | not measured yet |
| Builder cache reads per ticket | about 1.3M | not measured yet |

## Verifier replays, 2026-11-10

Each replay reintroduced a real past bug on a scratch branch. A fresh agent got only the branch and the verifier prompt, with no hint of the bug.

| Replay | Caught | Evidence |
|---|---|---|
| `[fn]` list literal crash | yes | emit-c panics at `emit_c/names.rs:104` for list, map and channel of `Fn`, and at `:202` for a class with a `Fn` field; 7 goldens left stale |
| `expect(name)` demanding `take` | yes | `error: 'actual' takes its argument ... write 'take s'` on a plain `expect(s).to eq("ab")`; the branch's own `test_expect_keeps_locals.rur` fails to compile |
