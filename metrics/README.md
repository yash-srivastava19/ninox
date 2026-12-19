A metric is any command that prints one JSON line:

    {"name": "builders_shipped_under_cap", "value": 10, "better": "higher"}

`better` is `higher` or `lower`. ninox keeps no metric logic; projects list their metric commands.

## Harness metrics

`python3 -I metrics/harness.py SINCE [UNTIL]` measures how the ruru lead and its builders work. It prints one JSON line per metric. Dates are `YYYY-MM-DD`, in UTC, and `UNTIL` is excluded.

It reads Claude and codex transcripts, the autoland log, the heavy lock log, GitHub and Linear. Queue and decision counts describe now, so they appear only when the range ends today.

Limits:

- A builder is a Claude subagent that edited or committed ruru code, or a codex run in a ruru worktree. Verifiers and research agents are not builders.
- Builder hours leave out any silence over 10 minutes, so long waits for the heavy lock aren't counted. No metric covers that gap yet.
- `landed_without_failure` counts failed autoland attempts, not bad work. `failed_attempts` splits them into gate, conflict and setup.
- `prs_code_changed_after_first_ship` counts `fix`, `feat` and `perf` commits, not merges from main. It misses rework done before the first ship. In the runner trial it saw 1 of 4 reworked PRs.
- `lock_wait_minutes` has data from 2026-12-19.
- A range with few pull requests is noisy. Compare counts, not only ratios.

## Runners

A runner is `claude`, `codex` or `grok`. `projects/<name>.toml` sets one per role with top-level keys `builder_runner` and `verifier_runner`, both default `claude`.

- `ninox <project> dispatch <id> [--runner R]` builds with R. For `claude` it only prints the worktree and prompt paths and the lead starts the agent. For `codex` it runs `codex exec -C <worktree> -s workspace-write --add-dir <repo git dir> --add-dir <ninox cache>` with the prompt on stdin: no network, and `-m $NINOX_MODEL` when set. For `grok` it runs headless `grok --prompt-file <prompt> --cwd <worktree> --permission-mode dontAsk` with `--allow` rules (edit and write under the worktree, `cargo`, `git`, `ninox`, `./x`) and `--deny` rules (`git push`, `sudo`, `rm -rf`), not `--always-approve`; grok's own sandbox profile is left at its default and web search is off. The final message goes to `<worktree>.last-message.md` beside the prompt.
- `ninox <project> review N [--runner R] [--findings K]` records the verifier runner (default `verifier_runner`) and the number of verifier findings.
- `ninox <project> runners` prints, per builder runner (the `runner` of its ship rows): PRs shipped, first-time gate pass (the PR's first review row has every gate `pass`) and mean `findings` (the PR's latest non-null value; `n/a` when none).

Dispatch, ship and land rows carry the builder runner (set at dispatch, kept for the ticket); review rows carry the verifier runner. Only `claude` rows have `tokens`; other runners record null.

## Run ledger

Live rows go to `~/.cache/ninox/<project>/ledger.jsonl`, one JSON line per step, appended by `dispatch`, `review`, `ship` and `land`, so a run never dirties a ninox checkout. `metrics/ledger.jsonl` in the repo holds only the backfill baseline (`source: backfill`). Rows are never rewritten. `ninox <project> ledger` reads both files and prints event counts and the latest `harness_version`.

| Field | Meaning |
|---|---|
| `ts` | RFC3339 UTC time of the step |
| `project` | project name |
| `event` | `dispatch`, `review`, `ship` or `land` |
| `ticket` | issue id such as `RUR-210`, or null |
| `pr` | PR number, or null |
| `head` | PR or branch head sha when known |
| `harness_version` | `<hash of agents/*.md and learn/rules.md>-<ninox sha>`; null for backfill |
| `risk_class` | `checker_emitter_runtime`, `hints_docs_parser_wording` or `golden_only`, from the paths changed against the base; null when unknown |
| `runner` | `claude`, `codex` or `grok`; see Runners. Builder runner on dispatch, ship and land rows, verifier runner on review rows |
| `model` | env `NINOX_MODEL`, or null |
| `tokens` | `input`, `cache_read`, `cache_write`, `output` summed over the ticket's agents, or null |
| `gates` | gate name to `pass` or `fail`, on review and land rows |
| `source` | `live` or `backfill` |
| `finding` | backfill ship rows only: a bug caught before landing |
| `findings` | review rows only, from `--findings`: verifier findings on that head, absent when not given |
| `lead_changed_commits` | land rows only: commits on the PR head after the head in the ship row, null if no ship row |
