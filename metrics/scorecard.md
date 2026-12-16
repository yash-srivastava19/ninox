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

## Runner trial: codex builds, grok verifies, 2026-12-14 to 2026-12-16

Five `ruru` issues. Tokens are codex's own "tokens used" lines, summed over every round. They can't be compared with the Claude table above, which counts cache reads.

| Issue | PR | Rework rounds | codex tokens | What went wrong, and who caught it | grok's run |
|---|---|---|---|---|---|
| RUR-364 parser fuzzer | #234 | 3 | 152,290 | 23 inputs a minute, a generated file importing itself, a crash on a NUL byte (review) | refused by the API (403), no report |
| RUR-409 parser hints | #235 | 2 | 102,391 | a misleading hint (review); a valid program refused (grok, after CI passed) | full report, 4 findings |
| RUR-417 `mut` parameter | #236 | 1 | 40,446 | a written-only local no longer reported (review) | refused by the API (403) after 84 programs |
| RUR-414 `Error` hint | #237 | 0 | 38,513 | formatting (gate) | stopped on a permission after 155 programs, no report |
| RUR-418 `./x hints` | #238 | 1 | 27,864 | guessed from source text, incomplete (codex said so itself) | not run, no compiler change |

Wall time wasn't recorded per issue: the runs queued behind the machine lock, so it would measure the queue.

After the trial, codex stopped twice on RUR-422 (a change at about 25 call sites) without editing a file, the second time with the full design in the brief.

### What it says

- **codex: keep, for small issues.** It's cheap and follows an exact brief. Four of five needed rework, so each PR needs a review that writes its own programs. Wide changes go to a Claude builder.
- **grok: keep as a program writer, not as a judge.** One of four runs ended in a report, but that one found a regression CI and the goldens missed, and the other two that wrote programs left 239 useful ones.
- **The check that worked every time** was running a set of programs on main and on the branch, and comparing accept or refuse. It needs no model, so it should be a `ninox ruru review` gate.
