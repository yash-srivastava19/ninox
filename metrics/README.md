A metric is any command that prints one JSON line:

    {"name": "builders_shipped_under_cap", "value": 10, "better": "higher"}

`better` is `higher` or `lower`. ninox keeps no metric logic; projects list their metric commands.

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
| `runner` | `claude` |
| `model` | env `NINOX_MODEL`, or null |
| `tokens` | `input`, `cache_read`, `cache_write`, `output` summed over the ticket's agents, or null |
| `gates` | gate name to `pass` or `fail`, on review and land rows |
| `source` | `live` or `backfill` |
| `finding` | backfill ship rows only: a bug caught before landing |
| `lead_changed_commits` | land rows only: commits on the PR head after the head in the ship row, null if no ship row |

## Worker checks

From the ticket worktree, run `ninox ruru gates check lint` using the Ninox binary named in the builder prompt. With no gate names, `gates` runs the configured ship gates. An explicit list runs the named project gates in the given order and reports each result. The command exits nonzero if any gate fails and prints the directory containing numbered logs for commands that ran. Each failure preview is capped at 2,000 characters. The logs contain the output emitted by `./x`, which can summarize its own subprocesses.

See the [scorecard](scorecard.md#worker-gate-benchmark-2026-11-27) for the gate benchmark and worker replay protocol.
