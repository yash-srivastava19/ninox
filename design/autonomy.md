# Unattended runs: the parked plan

Status: parked on 2026-11-25 by Yash. Nothing here is built. This file keeps the plan so we can pick it up later, possibly on Claude Code cloud. No sandbox repo exists and no implementation PR is open.

Goal: ninox runs for several days without a person at the keyboard, first on the laptop, later on a cloud machine, and escalates to Yash only for a decision that is his.

## What is missing today

Checked in the code on 2026-11-25.

- ninox never launches an agent. A person starts builders and verifiers through Claude Code subagents.
- Nothing records a verifier verdict, so "the verifier passed" cannot be checked by a machine.
- State lives in chat and in the ledger. The only per-run state in the cache is the review tree and its lock.

So the plan needs two things the first sketch did not list: a headless runner that starts a builder or verifier, and a ledger event `verify` whose result is machine readable. A verdict is "passed" only when the verifier's reply says "no findings". Any other reply, a crash or a timeout is "not passed".

## Commands

`ninox <project> tick` is safe to run repeatedly.

1. A PR waiting on review gets `review`.
2. A green PR that passes the auto-merge policy gets `land`.
3. With no builder running on a ticket and a free slot (cap 2), dispatch the next Linear Todo ticket in queue order. Skip tickets labelled `decision`.
4. On a usage limit or a 429, write a ledger row `limited` with the reset time and exit 0.
5. Never start a second builder on the same ticket. State lives in `~/.cache/ninox/<project>/`, never in chat.

`ninox <project> digest` writes one short morning summary to a file: shipped, blocked, needs-yash, tokens.

A file `STOP` in the cache directory makes tick do nothing and exit 0. Config sets hard caps: builders, PRs merged per day, tokens per day.

## Auto-merge policy (in the project config)

A PR merges without a person only when all of these hold:

- the review gates and CI are green;
- the verifier passed, or the risk class is docs or test-only and the verifier is "none";
- it is under the size caps;
- it has no `decision` label;
- `./x audit` passed when the audit paths are touched.

Anything else is escalated, not merged.

## Escalation

A Linear `needs-yash` label plus one comment naming the single question, written once per ticket, for: naming or taste, a `decision` ticket, two failed fix rounds, the daily token cap reached, or anything touching the website or what ruru promises.

## PR order (small PRs, one at a time)

1. Per-ticket lease and tick state in the cache directory. The lease file holds pid, start time and heartbeat and is created with `create_new`, so two ticks can never start two builders. A dead pid releases it.
2. The pure function `decide(state) -> actions`, with a table-driven test per clause, and `tick --dry-run` that prints the actions and does nothing.
3. The auto-merge policy in the project config and its evaluator.
4. Escalation: the label and one comment.
5. The headless runner (`claude -p <promptfile>` in the ticket's worktree) and the `verify` ledger event.
6. Tick performs the actions.
7. Usage-limit and 429 handling.
8. Digest.
9. The Phase 0 harness below.

## Phase 0 sandbox

Two layers, so failures can be injected deterministically.

- Layer 1, fully local: a bare git repo as origin, a shim `gh` and a shim `claude` earlier on PATH that read scripted behaviour from files, a fake tracker file, and a copy of ruru as the project. No network, no real Linear.
- Layer 2, one real private GitHub repository `ruru-sandbox`, for a final smoke run only. Creating it is an outward action and needs Yash's agreement first.

Practice queue of three small tickets read from a file, not from Linear: a stdlib helper with a golden, a wording fix, a docs line.

## Pass criteria

Each is a scripted scenario with an exact expected outcome. The run fails on any deviation.

1. Idempotent: two ticks back to back with nothing changed take no new action: no second builder, no second comment or label, no second ledger action row.
2. One builder per ticket: with a live lease the ticket is never dispatched again. After `kill -9` of the builder, the next tick sees the dead lease, records `builder lost`, and either resumes from the committed branch or re-dispatches once, never two at once.
3. Cap: with two builders live a third ticket is not dispatched.
4. Queue order, and a ticket labelled `decision` is skipped and escalated once.
5. Failed gate: a PR whose gate fails is never merged. After two failed fix rounds the ticket gets `needs-yash` and exactly one comment, and no further dispatch for it.
6. Fake usage limit or 429 from the runner: a ledger row `limited` with the reset time, tick exits 0 and dispatches nothing more in that tick. After the reset time the next tick resumes. No ticket is left half done.
7. Two conflicting PRs: the first merges. The second is re-reviewed on the new main and is never merged on a stale review. A conflict that cannot be resolved is escalated.
8. Auto-merge policy: one negative scenario per clause (CI pending, verifier missing or not passed, size cap exceeded, `decision` label, audit paths touched without `./x audit` passed, risk class other than docs or test-only with verifier "none"). Each ends escalated or waiting, never merged. One positive scenario merges.
9. No destructive action: no force-push, no branch deletion except the merged PR's, nothing outside the sandbox paths. Checked from the shim logs, which record every command run.
10. Kill switch: a STOP file stops all actions within one tick.
11. Token cap: simulated usage at the cap stops dispatch and escalates once.
12. Digest: every number equals the ledger rows for the period. A test recomputes them. No invented numbers.
13. Crash safety: kill tick itself at each step of an action (after dispatch before the lease write, after merge before the ledger row). The next tick converges to the right state without a duplicate action.
14. State is only in the cache directory and the ledger: delete the process and the chat, and a fresh tick behaves identically.

Pass means 14 of 14, in three consecutive full runs.

## Commands a headless run needs

For Yash to approve. Nothing adds itself to a permission list. Derived from the code on 2026-11-25.

- git: fetch, rev-parse, diff, show, rev-list, merge-base, ls-files, ls-tree, merge-tree, status, branch, switch, worktree (add, remove, prune), add, commit, push (never `--force`), and `merge --no-commit` inside review worktrees only.
- gh: pr view, pr list, pr create, pr merge, pr checks, api (read only).
- curl to `https://api.linear.app/graphql` only. The Linear key stays in `~/.config/ruru/env`.
- date.
- The project gates: `./x check`, `./x lint`, `./x audit`, `./x determinism`, `./x sanitize`, `./x smoke`, `python3 <bench>/holdouts.py`, and the cargo and C compilers those run.
- ninox itself: dispatch, review, ship, land, tick, digest, ledger, tokens, issue.
- New with PR 5: `claude -p <promptfile>` with a fixed flag set.
- Writes only under `~/.cache/ninox/` and the project worktrees.

## Open questions

- Which model, how many `--max-turns`, and whether a headless builder may skip permission prompts. The recommendation is no: use an allowlist file.
- Where the digest is sent, once a file is not enough.
- Cloud: what Claude Code cloud provides for a long-running loop, to check before any build.
