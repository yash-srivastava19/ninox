# Scorecard

| Metric | Baseline 2026-11-09 | Now, 2026-11-13 |
|---|---|---|
| Builders that shipped without hitting the cap | 10 of 14 | 8 of 8 dispatched by ninox (RUR-280, 208, 210, 191, 284, 283, 286, 288) |
| Bugs caught before landing | 2, by hand | 2 replayed bugs caught by the verifier, plus 2 bugs in the change itself, below |
| Lands needing an override flag | 5 of the last 9 | not measured by ninox, `ruru-lead` runs the lands |
| Builder cache reads per ticket | about 1.3M | builder and verifier together: 1.6M to 5.5M, builder alone not separated yet |

The cache-read figure is not comparable to the baseline: the baseline counted a builder only, and these figures count the builder and verifier agents together.

## Verifier replays, 2026-11-10

Each replay reintroduced a real past bug on a scratch branch. A fresh agent got only the branch and the verifier prompt, with no hint of the bug.

| Replay | Caught | Evidence |
|---|---|---|
| `[fn]` list literal crash | yes | emit-c panics at `emit_c/names.rs:104` for list, map and channel of `Fn`, and at `:202` for a class with a `Fn` field; 7 goldens left stale |
| `expect(name)` demanding `take` | yes | `error: 'actual' takes its argument ... write 'take s'` on a plain `expect(s).to eq("ab")`; the branch's own `test_expect_keeps_locals.rur` fails to compile |

## Bugs the verifier found in a change before it landed

| Ticket | Finding | Fix |
|---|---|---|
| RUR-210 (#122) | `Pair(p: (1, 2))` for `class Pair[T]` with a `(T, T)` field newly reached the C emitter and panicked at `emit_c/names.rs:25`; main gave a clean error | the builder skipped generic tuples in `Classes::in_order`; a second pass found nothing |
| RUR-283 (#125) | the leading-operator message said "this `(` is never closed" when the `)` existed, and blamed `(` when a `[` was open | its own headline, plus list literal handling |

Smaller wording findings were also fixed before landing: the `.clone` hint on RUR-284 (#124) did not say what to write instead.

## Agent cost per ticket, `ninox ruru tokens RUR-n`

Builder and verifier agents tied to the ticket's branch. Tokens are counted from the agent transcripts, `input` is uncached input.

| Ticket | Agents | Calls | Input | Cache read | Cache write | Output |
|---|---|---|---|---|---|---|
| RUR-208 | 3 | 37 | 74 | 1,551,924 | 120,346 | 15,597 |
| RUR-210 | 3 | 57 | 116 | 2,685,858 | 185,133 | 27,905 |
| RUR-191 | 2 | 38 | 76 | 1,859,022 | 106,003 | 17,720 |
| RUR-284 | 2 | 48 | 98 | 2,413,194 | 112,447 | 21,314 |
| RUR-283 | 2 | 43 | 88 | 2,534,234 | 133,885 | 30,822 |
| RUR-286 | 2 | 43 | 86 | 2,069,422 | 110,872 | 19,255 |
| RUR-288 | 2 | 81 | 162 | 5,501,705 | 159,815 | 41,055 |

RUR-208 counts a third agent: the builder `ruru-lead` stopped early.

## Worker gate benchmark, 2026-11-27

Run from Ruru revision `648b6a3` with the local Ninox worker-gate patch on `e340fe1`. The two arms ran the same real checks with Cargo offline. Run order was separate, batched, batched, separate. Each command's combined stdout and stderr was captured as the tool response. A tool invocation is one shell command submitted by a worker. The benchmark did not invoke Claude.

| Scenario | Separate `./x` calls | `ninox ruru gates check lint` | Outcome |
|---|---:|---:|---|
| Real Ruru checks, two runs per arm | 2 calls, 10 bytes, 23.51 / 24.42 s | 1 call, 86 bytes, 24.43 / 23.97 s | Both gates passed on all four runs |
| Synthetic 20 KB failure followed by a passing gate | 2 calls, 20,013 bytes | 1 call, 2,138 bytes | Same pass/fail outcomes, complete output retained in both batch logs |

To reproduce the real arms, run `./x check` and `./x lint` separately, then run the rebuilt Ninox binary with `ruru gates check lint` from the same worktree. Capture combined output and use `wc -c` for each invocation. For the synthetic case, use a scratch directory with an executable `x` that writes `error: `, 20,000 ASCII characters and a newline for `check`, exits 1, and prints `PASS` and exits 0 for `lint`.

The normal success path already has tiny output. Batching cuts tool invocations in half for this step and adds a short log reference. The synthetic case tests the output cap and continuation after failure. Tool invocations and bytes are proxy measures. Claude can issue two tool calls in one response, and bytes do not measure subscription usage. There is no worker-level token or throughput result from this benchmark.

## Measuring factory throughput

Use **verified tickets shipped per Claude usage window** as the primary outcome. Track elapsed time and model calls plus fresh input, cache reads, cache writes and output tokens per verified ticket. Include failed attempts in the usage totals and record lead, builder and verifier separately. Pair throughput with first-pass gate success, verifier replay results and rework after landing. This follows DORA's practice of tracking both delivery throughput and instability. [DORA delivery performance metrics](https://dora.dev/guides/dora-metrics/)

Replay a fixed set of representative tasks from the same base in disposable worktrees, including a clean change and a gate failure that needs a fix. Keep model, effort, concurrency, ticket text and acceptance criteria fixed. Compare separate gate commands against the batched command. Use isolated account windows when measuring the before-and-after Claude plan bars with `/usage`. Report local transcript tokens by role independently of the account's plan usage. Use the two existing verifier replays to check that quality holds if verifier inputs or model routing change. [Claude Code plan usage](https://code.claude.com/docs/en/costs#plan-usage-breakdown)

Keep deterministic checks in `./x` and use Ninox for ticket dispatch, worktree state, gate evidence and coordination. The next gap is a durable worker queue with one lease per ticket, checkpoint recovery and a persisted pause until quota resets. Log each attempt and reconcile external state before retrying a publish or land. Bind any verification verdict to the candidate head and base SHAs so a changed base triggers fresh verification. [GitHub merge queue](https://docs.github.com/en/repositories/configuring-branches-and-merges-in-your-repository/configuring-pull-request-merges/managing-a-merge-queue) · [AWS queue recovery](https://docs.aws.amazon.com/AWSSimpleQueueService/latest/SQSDeveloperGuide/designing-for-outage-recovery-scenarios.html)
