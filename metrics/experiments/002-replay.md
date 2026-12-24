# 002: replay old issues to test a change to the builder brief

Status: blocked. `ruru-research` [found answer leaks](https://github.com/yash-srivastava19/ninox/pull/43#issuecomment-7861110338) in this design: local clones keep the fix commits, the installed compiler is newer than the task, and `learn/rules.md` was written from some of the tasks. Its cost and power figures are also too optimistic. Only isolation and task validation may go ahead, and only after this page is rewritten to fix those points.

## Question

Does a change to the builder brief make builders solve more issues?

## Tasks

51 merged ruru PRs since 2026-11-23 name an issue, change at most 400 source lines and add a golden. A task is the issue text and the parent commit. The PR's goldens stay hidden and grade the result.

A task is valid only if its hidden goldens fail on the parent and pass on the merged commit. Expect to lose some: a golden can pin exact wording that the issue never states. Grade those on accept or refuse and the exit code instead of the text.

## Keeping it honest

- **No answers in reach.** The builder gets a clone that ends at the parent commit, with no remote, no network, no funes and no project memory. The docs are pinned to the same date: 16 candidate issues are already named in the current design docs, decisions or research notes, which can describe the solution. Issue comments written after the work began are removed.
- **Two sets, split once by a hash of the issue number.** The proposer reads failures from the tuning set only. The held-out set is scored, never read.
- **One change per run,** with the model, effort and gates fixed.
- **Blind grading.** Scripts grade. A model judges nothing.

## Order

1. Validate the tasks. This needs builds and no model. Recompute the table below from the number that survive.
2. Run the current brief twice on the same tasks. The disagreement is the noise floor, and replaces the assumed 50% in the table.
3. Only then compare a change with the current brief, on the same tasks.

## Size

Chance of detecting a real gain (two-sided sign test at 5%, half of task difficulty shared between arms):

| Tasks | Pass rate 60% to 80% | Pass rate 60% to 90% |
|---|---|---|
| 10 | 2% | 6% |
| 20 | 19% | 50% |
| 30 | 37% | 79% |
| 51 | 68% | 97% |

So ten tasks can't answer the question. Use every valid task, and test only changes expected to matter a lot.

`power.py` reproduces the table.

## Cost

Past tickets used 1.6M to 5.5M input tokens each, builder and verifier together. At 51 tasks and two arms that is 160M to 560M tokens per comparison, plus about 15 hours of gates at 9 minutes a run. Yash approves the spend before step 2.

## Decision

Keep a change only if neither set gets worse and the combined gain passes the test. Otherwise the answer is "not shown", and the brief stays as it is.
