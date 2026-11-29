# ninox on top of pstack

Status: proposal, 2026-11-25. Nothing in this file is built unless it says so.

Goal: anyone can use ninox for any project. pstack does the thinking. ninox is the hard layer around it: programs that enforce, measure and remember.

## The split

| pstack (judgment, read by the model) | ninox (hard, run as programs) |
|---|---|
| Skills and playbooks: how to build a feature, fix a bug, review, hillclimb, eval | Commands with exit codes: dispatch, checkpoint, review, ship, land |
| `interrogate`: several models review and a lead sorts the findings | Gates that cannot be talked out of: path-scoped, audit mode, sanitizers, size caps, a clean-tree check |
| `correct`: fix each repeated mistake at the highest level that works | The rule table with an enforcer for each rule, and a check that a rule without one is flagged |
| `hillclimb` and `eval`: one change, one measurement, keep or revert; blind comparison | The ledger and the report that supply the measurement across runs |
| `statechart`: draw a state machine a person can review | The ticket lifecycle derived from evidence, never stored |
| `~/.claude/rules/pstack-models.md`: which model for which role | Runner adapters that read that file, never a second copy |

pstack's own principle "encode lessons in structure" is the line between them. A lesson that a program can enforce belongs in ninox. A judgment call stays a pstack skill.

ninox never reimplements a pstack skill. It names the skill in the agent prompt and records the outcome.

## What ninox adds that pstack does not have

1. A durable record across runs: the ledger, with the harness version on every row. pstack keeps a decision log per run.
2. Enforcement that a model cannot skip: locks per PR, gates by path, `./x audit`, a dirty-tree check before a handoff.
3. Per-project configuration, so the same harness serves any project.
4. Measurement of the harness itself, so a change to a prompt or a rule is kept only when the data says it helped.

## Any project

The generic harness mentions no project. Everything specific lives in a project directory outside the ninox source: `~/.config/ninox/projects/<name>/` with `project.toml` (gates, tracker, size caps, risk classes), `rules.md`, `replays/`, and `brief.md`. The project's own repo stays clean, as the original brief requires, and ninox's source repo holds no one's project.

Commands for a newcomer:

- `ninox init`: detect the remote, the forge login, the tracker and the check command, and write the project directory.
- `ninox <project> doctor`: check the forge CLI, the tracker key, the runner login and the config, and name the real cause of any failure.
- `ninox <project> baseline`: read the project's git and PR history and print the numbers before ninox touched anything.
- `ninox <project> report`: the ledger as a table, split by harness version.

## Review

Today one model attacks a PR. Review becomes the verifier plus pstack's `interrogate` with two model families, and the ledger records each finding with the model that raised it. A finding two models raise independently counts for most. This is already what caught nine wrong proofs in one RUR-290 slice that a single model had missed.

## Improvement

1. The ledger gives the metrics: fix rounds, commits the lead added after a handoff, tokens, gate results, bugs found per model, bugs that escaped to a later PR.
2. A change to a prompt, a rule or a gate is tried as pstack's `eval` playbook describes: blind, against a baseline that gets the same budget, on tasks the change was not tuned on.
3. Kept changes go through `hillclimb`'s discipline: one change, one measurement, keep or revert, a log row either way.
4. `reflect` proposes edits from transcripts and ledger rows. A person approves them.

Until the ledger holds enough rows, ninox says so and claims no improvement.

## Order

1. `report` over the ledger (small, works for any config layout).
2. The project directory, and move ruru's text and data out of the generic harness; give the tests a neutral fixture project.
3. Verifier and interrogate verdicts as ledger events, per model.
4. The rule table with an enforcer column, and a check that lists rules with none.
5. An experiment command that wraps `eval` and `hillclimb` around ledger metrics.
6. Runner adapters (Claude Code first) reading `pstack-models.md`.
7. `init`, `doctor`, `baseline`, and the README written against the finished commands.

## What I have and have not read

Read in full: poteto-mode, interrogate, correct, the hillclimb and eval playbooks, statechart, the Claude Code adapter. Skimmed: reflect, arena. Not read yet: autopilot-full, orchestrate, shipping, babysit, how, swarm, architect, show-me-your-work, benchmark-checklist. The first two are the closest to what ninox's ticket-to-PR loop does, so they come next.
