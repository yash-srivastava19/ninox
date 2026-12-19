# 001: a stocked queue and two builders

Status: running as a pilot since 2026-12-19. This protocol was written a few hours after the start, before any result was read. It can't prove that two builders are better.

## Question

Does keeping five ready issues in Todo let `ruru-lead` keep two builders busy, without more failed work?

## Evidence so far

| | 2026-11-23 to 12-03 | 2026-12-15 to 12-19 |
|---|---|---|
| Active builder time with two or more running | 51% of 17.5 h | 14% of 2.0 h |
| Dispatch-to-ship time with two or more open | 30% of 111.8 h | 5% of 100.8 h |
| PRs landed without a failed attempt | 28 of 42 | 12 of 13 |
| Ready builder issues | not recorded | 1 at the start of the trial |

The periods differ in project phase, model mix and Yash's hours, so this is a correlation.

## Predictions

1. **Was the change made?** Active time with two or more builders rises above 50%. Dispatching two at once raises this by itself, so it checks the setup and isn't a benefit.
2. **Did quality hold?** At most 2 of the first 15 PRs fail to land.

Lock wait is reported without a prediction. It has no baseline, because logging began on 2026-12-19.

## What counts

- **Unit:** the issue, for rework, failed landings and lead commits. The day is too noisy: from 2026-11-23, PRs per lead day have mean 5.1 and standard deviation 4.8.
- **Range:** the first 15 PRs dispatched after 2026-12-19 10:00 IST, or 10 lead days, whichever comes first.
- **Exclusions:** none. A failure caused by the setup counts, with its cause noted.
- **PRs per day** is reported and decides nothing.

## Decision

- Prediction 1 fails: the queue wasn't the constraint. Look at the lock and at the lead's dispatching.
- Both predictions hold: keep it provisionally and run a controlled comparison.
- Prediction 2 fails: go back to one builder and read every failure.

## What this can't show

- The old rule, "undo below 4.5 PRs a day", is withdrawn. In a simulation from recent days it rejected a true doubling 58% of the time (`power.py`).
- "More than 2 of 15" is a weak alarm. It fires 11% of the time at a true failure rate of 8%, and 60% at 20%.
- The trial issues are small fixes, so they may land more easily than the baseline's.
- The lead knows about the trial.
- The two overlap measures err in opposite directions. Active time drops a builder that is silent for over 10 minutes. Dispatch-to-ship time includes nights and abandoned work, and older dispatches are missing from the ledger.

## How the builder measure was checked

The first version matched the prompt text. An audit found that it counted 41 agents that changed no code and missed 14 that did. The current rule looks at edits and commits. On 24 random agents, labelled from their prompt and last message with the rule's answer hidden, it agreed on 23. The miss is a website task counted as a builder. One person labelled them once, and `label_sample.py` redraws the same sample.

## Review

| Reviewer | Point | Response |
|---|---|---|
| Advisor model, 2026-12-19 | The audit used the same rule it was checking | Blind labels added |
| Advisor model, 2026-12-19 | Any commit counted as building | Limited to ruru worktrees, with a test |
| Advisor model, 2026-12-19 | Lock waits look like idle time | Dispatch-to-ship measure added |
| Advisor model, 2026-12-19 | Prediction 1 is not an outcome | Relabelled |
| `ruru-research` | Requested | |
| Yash | Requested | |
