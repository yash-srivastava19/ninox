# 001: a stocked queue and two builders

Status: running as a pilot since 2026-12-19. The first trial dispatch was RUR-420 at 04:38:47 UTC. This protocol was committed at 04:46:57 UTC, 8 minutes later and before any result. It can't prove that two builders are better.

## Question

Does keeping five ready issues in Todo let `ruru-lead` keep two builders busy, without more failed work?

## Evidence so far

| | 2026-11-23 to 12-03 | 2026-12-15 to 12-19 |
|---|---|---|
| Active builder time with two or more running | 51% of 17.5 h | 14% of 2.0 h |
| PRs landed without a failed attempt | 28 of 42 | 12 of 13 |
| Ready builder issues | not recorded | 1 at the start of the trial |

The periods differ in project phase, model mix and Yash's hours, so this is a correlation.

## Predictions

1. **Was the change made?** Active time with two or more builders rises above 50%. Dispatching two at once raises this by itself, so it checks the setup and isn't a benefit.
2. **Did quality hold?** At most 2 of the first 15 PRs fail to land.

Lock wait is reported without a prediction. It has no baseline, because logging began on 2026-12-19.

## What counts

- **Unit:** the issue, for rework, failed landings and lead commits. The day is too noisy: from 2026-11-23, PRs per lead day have mean 5.1 and standard deviation 4.8.
- **Range:** the first 15 PRs dispatched from 2026-12-19 04:38:47 UTC, or 10 lead days, whichever comes first.
- **Failures:** every one counts. One caused by the setup has its cause noted.
- **Exclusions:** RUR-430, dispatched at 04:19:20 UTC, because `ruru-lead` built it without a builder. RUR-428 was dispatched and shipped before the start. Leave RUR-428's builder out of active time by hand.
- **PRs per day** is reported and decides nothing.

## Decision

- Prediction 1 fails: the queue wasn't the only constraint. Look at the lock and at the lead's dispatching.
- Lock wait grows while landed PRs don't: the shared lock is the likely limit, and the next experiment is about the gates.
- Both predictions hold: keep it provisionally and run a controlled comparison.
- Prediction 2 fails: go back to one builder and read every failure.

## What this can't show

- The old rule, "undo below 4.5 PRs a day", is withdrawn. In a simulation from recent days it rejected a true doubling 58% of the time (`power.py`).
- "More than 2 of 15" is a weak alarm. It fires 11% of the time at a true failure rate of 8%, and 60% at 20%.
- The trial issues are small fixes, so they may land more easily than the baseline's.
- The lead knows about the trial.
- Active time drops a builder that is silent for over 10 minutes, as one waiting for the lock is.
- Gates run about four times slower on battery (see 003), so any comparison of time must be split by power source. `ruru-heavy` has logged it since 2026-12-19.

## Change log

Reported by `ruru-lead`, times in UTC on 2026-12-19. These landed before the start, so the baseline ran without them.

| Time | Change | Possible effect |
|---|---|---|
| 04:07, 04:10 | ruru-verify #12 and #13: cancellation proofs repaired, proofs run from the newest main | Fewer failed landings |
| 04:10 | ninox #42: both proof gates use that copy | Fewer failed landings |
| About 04:27 | `ruru-heavy` logs lock waits | None expected |

Failed landings may therefore fall for reasons unrelated to the trial.

## How the builder measure was checked

The first version matched the prompt text. An audit found that it counted 41 agents that changed no code and missed 14 that did. The current rule looks at edits and commits. On 24 random agents, labelled from their prompt and last message with the rule's answer hidden, it agreed on 23. The miss is a website task counted as a builder. One person labelled them once, and `label_sample.py` redraws the same sample.

## Review

| Reviewer | Point | Response |
|---|---|---|
| Advisor model, 2026-12-19 | The audit used the same rule it was checking | Blind labels added |
| Advisor model, 2026-12-19 | Any commit counted as building | Limited to ruru worktrees, with a test |
| Advisor model, 2026-12-19 | Lock waits look like idle time | A dispatch-to-ship measure was added, then removed: one ticket made up most of it |
| Advisor model, 2026-12-19 | Prediction 1 is not an outcome | Relabelled |
| `ruru-research`, [2026-12-19](https://github.com/yash-srivastava19/ninox/pull/43#issuecomment-7861110338) | The dispatch measure rested on one stale ticket | Confirmed and removed |
| `ruru-research` | Landing failures aren't a measure of bad work | Confirmed. Split by cause, with the limit written down |
| `ruru-research`, [round 2](https://github.com/yash-srivastava19/ninox/pull/43#issuecomment-7861158085) | The rework count included merges from main, which would count against two builders | Confirmed. Only fix, feat and perf commits count now, and the result matches the reviewer's reading of 14 PRs. The November figure fell from 17 of 54 to 9 of 54 |
| `ruru-research`, round 2 | Both halves of a pair need the same power source | Accepted, see 003 |
| `ruru-research` | Randomize pairs of issues, and time both to landing | Accepted as the next design. This pilot supplies the spread |
| Yash | Requested | |
